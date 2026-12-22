//! Sending files (`ApiWrap::sendFiles`): photos and videos, alone or in
//! albums of up to ten, and files, grouped the way tdesktop groups them
//! (`Ui::DivideByGroups`). TDLib uploads them and reports the progress
//! through `updateFile`.

use crate::session::rounds::{Outbox, Staged};
use std::fs::File;
use std::future::Future;
use std::io;
use std::io::Seek as _;
use std::ops::Range;
use std::path::PathBuf;

use base64::Engine as _;
use td_api::enums::{InputFile, InputMessageContent};
use td_api::functions::{SendMessage, SendMessageAlbum};
use td_api::types::{
    FormattedText, InputDocument, InputFileLocal, InputMessageDocument, InputMessagePhoto,
    InputMessageVideo, InputMessageVoiceNote, InputPhoto, InputVideo, InputVoiceNote,
};

use crate::ids::{ChatId, MessageId};
use crate::message::Topic;
use crate::send::{SendOptions, reply};
use crate::session::{RequestError, Session};
use crate::thread::Key;

/// An album holds at most this many (`kMaxAlbumCount`).
pub const MAX_ALBUM_COUNT: usize = 10;

/// How a file goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttachmentKind {
    /// Compressed by the server, shown as a photo.
    Photo {
        width: u32,
        height: u32,
    },
    Video,
    /// As it is, whatever it holds.
    File,
}

#[derive(Debug)]
pub enum AttachmentSource {
    /// Never remove a path selected by the user.
    Original(PathBuf),
    /// Unnamed scratch; the OS releases this even if the process exits.
    Temporary { data: File, name: String },
}

impl AttachmentSource {
    pub fn open(&self) -> io::Result<File> {
        match self {
            Self::Original(p) => File::open(p),
            Self::Temporary { data, .. } => {
                let mut reader = data.try_clone()?;
                reader.rewind()?;
                Ok(reader)
            }
        }
    }
}

#[derive(Debug)]
pub struct Attachment {
    pub source: AttachmentSource,
    pub kind: AttachmentKind,
}

/// Whether consecutive files of one kind go as one album.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grouping {
    Albums,
    Separate,
}

/// What an album holds (`Ui::AlbumType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Album {
    PhotoVideo,
    Files,
}

fn album_of(kind: AttachmentKind, grouping: Grouping) -> Option<Album> {
    match (grouping, kind) {
        (Grouping::Separate, _) => None,
        (Grouping::Albums, AttachmentKind::Photo { .. } | AttachmentKind::Video) => {
            Some(Album::PhotoVideo)
        }
        (Grouping::Albums, AttachmentKind::File) => Some(Album::Files),
    }
}

/// Runs of attachments, each with its album if it has more than one; a
/// run without one goes file by file (`GroupRanges`).
fn groups(attachments: &[Attachment], grouping: Grouping) -> Vec<(Range<usize>, Option<Album>)> {
    let mut result = Vec::new();
    let mut from = 0;
    let mut album = None;
    for (index, attachment) in attachments.iter().enumerate() {
        let next = album_of(attachment.kind, grouping);
        let count = index - from;
        if (count > 0 && album != next) || (album.is_some() && count == MAX_ALBUM_COUNT) {
            result.push((from..index, album.filter(|_| count > 1)));
            from = index;
        }
        album = next;
    }
    let count = attachments.len() - from;
    if count > 0 {
        result.push((from..attachments.len(), album.filter(|_| count > 1)));
    }
    result
}

/// Where the caption goes: on the last group, its first item in a photo
/// and video album, else its last (`SendFilesBox::send`).
fn captioned(groups: &[(Range<usize>, Option<Album>)]) -> Option<usize> {
    let (range, album) = groups.last()?;
    Some(if *album == Some(Album::PhotoVideo) {
        range.start
    } else {
        range.end - 1
    })
}

fn content(kind: AttachmentKind, input: InputFile, caption: Option<String>) -> InputMessageContent {
    let file = Box::new(input);
    let caption = caption.map(|text| {
        Box::new(FormattedText {
            text,
            entities: Vec::new(),
        })
    });
    let side = |side: u32| i32::try_from(side).unwrap_or(0);
    match kind {
        AttachmentKind::Photo { width, height } => {
            InputMessageContent::InputMessagePhoto(InputMessagePhoto {
                photo: Box::new(InputPhoto {
                    photo: file,
                    thumbnail: None,
                    video: None,
                    added_sticker_file_ids: Vec::new(),
                    width: side(width),
                    height: side(height),
                }),
                caption,
                show_caption_above_media: false,
                self_destruct_type: None,
                has_spoiler: false,
            })
        }
        // shortcut: no duration, size or thumbnail; read them with the video decoder in M5.
        AttachmentKind::Video => InputMessageContent::InputMessageVideo(InputMessageVideo {
            video: Box::new(InputVideo {
                video: file,
                thumbnail: None,
                cover: None,
                start_timestamp: 0,
                added_sticker_file_ids: Vec::new(),
                duration: 0,
                width: 0,
                height: 0,
                supports_streaming: false,
            }),
            caption,
            show_caption_above_media: false,
            self_destruct_type: None,
            has_spoiler: false,
        }),
        // shortcut: music and GIFs go as files too; as audio and animations with the media work in M5.
        AttachmentKind::File => InputMessageContent::InputMessageDocument(InputMessageDocument {
            document: Box::new(InputDocument {
                document: file,
                thumbnail: None,
                disable_content_type_detection: true,
            }),
            caption,
        }),
    }
}

impl Session {
    /// Sends `attachments` to the chat or topic `to`, replying to
    /// `reply_to`, with `caption` where tdesktop puts it; one group at a
    /// time, so they arrive in order.
    pub async fn send_files(
        &self,
        to: Key,
        reply_to: Option<MessageId>,
        attachments: Vec<Attachment>,
        caption: &str,
        grouping: Grouping,
        options: SendOptions,
    ) -> io::Result<()> {
        let Key { chat, topic } = to;
        for batch in batches(attachments, caption, grouping, self.rounds.as_ref()) {
            let (mut contents, mut pending) = batch?;
            let handed_off = std::mem::take(&mut pending.0);
            let result = if contents.len() > 1 {
                self.client()
                    .request(&SendMessageAlbum {
                        chat_id: chat.0,
                        topic_id: topic.map(|t| Box::new(t.to_td())),
                        reply_to: reply(reply_to),
                        options: options.to_td(),
                        input_message_contents: contents,
                    })
                    .await
                    .map(drop)
                    .map_err(RequestError::from)
            } else {
                let Some(content) = contents.pop() else {
                    unreachable!("nonempty group")
                };
                self.send_recording(to, reply_to, content, options).await
            };
            if result
                .as_ref()
                .is_err_and(RequestError::definitely_rejected)
            {
                for staged in handed_off {
                    staged.discard();
                }
            }
            result.map_err(io::Error::other)?;
        }
        Ok(())
    }
}

/// Albums use one request. Ungrouped files each need their own request.
fn request_sizes(groups: Vec<(Range<usize>, Option<Album>)>) -> impl Iterator<Item = usize> {
    groups.into_iter().flat_map(|(range, album)| {
        let size = if album.is_some() { range.len() } else { 1 };
        range.step_by(size).map(move |_| size)
    })
}

/// Prepare just one request at a time. Dropping an unsubmitted batch releases its scratch files.
fn batches<'a>(
    attachments: Vec<Attachment>,
    caption: &'a str,
    grouping: Grouping,
    outbox: Option<&'a Outbox>,
) -> impl Iterator<Item = io::Result<(Vec<InputMessageContent>, Unsubmitted)>> + 'a {
    let groups = groups(&attachments, grouping);
    let caption = caption.trim();
    let caption_at = captioned(&groups).filter(|_| !caption.is_empty());
    let mut files = attachments.into_iter().enumerate();
    request_sizes(groups).map(move |size| {
        let mut pending = Unsubmitted::default();
        let mut contents = Vec::with_capacity(size);
        for (index, item) in files.by_ref().take(size) {
            let file = pending.input(&item.source, outbox)?;
            let caption = (caption_at == Some(index)).then(|| caption.to_owned());
            contents.push(content(item.kind, file, caption));
        }
        Ok((contents, pending))
    })
}

// If preparing the next member of an album fails, nothing in this batch was submitted.
#[derive(Default)]
struct Unsubmitted(Vec<Staged>);
impl Unsubmitted {
    fn input(
        &mut self,
        source: &AttachmentSource,
        outbox: Option<&Outbox>,
    ) -> io::Result<InputFile> {
        Ok(match source {
            AttachmentSource::Original(path) => InputFile::Local(InputFileLocal {
                path: path.to_string_lossy().into_owned(),
            }),
            AttachmentSource::Temporary { name, .. } => {
                let staged = outbox
                    .ok_or(io::ErrorKind::NotFound)?
                    .stage_reader(source.open()?)?;
                let input = staged.input_named(name);
                self.0.push(staged);
                input
            }
        })
    }
}
impl Drop for Unsubmitted {
    fn drop(&mut self) {
        for staged in self.0.drain(..) {
            staged.discard();
        }
    }
}

/// A recorded voice message (`inputMessageVoiceNote`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceNote {
    /// OGG Opus, one channel.
    pub path: PathBuf,
    pub duration: std::time::Duration,
    /// 5 bits per value.
    pub waveform: Vec<u8>,
}

impl Session {
    /// Imports a square MP4 into TDLib's managed file cache. A local
    /// sendMessage reply is not confirmation that TDLib has read the source.
    pub async fn send_round(
        &self,
        key: Key,
        reply_to: Option<MessageId>,
        path: &std::path::Path,
        duration: std::time::Duration,
    ) -> std::io::Result<()> {
        let outbox = self.rounds.as_ref().ok_or(std::io::ErrorKind::NotFound)?;
        let staged = outbox.stage(path)?;
        let content =
            InputMessageContent::InputMessageVideoNote(td_api::types::InputMessageVideoNote {
                video_note: Box::new(td_api::types::InputVideoNote {
                    video_note: Box::new(staged.input_named("round.mp4")),
                    thumbnail: None,
                    duration: duration.as_secs().clamp(1, 60) as i32,
                    length: 384,
                }),
                self_destruct_type: None,
            });
        let result = self
            .send_recording(key, reply_to, content, SendOptions::default())
            .await;
        // A rejected request cannot need the source. If the connection closed
        // before answering, TDLib may have queued the message for restart.
        if result
            .as_ref()
            .is_err_and(RequestError::definitely_rejected)
        {
            staged.discard();
        }
        result.map_err(std::io::Error::other)
    }

    /// Sends `voice` to `chat` or its topic, replying to `reply_to`.
    pub fn send_voice(
        &self,
        chat: ChatId,
        topic: Option<Topic>,
        reply_to: Option<MessageId>,
        voice: &VoiceNote,
        options: SendOptions,
    ) -> impl Future<Output = Result<(), RequestError>> + Send + use<> {
        let content = InputMessageContent::InputMessageVoiceNote(InputMessageVoiceNote {
            voice_note: Box::new(InputVoiceNote {
                voice_note: Box::new(InputFile::Local(InputFileLocal {
                    path: voice.path.to_string_lossy().into_owned(),
                })),
                duration: i32::try_from(voice.duration.as_secs()).unwrap_or(i32::MAX),
                // TDLib's JSON carries bytes in base64.
                waveform: base64::engine::general_purpose::STANDARD.encode(&voice.waveform),
            }),
            caption: None,
            self_destruct_type: None,
        });
        self.send_recording(Key { chat, topic }, reply_to, content, options)
    }

    fn send_recording(
        &self,
        key: Key,
        reply_to: Option<MessageId>,
        content: InputMessageContent,
        options: SendOptions,
    ) -> impl Future<Output = Result<(), RequestError>> + Send + use<> {
        let Key { chat, topic } = key;
        let request = self.client().request(&SendMessage {
            chat_id: chat.0,
            topic_id: topic.map(|topic| Box::new(topic.to_td())),
            reply_to: reply(reply_to),
            options: options.to_td(),
            reply_markup: None,
            input_message_content: Box::new(content),
        });
        async move { request.await.map(drop).map_err(RequestError::from) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn attachment(kind: AttachmentKind) -> Attachment {
        Attachment {
            source: AttachmentSource::Original(PathBuf::from("/tmp/x")),
            kind,
        }
    }

    fn local(kind: AttachmentKind) -> InputMessageContent {
        content(
            kind,
            InputFile::Local(InputFileLocal {
                path: "selected".into(),
            }),
            None,
        )
    }
    const PHOTO: AttachmentKind = AttachmentKind::Photo {
        width: 10,
        height: 10,
    };

    #[test]
    fn album_prepare_failure_discards_only_generated_scratch() -> io::Result<()> {
        use std::io::Write as _;
        let dir = tempfile::tempdir()?;
        let original = dir.path().join("selected.txt");
        std::fs::write(&original, b"user document")?;
        let staged = dir.path().join("out");
        let outbox = Outbox::new(staged.clone());
        let mut batch = Unsubmitted::default();
        assert!(matches!(
            batch.input(&AttachmentSource::Original(original.clone()), None)?,
            InputFile::Local(_)
        ));
        let mut data = tempfile::tempfile()?;
        data.write_all(b"clipboard")?;
        let source = AttachmentSource::Temporary {
            data,
            name: "image.png".into(),
        };
        let InputFile::Generated(file) = batch.input(&source, Some(&outbox))? else {
            panic!("temporary uploads must be generated");
        };
        assert_eq!(file.original_path, "image.png");
        assert_eq!(file.expected_size, 9);
        let start = std::fs::read_dir(&staged)?
            .next()
            .expect("staged file")?
            .path();
        assert_eq!(std::fs::read(&start)?, b"clipboard");
        // A later member failed locally and the album was never handed to TDLib.
        assert!(batch.input(&source, None).is_err());
        drop(batch);
        assert!(original.exists() && !start.exists());
        Ok(())
    }

    #[test]
    fn document_mode_disables_automatic_media_detection() {
        let InputMessageContent::InputMessageDocument(message) = local(AttachmentKind::File) else {
            panic!("expected a document");
        };
        assert!(message.document.disable_content_type_detection);
        assert!(matches!(
            local(AttachmentKind::Video),
            InputMessageContent::InputMessageVideo(_)
        ));
        assert!(matches!(
            local(PHOTO),
            InputMessageContent::InputMessagePhoto(_)
        ));
    }

    #[test]
    fn batches_keep_files_separate_and_caption_only_the_last() -> io::Result<()> {
        let files = (0..3).map(|_| attachment(AttachmentKind::File)).collect();
        let mut requests = batches(files, " caption ", Grouping::Separate, None);
        for expected in [None, None, Some("caption")] {
            let (contents, _) = requests.next().expect("one request per file")?;
            let [InputMessageContent::InputMessageDocument(file)] = contents.as_slice() else {
                panic!("expected one document");
            };
            assert_eq!(
                file.caption.as_ref().map(|text| text.text.as_str()),
                expected
            );
        }
        assert!(requests.next().is_none());
        Ok(())
    }

    #[test]
    fn albums_split_by_kind_and_at_ten() {
        let mut list: Vec<_> = (0..12).map(|_| attachment(PHOTO)).collect();
        list.push(attachment(AttachmentKind::Video));
        list.push(attachment(AttachmentKind::File));
        list.push(attachment(AttachmentKind::File));
        assert_eq!(
            groups(&list, Grouping::Albums),
            [
                (0..10, Some(Album::PhotoVideo)),
                (10..13, Some(Album::PhotoVideo)),
                (13..15, Some(Album::Files)),
            ]
        );
    }

    #[test]
    fn a_lone_item_or_no_grouping_goes_alone() {
        let list = [attachment(PHOTO), attachment(AttachmentKind::File)];
        assert_eq!(
            groups(&list, Grouping::Albums),
            [(0..1, None), (1..2, None)]
        );
        assert_eq!(groups(&list[..1], Grouping::Separate), [(0..1, None)]);
        let two = [attachment(PHOTO), attachment(PHOTO)];
        assert_eq!(groups(&two, Grouping::Separate), [(0..2, None)]);
    }

    #[test]
    fn the_caption_goes_first_in_an_album_and_last_among_files() {
        assert_eq!(captioned(&[(0..3, Some(Album::PhotoVideo))]), Some(0));
        assert_eq!(
            captioned(&[(0..1, None), (1..4, Some(Album::Files))]),
            Some(3)
        );
        assert_eq!(captioned(&[]), None);
    }
}
