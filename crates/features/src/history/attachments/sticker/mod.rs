//! Stickers in the history (`HistoryView::Sticker` in `UnwrappedMedia`):
//! the picture alone at tdesktop's size, no bubble, the time on a pill.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{App, Context, Entity, ImageSource, RenderImage};
use model::MessageId;
use model::message::Message;
use model::sticker::{StickerKind, StickerPicture};
use style::chat::MAX_STICKER_SIZE;

use crate::Store;
use crate::history::HistoryView;
use crate::history::picture::{PHOTO_PRIORITY, Photo};
use crate::power_saving::Flag;

pub(super) mod set_box;

/// Pack previews load after visible messages.
const PICTURE_PRIORITY: i32 = 8;

pub(in crate::history) fn pack_still(
    store: &Entity<Store>,
    sticker: &StickerPicture,
    cx: &mut App,
) -> Option<PathBuf> {
    let own = (sticker.kind == StickerKind::Still).then_some(&sticker.file);
    pack_file_picture(store, own.or(sticker.still.as_ref())?, cx)
}

pub(in crate::history) fn pack_file_picture(
    store: &Entity<Store>,
    file: &model::file::File,
    cx: &mut App,
) -> Option<PathBuf> {
    let known = store.read(cx).state().chats().file(file.id).unwrap_or(file);
    if let Some(path) = &known.path {
        return Some(PathBuf::from(path));
    }
    let id = file.id;
    store.update(cx, |store, cx| store.load_userpic(id, PICTURE_PRIORITY, cx));
    None
}

/// `DownscaledSize` into the sticker box: smaller ones keep their size.
fn size(picture: &StickerPicture) -> (i32, i32) {
    let side = MAX_STICKER_SIZE.0;
    let Some(dimensions) = picture.dimensions else {
        return (side, side);
    };
    let narrow = |value: u32| i32::try_from(value).unwrap_or(i32::MAX).max(1);
    let (width, height) = (narrow(dimensions.width), narrow(dimensions.height));
    if width <= side && height <= side {
        return (width, height);
    }
    let (wide, high) = (i64::from(width), i64::from(height));
    let side = i64::from(side);
    let fitted = if wide >= high {
        (side, (high * side / wide).max(1))
    } else {
        ((wide * side / high).max(1), side)
    };
    let narrow = |value: i64| i32::try_from(value).unwrap_or(i32::MAX);
    (narrow(fitted.0), narrow(fitted.1))
}

/// Whether the sticker can be drawn: a still or TGS one (the Lottie
/// player), or a video one with a still.
pub(in crate::history) fn is_drawable(sticker: &StickerPicture) -> bool {
    sticker.kind != StickerKind::Video || sticker.still.is_some()
}

impl HistoryView {
    /// A click on a sticker opens its set (`StickerSetLink`).
    // shortcut: a Premium sticker opens its set too; tdesktop replays its effect first, which comes with the effect replay.
    fn on_open_set(&self, set: model::StickerSetId) -> crate::history::OnClick {
        let (store, layers) = (self.store.clone(), self.layers.clone());
        std::rc::Rc::new(move |_, window, cx| {
            set_box::show(&store, &layers, set, window, cx);
        })
    }

    /// A sticker with its Premium effect while that plays.
    pub(in crate::history) fn premium_sticker(
        &mut self,
        message: &Message,
        picture: &StickerPicture,
        cx: &mut Context<Self>,
    ) -> Photo {
        let sticker = self.sticker(message.id, picture, cx);
        let side = if message.is_outgoing {
            crate::history::animated::Side::Outgoing
        } else {
            crate::history::animated::Side::Incoming
        };
        let effect = self.premium_effect(
            message.id,
            picture,
            crate::history::animated::box_size(&sticker),
            side,
            cx,
        );
        let open = picture.set.map(|set| self.on_open_set(set));
        Photo {
            effect,
            open,
            ..sticker
        }
    }

    /// `message`'s sticker: the file of a still one, else its still; a
    /// video one loops over its still once on disk, a TGS one plays in the
    /// Lottie player.
    pub(in crate::history) fn sticker(
        &mut self,
        message: MessageId,
        picture: &StickerPicture,
        cx: &mut Context<Self>,
    ) -> Photo {
        let still = self.sticker_still(picture, cx);
        let size = crate::history::animated::box_size(&still);
        let frame = match picture.kind {
            StickerKind::Video if crate::settings::plays(Flag::StickersChat, cx) => {
                self.video_sticker(message, picture, (still.width, still.height), cx)
            }
            StickerKind::Animated => self.lottie_sticker(picture, size, cx),
            StickerKind::Still | StickerKind::Video => None,
        };
        Photo { frame, ..still }
    }

    /// The sticker's picture before it moves: its file or its still.
    pub(in crate::history) fn sticker_still(
        &mut self,
        picture: &StickerPicture,
        cx: &mut Context<Self>,
    ) -> Photo {
        let shown = match picture.kind {
            StickerKind::Still => Some(&picture.file),
            StickerKind::Animated | StickerKind::Video => None,
        };
        let mut path = None;
        for file in shown.into_iter().chain(picture.still.as_ref()) {
            let file = self
                .store
                .read(cx)
                .state()
                .chats()
                .current_file(file)
                .clone();
            match file.path {
                Some(found) if path.is_none() => path = Some(found),
                Some(_) => {}
                None => self.fetch(file.id, PHOTO_PRIORITY, cx),
            }
        }
        let (width, height) = size(picture);
        Photo {
            width,
            height,
            source: path.map(|path| ImageSource::from(PathBuf::from(path))),
            thumbnail: None,
            video: None,
            frame: None,
            map: None,
            placeholder: None,
            spoiler: None,
            open: None,
            once: None,
            effect: None,
        }
    }
}

impl HistoryView {
    /// A WebM sticker's frame, muted and looped as GIFs are; it downloads
    /// the first time it shows.
    pub(in crate::history) fn video_sticker(
        &mut self,
        message: MessageId,
        picture: &StickerPicture,
        (width, height): (i32, i32),
        cx: &mut Context<Self>,
    ) -> Option<Arc<RenderImage>> {
        let file = self
            .store
            .read(cx)
            .state()
            .chats()
            .current_file(&picture.file)
            .clone();
        let Some(path) = file.path else {
            self.fetch(file.id, PHOTO_PRIORITY, cx);
            return None;
        };
        #[expect(clippy::cast_precision_loss, reason = "a size in points")]
        let size = (width as f32, height as f32);
        self.autoplay(message, Path::new(&path), size, cx);
        self.inline_frame(message, cx)?.image
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use model::FileId;
    use model::file::{Dimensions, File};

    fn sized(width: i32, height: i32) -> (i32, i32) {
        let file = File {
            id: FileId(1),
            path: None,
            is_downloading: false,
            downloaded: 0,
            size: 0,
            uploaded: 0,
            is_uploading: false,
            prefix: model::file::Prefix::default(),
        };
        size(&StickerPicture {
            kind: StickerKind::Still,
            dimensions: Dimensions::new(width, height),
            file,
            still: None,
            premium_effect: None,
            set: None,
            skin_tone: None,
        })
    }

    #[test]
    fn stickers_fit_the_box_and_small_ones_stay() {
        assert_eq!(sized(512, 512), (224, 224));
        assert_eq!(sized(512, 256), (224, 112));
        assert_eq!(sized(100, 80), (100, 80));
    }
}
