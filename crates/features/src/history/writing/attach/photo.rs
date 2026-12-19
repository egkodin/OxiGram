//! Header-only classification before the send dialog; bounded conversion only on Send.
use std::fs::File;
use std::io::{self, Cursor, Read as _};
use std::sync::Mutex;

use super::PHOTO_SIZE_LIMIT;
use image::ImageDecoder as _;
use model::send_files::AttachmentKind;

const INPUT_LIMIT: u64 = 12 << 20;
const HEADER_LIMIT: u64 = 64 << 10;
const WORK_LIMIT: u64 = 48 << 20;
static CONVERTING: Mutex<()> = Mutex::new(());

// Include encoded input (the reader and codec may each own a copy), decoded
// pixels, codec scratch, orientation, resize and alpha/RGB intermediates.
pub(super) fn fits(size: u64, width: u32, height: u32) -> bool {
    size <= INPUT_LIMIT
        && (u64::from(width) * u64::from(height))
            .saturating_mul(64)
            .saturating_add(size.saturating_mul(2))
            <= WORK_LIMIT
}

fn inspect(bytes: &[u8]) -> Option<(u32, u32, bool)> {
    let format = image::guess_format(bytes).ok()?;
    // Animation is signalled in VP8X before any frame payload. TIFF may be
    // multipage, so leave it intact too. Never discard unknown content.
    match format {
        image::ImageFormat::WebP => match bytes.get(12..16)? {
            b"VP8 " | b"VP8L" => (),
            b"VP8X" if bytes.get(20)? & 2 == 0 => (),
            _ => return None,
        },
        image::ImageFormat::Jpeg | image::ImageFormat::Png | image::ImageFormat::Bmp => (),
        _ => return None,
    }
    let size = imagesize::blob_size(bytes).ok()?;
    Some((
        size.width.try_into().ok()?,
        size.height.try_into().ok()?,
        matches!(format, image::ImageFormat::Jpeg | image::ImageFormat::Png),
    ))
}

pub(super) fn probe(source: File) -> Option<(u32, u32, bool)> {
    let mut prefix = Vec::new();
    source.take(HEADER_LIMIT).read_to_end(&mut prefix).ok()?;
    inspect(&prefix)
}

pub(super) fn scaled(mut source: File) -> io::Result<(File, AttachmentKind)> {
    let _slot = CONVERTING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let len = source.metadata()?.len();
    if len > INPUT_LIMIT {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    let mut bytes = vec![0; len as usize];
    source.read_exact(&mut bytes)?;
    if source.read(&mut [0])? != 0 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let (w, h, _) = inspect(&bytes).ok_or(io::ErrorKind::InvalidData)?;
    if !fits(bytes.len() as u64, w, h) {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    let mut reader = image::ImageReader::new(Cursor::new(&bytes)).with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(w);
    limits.max_image_height = Some(h);
    limits.max_alloc = Some(16 << 20);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(io::Error::other)?;
    if decoder.dimensions() != (w, h) || decoder.total_bytes() > 16 << 20 {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    let orientation = decoder.orientation().map_err(io::Error::other)?;
    let mut image = image::DynamicImage::from_decoder(decoder).map_err(io::Error::other)?;
    drop(bytes);
    image.apply_orientation(orientation);
    if image.width().max(image.height()) > 1920 {
        image = image.thumbnail(1920, 1920);
    }
    if image.color().has_alpha() {
        let mut opaque =
            image::RgbaImage::from_pixel(image.width(), image.height(), image::Rgba([255; 4]));
        image::imageops::overlay(&mut opaque, &image.into_rgba8(), 0, 0);
        image = image::DynamicImage::ImageRgba8(opaque);
    }
    let rgb = image.into_rgb8();
    let mut file = tempfile::tempfile()?;
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut file, 87)
        .encode_image(&rgb)
        .map_err(io::Error::other)?;
    if file.metadata()?.len() > PHOTO_SIZE_LIMIT {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    let (width, height) = rgb.dimensions();
    Ok((file, AttachmentKind::Photo { width, height }))
}
