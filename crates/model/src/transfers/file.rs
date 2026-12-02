//! Files TDLib downloads on request, and the tiny inline previews it sends
//! with photos.

use std::future::Future;

use base64::Engine as _;
use futures::FutureExt as _;
use td_api::functions::{CancelDownloadFile, DownloadFile, GetFile, GetFileDownloadedPrefixSize};

use crate::ids::FileId;
use crate::session::{RequestError, Session};

/// What the UI needs about a file: where it is once downloaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    pub id: FileId,
    /// The local path once the download completed.
    pub path: Option<String>,
    pub is_downloading: bool,
    /// The bytes on disk while it downloads.
    pub downloaded: i64,
    /// In bytes, exact or TDLib's estimate; 0 if unknown.
    pub size: i64,
    /// The bytes on the server while it uploads.
    pub uploaded: i64,
    pub is_uploading: bool,
    /// The run of bytes on disk where the download stands.
    pub prefix: Prefix,
}

/// Bytes ready to read: `size` of them from `offset` (TDLib's
/// `download_offset` and `downloaded_prefix_size`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Prefix {
    pub offset: i64,
    pub size: i64,
}

/// A photo's or video's size in pixels, which lays it out before it loads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Dimensions {
    pub width: u32,
    pub height: u32,
}

impl Dimensions {
    /// `None` unless both sides are positive, as TDLib sends 0 when unknown.
    #[must_use]
    pub fn new(width: i32, height: i32) -> Option<Self> {
        let width = u32::try_from(width).ok().filter(|width| *width > 0)?;
        let height = u32::try_from(height).ok().filter(|height| *height > 0)?;
        Some(Self { width, height })
    }
}

/// A blurred JPEG preview of at most 40x40 pixels, shown until the real
/// image loads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Minithumbnail {
    pub width: u32,
    pub height: u32,
    pub jpeg: Vec<u8>,
}

impl From<td_api::types::File> for File {
    fn from(file: td_api::types::File) -> Self {
        let local = file.local;
        Self {
            id: FileId(file.id),
            path: (local.is_downloading_completed && !local.path.is_empty()).then_some(local.path),
            is_downloading: local.is_downloading_active,
            downloaded: local.downloaded_size,
            size: if file.size > 0 {
                file.size
            } else {
                file.expected_size
            },
            uploaded: file.remote.uploaded_size,
            is_uploading: file.remote.is_uploading_active,
            prefix: Prefix {
                offset: local.download_offset,
                size: local.downloaded_prefix_size,
            },
        }
    }
}

impl Minithumbnail {
    /// `None` when TDLib's base64 data does not decode.
    pub(crate) fn from_td(thumbnail: td_api::types::Minithumbnail) -> Option<Self> {
        let jpeg = base64::engine::general_purpose::STANDARD
            .decode(thumbnail.data)
            .ok()?;
        Some(Self {
            width: u32::try_from(thumbnail.width).ok()?,
            height: u32::try_from(thumbnail.height).ok()?,
            jpeg,
        })
    }
}

/// `downloadFile`'s priority for a file a player streams, the highest, as
/// tdesktop's streaming loader asks.
const STREAMING_PRIORITY: i32 = 32;

/// A file's downloaded part on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartialFile {
    /// Empty until the download wrote something.
    pub path: Option<String>,
    pub is_loading: bool,
    pub is_complete: bool,
}

impl Session {
    /// Starts downloading a file; progress arrives as file updates. Priority
    /// runs from 1 (lowest) to 32.
    pub fn download_file(
        &self,
        file: FileId,
        priority: i32,
    ) -> impl Future<Output = Result<(), RequestError>> + Send + use<> {
        self.client()
            .request(&DownloadFile {
                file_id: file.0,
                priority,
                offset: 0,
                limit: 0,
                synchronous: false,
            })
            .map(|result| result.map(drop).map_err(RequestError::from))
    }

    /// Downloads `file` and resolves to its path once it is on disk, at once
    /// if it already is; `None` when the download stopped short.
    pub fn fetch_file(
        &self,
        file: FileId,
        priority: i32,
    ) -> impl Future<Output = Result<Option<String>, RequestError>> + Send + use<> {
        self.client()
            .request(&DownloadFile {
                file_id: file.0,
                priority,
                offset: 0,
                limit: 0,
                synchronous: true,
            })
            .map(|result| {
                result
                    .map(|file| File::from(file).path)
                    .map_err(RequestError::from)
            })
    }

    /// Downloads `file` and resolves to it once the download stops, done
    /// (with its path) or short of it.
    pub fn download_whole_file(
        &self,
        file: FileId,
        priority: i32,
    ) -> impl Future<Output = Result<File, RequestError>> + Send + use<> {
        self.client()
            .request(&DownloadFile {
                file_id: file.0,
                priority,
                offset: 0,
                limit: 0,
                synchronous: true,
            })
            .map(|result| result.map(File::from).map_err(RequestError::from))
    }

    /// Downloads `limit` bytes of `file` from `offset` at the top priority,
    /// as a player streaming it does; a range already on disk is skipped,
    /// and a download running elsewhere in the file moves here.
    pub fn download_range(
        &self,
        file: FileId,
        offset: i64,
        limit: i64,
    ) -> impl Future<Output = Result<(), RequestError>> + Send + use<> {
        self.client()
            .request(&DownloadFile {
                file_id: file.0,
                priority: STREAMING_PRIORITY,
                offset,
                limit,
                synchronous: false,
            })
            .map(|result| result.map(drop).map_err(RequestError::from))
    }

    /// How many bytes of `file` are on disk from `offset` on.
    pub fn downloaded_prefix(
        &self,
        file: FileId,
        offset: i64,
    ) -> impl Future<Output = Result<i64, RequestError>> + Send + use<> {
        self.client()
            .request(&GetFileDownloadedPrefixSize {
                file_id: file.0,
                offset,
            })
            .map(|result| result.map(|prefix| prefix.size).map_err(RequestError::from))
    }

    /// Where `file`'s downloaded part is on disk, even before it is
    /// complete.
    /// `file` as TDLib has it now.
    pub fn file(
        &self,
        file: FileId,
    ) -> impl Future<Output = Result<File, RequestError>> + Send + use<> {
        self.client()
            .request(&GetFile { file_id: file.0 })
            .map(|result| result.map(File::from).map_err(RequestError::from))
    }

    pub fn partial_file(
        &self,
        file: FileId,
    ) -> impl Future<Output = Result<PartialFile, RequestError>> + Send + use<> {
        self.client()
            .request(&GetFile { file_id: file.0 })
            .map(|result| {
                result
                    .map(|file| PartialFile {
                        path: Some(file.local.path).filter(|path| !path.is_empty()),
                        is_loading: file.local.is_downloading_active,
                        is_complete: file.local.is_downloading_completed,
                    })
                    .map_err(RequestError::from)
            })
    }

    /// Stops a download; the part already loaded stays for a later one.
    pub fn cancel_download_file(
        &self,
        file: FileId,
    ) -> impl Future<Output = Result<(), RequestError>> + Send + use<> {
        self.client()
            .request(&CancelDownloadFile {
                file_id: file.0,
                only_if_pending: false,
            })
            .map(|result| result.map(drop).map_err(RequestError::from))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dimensions_need_both_sides() {
        assert_eq!(
            Dimensions::new(640, 427),
            Some(Dimensions {
                width: 640,
                height: 427
            })
        );
        assert_eq!(Dimensions::new(0, 427), None);
        assert_eq!(Dimensions::new(640, -1), None);
    }

    #[test]
    fn keeps_the_path_only_after_the_download_completed() {
        let file: td_api::types::File = serde_json::from_str(
            r#"{"@type":"file","id":7,"size":10,"expected_size":10,
            "local":{"@type":"localFile","path":"/tmp/a.jpg","can_be_downloaded":true,"can_be_deleted":true,
            "is_downloading_active":false,"is_downloading_completed":true,"download_offset":0,
            "downloaded_prefix_size":10,"downloaded_size":10},
            "remote":{"@type":"remoteFile","id":"x","unique_id":"y","is_uploading_active":false,
            "is_uploading_completed":true,"uploaded_size":10}}"#,
        )
        .expect("fixture is a valid file");
        let file = File::from(file);
        assert_eq!(file.id, FileId(7));
        assert_eq!(file.path.as_deref(), Some("/tmp/a.jpg"));
        assert_eq!(
            (file.size, file.downloaded, file.uploaded, file.is_uploading),
            (10, 10, 10, false)
        );
    }

    #[test]
    fn decodes_minithumbnail_bytes() {
        let thumbnail = td_api::types::Minithumbnail {
            width: 2,
            height: 1,
            data: "/9j/".to_owned(),
        };
        let thumbnail = Minithumbnail::from_td(thumbnail).expect("valid base64");
        assert_eq!(thumbnail.jpeg, vec![0xff, 0xd8, 0xff]);
    }
}
