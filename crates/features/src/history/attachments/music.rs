//! Music files in the history (`HistoryView::Document` for songs): the
//! circle downloads, then plays and pauses; "Performer – Title" above the
//! length, the transfer, or the time played.

use std::rc::Rc;

use gpui::Context;
use model::MessageId;
use model::message::{Content, Message};

use crate::history::HistoryView;
use crate::history::file_row::{FileRow, Thumb, Title, sound_status};
use crate::player::{Playlist, QueueItem, Sound, Track};
use crate::streaming::Playable;

impl HistoryView {
    /// A music message's row.
    // shortcut: no seek bar under the name while it plays, and the next song does not follow; with the player bar (rows 301, 302).
    pub(in crate::history) fn music(
        &self,
        message: &Message,
        cx: &Context<Self>,
    ) -> Option<FileRow> {
        let Content::Audio { name, music, .. } = &message.content else {
            return None;
        };
        let file = self
            .store
            .read(cx)
            .state()
            .chats()
            .current_file(&music.file);
        let playing = self.player.read(cx).sound_of(self.chat, message.id);

        let weak = cx.weak_entity();
        let (chat, id, file_id) = (message.chat, message.id, file.id);
        let playable = Playable::of(self.store.read(cx).session(), file);
        let (thumb, status) = sound_status(file, playing, music.duration, playable.is_some(), cx);
        let (performer, title) = music.parts(name);
        let track = Track::Song { performer, title };
        Some(FileRow {
            title: Title::Name(music.name(name)),
            status,
            is_unread: false,
            thumb,
            on_click: Rc::new(move |_, window, cx| {
                let _ = weak.update(cx, |this, cx| match thumb {
                    Thumb::Download => this.add_to_downloads(file_id, (chat, id), cx),
                    Thumb::Cancel { .. } => this.cancel_download(file_id, cx),
                    Thumb::Play | Thumb::Pause | Thumb::Document => {
                        if let Some(file) = &playable {
                            this.toggle_music(id, file, track.clone(), window, cx);
                        }
                    }
                });
            }),
        })
    }

    /// The loaded songs of this chat, oldest first.
    fn playlist(&self, cx: &Context<Self>) -> Rc<Playlist> {
        let store = self.store.read(cx);
        let songs = store
            .state()
            .history(self.key())
            .map(|history| {
                history
                    .messages()
                    .iter()
                    .filter_map(|message| QueueItem::song(message))
                    .collect()
            })
            .unwrap_or_default();
        Rc::new(Playlist {
            key: self.chat.into(),
            session: store.session().clone(),
            voice_store: None,
            items: songs,
        })
    }

    /// Pauses or resumes the song playing, or starts `message`'s, streamed
    /// while it downloads; a file on disk FFmpeg cannot play opens in the
    /// system player.
    fn toggle_music(
        &mut self,
        message: MessageId,
        file: &Playable,
        track: Track,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        if self.toggle_playing(message, cx) {
            return;
        }
        self.player.update(cx, |player, cx| player.stop(cx));
        let volume = crate::settings::song_volume(cx);
        match (self.stream(file, volume), file.path()) {
            (Some(player), _) => {
                let playlist = self.playlist(cx);
                self.play(message, (track, Some(playlist)), Sound::Music(player), cx);
            }
            (None, Some(path)) => self.open_file(path, window, cx),
            (None, None) => {}
        }
    }
}
