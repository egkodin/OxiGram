//! Message rows, attribution and message-content renderers.

pub(super) mod authors;
pub(super) mod body;
pub(super) mod bubble;
pub(super) mod comments;
pub(super) mod content;
pub(super) mod inline_emoji;
pub(super) mod location;
pub(super) mod sponsored;
pub(super) mod web_page;

pub(super) use bubble::{album, large_emoji, photo};
use style::color::ColorId;

const NAME_COLORS: [ColorId; 8] = [
    ColorId::HistoryPeer1NameFg,
    ColorId::HistoryPeer2NameFg,
    ColorId::HistoryPeer3NameFg,
    ColorId::HistoryPeer4NameFg,
    ColorId::HistoryPeer5NameFg,
    ColorId::HistoryPeer6NameFg,
    ColorId::HistoryPeer7NameFg,
    ColorId::HistoryPeer8NameFg,
];

/// A sender's name color (`FromNameFg`).
pub(in crate::history) fn name_color(color_index: i32) -> ColorId {
    NAME_COLORS[ui::peer_palette_index(color_index)]
}
