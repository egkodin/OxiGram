//! The domain model: compact types converted from TDLib at the `tg -> model`
//! boundary, the [`State`] they build, and the [`Session`] that turns actions
//! into TDLib requests. Nothing above this crate sees a TDLib type.
//!
//! Data flows one way: TDLib update -> [`Event`] -> [`State::apply`] -> UI.
//! Responses to requests only report success or an error; every state change
//! arrives as an event.

pub mod chat_folders;
mod commerce;
mod content;
mod conversations;
pub mod downloads;
mod identity;
mod ids;
mod preferences;
pub mod profile;
mod secret;
mod session;
mod timeline;
mod transfers;

pub use chat_actions::ListLoad;
pub use commerce::{business, premium, stars};
pub use content::{checklist, message, poll, reaction, sticker, text, text_links};
pub use conversations::event::{ConnectionState, Event, UnreadMessages, events};
pub use conversations::state::State;
pub use conversations::{
    action_bar, chat, chat_actions, chats, create, history, notifications, rights, scheduled,
    search, thread, user,
};
pub use identity::{account, auth, phone, sessions};
pub use ids::{
    BasicGroupId, ChatId, CustomEmojiId, FileId, FolderId, MessageId, SavedTopicId, StickerSetId,
    SupergroupId, UserId,
};
pub use preferences::{archive_settings, language, privacy, proxies, websites};
pub use search::saved_tags;
pub use secret::Secret;
pub use session::{
    ClientId, Environment, Parameters, Presence, RequestError, Session, Views, rounds,
};
pub use timeline::{message_actions, saved_gifs, send, send_files, sponsored, sticker_set};
pub use transfers::{file, location, storage};
