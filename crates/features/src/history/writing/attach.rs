//! Files picked with the attach button, pasted or dropped, readied for the
//! send box (`Storage::PrepareMediaList`): each with its name, size and
//! how it goes when compressed.

use std::path::{Path, PathBuf};

use gpui::{ClipboardEntry, ClipboardItem, Context, ImageFormat, PathPromptOptions, Window};
use i18n::key;
mod photo;
use model::send_files::{Attachment, AttachmentKind, AttachmentSource};

use crate::history::HistoryView;
use crate::history::send_files_box::Compression;
use crate::lang::tr;

/// The server takes photos up to this size (`PreparedFile::Type::Photo`).
const PHOTO_SIZE_LIMIT: u64 = 10 * 1024 * 1024;
/// The server's limit on a photo's width plus height.
const PHOTO_SIDES_LIMIT: u32 = 10_000;
/// The longer side may be at most this many times the shorter
/// (`ValidateThumbDimensions`).
const PHOTO_RATIO_LIMIT: u32 = 20;
const PHOTO_EXTENSIONS: &[&str] = &["jpg", "jpeg", "png", "bmp", "webp", "tif", "tiff"];
// shortcut: by extension; tdesktop asks the video decoder, which comes in M5.
const VIDEO_EXTENSIONS: &[&str] = &["mp4", "mov", "m4v"];

pub(in crate::history) struct Prepared {
    source: AttachmentSource,
    convert: bool,
    pub name: String,
    pub size: u64,
    /// How it goes when compressed; files go as files either way.
    pub kind: AttachmentKind,
}

fn extension(path: &Path) -> String {
    path.extension()
        .map(|extension| extension.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

pub(in crate::history) fn is_media_path(path: &Path) -> bool {
    let ext = extension(path);
    PHOTO_EXTENSIONS.contains(&ext.as_str()) || VIDEO_EXTENSIONS.contains(&ext.as_str())
}

impl Prepared {
    pub fn kind_for(&self, compression: Compression) -> AttachmentKind {
        match compression {
            Compression::Compressed => self.kind,
            Compression::AsFiles => AttachmentKind::File,
        }
    }

    pub fn into_attachment(self, compression: Compression) -> std::io::Result<Attachment> {
        let kind = self.kind_for(compression);
        if self.convert && matches!(kind, AttachmentKind::Photo { .. }) {
            // Only after the user chose media. Never silently send their original
            // (including metadata) if the requested conversion fails.
            let (temp, kind) = photo::scaled(self.source.open()?)?;
            return Ok(Attachment {
                source: AttachmentSource::Temporary {
                    data: temp,
                    name: "photo.jpg".into(),
                },
                kind,
            });
        }
        Ok(Attachment {
            source: self.source,
            kind,
        })
    }

    fn prepare_media(&mut self) {
        let ext = extension(Path::new(&self.name));
        if VIDEO_EXTENSIONS.contains(&ext.as_str()) {
            self.kind = AttachmentKind::Video;
        } else if PHOTO_EXTENSIONS.contains(&ext.as_str())
            && let Some((width, height, native)) = self.source.open().ok().and_then(photo::probe)
            && width.min(height) > 0
            && width.max(height) <= width.min(height).saturating_mul(PHOTO_RATIO_LIMIT)
        {
            if native
                && self.size <= PHOTO_SIZE_LIMIT
                && width.saturating_add(height) <= PHOTO_SIDES_LIMIT
            {
                self.kind = AttachmentKind::Photo { width, height };
            } else if photo::fits(self.size, width, height) {
                self.convert = true;
                self.kind = AttachmentKind::Photo { width, height };
            }
        }
    }
}

/// The regular files among `paths`, read from disk; call it off the main
/// thread.
// shortcut: folders are left out; tdesktop offers to send them zipped.
fn prepare(paths: Vec<PathBuf>) -> Vec<Prepared> {
    paths
        .into_iter()
        .filter_map(|path| {
            let metadata = std::fs::metadata(&path)
                .inspect_err(|error| tracing::warn!(%error, "an attached file is unreadable"))
                .ok()?;
            if !metadata.is_file() {
                return None;
            }
            let name = path.file_name()?.to_string_lossy().into_owned();
            let mut file = Prepared {
                kind: AttachmentKind::File,
                source: AttachmentSource::Original(path),
                convert: false,
                name,
                size: metadata.len(),
            };
            file.prepare_media();
            Some(file)
        })
        .collect()
}

/// What a paste brings besides text: local files, else an image
/// (`HistoryWidget::canSendFiles`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::history) enum Pasted {
    Files(Vec<PathBuf>),
    Image {
        bytes: Vec<u8>,
        extension: &'static str,
    },
}

pub(in crate::history) fn pasted(item: ClipboardItem) -> Option<Pasted> {
    let entries = item.entries();
    let paths = entries.iter().find_map(|entry| match entry {
        ClipboardEntry::ExternalPaths(paths) if !paths.0.is_empty() => Some(paths.0.to_vec()),
        _ => None,
    });
    if let Some(paths) = paths {
        return Some(Pasted::Files(paths));
    }
    item.into_entries().find_map(|entry| match entry {
        ClipboardEntry::Image(image) => Some(Pasted::Image {
            bytes: image.bytes,
            extension: image_extension(image.format),
        }),
        _ => None,
    })
}

fn image_extension(format: ImageFormat) -> &'static str {
    match format {
        ImageFormat::Png => "png",
        ImageFormat::Jpeg => "jpg",
        ImageFormat::Webp => "webp",
        ImageFormat::Gif => "gif",
        ImageFormat::Svg => "svg",
        ImageFormat::Bmp => "bmp",
        ImageFormat::Tiff => "tiff",
        _ => "img",
    }
}

impl Pasted {
    fn prepare(self) -> std::io::Result<Vec<Prepared>> {
        use std::io::Write as _;
        match self {
            Self::Files(paths) => Ok(prepare(paths)),
            Self::Image { bytes, extension } => {
                let mut data = tempfile::tempfile()?;
                data.write_all(&bytes)?;
                let size = bytes.len() as u64;
                drop(bytes);
                let name = format!("image.{extension}");
                let mut file = Prepared {
                    source: AttachmentSource::Temporary {
                        data,
                        name: name.clone(),
                    },
                    convert: false,
                    name,
                    size,
                    kind: AttachmentKind::File,
                };
                file.prepare_media();
                Ok(vec![file])
            }
        }
    }
}

impl HistoryView {
    /// The attach button: the system's file picker (`chooseAttach`).
    pub(in crate::history) fn choose_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(tr(cx, key::lng_choose_files)),
        });
        cx.spawn_in(window, async move |this, cx| {
            let paths = match paths.await {
                Ok(Ok(Some(paths))) => paths,
                Ok(Ok(None)) | Err(_) => return,
                Ok(Err(error)) => {
                    tracing::warn!(%error, "choosing files failed");
                    return;
                }
            };
            // The view is gone once its chat closed.
            let _ = this.update_in(cx, |this, window, cx| {
                this.confirm_files(Pasted::Files(paths), Compression::Compressed, window, cx);
            });
        })
        .detach();
    }

    /// Takes a paste of files or an image; `false` leaves it to the field.
    pub(in crate::history) fn paste_files(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(pasted) = cx.read_from_clipboard().and_then(pasted) else {
            return false;
        };
        self.confirm_files(pasted, Compression::Compressed, window, cx);
        true
    }

    /// Prepares the attachments off the main thread, then asks how to send them.
    pub(in crate::history) fn confirm_files(
        &mut self,
        input: Pasted,
        compression: Compression,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let task = cx
            .background_executor()
            .spawn(async move { input.prepare() });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(prepared) = task.await else {
                tracing::warn!("cannot keep the pasted image");
                return;
            };
            if prepared.is_empty() {
                return;
            }
            // The view is gone once its chat closed.
            let _ = this.update_in(cx, |this, window, cx| {
                this.show_send_files(prepared, compression, window, cx);
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oversized_paste_has_both_send_modes() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let original = dir.path().join("paste.png");
        image::RgbImage::new(40, 30).save(&original)?;
        std::fs::OpenOptions::new()
            .write(true)
            .open(&original)?
            .set_len(PHOTO_SIZE_LIMIT + 1)?;
        let item = || prepare(vec![original.clone()]).pop().unwrap();
        let as_file = item().into_attachment(Compression::AsFiles)?;
        assert_eq!(as_file.kind, AttachmentKind::File);
        assert!(matches!(as_file.source, AttachmentSource::Original(ref p) if p == &original));
        let photo = item().into_attachment(Compression::Compressed)?;
        assert!(matches!(photo.source, AttachmentSource::Temporary { .. }));
        assert_eq!(
            photo.kind,
            AttachmentKind::Photo {
                width: 40,
                height: 30
            }
        );
        assert_eq!(photo::probe(photo.source.open()?), Some((40, 30, true)));
        drop(photo);
        assert_eq!(original.metadata()?.len(), PHOTO_SIZE_LIMIT + 1);
        Ok(())
    }

    #[test]
    fn panoramas_and_over_budget_photos_stay_documents() -> image::ImageResult<()> {
        let dir = tempfile::tempdir()?;
        let wide = dir.path().join("wide.png");
        let large = dir.path().join("large.png");
        image::RgbImage::new(210, 10).save(&wide)?;
        image::RgbImage::new(9600, 480).save(&large)?;
        let files = prepare(vec![wide, large]);
        assert_eq!(files[0].kind, AttachmentKind::File);
        assert_eq!(files[1].kind, AttachmentKind::File);
        Ok(())
    }

    #[test]
    fn two_frame_webp_keeps_both_frames_in_default_send_mode() -> std::io::Result<()> {
        use std::io::Read as _;
        let bytes = include_bytes!("attach/animated-test.webp");
        let files = Pasted::Image {
            bytes: bytes.to_vec(),
            extension: "webp",
        }
        .prepare()?;
        let attachment = files
            .into_iter()
            .next()
            .expect("pasted webp")
            .into_attachment(Compression::Compressed)?;
        assert_eq!(attachment.kind, AttachmentKind::File);
        let mut preserved = Vec::new();
        attachment.source.open()?.read_to_end(&mut preserved)?;
        assert_eq!(preserved, bytes);
        Ok(())
    }

    #[test]
    fn a_48mp_header_without_pixels_never_enters_the_decoder() -> std::io::Result<()> {
        let header = [
            137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 31, 64, 0, 0, 23,
            112, 8, 2, 0, 0, 0,
        ]; // PNG IHDR: 8000 x 6000, RGB8, deliberately no IDAT.
        let make = || {
            Pasted::Image {
                bytes: header.to_vec(),
                extension: "png",
            }
            .prepare()
        };
        for mode in [Compression::Compressed, Compression::AsFiles] {
            let item = make()?.pop().expect("pasted header");
            assert_eq!(photo::probe(item.source.open()?), Some((8000, 6000, true)));
            assert!(!item.convert);
            assert_eq!(item.into_attachment(mode)?.kind, AttachmentKind::File);
        }
        Ok(())
    }

    #[test]
    fn cancelling_a_paste_removes_its_source() -> std::io::Result<()> {
        let files = Pasted::Image {
            bytes: vec![1, 2],
            extension: "png",
        }
        .prepare()?;
        assert_eq!(files[0].kind, AttachmentKind::File);
        assert!(matches!(
            files[0].source,
            AttachmentSource::Temporary { .. }
        ));
        // No pathname to sweep, even if the process exits with the box open.
        drop(files);
        Ok(())
    }

    #[test]
    fn a_paste_prefers_files_then_an_image() {
        let image = gpui::Image::from_bytes(ImageFormat::Png, vec![1, 2]);
        let item = ClipboardItem::new_image(&image);
        assert_eq!(
            pasted(item),
            Some(Pasted::Image {
                bytes: vec![1, 2],
                extension: "png"
            })
        );
        assert_eq!(pasted(ClipboardItem::new_string("hi".to_owned())), None);
    }

    #[test]
    fn files_are_read_with_their_kind() {
        let dir = std::env::temp_dir().join(format!("oxigram-attach-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("the temp dir is writable");
        let photo = dir.join("a.PNG");
        image::RgbImage::new(4, 3)
            .save(&photo)
            .expect("the temp dir is writable");
        let text = dir.join("notes.txt");
        std::fs::write(&text, "hello").expect("the temp dir is writable");
        let video = dir.join("clip.mp4");
        std::fs::write(&video, "x").expect("the temp dir is writable");
        let prepared = prepare(vec![
            photo,
            text,
            video.clone(),
            dir.clone(),
            dir.join("missing"),
        ]);
        let kinds: Vec<_> = prepared
            .iter()
            .map(|file| (file.name.as_str(), file.kind))
            .collect();
        assert_eq!(
            kinds,
            [
                (
                    "a.PNG",
                    AttachmentKind::Photo {
                        width: 4,
                        height: 3
                    }
                ),
                ("notes.txt", AttachmentKind::File),
                ("clip.mp4", AttachmentKind::Video),
            ]
        );
        assert_eq!(prepared[1].size, 5);
        let item = || prepare(vec![video.clone()]).pop().unwrap();
        let media = item().into_attachment(Compression::Compressed).unwrap();
        let document = item().into_attachment(Compression::AsFiles).unwrap();
        assert!(matches!(media.source, AttachmentSource::Original(ref p) if p == &video));
        assert!(matches!(document.source, AttachmentSource::Original(ref p) if p == &video));
        assert_eq!(media.kind, AttachmentKind::Video);
        assert_eq!(document.kind, AttachmentKind::File);
        std::fs::remove_dir_all(&dir).ok();
    }
}
