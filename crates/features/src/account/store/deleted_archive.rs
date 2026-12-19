//! Per-account copies of message content. Incoming messages stay in memory
//! until TDLib reports a permanent deletion.

mod snapshot;

use std::collections::{BTreeSet, VecDeque};
use std::fmt;
use std::future::Future;
use std::io::{self, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use chacha20poly1305::{KeyInit, XChaCha20Poly1305, aead::AeadInPlace};
use model::message::{Content, Message};
use model::{ChatId, MessageId, UserId};
use serde::{Deserialize, Serialize};

use snapshot::{PollSnapshot, Snapshot, is_expired_placeholder};

const CANDIDATE_LIMIT: usize = 512;
const ARCHIVE_LIMIT: usize = 256;
const TEXT_BUDGET: usize = 1024 * 1024;
const TEXT_LIMIT: usize = 16 * 1024;
const MAX_FILE_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Clone, Serialize)]
pub(crate) struct Entry {
    chat: i64,
    message: i64,
    pub(crate) date: i32,
    pub(crate) author: String,
    content: Snapshot,
    #[serde(skip)]
    revision: i32,
}

#[derive(Deserialize)]
struct StoredEntry {
    chat: i64,
    message: i64,
    date: i32,
    #[serde(default)]
    author: String,
    /// Legacy archives stored only plain text.
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    content: Option<Snapshot>,
}

impl<'de> Deserialize<'de> for Entry {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let stored = StoredEntry::deserialize(deserializer)?;
        let content = match (stored.content, stored.text) {
            (Some(content), _) => content,
            (None, Some(text)) => Snapshot::Text { text },
            (None, None) => return Err(serde::de::Error::missing_field("content")),
        };
        Ok(Self {
            chat: stored.chat,
            message: stored.message,
            date: stored.date,
            author: stored.author,
            content,
            revision: 0,
        })
    }
}

impl Entry {
    fn is(&self, chat: ChatId, message: MessageId) -> bool {
        self.chat == chat.0 && self.message == message.0
    }

    pub(crate) fn describe(
        &self,
        strings: &i18n::Strings,
        chats: model::chats::ChatDirectory<'_>,
    ) -> String {
        self.content.describe(strings, chats, &self.author)
    }
}

fn snapshot_from(content: &Content) -> Option<Snapshot> {
    if is_expired_placeholder(content) {
        return None;
    }
    let snapshot = Snapshot::from(content);
    if matches!(&snapshot, Snapshot::Text { text } if text.is_empty()) {
        return None;
    }
    (snapshot.bytes() <= TEXT_LIMIT).then_some(snapshot)
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Saved {
    watched: BTreeSet<i64>,
    #[serde(with = "shared_entries")]
    entries: VecDeque<Arc<Entry>>,
}

// Clone snapshots without duplicating message and author strings.
mod shared_entries {
    use super::*;
    use serde::ser::SerializeSeq as _;

    pub(super) fn serialize<S: serde::Serializer>(
        entries: &VecDeque<Arc<Entry>>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let mut seq = serializer.serialize_seq(Some(entries.len()))?;
        for entry in entries {
            seq.serialize_element(entry.as_ref())?;
        }
        seq.end()
    }

    pub(super) fn deserialize<'de, D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> Result<VecDeque<Arc<Entry>>, D::Error> {
        VecDeque::<Entry>::deserialize(deserializer)
            .map(|entries| entries.into_iter().map(Arc::new).collect())
    }
}

pub(crate) struct Clear {
    chat: ChatId,
    messages: BTreeSet<i64>,
}

impl Clear {
    fn apply(&self, saved: &mut Saved) {
        saved
            .entries
            .retain(|entry| entry.chat != self.chat.0 || !self.messages.contains(&entry.message));
    }
}

type PendingWrite = Arc<Mutex<Option<(Arc<()>, Saved)>>>;

pub(crate) struct Archive {
    owner: UserId,
    path: PathBuf,
    cipher: Arc<XChaCha20Poly1305>,
    saved: Saved,
    candidates: VecDeque<Entry>,
    pending_write: PendingWrite,
}

impl fmt::Debug for Archive {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Archive").finish_non_exhaustive()
    }
}

impl Archive {
    pub(crate) fn load(directory: &Path, owner: UserId, key: &[u8; 32]) -> io::Result<Self> {
        let cipher = Arc::new(XChaCha20Poly1305::new(key.into()));
        let path = directory.join(format!("deleted-messages-{}.bin", owner.0));
        let mut saved = match std::fs::File::open(&path) {
            Ok(file) => {
                let mut bytes = Vec::new();
                file.take(MAX_FILE_BYTES + 1).read_to_end(&mut bytes)?;
                if bytes.len() as u64 > MAX_FILE_BYTES {
                    return Err(io::Error::other(
                        "deleted message archive exceeds its size limit",
                    ));
                }
                let (nonce, data) = bytes
                    .split_first_chunk::<24>()
                    .ok_or_else(|| io::Error::other("truncated archive"))?;
                let mut plain = data.to_vec();
                cipher
                    .decrypt_in_place(nonce.into(), b"", &mut plain)
                    .map_err(|_| io::Error::other("archive authentication failed"))?;
                serde_json::from_slice::<Saved>(&plain)?
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Saved::default(),
            Err(error) => return Err(error),
        };
        saved
            .entries
            .retain(|entry| entry.content.bytes() <= TEXT_LIMIT);
        while saved.entries.len() > ARCHIVE_LIMIT {
            saved.entries.pop_front();
        }
        trim_saved(&mut saved.entries);
        Ok(Self {
            owner,
            path,
            cipher,
            saved,
            candidates: VecDeque::new(),
            pending_write: Arc::default(),
        })
    }

    pub(crate) fn owner(&self) -> UserId {
        self.owner
    }

    pub(crate) fn watching(&self, chat: ChatId) -> bool {
        self.saved.watched.contains(&chat.0)
    }

    pub(crate) fn set_watching(&mut self, chat: ChatId, watching: bool) -> bool {
        if watching {
            self.saved.watched.insert(chat.0)
        } else {
            self.forget_candidates(chat);
            self.saved.watched.remove(&chat.0)
        }
    }

    pub(crate) fn entries(&self, chat: ChatId) -> impl Iterator<Item = &Entry> {
        self.saved
            .entries
            .iter()
            .rev()
            .filter(move |entry| entry.chat == chat.0)
            .map(Arc::as_ref)
    }

    pub(crate) fn stage_clear(
        &self,
        chat: ChatId,
    ) -> Option<(Clear, impl Future<Output = io::Result<()>> + Send + use<>)> {
        let messages: BTreeSet<_> = self.entries(chat).map(|entry| entry.message).collect();
        if messages.is_empty() {
            return None;
        }
        let clear = Clear { chat, messages };
        let mut saved = self.saved.clone();
        clear.apply(&mut saved);
        let path = self.path.clone();
        let cipher = self.cipher.clone();
        Some((clear, async move { persist(&path, &saved, &cipher) }))
    }

    pub(crate) fn finish_clear(&mut self, clear: Clear) {
        clear.apply(&mut self.saved);
    }

    fn forget_candidates(&mut self, chat: ChatId) {
        self.candidates.retain(|entry| entry.chat != chat.0);
    }

    pub(crate) fn observe(&mut self, message: &Message, author: impl FnOnce() -> String) {
        if !self.watching(message.chat) {
            return;
        }
        let previous = self.take_candidate(message.chat, message.id);
        if message.is_outgoing || message.sending.is_some() || message.schedule.is_some() {
            if let Some(entry) = previous {
                self.candidates.push_back(entry);
            }
            return;
        }
        let Some(snapshot) = snapshot_from(&message.content) else {
            // An expired placeholder never replaces the content observed
            // before it was opened.
            if let Some(entry) = previous {
                self.candidates.push_back(entry);
            }
            return;
        };
        let was_candidate = previous.is_some();
        let mut entry = match previous {
            Some(entry) if entry.revision >= message.edit_date => {
                self.candidates.push_back(entry);
                return;
            }
            Some(mut entry) => {
                entry.revision = message.edit_date;
                entry.content = snapshot;
                entry
            }
            None => Entry {
                chat: message.chat.0,
                message: message.id.0,
                date: message.date,
                author: author().chars().take(256).collect(),
                content: snapshot,
                revision: message.edit_date,
            },
        };
        entry.revision = message.edit_date;
        if !was_candidate && self.candidates.len() == CANDIDATE_LIMIT {
            let oldest = self
                .candidates
                .iter()
                .enumerate()
                .min_by_key(|(_, entry)| entry.date);
            if let Some((index, oldest)) = oldest {
                if oldest.date > entry.date {
                    return;
                }
                self.candidates.remove(index);
            }
        }
        self.candidates.push_back(entry);
        self.trim_candidates();
    }

    pub(crate) fn edit(&mut self, chat: ChatId, message: MessageId, content: &Content) {
        let Some(snapshot) = snapshot_from(content) else {
            return;
        };
        let Some(index) = self
            .candidates
            .iter()
            .position(|entry| entry.is(chat, message))
        else {
            return;
        };
        let Some(mut entry) = self.candidates.remove(index) else {
            return;
        };
        entry.content = snapshot;
        self.candidates.push_back(entry);
        self.trim_candidates();
    }

    pub(crate) fn edited_at(&mut self, chat: ChatId, message: MessageId, revision: i32) {
        if let Some(entry) = self
            .candidates
            .iter_mut()
            .find(|entry| entry.is(chat, message))
        {
            entry.revision = entry.revision.max(revision);
        }
    }

    pub(crate) fn observe_poll(&mut self, poll: &model::poll::Poll) {
        let snapshot = Snapshot::Poll {
            poll: PollSnapshot::from(poll),
        };
        if snapshot.bytes() > TEXT_LIMIT {
            return;
        }
        let mut changed = false;
        for entry in &mut self.candidates {
            if matches!(
                &entry.content,
                Snapshot::Poll { poll: current } if current.id == poll.id
            ) {
                entry.content = snapshot.clone();
                changed = true;
            }
        }
        if changed {
            self.trim_candidates();
        }
    }

    pub(crate) fn deleted(&mut self, chat: ChatId, messages: &[MessageId]) -> bool {
        let mut changed = false;
        for &message in messages {
            let Some(entry) = self.take_candidate(chat, message) else {
                continue;
            };
            if self
                .saved
                .entries
                .iter()
                .any(|entry| entry.is(chat, message))
            {
                continue;
            }
            if self.saved.entries.len() == ARCHIVE_LIMIT {
                self.saved.entries.pop_front();
            }
            self.saved.entries.push_back(Arc::new(entry));
            trim_saved(&mut self.saved.entries);
            changed = true;
        }
        changed
    }

    fn trim_candidates(&mut self) {
        let mut bytes: usize = self
            .candidates
            .iter()
            .map(|entry| entry.content.bytes())
            .sum();
        while bytes > TEXT_BUDGET {
            let Some(index) = self
                .candidates
                .iter()
                .enumerate()
                .min_by_key(|(_, entry)| entry.date)
                .map(|(index, _)| index)
            else {
                break;
            };
            if let Some(entry) = self.candidates.remove(index) {
                bytes = bytes.saturating_sub(entry.content.bytes());
            }
        }
    }

    fn take_candidate(&mut self, chat: ChatId, message: MessageId) -> Option<Entry> {
        let index = self
            .candidates
            .iter()
            .position(|entry| entry.is(chat, message))?;
        self.candidates.remove(index)
    }

    pub(crate) fn write(&self) -> impl Future<Output = io::Result<()>> + Send + use<> {
        let path = self.path.clone();
        let cipher = self.cipher.clone();
        let pending = self.pending_write.clone();
        // A burst of deletions can share one disk write. Store awaits write
        // tasks in submission order so an older snapshot cannot replace a newer one.
        let token = Arc::new(());
        *pending.lock().unwrap_or_else(PoisonError::into_inner) =
            Some((token.clone(), self.saved.clone()));
        async move {
            let saved = {
                let mut pending = pending.lock().unwrap_or_else(PoisonError::into_inner);
                // Only the latest submitted task may write the latest snapshot. Its
                // actual result is what the UI can safely acknowledge.
                if !pending
                    .as_ref()
                    .is_some_and(|(current, _)| Arc::ptr_eq(current, &token))
                {
                    return Ok(());
                }
                pending.take().map(|(_, saved)| saved)
            };
            if let Some(saved) = saved {
                persist(&path, &saved, &cipher)?;
            }
            Ok(())
        }
    }
}

fn trim_saved(entries: &mut VecDeque<Arc<Entry>>) {
    let mut bytes: usize = entries.iter().map(|entry| entry.content.bytes()).sum();
    while bytes > TEXT_BUDGET {
        let Some(entry) = entries.pop_front() else {
            break;
        };
        bytes = bytes.saturating_sub(entry.content.bytes());
    }
}

fn persist(path: &Path, saved: &Saved, cipher: &XChaCha20Poly1305) -> io::Result<()> {
    let directory = path
        .parent()
        .ok_or_else(|| io::Error::other("missing archive directory"))?;
    let mut file = tempfile::NamedTempFile::new_in(directory)?;
    let mut nonce = [0u8; 24];
    getrandom::fill(&mut nonce).map_err(|_| io::Error::other("system randomness unavailable"))?;
    let mut data = serde_json::to_vec(saved)?;
    cipher
        .encrypt_in_place((&nonce).into(), b"", &mut data)
        .map_err(|_| io::Error::other("archive encryption failed"))?;
    file.write_all(&nonce)?;
    file.write_all(&data)?;
    file.flush()?;
    file.as_file().sync_all()?;
    file.persist(path).map_err(|error| error.error)?;
    #[cfg(unix)]
    std::fs::File::open(directory)?.sync_all()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use model::Secret;
    use model::checklist::{Checklist, Task};
    use model::file::File;
    use model::location::Point;
    use model::message::{
        Expired, Media, Music, SelfDestruct, Sender, Service, SharedContact, VoiceNote,
    };
    use model::poll::{Poll, PollKind, PollOption};
    use model::text::FormattedText;

    fn load(dir: &Path, owner: UserId) -> io::Result<Archive> {
        Archive::load(dir, owner, &[7; 32])
    }

    #[test]
    fn encrypted_archive_rejects_wrong_keys_and_tampering() {
        let dir = tempfile::tempdir().unwrap();
        let owner = UserId(3);
        let mut archive = load(dir.path(), owner).unwrap();
        archive.set_watching(ChatId(1), true);
        archive.observe(&message(10), String::new);
        assert!(archive.deleted(ChatId(1), &[MessageId(10)]));
        futures::executor::block_on(archive.write()).unwrap();
        let bytes = std::fs::read(&archive.path).unwrap();
        assert!(!bytes.windows(7).any(|w| w == b"fixture"));
        assert!(Archive::load(dir.path(), owner, &[8; 32]).is_err());
        futures::executor::block_on(archive.write()).unwrap();
        let mut second = std::fs::read(&archive.path).unwrap();
        assert_ne!(bytes[..24], second[..24]);
        second[24] ^= 1;
        std::fs::write(&archive.path, &second).unwrap();
        assert!(load(dir.path(), owner).is_err());
        assert_eq!(std::fs::read(&archive.path).unwrap(), second);
    }

    fn text(value: &str) -> Content {
        Content::Text {
            text: FormattedText {
                text: value.to_owned(),
                entities: Vec::new(),
            },
            preview: None,
        }
    }

    fn message(id: i64) -> Message {
        Message::new(
            MessageId(id),
            ChatId(1),
            Sender::User(UserId(2)),
            text("fixture"),
        )
    }

    #[test]
    fn keeps_only_deleted_copies_on_disk_and_isolates_accounts() {
        let directory = tempfile::tempdir().expect("create a local fixture");
        let chat = ChatId(1);
        let owner = UserId(3);
        let mut archive = load(directory.path(), owner).expect("open archive");
        let observed = message(10);
        archive.observe(&observed, String::new);
        assert!(!archive.deleted(chat, &[observed.id]));
        assert!(archive.set_watching(chat, true));

        archive.observe(&observed, String::new);
        archive.observe(&message(11), String::new);
        archive.edit(chat, observed.id, &text("edited fixture"));
        assert!(archive.deleted(chat, &[observed.id]));
        assert!(!archive.deleted(chat, &[observed.id]));
        futures::executor::block_on(archive.write()).expect("write archive");
        let mut reopened = load(directory.path(), owner).expect("read archive");
        assert!(reopened.watching(chat));
        assert_eq!(reopened.entries(chat).count(), 1);
        assert_eq!(
            reopened.entries(chat).next().map(|entry| &entry.content),
            Some(&Snapshot::Text {
                text: "edited fixture".to_owned()
            })
        );
        assert!(!reopened.deleted(chat, &[MessageId(11)]));
        let other = load(directory.path(), UserId(4)).expect("open other account");
        assert!(!other.watching(chat));
        assert_eq!(other.entries(chat).count(), 0);

        let (clear, write) = reopened.stage_clear(chat).expect("saved entry to clear");
        assert_eq!(reopened.entries(chat).count(), 1);
        futures::executor::block_on(write).expect("persist empty history");
        reopened.finish_clear(clear);
        assert_eq!(reopened.entries(chat).count(), 0);
        let empty = load(directory.path(), owner).expect("read after clearing");
        assert_eq!(empty.entries(chat).count(), 0);
    }

    #[test]
    fn a_stale_history_page_does_not_replace_a_live_edit() {
        let profile = tempfile::tempdir().expect("profile");
        let mut archive = load(profile.path(), UserId(3)).expect("archive");
        let original = message(10);
        archive.set_watching(original.chat, true);
        archive.observe(&original, String::new);
        archive.edit(original.chat, original.id, &text("edited fixture"));
        archive.edited_at(original.chat, original.id, 100);
        archive.observe(&original, String::new);
        assert!(archive.deleted(original.chat, &[original.id]));
        assert_eq!(
            archive
                .entries(original.chat)
                .next()
                .expect("entry")
                .content,
            Snapshot::Text {
                text: "edited fixture".to_owned()
            }
        );
    }

    #[test]
    fn clearing_preserves_deletions_received_while_writing() {
        let profile = tempfile::tempdir().expect("profile");
        let owner = UserId(3);
        let mut archive = load(profile.path(), owner).expect("archive");
        let first = message(10);
        let later = message(11);
        archive.set_watching(first.chat, true);
        archive.observe(&first, String::new);
        archive.observe(&later, String::new);
        assert!(archive.deleted(first.chat, &[first.id]));
        let (clear, write) = archive.stage_clear(first.chat).expect("stage clear");
        assert!(archive.deleted(later.chat, &[later.id]));
        futures::executor::block_on(write).expect("persist clear");
        archive.finish_clear(clear);
        futures::executor::block_on(archive.write()).expect("persist pending deletion");

        let reopened = load(profile.path(), owner).expect("reopen");
        let mut entries = reopened.entries(first.chat);
        assert!(
            entries
                .next()
                .is_some_and(|entry| entry.is(later.chat, later.id))
        );
        assert!(entries.next().is_none());
    }

    #[test]
    fn a_failed_clear_keeps_the_saved_copies_available_for_retry() {
        let root = tempfile::tempdir().expect("root");
        let profile = root.path().join("profile");
        let backup = root.path().join("backup");
        std::fs::create_dir(&profile).expect("profile");
        let mut archive = load(&profile, UserId(3)).expect("archive");
        let original = message(10);
        archive.set_watching(original.chat, true);
        archive.observe(&original, String::new);
        assert!(archive.deleted(original.chat, &[original.id]));
        futures::executor::block_on(archive.write()).expect("first write");
        std::fs::rename(&profile, &backup).expect("profile temporarily unavailable");
        let (_, write) = archive.stage_clear(original.chat).expect("stage clear");
        assert!(futures::executor::block_on(write).is_err());
        assert_eq!(archive.entries(original.chat).count(), 1);
        std::fs::rename(&backup, &profile).expect("restore profile");
        let (clear, write) = archive.stage_clear(original.chat).expect("retry clear");
        futures::executor::block_on(write).expect("persist clear");
        archive.finish_clear(clear);
        assert_eq!(archive.entries(original.chat).count(), 0);
    }

    #[test]
    fn failure_of_latest_disable_is_not_acknowledged_by_an_obsolete_write() {
        let root = tempfile::tempdir().expect("root");
        let profile = root.path().join("profile");
        let backup = root.path().join("backup");
        std::fs::create_dir(&profile).expect("profile");
        let chat = ChatId(1);
        let owner = UserId(3);
        let mut archive = load(&profile, owner).expect("archive");
        archive.set_watching(chat, true);
        futures::executor::block_on(archive.write()).expect("enabled on disk");
        let obsolete = archive.write();
        archive.set_watching(chat, false);
        let disable = archive.write();
        std::fs::rename(&profile, &backup).expect("simulate unavailable profile");
        futures::executor::block_on(obsolete).expect("obsolete snapshot skipped");
        assert!(futures::executor::block_on(disable).is_err());
        assert!(!archive.watching(chat));
        std::fs::rename(&backup, &profile).expect("restore profile");
        futures::executor::block_on(archive.write()).expect("retry disable");
        assert!(!load(&profile, owner).expect("reopen").watching(chat));
    }

    #[test]
    fn keeps_one_time_and_non_text_but_skips_outgoing_and_unwatched() {
        let directory = tempfile::tempdir().expect("create a local fixture");
        let chat = ChatId(1);
        let mut archive = load(directory.path(), UserId(3)).expect("open archive");
        archive.set_watching(chat, true);
        let self_destructing = Message {
            self_destruct: Some(SelfDestruct::Timer(60)),
            content: Content::Voice {
                caption: FormattedText::plain("one-time voice caption"),
                note: Box::new(VoiceNote {
                    transcript: None,
                    duration: 5,
                    waveform: Vec::new(),
                    file: File {
                        id: model::FileId(1),
                        path: None,
                        is_downloading: false,
                        downloaded: 0,
                        size: 0,
                        uploaded: 0,
                        is_uploading: false,
                        prefix: model::file::Prefix::default(),
                    },
                    is_listened: false,
                }),
            },
            ..message(11)
        };
        archive.observe(&self_destructing, String::new);
        assert!(archive.deleted(chat, &[self_destructing.id]));
        assert_eq!(
            archive.entries(chat).next().expect("entry").content,
            Snapshot::Voice {
                caption: "one-time voice caption".to_owned(),
                duration: 5,
            }
        );
        for message in [
            Message {
                is_outgoing: true,
                ..message(13)
            },
            Message {
                content: Content::Unsupported,
                ..message(14)
            },
        ] {
            archive.observe(&message, String::new);
            if message.id == MessageId(13) {
                assert!(!archive.deleted(chat, &[message.id]));
            } else {
                assert!(archive.deleted(chat, &[message.id]));
            }
        }
        archive.observe(&message(15), String::new);
        archive.set_watching(chat, false);
        assert!(!archive.deleted(chat, &[MessageId(15)]));
    }

    #[test]
    fn expiry_placeholder_does_not_replace_one_time_content() {
        let directory = tempfile::tempdir().expect("create a local fixture");
        let chat = ChatId(1);
        let mut archive = load(directory.path(), UserId(3)).expect("open archive");
        archive.set_watching(chat, true);
        let original = Message {
            self_destruct: Some(SelfDestruct::Immediately),
            content: Content::Photo(Media {
                caption: FormattedText::plain("one-time caption"),
                ..Media::default()
            }),
            ..message(20)
        };
        archive.observe(&original, String::new);
        let expired = Content::Service(Service::Expired(Expired::Photo));
        archive.edit(chat, original.id, &expired);
        archive.observe(
            &Message {
                edit_date: 100,
                content: expired,
                ..original.clone()
            },
            String::new,
        );
        assert!(archive.deleted(chat, &[original.id]));
        assert_eq!(
            archive.entries(chat).next().expect("entry").content,
            Snapshot::Photo {
                caption: "one-time caption".to_owned()
            }
        );
    }

    #[test]
    fn all_content_types_round_trip_and_describe() {
        let file = File {
            id: model::FileId(1),
            path: None,
            is_downloading: false,
            downloaded: 0,
            size: 0,
            uploaded: 0,
            is_uploading: false,
            prefix: model::file::Prefix::default(),
        };
        let poll = Poll {
            id: 1,
            question: FormattedText::plain("Question?"),
            options: vec![
                PollOption {
                    index: 0,
                    text: FormattedText::plain("Yes"),
                    voters: 2,
                    percentage: 66,
                    is_chosen: true,
                    is_being_chosen: false,
                },
                PollOption {
                    index: 1,
                    text: FormattedText::plain("No"),
                    voters: 1,
                    percentage: 34,
                    is_chosen: false,
                    is_being_chosen: false,
                },
            ],
            total_voters: 3,
            is_anonymous: true,
            allows_multiple_answers: false,
            allows_revoting: true,
            can_see_results: true,
            is_closed: false,
            close_date: 0,
            kind: PollKind::Quiz {
                correct: vec![0],
                explanation: FormattedText::plain("Because."),
            },
        };
        let checklist = Checklist {
            title: FormattedText::plain("Trip"),
            tasks: vec![
                Task {
                    id: 1,
                    text: FormattedText::plain("Tickets"),
                    completed_by: Some(Sender::User(UserId(2))),
                },
                Task {
                    id: 2,
                    text: FormattedText::plain("Hotel"),
                    completed_by: None,
                },
            ],
            others_can_mark_tasks_as_done: true,
            can_mark_tasks_as_done: true,
        };
        let service = |service| Content::Service(service);
        let contents = vec![
            text("plain fixture"),
            Content::Photo(Media {
                caption: FormattedText::plain("photo caption"),
                ..Media::default()
            }),
            Content::Video(Media {
                caption: FormattedText::plain("video caption"),
                duration: 42,
                ..Media::default()
            }),
            Content::Animation(Media {
                caption: FormattedText::plain("gif caption"),
                duration: 3,
                ..Media::default()
            }),
            Content::Document {
                name: "notes.txt".to_owned(),
                media: Media {
                    caption: FormattedText::plain("document caption"),
                    ..Media::default()
                },
            },
            Content::Audio {
                name: "track.mp3".to_owned(),
                caption: FormattedText::plain("audio caption"),
                music: Box::new(Music {
                    title: "Track".to_owned(),
                    performer: "Artist".to_owned(),
                    duration: 125,
                    file: file.clone(),
                }),
            },
            Content::Voice {
                caption: FormattedText::plain("voice caption"),
                note: Box::new(VoiceNote {
                    transcript: None,
                    duration: 7,
                    waveform: vec![1, 2, 3],
                    file: file.clone(),
                    is_listened: true,
                }),
            },
            Content::VideoNote {
                media: Box::new(Media {
                    duration: 9,
                    ..Media::default()
                }),
                is_viewed: false,
                transcript: None,
            },
            Content::Sticker {
                emoji: "🙂".to_owned(),
                picture: None,
            },
            Content::Emoji {
                emoji: "🎲".to_owned(),
                sticker: None,
            },
            Content::Contact(Box::new(SharedContact {
                first_name: "Ann".to_owned(),
                last_name: "Lee".to_owned(),
                phone: Secret::new("15551234567"),
                user: Some(UserId(8)),
                has_vcard: false,
            })),
            Content::Location(Point::new(55.751_244, 37.618_423)),
            Content::LiveLocation(Point::new(1.25, 2.5)),
            Content::Venue {
                point: Point::new(3.0, 4.0),
                title: "Cafe".to_owned(),
                address: "Main Street".to_owned(),
            },
            Content::Poll(Box::new(poll)),
            Content::Checklist(Box::new(checklist)),
            Content::Game {
                title: "Chess".to_owned(),
            },
            Content::Invoice {
                title: "Order".to_owned(),
            },
            Content::Story,
            Content::Call {
                is_video: true,
                is_group: false,
                is_missed: true,
                duration: 15,
            },
            service(Service::GroupCreated {
                title: "Club".to_owned(),
            }),
            service(Service::SupergroupCreated {
                title: "Club".to_owned(),
            }),
            service(Service::TitleChanged {
                title: "New Club".to_owned(),
            }),
            service(Service::PhotoChanged),
            service(Service::PhotoDeleted),
            service(Service::MembersAdded(vec![UserId(2), UserId(8)])),
            service(Service::JoinedByLink),
            service(Service::JoinedByRequest),
            service(Service::MemberRemoved(UserId(8))),
            service(Service::Upgraded),
            service(Service::Pinned(MessageId(5))),
            service(Service::ScreenshotTaken),
            service(Service::ContactRegistered),
            service(Service::AutoDelete { seconds: 3600 }),
            service(Service::AutoDelete { seconds: 0 }),
            service(Service::VideoChatStarted),
            service(Service::VideoChatEnded { seconds: 90 }),
            service(Service::Custom("Custom notice".to_owned())),
            service(Service::Other),
            Content::Unsupported,
        ];
        let directory = tempfile::tempdir().expect("fixture");
        let owner = UserId(3);
        let chat = ChatId(1);
        let mut archive = load(directory.path(), owner).expect("archive");
        archive.set_watching(chat, true);
        for (index, content) in contents.iter().enumerate() {
            let id = i64::try_from(index).expect("index") + 100;
            let message = Message::new(
                MessageId(id),
                chat,
                Sender::User(UserId(2)),
                content.clone(),
            );
            archive.observe(&message, || "Ann".to_owned());
        }
        for (index, _) in contents.iter().enumerate() {
            let id = MessageId(i64::try_from(index).expect("index") + 100);
            assert!(archive.deleted(chat, &[id]));
        }
        assert_eq!(archive.entries(chat).count(), contents.len());
        futures::executor::block_on(archive.write()).expect("write");
        let reopened = load(directory.path(), owner).expect("reopen");
        let strings = i18n::Strings::english();
        let chats = model::chats::Chats::default();
        let mut entries = reopened.entries(chat);
        for content in contents.iter().rev() {
            let entry = entries.next().expect("saved entry");
            assert_eq!(entry.content, Snapshot::from(content));
            assert!(!entry.describe(&strings, chats.directory()).is_empty());
        }
        assert!(entries.next().is_none());

        let expired = service(Service::Expired(Expired::VideoNote));
        let mut archive = load(directory.path(), owner).expect("open archive");
        archive.set_watching(chat, true);
        let placeholder = Message::new(
            MessageId(999),
            chat,
            Sender::User(UserId(2)),
            expired.clone(),
        );
        archive.observe(&placeholder, || "Ann".to_owned());
        assert!(!archive.deleted(chat, &[placeholder.id]));
        let described = Snapshot::from(&expired).describe(&strings, chats.directory(), "Ann");
        assert!(!described.is_empty());
    }

    #[test]
    fn rejected_edits_keep_the_previous_candidate() {
        let directory = tempfile::tempdir().expect("fixture");
        let owner = UserId(3);
        let chat = ChatId(1);
        let mut archive = load(directory.path(), owner).expect("archive");
        archive.set_watching(chat, true);
        let original = Message {
            content: Content::Photo(Media {
                caption: FormattedText::plain("original caption"),
                ..Media::default()
            }),
            ..message(10)
        };
        archive.observe(&original, String::new);
        archive.edit(chat, original.id, &text(&"x".repeat(TEXT_LIMIT + 1)));
        archive.edit(
            chat,
            original.id,
            &Content::Service(Service::Expired(Expired::Photo)),
        );
        archive.observe(
            &Message {
                content: Content::Service(Service::Expired(Expired::Photo)),
                ..original.clone()
            },
            String::new,
        );
        archive.observe(
            &Message {
                is_outgoing: true,
                ..original.clone()
            },
            String::new,
        );
        assert!(archive.deleted(chat, &[original.id]));
        assert_eq!(
            archive.entries(chat).next().expect("entry").content,
            Snapshot::Photo {
                caption: "original caption".to_owned(),
            }
        );
    }

    #[test]
    fn caption_budget_and_entry_limit_cover_non_text_snapshots() {
        let directory = tempfile::tempdir().expect("fixture");
        let owner = UserId(3);
        let chat = ChatId(1);
        let mut archive = load(directory.path(), owner).expect("archive");
        archive.set_watching(chat, true);

        let oversized = [
            Content::Photo(Media {
                caption: FormattedText::plain("p".repeat(TEXT_LIMIT + 1)),
                ..Media::default()
            }),
            Content::Service(Service::Custom("s".repeat(TEXT_LIMIT + 1))),
            Content::Document {
                name: "n".repeat(TEXT_LIMIT),
                media: Media {
                    caption: FormattedText::plain("caption"),
                    ..Media::default()
                },
            },
            Content::Poll(Box::new(Poll {
                id: 1,
                question: FormattedText::plain("q".repeat(TEXT_LIMIT + 1)),
                options: Vec::new(),
                total_voters: 0,
                is_anonymous: true,
                allows_multiple_answers: false,
                allows_revoting: true,
                can_see_results: true,
                is_closed: false,
                close_date: 0,
                kind: PollKind::Regular,
            })),
        ];
        for (index, content) in oversized.into_iter().enumerate() {
            let item = Message::new(
                MessageId(i64::try_from(index).expect("id") + 1),
                chat,
                Sender::User(UserId(2)),
                content,
            );
            archive.observe(&item, String::new);
            assert!(!archive.deleted(chat, &[item.id]));
        }

        let caption = content_photo_caption(&"c".repeat(TEXT_LIMIT));
        for id in 100..=163 {
            let mut item = message(id);
            item.content = content_photo_caption(&"c".repeat(TEXT_LIMIT));
            archive.observe(&item, String::new);
        }
        assert_eq!(archive.candidates.len(), TEXT_BUDGET / TEXT_LIMIT);
        let mut newest = message(164);
        newest.content = caption;
        archive.observe(&newest, String::new);
        assert_eq!(archive.candidates.len(), TEXT_BUDGET / TEXT_LIMIT);
        assert!(archive.candidates.iter().all(|entry| entry.message > 100));
        let ids: Vec<_> = archive
            .candidates
            .iter()
            .map(|entry| MessageId(entry.message))
            .collect();
        assert!(archive.deleted(chat, &ids));
        assert_eq!(archive.saved.entries.len(), TEXT_BUDGET / TEXT_LIMIT);

        let before = archive.saved.entries.len();
        let mut extra = message(165);
        extra.content = content_photo_caption(&"d".repeat(TEXT_LIMIT));
        archive.observe(&extra, String::new);
        assert!(archive.deleted(chat, &[extra.id]));
        assert_eq!(archive.saved.entries.len(), before);
        assert!(
            archive
                .saved
                .entries
                .back()
                .is_some_and(|entry| entry.message == 165)
        );
    }

    fn content_photo_caption(caption: &str) -> Content {
        Content::Photo(Media {
            caption: FormattedText::plain(caption),
            ..Media::default()
        })
    }

    #[test]
    fn poll_updates_refresh_candidates_before_deletion() {
        let directory = tempfile::tempdir().expect("fixture");
        let owner = UserId(3);
        let chat = ChatId(1);
        let mut archive = load(directory.path(), owner).expect("archive");
        archive.set_watching(chat, true);
        let mut updated = Poll {
            id: 42,
            question: FormattedText::plain("Lunch?"),
            options: vec![
                PollOption {
                    index: 0,
                    text: FormattedText::plain("Yes"),
                    voters: 0,
                    percentage: 0,
                    is_chosen: false,
                    is_being_chosen: false,
                },
                PollOption {
                    index: 1,
                    text: FormattedText::plain("No"),
                    voters: 1,
                    percentage: 100,
                    is_chosen: false,
                    is_being_chosen: false,
                },
            ],
            total_voters: 1,
            is_anonymous: true,
            allows_multiple_answers: false,
            allows_revoting: false,
            can_see_results: false,
            is_closed: false,
            close_date: 0,
            kind: PollKind::Regular,
        };
        let original = Message::new(
            MessageId(10),
            chat,
            Sender::User(UserId(2)),
            Content::Poll(Box::new(updated.clone())),
        );
        archive.observe(&original, String::new);

        updated.is_closed = true;
        updated.is_anonymous = false;
        updated.total_voters = 3;
        updated.options[0].voters = 2;
        updated.options[0].percentage = 67;
        updated.options[0].is_chosen = true;
        updated.options[1].voters = 1;
        updated.options[1].percentage = 33;
        let mut unrelated = updated.clone();
        unrelated.id = 43;
        archive.observe_poll(&unrelated);
        archive.observe_poll(&updated);

        assert!(archive.deleted(chat, &[original.id]));
        assert_eq!(
            archive.entries(chat).next().expect("entry").content,
            Snapshot::Poll {
                poll: PollSnapshot::from(&updated),
            }
        );
    }

    #[test]
    fn editing_to_other_content_updates_the_candidate() {
        let directory = tempfile::tempdir().expect("fixture");
        let owner = UserId(3);
        let chat = ChatId(1);
        let mut archive = load(directory.path(), owner).expect("archive");
        archive.set_watching(chat, true);
        let original = message(10);
        archive.observe(&original, String::new);
        archive.edit(chat, original.id, &content_photo_caption("edited caption"));
        assert!(archive.deleted(chat, &[original.id]));
        assert_eq!(
            archive.entries(chat).next().expect("entry").content,
            Snapshot::Photo {
                caption: "edited caption".to_owned(),
            }
        );
    }

    #[test]
    fn legacy_text_entries_load_and_invalid_ones_are_dropped() {
        let directory = tempfile::tempdir().expect("fixture");
        let owner = UserId(3);
        let key = [7u8; 32];
        let legacy = serde_json::json!({
            "watched": [1],
            "entries": [
                {
                    "chat": 1,
                    "message": 10,
                    "date": 123000,
                    "author": "Ann",
                    "text": "legacy fixture"
                },
                {
                    "chat": 1,
                    "message": 11,
                    "date": 123001,
                    "author": "Ann",
                    "text": "x".repeat(TEXT_LIMIT + 1)
                }
            ]
        });
        let cipher = XChaCha20Poly1305::new((&key).into());
        let nonce = [9u8; 24];
        let mut plain = serde_json::to_vec(&legacy).expect("legacy json");
        cipher
            .encrypt_in_place((&nonce).into(), b"", &mut plain)
            .expect("encrypt fixture");
        let mut bytes = nonce.to_vec();
        bytes.extend_from_slice(&plain);
        std::fs::write(directory.path().join("deleted-messages-3.bin"), bytes).expect("write");

        let archive = Archive::load(directory.path(), owner, &key).expect("load legacy");
        assert!(archive.watching(ChatId(1)));
        assert_eq!(archive.entries(ChatId(1)).count(), 1);
        let entry = archive.entries(ChatId(1)).next().expect("entry");
        assert_eq!(
            entry.content,
            Snapshot::Text {
                text: "legacy fixture".to_owned()
            }
        );
        assert_eq!(entry.date, 123000);
        assert_eq!(entry.author, "Ann");
        futures::executor::block_on(archive.write()).expect("rewrite");
        let reopened = Archive::load(directory.path(), owner, &[7u8; 32]).expect("reopen");
        assert_eq!(
            reopened.entries(ChatId(1)).next().expect("entry").content,
            Snapshot::Text {
                text: "legacy fixture".to_owned()
            }
        );
    }

    #[test]
    fn text_budget_is_shared_across_chats_and_enforced_after_loading() {
        let profile = tempfile::tempdir().expect("profile");
        let account = UserId(3);
        let mut archive = load(profile.path(), account).expect("archive");
        let chats = [ChatId(1), ChatId(2)];
        for chat in chats {
            archive.set_watching(chat, true);
        }
        let text_fixture = text(&"x".repeat(TEXT_LIMIT));
        for id in 1..=80 {
            let mut item = message(id);
            item.chat = chats[usize::from(id % 2 != 0)];
            item.date = i32::try_from(id).expect("fixture date");
            item.content = text_fixture.clone();
            archive.observe(&item, String::new);
        }
        assert_eq!(archive.candidates.len(), TEXT_BUDGET / TEXT_LIMIT);
        assert!(archive.candidates.iter().all(|entry| entry.message > 16));
        for id in 17..=100 {
            let mut item = message(id);
            item.chat = chats[usize::from(id % 2 != 0)];
            item.date = i32::try_from(id).expect("fixture date");
            item.content = text_fixture.clone();
            archive.observe(&item, String::new);
            assert!(archive.deleted(item.chat, &[item.id]));
        }
        assert_eq!(archive.saved.entries.len(), TEXT_BUDGET / TEXT_LIMIT);
        // Simulate an existing profile written before the byte cap.
        let oldest = archive.saved.entries.front().expect("entry").clone();
        archive.saved.entries.push_front(oldest);
        futures::executor::block_on(archive.write()).expect("persist");
        let reopened = load(profile.path(), account).expect("reopen");
        assert_eq!(reopened.saved.entries.len(), TEXT_BUDGET / TEXT_LIMIT);
        assert!(
            reopened
                .saved
                .entries
                .iter()
                .all(|entry| entry.message > 36)
        );
    }

    #[test]
    fn capacity_is_shared_but_clearing_is_per_chat() {
        let dir = tempfile::tempdir().unwrap();
        let owner = UserId(3);
        let mut archive = load(dir.path(), owner).unwrap();
        let chat = ChatId(1);
        let other = ChatId(2);
        archive.set_watching(chat, true);
        archive.set_watching(other, true);
        for id in 1..=i64::try_from(CANDIDATE_LIMIT + 1).unwrap() {
            let mut item = message(id);
            item.date = i32::try_from(id).unwrap();
            archive.observe(&item, String::new);
        }
        assert!(!archive.deleted(chat, &[MessageId(1)]));
        let ids = archive
            .candidates
            .iter()
            .map(|item| MessageId(item.message))
            .collect::<Vec<_>>();
        assert!(archive.deleted(chat, &ids));
        assert_eq!(archive.entries(chat).count(), ARCHIVE_LIMIT);
        let mut item = message(ids.last().unwrap().0);
        item.chat = other;
        archive.observe(&item, String::new);
        assert!(archive.deleted(other, &[item.id]));
        assert_eq!(archive.entries(chat).count(), ARCHIVE_LIMIT - 1);
        let (_, write) = archive.stage_clear(chat).unwrap();
        futures::executor::block_on(write).unwrap();
        let reopened = load(dir.path(), owner).unwrap();
        assert_eq!(reopened.entries(chat).count(), 0);
        assert_eq!(reopened.entries(other).count(), 1);
    }
}
