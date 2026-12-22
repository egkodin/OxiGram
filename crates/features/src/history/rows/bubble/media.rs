//! Resolve a message to its display picture before arranging a bubble or album.

use crate::history::{HistoryView, picture::Photo};
use crate::power_saving::Flag;
use gpui::Context;
use model::MessageId;
use model::message::{Content, Message};
use model::sticker::{StickerKind, StickerPicture};
use std::rc::Rc;
use style::chat::MAX_ANIMATED_EMOJI_SIZE;

impl HistoryView {
    /// An animated emoji at `Sticker::EmojiSize`, played once and again on a
    /// click.
    fn emoji_sticker(
        &mut self,
        message: MessageId,
        picture: &StickerPicture,
        cx: &mut Context<Self>,
    ) -> Photo {
        let side = MAX_ANIMATED_EMOJI_SIZE.0;
        #[expect(clippy::cast_precision_loss, reason = "a size in points")]
        let size = (side as f32, side as f32);
        let still = self.sticker_still(picture, cx);
        let frame = match picture.kind {
            StickerKind::Animated => self.lottie_emoji(message, picture, size, cx),
            StickerKind::Video if crate::settings::plays(Flag::EmojiChat, cx) => {
                self.video_sticker(message, picture, (side, side), cx)
            }
            StickerKind::Still | StickerKind::Video => None,
        };
        let weak = cx.weak_entity();
        let replayed = picture.clone();
        Photo {
            width: side,
            height: side,
            frame,
            open: Some(Rc::new(move |_, _, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.replay_emoji(message, &replayed, size, cx)
                });
            })),
            ..still
        }
    }

    /// A lone emoji's sticker from `getAnimatedEmoji`, once TDLib tells.
    fn animated_emoji(&mut self, message: &Message, cx: &mut Context<Self>) -> Option<Photo> {
        let Content::Emoji { emoji, .. } = &message.content else {
            return None;
        };
        let key = crate::store::EmojiKey::Animated(emoji.clone());
        let sticker = self
            .store
            .update(cx, |store, cx| store.emoji_sticker(&key, cx))
            .filter(crate::history::attachments::sticker::is_drawable)?;
        Some(self.emoji_sticker(message.id, &sticker, cx))
    }

    /// A photo, video or GIF message's picture.
    pub(in crate::history) fn photo(
        &mut self,
        message: &Message,
        cx: &mut Context<Self>,
    ) -> Option<Photo> {
        let photo = match &message.content {
            Content::Photo(media) => Some(Photo {
                open: Some(self.on_open_photo(message.id, cx)),
                ..self.still(media.file.as_ref(), media, cx)
            }),
            Content::Video(_) | Content::Animation(_) | Content::VideoNote { .. } => {
                self.video(message, cx)
            }
            Content::Location(_) | Content::LiveLocation(_) | Content::Venue { .. } => {
                self.map(message, cx)
            }
            Content::Sticker {
                picture: Some(picture),
                ..
            } => Some(self.premium_sticker(message, picture, cx)),
            // `Sticker::EmojiSize`, for animated emoji and dice alike.
            Content::Emoji {
                sticker: Some(picture),
                ..
            } if crate::history::attachments::sticker::is_drawable(picture)
                && crate::settings::is_large_emoji(cx) =>
            {
                Some(self.emoji_sticker(message.id, picture, cx))
            }
            // TDLib had no sticker yet: Telegram's picture once asked for,
            // the glyph until then.
            Content::Emoji { sticker: None, .. } if crate::settings::is_large_emoji(cx) => {
                self.animated_emoji(message, cx)
            }
            _ => None,
        };
        photo.map(|photo| match message.self_destruct {
            Some(kind) => self.once(message, kind, photo, cx),
            None => self.spoil(message, photo, cx),
        })
    }
}
