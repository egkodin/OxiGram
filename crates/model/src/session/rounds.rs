//! Hand off application-owned temporary files using TDLib's generated-file interface. Only
//! a complete, acknowledged local import releases the source; network
//! uploads and retries subsequently read TDLib's own managed file.
use std::fs;
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use base64::Engine as _;
use td_api::enums::InputFile;
use td_api::functions::{FinishFileGeneration, WriteGeneratedFilePart};
use td_api::types::{Error, InputFileGenerated};

use crate::Session;

const PREFIX: &str = "oxigram:round:v1:";
const TOKEN_LENGTH: usize = 20;
const CHUNK: usize = 64 * 1024;

#[derive(Debug, Clone)]
pub(crate) struct Outbox(Arc<Path>);

pub(crate) struct Staged {
    path: PathBuf,
    conversion: String,
    size: i64,
}

/// A capability naming one of our files, never a path supplied by a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Generation {
    id: i64,
    token: String,
}

fn valid_token(token: &str) -> bool {
    token.len() == TOKEN_LENGTH && token.bytes().all(|c| c.is_ascii_alphanumeric())
}

impl Generation {
    pub(crate) fn new(id: i64, conversion: &str) -> Option<Self> {
        let token = conversion.strip_prefix(PREFIX)?;
        valid_token(token).then(|| Self {
            id,
            token: token.to_owned(),
        })
    }
}

impl Outbox {
    fn discard_abandoned(&self) {
        let Ok(entries) = fs::read_dir(&self.0) else {
            return;
        };
        for entry in entries.flatten() {
            if entry.file_type().is_ok_and(|t| t.is_file())
                && entry.file_name().to_str().is_some_and(valid_token)
            {
                remove(&entry.path());
            }
        }
    }

    pub(crate) fn new(directory: PathBuf) -> Self {
        Self(directory.into())
    }

    pub(crate) fn stage(&self, path: &Path) -> io::Result<Staged> {
        self.stage_reader(fs::File::open(path)?)
    }

    pub(crate) fn stage_reader(&self, mut source: impl io::Read) -> io::Result<Staged> {
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt as _;
            builder.mode(0o700);
        }
        builder.recursive(true).create(&self.0)?;
        let mut file = tempfile::Builder::new()
            .prefix("")
            .rand_bytes(TOKEN_LENGTH)
            .tempfile_in(&self.0)?;
        let size = io::copy(&mut source, &mut file)?;
        file.as_file().sync_all()?;
        let token = file
            .path()
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or(io::ErrorKind::InvalidData)?;
        let conversion = format!("{PREFIX}{token}");
        if Generation::new(0, &conversion).is_none() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let (_, path) = file.keep()?;
        Ok(Staged {
            path,
            conversion,
            size: size.try_into().map_err(io::Error::other)?,
        })
    }
}

impl Staged {
    pub(crate) fn input_named(&self, name: &str) -> InputFile {
        InputFile::Generated(InputFileGenerated {
            original_path: name.into(),
            conversion: self.conversion.clone(),
            expected_size: self.size,
        })
    }

    pub(crate) fn discard(self) {
        remove(&self.path);
    }
}

fn remove(path: &Path) {
    if let Err(e) = fs::remove_file(path)
        && e.kind() != io::ErrorKind::NotFound
    {
        tracing::warn!(kind=?e.kind(), "could not remove a staged upload");
    }
}

impl Session {
    #[must_use]
    pub fn with_round_outbox(mut self, directory: PathBuf) -> Self {
        self.rounds = Some(Outbox::new(directory));
        self
    }

    /// Logging out discards unsent messages; a normal close must keep
    /// paused imports for the next run. Do not touch the system temp root.
    pub fn discard_rounds_on_logout(&self) {
        if let Some(outbox) = &self.rounds {
            outbox.discard_abandoned();
        }
    }

    /// The producer is account-scoped, not owned by the chat window. TDLib
    /// assigns a new generation id when resuming an interrupted local import.
    pub async fn generate_round(&self, generation: Generation) {
        let Some(outbox) = &self.rounds else { return };
        let path = outbox.0.join(&generation.token);
        import(self, generation.id, &path).await;
    }
}

trait ImportSink {
    async fn part(&self, id: i64, offset: i64, data: &[u8]) -> io::Result<()>;
    async fn finish(&self, id: i64, complete: bool) -> io::Result<()>;
}

impl ImportSink for Session {
    async fn part(&self, id: i64, offset: i64, data: &[u8]) -> io::Result<()> {
        self.client()
            .request(&WriteGeneratedFilePart {
                generation_id: id,
                offset,
                data: base64::engine::general_purpose::STANDARD.encode(data),
            })
            .await
            .map(drop)
            .map_err(io::Error::other)
    }

    async fn finish(&self, id: i64, complete: bool) -> io::Result<()> {
        self.client()
            .request(&FinishFileGeneration {
                generation_id: id,
                error: (!complete).then(|| {
                    Box::new(Error {
                        code: 400,
                        message: "Local file import failed".into(),
                    })
                }),
            })
            .await
            .map(drop)
            .map_err(io::Error::other)
    }
}

async fn import(sink: &impl ImportSink, id: i64, path: &Path) {
    let copied = write_parts(sink, id, path).await.is_ok();
    let acknowledged = sink.finish(id, copied).await.is_ok();
    // Stop / close can invalidate the id while we are writing. Do not
    // delete on either error: the same conversion can be requested again.
    if copied && acknowledged {
        remove(path);
    }
}

async fn write_parts(sink: &impl ImportSink, id: i64, path: &Path) -> io::Result<()> {
    let mut file = fs::File::open(path)?;
    let mut buffer = vec![0; CHUNK];
    let mut offset = 0i64;
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        sink.part(id, offset, &buffer[..n]).await?;
        offset += i64::try_from(n).map_err(io::Error::other)?;
    }
    if offset == 0 {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pending_source_is_account_scoped_and_can_be_reopened_after_restart() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("capture.mp4");
        fs::write(&file, b"recorded video").unwrap();
        let outbox = Outbox(dir.path().join("one").into());
        let staged = outbox.stage(&file).unwrap();
        let InputFile::Generated(input) = staged.input_named("round.mp4") else {
            panic!("generated input required")
        };
        assert_eq!(input.expected_size, 14);
        let generation = Generation::new(7, &input.conversion).unwrap();
        let path = outbox.0.join(&generation.token);
        assert!(path.exists());
        drop(staged);
        assert_eq!(fs::read(&path).unwrap(), b"recorded video");
        assert!(!dir.path().join("two").join(generation.token).exists());
        remove(&path);
        assert!(!path.exists());
        assert!(file.exists());
    }
    #[test]
    fn rejection_discards_only_its_source_and_a_conversion_cannot_name_another_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("original");
        fs::write(&file, b"video").unwrap();
        let outbox = Outbox(dir.path().join("out").into());
        let staged = outbox.stage(&file).unwrap();
        let path = staged.path.clone();
        staged.discard();
        assert!(!path.exists() && file.exists());
        for token in [
            "",
            "other:input",
            "oxigram:round:v1:../../do-not-read",
            "oxigram:round:v1:abcdefghijklmnopqrs/",
        ] {
            assert!(Generation::new(1, token).is_none());
        }
    }

    #[derive(Default)]
    struct Sink {
        data: std::cell::RefCell<Vec<u8>>,
        finishes: std::cell::RefCell<Vec<bool>>,
        reject_second_part: bool,
        reject_finish: bool,
    }

    impl ImportSink for Sink {
        async fn part(&self, _: i64, offset: i64, data: &[u8]) -> io::Result<()> {
            assert_eq!(offset as usize, self.data.borrow().len());
            if self.reject_second_part && offset > 0 {
                return Err(io::ErrorKind::Interrupted.into());
            }
            self.data.borrow_mut().extend_from_slice(data);
            Ok(())
        }
        async fn finish(&self, _: i64, complete: bool) -> io::Result<()> {
            self.finishes.borrow_mut().push(complete);
            if self.reject_finish {
                return Err(io::ErrorKind::BrokenPipe.into());
            }
            Ok(())
        }
    }

    #[test]
    fn generation_stop_and_lost_finish_reply_preserve_bytes_until_acked_retry() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("round");
        let body: Vec<_> = (0..=CHUNK).map(|i| (i % 251) as u8).collect();
        fs::write(&file, &body).unwrap();
        for (i, sink) in [
            Sink {
                reject_second_part: true,
                ..Default::default()
            },
            Sink {
                reject_finish: true,
                ..Default::default()
            },
            Sink::default(),
        ]
        .into_iter()
        .enumerate()
        {
            futures::executor::block_on(import(&sink, i as i64, &file));
            assert_eq!(file.exists(), i < 2);
            assert_eq!(*sink.finishes.borrow(), [i > 0]);
            assert_eq!(
                *sink.data.borrow(),
                body[..if i == 0 { CHUNK } else { body.len() }]
            );
        }
    }
    #[test]
    fn logout_removes_only_the_selected_accounts_staged_files() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("original");
        fs::write(&file, b"recording").unwrap();
        let first = Outbox(dir.path().join("one").into());
        let second = Outbox(dir.path().join("two").into());
        let staged = first.stage(&file).unwrap();
        let other = second.stage(&file).unwrap();
        let unrelated = first.0.join("not-an-import");
        fs::write(&unrelated, b"x").unwrap();
        first.discard_abandoned();
        assert!(!staged.path.exists());
        assert!(file.exists() && unrelated.exists() && other.path.exists());
    }
}
