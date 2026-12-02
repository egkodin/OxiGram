//! Attachment geometry, still images and common picture painting.

use std::path::PathBuf;
use std::sync::Arc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, Context, Corners, ImageSource, IntoElement as _, ObjectFit,
    ParentElement as _, Pixels, RenderImage, SharedString, Styled, StyledImage as _, canvas, div,
    img, px,
};
use model::file::{Dimensions, File};
use model::message::Media;
use style::chat::{HISTORY_PHOTO_BUBBLE_MIN_WIDTH, MAX_MEDIA_SIZE, MIN_PHOTO_SIZE};
use style::color::{ColorId, ColorRef};
use style::geometry::Px;
use ui::{RadialState, color};

use crate::history::round_seek::Ring;
use crate::history::{HistoryView, OnClick};
use crate::px_of;

pub(in crate::history) mod cache;

/// Photos in view load before userpics (TDLib's 1..=32, higher first).
pub(in crate::history) const PHOTO_PRIORITY: i32 = 16;

pub(in crate::history) struct Photo {
    pub width: i32,
    pub height: i32,
    /// The downloaded photo, else its minithumbnail.
    pub source: Option<ImageSource>,
    pub thumbnail: Option<ImageSource>,
    /// A video's or GIF's button and status over the still.
    pub video: Option<Video>,
    /// The frame of the video playing in place of the still.
    pub frame: Option<Arc<RenderImage>>,
    /// A map's link to the point in Maps; the pin stands on it.
    pub map: Option<SharedString>,
    /// What shows until the picture loads; nothing for a sticker.
    pub placeholder: Option<ColorId>,
    /// Set while a spoiler hides it: the click that reveals it.
    pub spoiler: Option<crate::history::OnClick>,
    /// A photo's click, which opens it in the media viewer.
    pub open: Option<crate::history::OnClick>,
    /// Set on view-once and timed media: the fire over the cover.
    pub once: Option<model::message::SelfDestruct>,
    /// A Premium sticker's effect around it.
    pub effect: Option<Effect>,
}

/// `QSize::scaled` with `Qt::KeepAspectRatio` (`expanding` false) or
/// `KeepAspectRatioByExpanding`, truncating as Qt does.
fn scaled(
    (width, height): (i64, i64),
    (to_width, to_height): (i64, i64),
    expanding: bool,
) -> (i64, i64) {
    let scaled_width = to_height * width / height;
    let use_height = if expanding {
        scaled_width >= to_width
    } else {
        scaled_width <= to_width
    };
    if use_height {
        (scaled_width, to_height)
    } else {
        (to_width, to_width * height / width)
    }
}

/// `Photo::adjustHeightForLessCrop`: a bubble wider than the photo grows
/// taller to show all of it, unless that crops less than a quarter anyway
/// (`FrameResizeMayExpand`).
fn less_crop_height(original: (i64, i64), outer: (i64, i64)) -> i64 {
    let min = outer.0.min(outer.1).min(original.0).min(original.1);
    if 6 * min < 8 + 4 * min {
        return outer.1;
    }
    let big = scaled(original, outer, true);
    let is_expanding = big.0 <= outer.0 && big.1 * (3 * min - 4) <= outer.1 * 4 * min;
    if !is_expanding {
        return outer.1;
    }
    outer.1.max(outer.0 * original.1 / original.0)
}

/// The photo's size in a bubble wide enough for it (`Photo::countCurrentSize`
/// at `maxMediaSize`): fit into 430x430, at least 200 wide and 100 high.
// shortcut: a caption wider than the photo does not widen it, and a history narrower than 430 does not shrink it; with the album layout.
fn size(dimensions: Option<Dimensions>) -> (i32, i32) {
    let max = i64::from(MAX_MEDIA_SIZE.0);
    let original = dimensions.map_or((max, max), |d| (i64::from(d.width), i64::from(d.height)));
    let desired = if original.0 > max || original.1 > max {
        scaled(original, (max, max), false)
    } else {
        original
    };
    let width = desired
        .0
        .max(1)
        .max(i64::from(HISTORY_PHOTO_BUBBLE_MIN_WIDTH.0));
    let height = desired.1.max(1).max(i64::from(MIN_PHOTO_SIZE.0));
    let height = less_crop_height(original, (width, height));
    let narrow = |value: i64| i32::try_from(value).unwrap_or(i32::MAX);
    (narrow(width), narrow(height))
}

/// An animation drawn over and around a picture, in points from its box.
pub(in crate::history) struct Effect {
    pub image: Arc<RenderImage>,
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
}

/// What the middle button shows, and so what a click on the video does.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(in crate::history) enum Center {
    /// Not on disk: a click downloads.
    Download,
    /// Moving, `progress` of it done: a click cancels.
    Cancel { progress: f32 },
    /// On disk, or streamable while it downloads: a click plays it.
    Play,
    /// Playing in the bubble: no button, a click pauses.
    Pause,
    /// Playing in the bubble, waiting for data: the spinning arc.
    Waiting(RadialState),
}

/// Where the status goes and how it looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::history) enum Shape {
    /// A video or GIF: the pill top left.
    Frame,
    /// A round video: the service pill bottom left, a dot until viewed.
    Round { is_unviewed: bool },
}

pub(in crate::history) struct Video {
    pub center: Center,
    pub status: String,
    pub shape: Shape,
    pub on_click: OnClick,
    /// How far into the video it starts, 0 to 1, when the sender set a
    /// timestamp.
    pub timestamp: Option<f32>,
    /// A round video's ring while it plays in the bubble.
    pub ring: Option<Ring>,
}

impl HistoryView {
    /// `file` as `media`'s picture, downloading it the first time it shows.
    pub(in crate::history) fn still(
        &mut self,
        file: Option<&File>,
        media: &Media,
        cx: &mut Context<Self>,
    ) -> Photo {
        let file = file.map(|sent| {
            self.store
                .read(cx)
                .state()
                .chats()
                .current_file(sent)
                .clone()
        });
        let path = file.as_ref().and_then(|file| file.path.clone());
        if let Some(file) = file.filter(|file| file.path.is_none()) {
            self.fetch(file.id, PHOTO_PRIORITY, cx);
        }
        let (width, height) = size(media.dimensions);
        let thumbnail = media
            .thumbnail
            .as_ref()
            .map(|thumbnail| ImageSource::from(ui::jpeg_image(thumbnail.jpeg.clone())));
        Photo {
            width,
            height,
            source: path
                .map(|path| ImageSource::from(PathBuf::from(path)))
                .or(thumbnail.clone()),
            thumbnail,
            video: None,
            frame: None,
            map: None,
            placeholder: Some(ColorId::ImageBg),
            spoiler: None,
            open: None,
            once: None,
            effect: None,
        }
    }
}

/// The picture with the bubble's corners where it meets the bubble's edge.
pub(in crate::history) fn picture(
    mut photo: Photo,
    corners: Corners<Pixels>,
    cx: &App,
) -> AnyElement {
    let Some(effect) = photo.effect.take() else {
        return plain_picture(photo, corners, false, cx);
    };
    let image = effect.image;
    // Over the messages around it, unclipped, as tdesktop's effects layer.
    div()
        .relative()
        .child(plain_picture(photo, corners, false, cx))
        .child(
            canvas(
                |_, _, _| (),
                move |bounds, (), window, _| {
                    if let Err(error) =
                        window.paint_image(bounds, bounds, Corners::default(), image, 0, false)
                    {
                        tracing::warn!(%error, "cannot paint an effect frame");
                    }
                },
            )
            .absolute()
            .left(px(effect.left))
            .top(px(effect.top))
            .w(px(effect.width))
            .h(px(effect.height)),
        )
        .into_any_element()
}

pub(in crate::history) fn preview_picture(
    photo: Photo,
    corners: Corners<Pixels>,
    cx: &App,
) -> AnyElement {
    plain_picture(photo, corners, true, cx)
}

fn plain_picture(photo: Photo, corners: Corners<Pixels>, fit: bool, cx: &App) -> AnyElement {
    let (width, height) = (px_of(Px(photo.width)), px_of(Px(photo.height)));
    if let Some(frame) = photo.frame {
        return playing(frame, corners)
            .w(width)
            .h(height)
            .into_any_element();
    }
    let Some(source) = photo.source else {
        let bg = photo.placeholder.map(|bg| color(cx, ColorRef::Palette(bg)));
        return div()
            .when_some(bg, |this, bg| this.bg(bg))
            .map(|this| rounded(this, corners))
            .w(width)
            .aspect_ratio(width / height)
            .map(|view| {
                if fit {
                    view.max_w_full()
                } else {
                    view.h(height)
                }
            })
            .into_any_element();
    };
    let thumbnail = photo.thumbnail;
    let background = color(cx, ColorRef::Palette(ColorId::ImageBg));
    // The box's own ratio, or gpui takes the image's and a still of another
    // shape stretches the bubble past its height.
    cache::bounded(img(source), cx)
        .w(width)
        .map(|view| {
            if fit {
                view.max_w_full()
            } else {
                view.h(height)
            }
        })
        .aspect_ratio(width / height)
        .object_fit(ObjectFit::Cover)
        .map(|this| rounded(this, corners))
        .with_loading(move || match thumbnail.clone() {
            Some(thumbnail) => img(thumbnail)
                .size_full()
                .object_fit(ObjectFit::Cover)
                .map(|this| rounded(this, corners))
                .into_any_element(),
            None => div()
                .size_full()
                .bg(background)
                .map(|this| rounded(this, corners))
                .into_any_element(),
        })
        .into_any_element()
}

/// A video's frame over the whole box, cut to its corners.
// shortcut: the frame is stretched to the box, not cropped as the still is; fine for round videos, revisit with GIFs of odd sizes.
pub(in crate::history) fn playing(
    frame: Arc<RenderImage>,
    corners: Corners<Pixels>,
) -> gpui::Canvas<()> {
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            if let Err(error) = window.paint_image(bounds, bounds, corners, frame, 0, false) {
                tracing::warn!(%error, "cannot paint a video frame");
            }
        },
    )
}

/// Each corner's own radius; `Styled` has no setter for all four.
pub(in crate::history) fn rounded<E: Styled>(element: E, corners: Corners<Pixels>) -> E {
    element
        .rounded_tl(corners.top_left)
        .rounded_tr(corners.top_right)
        .rounded_bl(corners.bottom_left)
        .rounded_br(corners.bottom_right)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sized(width: i32, height: i32) -> (i32, i32) {
        size(Dimensions::new(width, height))
    }

    #[test]
    fn fits_photos_into_the_media_box() {
        assert_eq!(sized(640, 427), (430, 286));
        assert_eq!(sized(1080, 1920), (241, 430));
        assert_eq!(sized(4000, 1000), (430, 107));
    }

    #[test]
    fn small_photos_keep_the_bubble_minimum() {
        // Covering 200x100 would cut half of a square away, so it stays cropped.
        assert_eq!(sized(50, 50), (200, 100));
        // A 180x120 photo grows to show itself whole: it crops under a quarter.
        assert_eq!(sized(180, 120), (200, 133));
    }

    #[test]
    fn unknown_dimensions_take_the_whole_box() {
        assert_eq!(size(None), (430, 430));
    }
}
