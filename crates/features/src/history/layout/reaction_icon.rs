use crate::px_of;
use crate::store::{EmojiKey, Store};
use gpui::{App, Div, Entity, ParentElement as _, Styled as _, div, img, px};
use model::reaction::ReactionKind;
use std::path::PathBuf;
use style::chat::REACTION_INLINE_SIZE;

/// The emoji glyph's size inside its square.
const EMOJI_FONT_SIZE: f32 = 15.0;

/// The reaction's Telegram artwork once on disk; the first ask fetches it.
pub(in crate::history) fn picture(
    store: &Entity<Store>,
    kind: &ReactionKind,
    cx: &mut App,
) -> Option<String> {
    match kind {
        ReactionKind::CustomEmoji(id) => store.update(cx, |store, cx| {
            store.emoji_picture(&EmojiKey::Custom(*id), cx)
        }),
        ReactionKind::Emoji(emoji) => store.update(cx, |store, cx| {
            let icon = store.reaction_animations(emoji, cx)?.icon?;
            let known = store.state().chats().file(icon.id).unwrap_or(&icon);
            if let Some(path) = &known.path {
                return Some(path.clone());
            }
            store.load_userpic(icon.id, 8, cx);
            None
        }),
        ReactionKind::Paid => None,
    }
}

/// The reaction's emoji in its square: a custom one's picture, else the
/// glyph; a star until a custom one's picture lands.
pub(in crate::history) fn emoji(kind: &ReactionKind, picture: Option<&str>, cx: &App) -> Div {
    let square = div()
        .flex_none()
        .size(px_of(REACTION_INLINE_SIZE))
        .flex()
        .items_center()
        .justify_center();
    if let Some(path) = picture {
        return square.child(
            crate::history::picture_cache::bounded(img(PathBuf::from(path)), cx).size_full(),
        );
    }
    let glyph = match kind {
        ReactionKind::Emoji(emoji) => emoji_presentation(emoji),
        ReactionKind::CustomEmoji(_) | ReactionKind::Paid => "\u{2B50}".to_owned(),
    };
    square
        .text_size(px(EMOJI_FONT_SIZE))
        .line_height(px_of(REACTION_INLINE_SIZE))
        .child(glyph)
}

/// Telegram sends "❤" without the selector that asks for its emoji look;
/// a lone code point gets it so it does not draw as a black glyph.
fn emoji_presentation(emoji: &str) -> String {
    let mut chars = emoji.chars();
    match (chars.next(), chars.next()) {
        (Some(only), None) => format!("{only}\u{FE0F}"),
        _ => emoji.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lone_code_points_ask_for_the_emoji_look() {
        assert_eq!(emoji_presentation("\u{2764}"), "\u{2764}\u{FE0F}");
        assert_eq!(emoji_presentation("👍"), "👍\u{FE0F}");
        assert_eq!(emoji_presentation("\u{2764}\u{FE0F}"), "\u{2764}\u{FE0F}");
        assert_eq!(
            emoji_presentation("👍🏻"),
            "👍🏻",
            "a skin tone needs no selector"
        );
    }
}
