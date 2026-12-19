//! The domain model: compact types converted from TDLib at the `tg -> model`
//! boundary, the [`State`] they build, and the [`Session`] that turns actions
//! into TDLib requests. Nothing above this crate sees a TDLib type.
//!
//! Data flows one way: TDLib update -> [`Event`] -> [`State::apply`] -> UI.
//! Responses to requests only report success or an error; every state change
//! arrives as an event.

mod commerce;
mod content;
mod conversations;
mod event;
mod identity;
mod ids;
mod preferences;
mod secret;
mod session;
mod state;
mod timeline;
mod transfers;

pub use chat_actions::ListLoad;
pub use commerce::{business, premium, stars};
pub use content::{checklist, location, message, poll, reaction, sticker, text, text_links};
pub use conversations::{
    action_bar, archive_settings, chat, chat_actions, chat_folders, chats, create, notifications,
    rights, user,
};
pub use event::{ConnectionState, UnreadMessages};
pub use event::{Event, events};
pub use identity::{account, auth, phone, sessions};
pub use ids::{
    BasicGroupId, ChatId, CustomEmojiId, FileId, FolderId, MessageId, SavedTopicId, StickerSetId,
    SupergroupId, UserId,
};
pub use preferences::{language, privacy, proxies, websites};
pub use secret::Secret;
pub use session::{
    ClientId, Environment, Parameters, Presence, RequestError, Session, Views, rounds,
};
pub use state::State;
pub use timeline::{
    history, message_actions, profile, saved_gifs, saved_tags, scheduled, search, send, send_files,
    sponsored, sticker_set, thread,
};
pub use transfers::{downloads, file, storage};
