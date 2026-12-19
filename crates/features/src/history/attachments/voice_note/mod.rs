//! Voice messages in the history (`HistoryDocument` for voices): the circle
//! downloads, then plays and pauses; the waveform fills as it plays and a
//! click on it seeks; below, the length or the time played, with a dot
//! until someone listened.

pub(in crate::history) mod transcription;

use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use gpui::{Context, Window};
use model::MessageId;
use model::message::{Content, Message};

use crate::history::HistoryView;
use crate::history::documents::CLICKED_PRIORITY;
use crate::history::file_row::{FileRow, Thumb, Title, sound_status};
use crate::history::waveform::{OnSeek, Waveform};
use crate::player::{Origin, Playlist, QueueItem, Sound, Track};
use crate::store::spawn;
use crate::streaming::Playable;

impl HistoryView {
    /// A voice message's row once it is sent.
    pub(in crate::history) fn voice(
        &self,
        message: &Message,
        cx: &Context<Self>,
    ) -> Option<FileRow> {
        let Content::Voice { note, .. } = &message.content else {
            return None;
        };
        let file = self.store.read(cx).state().chats().current_file(&note.file);
        let playing = self.player.read(cx).sound_of(self.chat, message.id);
        let playable = Playable::of(self.store.read(cx).session(), file);
        let can_stream = playable.is_some();
        let (thumb, status) = sound_status(file, playing, note.duration, can_stream, cx);
        let is_unheard = !message.is_outgoing && !note.is_listened;
        let shown = match playing {
            Some(player) => player.progress(),
            // An incoming voice nobody played shows in the played color.
            None if is_unheard => 1.0,
            None => 0.0,
        };
        let weak = cx.weak_entity();
        let origin = Origin::of(message);
        let on_seek = playing.map(|_| -> OnSeek {
            let weak = weak.clone();
            Rc::new(move |share, _, cx| {
                let _ = weak.update(cx, |this, cx| {
                    if let Some(playing) = this.player.read(cx).current() {
                        playing.sound.seek(share);
                    }
                    cx.notify();
                });
            })
        });
        let (id, file_id) = (message.id, file.id);
        let duration = note.duration;
        Some(FileRow {
            title: Title::Waveform(Waveform {
                values: note.waveform.clone(),
                progress: shown,
                on_seek,
            }),
            status,
            is_unread: !note.is_listened,
            thumb,
            on_click: Rc::new(move |_, window, cx| {
                let _ = weak.update(cx, |this, cx| match thumb {
                    Thumb::Download => this.start_download(file_id, CLICKED_PRIORITY, cx),
                    Thumb::Cancel { .. } => this.cancel_download(file_id, cx),
                    Thumb::Play | Thumb::Pause | Thumb::Document => {
                        if let Some(file) = &playable {
                            if is_unheard {
                                this.mark_listened(id, cx);
                            }
                            this.toggle_voice((id, origin), file.clone(), duration, window, cx);
                        }
                    }
                });
            }),
        })
    }

    pub(in crate::history) fn mark_listened(&self, message: MessageId, cx: &mut Context<Self>) {
        let request = self
            .store
            .read(cx)
            .session()
            .open_message_content(self.chat, message);
        let task = spawn(request, cx);
        cx.spawn(async move |_, _| {
            if let Err(error) = task.await {
                tracing::warn!(%error, "marking a voice listened failed");
            }
        })
        .detach();
    }

    /// Pauses or resumes the voice playing, or starts `message`'s; one
    /// still downloading streams.
    fn toggle_voice(
        &mut self,
        (message, origin): (MessageId, Origin),
        file: Playable,
        duration: i32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.toggle_playing(message, cx) {
            return;
        }
        self.player.update(cx, |player, cx| player.stop(cx));
        let track = origin.track(self.store.read(cx).state().chats(), cx);
        let playlist = self.voice_playlist(Some(message), cx);
        if !(1..media::PREDECODE_VOICE_SECONDS).contains(&duration) {
            if let Some(player) = self.stream(&file, 100) {
                self.play(message, (track, playlist), Sound::Music(player), cx);
            } else if let Some(path) = file.path() {
                self.open_file(path, window, cx);
            }
            return;
        }
        let Some(path) = file.path().map(Path::to_path_buf) else {
            if let Some(player) = self.stream(&file, 100) {
                self.play(message, (track, playlist), Sound::Music(player), cx);
            }
            return;
        };
        let decoding = cx.background_executor().spawn({
            let path = path.clone();
            async move { media::decode(&path) }
        });
        cx.spawn_in(window, async move |this, cx| {
            let decoded = decoding.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let player = decoded
                    .inspect_err(|error| tracing::debug!(%error, "not an Opus voice"))
                    .ok()
                    .and_then(|decoded| {
                        media::Player::start(&decoded)
                            .inspect_err(|error| tracing::warn!(%error, "no audio output"))
                            .ok()
                    })
                    .map(Sound::Voice)
                    // MP3 and M4A voices stream as music do.
                    .or_else(|| this.stream(&file, 100).map(Sound::Music));
                match player {
                    Some(player) => this.play(message, (track, playlist), player, cx),
                    None => this.open_file(&path, window, cx),
                }
            });
        })
        .detach();
    }

    pub(in crate::history) fn voice_playlist(
        &self,
        voice: Option<MessageId>,
        cx: &Context<Self>,
    ) -> Option<Rc<Playlist>> {
        let store = self.store.read(cx);
        let state = store.state();
        let key = self.key();
        let items: Vec<_> = state
            .history(key)?
            .messages()
            .iter()
            .filter_map(|message| QueueItem::voice(message, state.chats(), cx))
            .collect();
        voice
            .is_none_or(|anchor| items.iter().any(|item| item.message == anchor))
            .then(|| {
                Rc::new(Playlist {
                    key,
                    session: store.session().clone(),
                    voice_store: Some(self.store.downgrade()),
                    items,
                })
            })
    }

    /// Pauses or resumes `message`'s sound; false when it does not play.
    pub(in crate::history) fn toggle_playing(
        &mut self,
        message: MessageId,
        cx: &mut Context<Self>,
    ) -> bool {
        let chat = self.chat;
        self.player
            .update(cx, |player, cx| player.toggle(chat, message, cx))
    }

    /// `file`'s sound from its start.
    pub(in crate::history) fn stream(
        &self,
        file: &Playable,
        volume: u8,
    ) -> Option<media::AudioPlayer> {
        file.audio(Duration::ZERO, volume)
            .inspect_err(|error| tracing::warn!(%error, "cannot play the file"))
            .ok()
    }

    /// Plays `sound` in the app's player, stopping what played.
    pub(in crate::history) fn play(
        &mut self,
        message: MessageId,
        (track, playlist): (Track, Option<Rc<Playlist>>),
        sound: Sound,
        cx: &mut Context<Self>,
    ) {
        let chat = self.chat;
        self.player.update(cx, |player, cx| {
            player.play((chat, message), track, sound, playlist, cx)
        });
    }
}
