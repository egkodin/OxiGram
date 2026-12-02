//! Message text and previews shared by history, chat lists and playback.

pub(crate) mod preview;
pub(crate) mod service;

/// The replied message as far as it is known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Replied<'a> {
    Loaded(&'a model::message::Message),
    Loading,
    Deleted,
}
