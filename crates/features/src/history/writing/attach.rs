//! Files picked with the attach button, pasted or dropped, readied for the
//! send box (`Storage::PrepareMediaList`): each with its name, size and
//! how it goes when compressed.

use std::path::{Path, PathBuf};

use gpui::{ClipboardEntry, ClipboardItem, Context, ImageFormat, PathPromptOptions, Window};
use i18n::key;
use image::ImageDecoder as _;
use model::send_files::{Attachment, AttachmentKind};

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
    path: PathBuf,
    pasted: Option<tempfile::TempPath>,
    photo: Option<tempfile::TempPath>,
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
    pub fn preview(&self) -> &Path {
        self.photo.as_deref().unwrap_or(&self.path)
    }

    pub fn kind_for(&self, compression: Compression) -> AttachmentKind {
        match compression {
            Compression::Compressed => self.kind,
            Compression::AsFiles => AttachmentKind::File,
        }
    }

    pub fn attachment(&mut self, compression: Compression) -> Attachment {
        let kind = self.kind_for(compression);
        let source = if matches!(kind, AttachmentKind::Photo { .. }) && self.photo.is_some() {
            &mut self.photo
        } else {
            &mut self.pasted
        };
        // TDLib may reopen the submitted file after sendMessage returns.
        // Unused alternatives and cancelled pastes are removed on drop.
        let path = if let Some(temp) = source {
            temp.disable_cleanup(true);
            temp.to_path_buf()
        } else {
            self.path.clone()
        };
        Attachment { path, kind }
    }

    fn prepare_media(&mut self) {
        let ext = extension(&self.path);
        if VIDEO_EXTENSIONS.contains(&ext.as_str()) {
            self.kind = AttachmentKind::Video;
        } else if PHOTO_EXTENSIONS.contains(&ext.as_str())
            && let Ok((width, height)) = image::image_dimensions(&self.path)
            && width.min(height) > 0
            && width.max(height) <= width.min(height).saturating_mul(PHOTO_RATIO_LIMIT)
        {
            if matches!(ext.as_str(), "jpg" | "jpeg" | "png")
                && self.size <= PHOTO_SIZE_LIMIT
                && width.saturating_add(height) <= PHOTO_SIDES_LIMIT
            {
                self.kind = AttachmentKind::Photo { width, height };
            } else if let Ok((photo, kind)) = scaled_photo(&self.path) {
                self.photo = Some(photo);
                self.kind = kind;
            }
        }
    }
}

fn scaled_photo(path: &Path) -> image::ImageResult<(tempfile::TempPath, AttachmentKind)> {
    let reader = image::ImageReader::open(path)?;
    let mut decoder = reader.into_decoder()?;
    image::Limits::default().reserve(decoder.total_bytes())?;
    let orientation = decoder.orientation()?;
    let mut image = image::DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    if image.width().max(image.height()) > 1920 {
        image = image.resize(1920, 1920, image::imageops::FilterType::Triangle);
    }
    if image.color().has_alpha() {
        let mut opaque =
            image::RgbaImage::from_pixel(image.width(), image.height(), image::Rgba([255; 4]));
        image::imageops::overlay(&mut opaque, &image.into_rgba8(), 0, 0);
        image = image::DynamicImage::ImageRgba8(opaque);
    }
    let rgb = image.into_rgb8();
    let mut file = tempfile::Builder::new()
        .prefix("oxigram-")
        .suffix(".jpg")
        .tempfile()?;
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut file, 87).encode_image(&rgb)?;
    if file.as_file().metadata()?.len() > PHOTO_SIZE_LIMIT {
        return Err(std::io::Error::from(std::io::ErrorKind::FileTooLarge).into());
    }
    let (width, height) = rgb.dimensions();
    Ok((
        file.into_temp_path(),
        AttachmentKind::Photo { width, height },
    ))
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
                pasted: None,
                photo: None,
                name,
                size: metadata.len(),
                path,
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

pub(in crate::history) fn pasted(item: &ClipboardItem) -> Option<Pasted> {
    let entries = item.entries();
    let paths = entries.iter().find_map(|entry| match entry {
        ClipboardEntry::ExternalPaths(paths) if !paths.0.is_empty() => Some(paths.0.to_vec()),
        _ => None,
    });
    if let Some(paths) = paths {
        return Some(Pasted::Files(paths));
    }
    entries.iter().find_map(|entry| match entry {
        ClipboardEntry::Image(image) => Some(Pasted::Image {
            bytes: image.bytes.clone(),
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
                let mut file = tempfile::Builder::new()
                    .prefix("image-")
                    .suffix(&format!(".{extension}"))
                    .tempfile()?;
                file.write_all(&bytes)?;
                let path = file.into_temp_path();
                let mut files = prepare(vec![path.to_path_buf()]);
                if let Some(first) = files.first_mut() {
                    first.pasted = Some(path);
                }
                Ok(files)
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
        let Some(pasted) = cx.read_from_clipboard().as_ref().and_then(pasted) else {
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
        let mut files = prepare(vec![original.clone()]);
        let file = &mut files[0];
        let copy = file.preview().to_owned();
        assert_ne!(copy, original);
        assert!(copy.metadata()?.len() <= PHOTO_SIZE_LIMIT);
        assert_eq!(image::image_dimensions(&copy)?, (40, 30));
        assert_eq!(
            file.attachment(Compression::AsFiles),
            Attachment {
                path: original.clone(),
                kind: AttachmentKind::File
            }
        );
        assert_eq!(original.metadata()?.len(), PHOTO_SIZE_LIMIT + 1);
        drop(files);
        assert!(!copy.exists());

        let mut files = prepare(vec![original]);
        let photo = files[0].attachment(Compression::Compressed);
        drop(files);
        assert_eq!(
            photo.kind,
            AttachmentKind::Photo {
                width: 40,
                height: 30
            }
        );
        assert_eq!(image::image_dimensions(&photo.path)?, (40, 30));
        std::fs::remove_file(photo.path)?;
        Ok(())
    }

    #[test]
    fn panoramas_stay_documents_and_large_dimensions_are_scaled() -> image::ImageResult<()> {
        let dir = tempfile::tempdir()?;
        let wide = dir.path().join("wide.png");
        let large = dir.path().join("large.png");
        image::RgbImage::new(210, 10).save(&wide)?;
        image::RgbImage::new(9600, 480).save(&large)?;
        let files = prepare(vec![wide, large]);
        assert_eq!(files[0].kind, AttachmentKind::File);
        assert_eq!(
            files[1].kind,
            AttachmentKind::Photo {
                width: 1920,
                height: 96
            }
        );
        Ok(())
    }

    #[test]
    fn cancelling_a_paste_removes_its_source() -> std::io::Result<()> {
        let files = Pasted::Image {
            bytes: vec![1, 2],
            extension: "png",
        }
        .prepare()?;
        let path = files[0].path.clone();
        assert_eq!(files[0].kind, AttachmentKind::File);
        assert!(path.exists());
        drop(files);
        assert!(!path.exists());
        Ok(())
    }

    #[test]
    fn a_paste_prefers_files_then_an_image() {
        let image = gpui::Image::from_bytes(ImageFormat::Png, vec![1, 2]);
        let item = ClipboardItem::new_image(&image);
        assert_eq!(
            pasted(&item),
            Some(Pasted::Image {
                bytes: vec![1, 2],
                extension: "png"
            })
        );
        assert_eq!(pasted(&ClipboardItem::new_string("hi".to_owned())), None);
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
        let mut prepared = prepare(vec![photo, text, video, dir.clone(), dir.join("missing")]);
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
        let video = &mut prepared[2];
        let media = video.attachment(Compression::Compressed);
        let document = video.attachment(Compression::AsFiles);
        assert_eq!(media.path, document.path);
        assert_eq!(media.kind, AttachmentKind::Video);
        assert_eq!(document.kind, AttachmentKind::File);
        std::fs::remove_dir_all(&dir).ok();
    }
}
