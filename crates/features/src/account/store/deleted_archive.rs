//! Per-account text snapshots. Incoming messages stay in memory until TDLib
//! reports a permanent deletion.

use std::collections::{BTreeSet, VecDeque};
use std::fmt;
use std::future::Future;
use std::io::{self, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use chacha20poly1305::{KeyInit, XChaCha20Poly1305, aead::Aead};
use model::message::{Content, Message};
use model::{ChatId, MessageId, UserId};
use serde::{Deserialize, Serialize};

const CANDIDATE_LIMIT: usize = 512;
const ARCHIVE_LIMIT: usize = 256;
const TEXT_LIMIT: usize = 16 * 1024;
const MAX_FILE_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Entry {
    chat: i64,
    message: i64,
    pub(crate) date: i32,
    pub(crate) author: String,
    pub(crate) text: String,
    #[serde(skip)]
    revision: i32,
}

impl Entry {
    fn is(&self, chat: ChatId, message: MessageId) -> bool {
        self.chat == chat.0 && self.message == message.0
    }

    fn update_text(&mut self, content: &Content) -> bool {
        if let Content::Text { text, .. } = content
            && !text.text.is_empty()
            && text.text.len() <= TEXT_LIMIT
        {
            self.text.clone_from(&text.text);
            return true;
        }
        false
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Saved {
    watched: BTreeSet<i64>,
    entries: VecDeque<Entry>,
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

pub(crate) struct Archive {
    owner: UserId,
    path: PathBuf,
    cipher: Arc<XChaCha20Poly1305>,
    saved: Saved,
    candidates: VecDeque<Entry>,
    pending_write: Arc<Mutex<Option<Saved>>>,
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
                let plain = cipher
                    .decrypt(nonce.into(), data)
                    .map_err(|_| io::Error::other("archive authentication failed"))?;
                serde_json::from_slice::<Saved>(&plain)?
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Saved::default(),
            Err(error) => return Err(error),
        };
        saved.entries.retain(|entry| entry.text.len() <= TEXT_LIMIT);
        while saved.entries.len() > ARCHIVE_LIMIT {
            saved.entries.pop_front();
        }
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

    pub(crate) fn forget_candidates(&mut self, chat: ChatId) {
        self.candidates.retain(|entry| entry.chat != chat.0);
    }

    pub(crate) fn observe(&mut self, message: &Message, author: impl FnOnce() -> String) {
        if !self.watching(message.chat) {
            return;
        }
        let previous = self.take_candidate(message.chat, message.id);
        if message.is_outgoing
            || !message.can_be_saved
            || message.self_destruct.is_some()
            || message.has_auto_delete
            || message.sending.is_some()
            || message.schedule.is_some()
        {
            return;
        }
        let previous = match previous {
            Some(entry) if entry.revision >= message.edit_date => {
                self.candidates.push_back(entry);
                return;
            }
            other => other,
        };
        let mut entry = previous.unwrap_or_else(|| Entry {
            chat: message.chat.0,
            message: message.id.0,
            date: message.date,
            author: author().chars().take(256).collect(),
            text: String::new(),
            revision: message.edit_date,
        });
        entry.revision = message.edit_date;
        if entry.update_text(&message.content) {
            if self.candidates.len() == CANDIDATE_LIMIT {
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
        }
    }

    pub(crate) fn edit(&mut self, chat: ChatId, message: MessageId, content: &Content) {
        if let Some(mut entry) = self.take_candidate(chat, message)
            && entry.update_text(content)
        {
            self.candidates.push_back(entry);
        }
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
            self.saved.entries.push_back(entry);
            changed = true;
        }
        changed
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
        *pending.lock().unwrap_or_else(PoisonError::into_inner) = Some(self.saved.clone());
        async move {
            let saved = pending
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take();
            let Some(saved) = saved else {
                return Ok(());
            };
            persist(&path, &saved, &cipher)
        }
    }
}

fn persist(path: &Path, saved: &Saved, cipher: &XChaCha20Poly1305) -> io::Result<()> {
    let directory = path
        .parent()
        .ok_or_else(|| io::Error::other("missing archive directory"))?;
    let mut file = tempfile::NamedTempFile::new_in(directory)?;
    let mut nonce = [0u8; 24];
    getrandom::fill(&mut nonce).map_err(|_| io::Error::other("system randomness unavailable"))?;
    let plain = serde_json::to_vec(saved)?;
    let data = cipher
        .encrypt((&nonce).into(), plain.as_slice())
        .map_err(|_| io::Error::other("archive encryption failed"))?;
    file.write_all(&nonce)?;
    file.write_all(&data)?;
    file.flush()?;
    file.as_file().sync_all()?;
    file.persist(path).map_err(|error| error.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use model::message::{SelfDestruct, Sender};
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
    fn keeps_only_deleted_text_on_disk_and_isolates_accounts() {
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
            reopened
                .entries(chat)
                .next()
                .map(|entry| entry.text.as_str()),
            Some("edited fixture")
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
            archive.entries(original.chat).next().expect("entry").text,
            "edited fixture"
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
    fn skips_protected_timed_outgoing_and_non_text_messages() {
        let directory = tempfile::tempdir().expect("create a local fixture");
        let chat = ChatId(1);
        let mut archive = load(directory.path(), UserId(3)).expect("open archive");
        archive.set_watching(chat, true);
        for message in [
            Message {
                can_be_saved: false,
                ..message(10)
            },
            Message {
                self_destruct: Some(SelfDestruct::Immediately),
                ..message(11)
            },
            Message {
                has_auto_delete: true,
                ..message(12)
            },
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
            assert!(!archive.deleted(chat, &[message.id]));
        }
        archive.observe(&message(15), String::new);
        archive.set_watching(chat, false);
        assert!(!archive.deleted(chat, &[MessageId(15)]));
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
