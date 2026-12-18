//! The chat list's part of the state: chats, users, files and the order of
//! every list, kept up to date from TDLib's updates.

use std::cmp::Reverse;
use std::collections::{BTreeSet, HashMap};

use td_api::enums::{ChatAction as TdChatAction, NotificationSettingsScope, Update};

use crate::action_bar::ActionBar;
use crate::chat::{self, Chat, ChatKind, ChatList, Draft, Folder, Position};
use crate::file::File;
use crate::ids::{BasicGroupId, ChatId, FileId, FolderId, MessageId, SupergroupId, UserId};
use crate::message::{Content, Message, Sender};
use crate::rights::{MemberStatus, Permissions, Writing, can_post, group_writing};
use crate::user::{Photo, User, UserKind, UserStatus};

/// A change to chats, users or files.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Change {
    Chat(Box<Chat>),
    /// A basic group's member count and the user's standing in it.
    Group {
        group: BasicGroupId,
        count: i32,
        status: MemberStatus,
    },
    /// A supergroup's member or channel's subscriber count (0 when
    /// unknown) and the user's standing in it.
    Supergroup {
        supergroup: SupergroupId,
        is_forum: bool,
        count: i32,
        status: MemberStatus,
    },
    Permissions {
        chat: ChatId,
        permissions: Permissions,
    },
    /// The user blocked or unblocked the chat's other user.
    Blocked {
        chat: ChatId,
        is_blocked: bool,
    },
    Title {
        chat: ChatId,
        title: String,
    },
    Photo {
        chat: ChatId,
        photo: Option<Photo>,
    },
    LastMessage {
        chat: ChatId,
        message: Option<Box<Message>>,
        positions: Vec<Position>,
    },
    Position {
        chat: ChatId,
        position: Position,
    },
    ReadInbox {
        chat: ChatId,
        last_read: MessageId,
        unread_count: i32,
    },
    ReadOutbox {
        chat: ChatId,
        last_read: MessageId,
    },
    Mentions {
        chat: ChatId,
        count: i32,
    },
    MentionRead {
        chat: ChatId,
        message: MessageId,
        count: i32,
    },
    MessageReactions {
        chat: ChatId,
        message: MessageId,
        unread: Vec<Sender>,
        count: i32,
    },
    Reactions {
        chat: ChatId,
        count: i32,
    },
    MarkedAsUnread {
        chat: ChatId,
        is_marked: bool,
    },
    HasScheduled {
        chat: ChatId,
        has: bool,
    },
    ProtectedContent {
        chat: ChatId,
        enabled: bool,
    },
    AutoDeleteTime {
        chat: ChatId,
        seconds: i32,
    },
    ActionBar {
        chat: ChatId,
        bar: Option<ActionBar>,
    },
    Mute {
        chat: ChatId,
        mute_for: i32,
        uses_default: bool,
    },
    DefaultMute {
        scope: MuteScope,
        mute_for: i32,
    },
    Draft {
        chat: ChatId,
        draft: Option<Draft>,
        positions: Vec<Position>,
    },
    MessageContent {
        chat: ChatId,
        message: MessageId,
        content: Box<Content>,
    },
    /// A poll's votes or state changed (`updatePoll`), in every message
    /// that has it.
    Poll(Box<crate::poll::Poll>),
    /// A voice or round video was played.
    ContentOpened {
        chat: ChatId,
        message: MessageId,
    },
    MessageSent {
        message: Box<Message>,
        old: MessageId,
    },
    Action {
        chat: ChatId,
        sender: Sender,
        action: Option<ChatAction>,
    },
    Folders(Vec<Folder>),
    UnreadChats {
        list: ChatList,
        unread: Unread,
    },
    User(Box<User>),
    UserStatus {
        user: UserId,
        status: UserStatus,
    },
    File(File),
}

/// The chat types notification defaults are set for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MuteScope {
    Private,
    Group,
    Channel,
}

/// What someone is doing in a chat right now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatAction {
    Typing,
    RecordingVideo,
    UploadingVideo,
    RecordingVoice,
    UploadingVoice,
    UploadingPhoto,
    UploadingDocument,
    ChoosingSticker,
    ChoosingLocation,
    ChoosingContact,
    PlayingGame,
    RecordingVideoNote,
    UploadingVideoNote,
    WatchingAnimations(String),
}

/// Unread chats in one list, for the folder tab counters.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Unread {
    pub chats: i32,
    pub unmuted_chats: i32,
}

/// A list's chats: descending order, then the chat id for ties.
type Ordered = BTreeSet<(Reverse<i64>, Reverse<ChatId>)>;

/// Every known chat and user, and the chat lists in TDLib's order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Chats {
    chats: HashMap<ChatId, Chat>,
    users: HashMap<UserId, User>,
    files: HashMap<FileId, File>,
    lists: HashMap<ChatList, Ordered>,
    default_mute: HashMap<MuteScope, i32>,
    actions: HashMap<ChatId, Vec<(Sender, ChatAction)>>,
    folders: Vec<Folder>,
    unread: HashMap<ChatList, Unread>,
    group_members: HashMap<BasicGroupId, (i32, MemberStatus)>,
    forums: std::collections::HashSet<SupergroupId>,
    supergroup_members: HashMap<SupergroupId, (i32, MemberStatus)>,
}

/// A read-only view of the current conversations and their metadata.
#[derive(Clone, Copy)]
pub struct ChatDirectory<'a> {
    source: &'a Chats,
}

impl std::fmt::Debug for ChatDirectory<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChatDirectory").finish_non_exhaustive()
    }
}

impl<'a> ChatDirectory<'a> {
    #[must_use]
    pub fn is_forum(self, id: ChatId) -> bool {
        matches!(self.chat(id).map(|chat| &chat.kind), Some(ChatKind::Supergroup {supergroup,..}) if self.source.forums.contains(supergroup))
    }

    #[must_use]
    pub fn chat(self, id: ChatId) -> Option<&'a Chat> {
        self.source.chat(id)
    }

    #[must_use]
    pub fn user(self, id: UserId) -> Option<&'a User> {
        self.source.user(id)
    }

    /// How many people are in a group or follow a channel, once known.
    #[must_use]
    pub fn member_count(self, chat: &Chat) -> Option<i32> {
        self.source.member_count(chat)
    }

    /// What the user can do at the bottom of `chat`, in tdesktop's order:
    /// blocked, then joining, then muting, then starting a bot, then the
    /// field (or why it is disabled).
    #[must_use]
    pub fn writing(self, chat: ChatId) -> Writing {
        self.source.writing(chat)
    }

    #[must_use]
    pub fn group_status(self, group: BasicGroupId) -> Option<MemberStatus> {
        self.source.group_status(group)
    }

    #[must_use]
    pub fn supergroup_status(self, supergroup: SupergroupId) -> Option<MemberStatus> {
        self.source.supergroup_status(supergroup)
    }

    /// Every user TDLib has told about, in no particular order.
    pub fn users(self) -> impl Iterator<Item = &'a User> {
        self.source.users()
    }

    #[must_use]
    pub fn file(self, id: FileId) -> Option<&'a File> {
        self.source.file(id)
    }

    /// Uses the latest transfer details, or the file embedded in the message.
    #[must_use]
    pub fn current_file(self, file: &'a File) -> &'a File {
        self.file(file.id).unwrap_or(file)
    }

    /// The chats of `list` from the top.
    pub fn list(self, list: ChatList) -> impl Iterator<Item = ChatId> + 'a {
        self.source.list(list)
    }

    #[must_use]
    pub fn list_len(self, list: ChatList) -> usize {
        self.source.list_len(list)
    }

    #[must_use]
    pub fn folders(self) -> &'a [Folder] {
        self.source.folders()
    }

    /// Whether there are any user-defined folders.
    #[must_use]
    pub fn has_folders(self) -> bool {
        self.source.has_folders()
    }

    /// Folder IDs in the order Telegram sent them.
    pub fn folder_ids(self) -> impl ExactSizeIterator<Item = FolderId> + 'a {
        self.source.folder_ids()
    }

    #[must_use]
    pub fn folder(self, id: FolderId) -> Option<&'a Folder> {
        self.source.folder(id)
    }

    #[must_use]
    pub fn unread(self, list: ChatList) -> Unread {
        self.source.unread(list)
    }

    /// What others are doing in the chat, oldest first.
    #[must_use]
    pub fn actions(self, chat: ChatId) -> &'a [(Sender, ChatAction)] {
        self.source.actions(chat)
    }

    /// Whether the chat is muted, its own setting or its type's default.
    #[must_use]
    pub fn is_muted(self, chat: &Chat) -> bool {
        self.source.is_muted(chat)
    }
}

impl Chats {
    /// Borrows the read side of the chat index without exposing its updates.
    pub fn directory(&self) -> ChatDirectory<'_> {
        ChatDirectory { source: self }
    }

    fn chat(&self, id: ChatId) -> Option<&Chat> {
        self.chats.get(&id)
    }

    fn user(&self, id: UserId) -> Option<&User> {
        self.users.get(&id)
    }

    fn member_count(&self, chat: &Chat) -> Option<i32> {
        match chat.kind {
            ChatKind::Group { group } => self.group_members.get(&group).map(|(count, _)| *count),
            ChatKind::Supergroup { supergroup, .. } => self
                .supergroup_members
                .get(&supergroup)
                .map(|(count, _)| *count),
            ChatKind::Private { .. } | ChatKind::Secret { .. } => None,
        }
        .filter(|count| *count > 0)
    }

    fn writing(&self, chat: ChatId) -> Writing {
        let Some(chat) = self.chat(chat) else {
            return Writing::Field;
        };
        match chat.kind {
            ChatKind::Private { user } | ChatKind::Secret { user } => {
                let is_bot = self
                    .user(user)
                    .is_some_and(|user| user.kind == UserKind::Bot);
                match (chat.is_blocked, is_bot) {
                    (true, true) => Writing::RestartBot,
                    (true, false) => Writing::Unblock,
                    (false, true) if chat.last_message.is_none() => Writing::StartBot,
                    (false, _) => Writing::Field,
                }
            }
            ChatKind::Supergroup {
                supergroup,
                is_channel,
            } => {
                let Some(status) = self.supergroup_status(supergroup) else {
                    return Writing::Field;
                };
                if !status.is_member() {
                    Writing::Join { is_channel }
                } else if is_channel && !can_post(status) {
                    Writing::Mute {
                        is_muted: self.is_muted(chat),
                    }
                } else {
                    group_writing(status, chat.permissions)
                }
            }
            ChatKind::Group { group } => {
                self.group_status(group).map_or(Writing::Field, |status| {
                    group_writing(status, chat.permissions)
                })
            }
        }
    }

    fn group_status(&self, group: BasicGroupId) -> Option<MemberStatus> {
        self.group_members.get(&group).map(|(_, status)| *status)
    }

    fn supergroup_status(&self, supergroup: SupergroupId) -> Option<MemberStatus> {
        self.supergroup_members
            .get(&supergroup)
            .map(|(_, status)| *status)
    }

    fn users(&self) -> impl Iterator<Item = &User> {
        self.users.values()
    }

    fn file(&self, id: FileId) -> Option<&File> {
        self.files.get(&id)
    }

    fn list(&self, list: ChatList) -> impl Iterator<Item = ChatId> + '_ {
        self.lists
            .get(&list)
            .into_iter()
            .flatten()
            .map(|(_, Reverse(id))| *id)
    }

    fn list_len(&self, list: ChatList) -> usize {
        self.lists.get(&list).map_or(0, BTreeSet::len)
    }

    fn folders(&self) -> &[Folder] {
        &self.folders
    }

    fn has_folders(&self) -> bool {
        !self.folders.is_empty()
    }

    fn folder_ids(&self) -> impl ExactSizeIterator<Item = FolderId> + '_ {
        self.folders.iter().map(|folder| folder.id)
    }

    fn folder(&self, id: FolderId) -> Option<&Folder> {
        self.folders.iter().find(|folder| folder.id == id)
    }

    fn unread(&self, list: ChatList) -> Unread {
        self.unread.get(&list).copied().unwrap_or_default()
    }

    fn actions(&self, chat: ChatId) -> &[(Sender, ChatAction)] {
        self.actions.get(&chat).map_or(&[], Vec::as_slice)
    }

    fn is_muted(&self, chat: &Chat) -> bool {
        if !chat.uses_default_mute {
            return chat.is_muted();
        }
        let scope = match chat.kind {
            ChatKind::Private { .. } | ChatKind::Secret { .. } => MuteScope::Private,
            ChatKind::Group { .. }
            | ChatKind::Supergroup {
                is_channel: false, ..
            } => MuteScope::Group,
            ChatKind::Supergroup {
                is_channel: true, ..
            } => MuteScope::Channel,
        };
        self.default_mute
            .get(&scope)
            .is_some_and(|mute_for| *mute_for > 0)
    }

    pub fn apply(&mut self, change: Change) {
        match change {
            Change::Chat(chat) => {
                let mut chat = *chat;
                self.seed(chat.photo.as_ref());
                let id = chat.id;
                let positions = std::mem::take(&mut chat.positions);
                if let Some(old) = self.chats.insert(id, chat) {
                    self.unlist(&old);
                }
                for position in positions {
                    self.place(id, position);
                }
            }
            Change::LastMessage {
                chat,
                message,
                positions,
            } => {
                self.update(chat, |chat| {
                    chat.last_message = message.map(|message| *message)
                });
                for position in positions {
                    self.place(chat, position);
                }
            }
            Change::Draft {
                chat,
                draft,
                positions,
            } => {
                self.update(chat, |chat| chat.draft = draft);
                for position in positions {
                    self.place(chat, position);
                }
            }
            Change::Position { chat, position } => self.place(chat, position),
            Change::Title { chat, title } => self.update(chat, |chat| chat.title = title),
            Change::Photo { chat, photo } => {
                self.seed(photo.as_ref());
                self.update(chat, |chat| chat.photo = photo);
            }
            Change::ReadInbox {
                chat,
                last_read,
                unread_count,
            } => self.update(chat, |chat| {
                chat.last_read_inbox = last_read;
                chat.unread_count = unread_count;
            }),
            Change::ReadOutbox { chat, last_read } => {
                self.update(chat, |chat| chat.last_read_outbox = last_read);
            }
            Change::Mentions { chat, count } | Change::MentionRead { chat, count, .. } => {
                self.update(chat, |chat| chat.unread_mentions = count);
            }
            Change::Reactions { chat, count } | Change::MessageReactions { chat, count, .. } => {
                self.update(chat, |chat| chat.unread_reactions = count);
            }
            Change::MarkedAsUnread { chat, is_marked } => {
                self.update(chat, |chat| chat.is_marked_as_unread = is_marked);
            }
            Change::HasScheduled { chat, has } => {
                self.update(chat, |chat| chat.has_scheduled_messages = has);
            }
            Change::ProtectedContent { chat, enabled } => {
                self.update(chat, |chat| chat.has_protected_content = enabled);
            }
            Change::AutoDeleteTime { chat, seconds } => {
                self.update(chat, |chat| chat.message_auto_delete_time = seconds);
            }
            Change::ActionBar { chat, bar } => self.update(chat, |chat| chat.action_bar = bar),
            Change::Mute {
                chat,
                mute_for,
                uses_default,
            } => self.update(chat, |chat| {
                chat.mute_for = mute_for;
                chat.uses_default_mute = uses_default;
            }),
            Change::DefaultMute { scope, mute_for } => {
                self.default_mute.insert(scope, mute_for);
            }
            // The chat list shows only the question, which does not change.
            Change::Poll(_) => {}
            Change::ContentOpened { chat, message } => self.update(chat, |chat| {
                if let Some(last) = chat.last_message.as_mut().filter(|last| last.id == message) {
                    last.content = last.content.opened();
                }
            }),
            Change::MessageContent {
                chat,
                message,
                content,
            } => self.update(chat, |chat| {
                if let Some(last) = chat.last_message.as_mut().filter(|last| last.id == message) {
                    last.content = *content;
                }
            }),
            Change::MessageSent { message, old } => {
                let message = *message;
                self.update(message.chat, |chat| {
                    if chat
                        .last_message
                        .as_ref()
                        .is_some_and(|last| last.id == old)
                    {
                        chat.last_message = Some(message);
                    }
                });
            }
            Change::Action {
                chat,
                sender,
                action,
            } => self.set_action(chat, sender, action),
            Change::Folders(folders) => self.folders = folders,
            Change::UnreadChats { list, unread } => {
                self.unread.insert(list, unread);
            }
            Change::User(user) => {
                self.seed(user.photo.as_ref());
                self.users.insert(user.id, *user);
            }
            Change::Group {
                group,
                count,
                status,
            } => {
                self.group_members.insert(group, (count, status));
            }
            Change::Supergroup {
                supergroup,
                is_forum,
                count,
                status,
            } => {
                if is_forum {
                    self.forums.insert(supergroup);
                } else {
                    self.forums.remove(&supergroup);
                }
                self.supergroup_members.insert(supergroup, (count, status));
            }
            Change::Permissions { chat, permissions } => {
                if let Some(chat) = self.chats.get_mut(&chat) {
                    chat.permissions = permissions;
                }
            }
            Change::Blocked { chat, is_blocked } => {
                if let Some(chat) = self.chats.get_mut(&chat) {
                    chat.is_blocked = is_blocked;
                }
            }
            Change::UserStatus { user, status } => {
                if let Some(user) = self.users.get_mut(&user) {
                    user.status = status;
                }
            }
            Change::File(file) => {
                self.files.insert(file.id, file);
            }
        }
    }

    /// Only trim after the last open history has released its file ids.
    /// Userpics embedded in the directory may not get another update.
    pub(crate) fn trim_files(&mut self) {
        if self.files.len() <= 4096 {
            return;
        }
        let photos: std::collections::HashSet<_> = self
            .chats
            .values()
            .filter_map(|c| c.photo.as_ref())
            .chain(self.users.values().filter_map(|u| u.photo.as_ref()))
            .flat_map(|p| [p.small.id, p.big.id])
            .collect();
        self.files
            .retain(|id, f| f.is_downloading || f.is_uploading || photos.contains(id));
        self.files.shrink_to(2048);
    }

    /// Learns a photo's files from the copies TDLib embeds in chats and
    /// users: one downloaded in an earlier run gets no `updateFile`. A file
    /// already known keeps its state unless only the copy has it on disk.
    fn seed(&mut self, photo: Option<&Photo>) {
        let Some(photo) = photo else {
            return;
        };
        for file in [&photo.small, &photo.big] {
            let is_newer = self
                .files
                .get(&file.id)
                .is_none_or(|known| known.path.is_none() && file.path.is_some());
            if is_newer {
                self.files.insert(file.id, file.clone());
            }
        }
    }

    fn update(&mut self, chat: ChatId, change: impl FnOnce(&mut Chat)) {
        match self.chats.get_mut(&chat) {
            Some(chat) => change(chat),
            // TDLib sends updateNewChat before any other update about a chat.
            None => tracing::warn!("update for an unknown chat"),
        }
    }

    fn unlist(&mut self, chat: &Chat) {
        for position in &chat.positions {
            if let Some(list) = self.lists.get_mut(&position.list) {
                list.remove(&(Reverse(position.order), Reverse(chat.id)));
            }
        }
    }

    /// Moves the chat within `position.list`; an order of 0 takes it out.
    fn place(&mut self, id: ChatId, position: Position) {
        let Some(chat) = self.chats.get_mut(&id) else {
            tracing::warn!("position for an unknown chat");
            return;
        };
        let list = self.lists.entry(position.list).or_default();
        if let Some(old) = chat.position(position.list) {
            list.remove(&(Reverse(old.order), Reverse(id)));
        }
        if position.order != 0 {
            list.insert((Reverse(position.order), Reverse(id)));
        }
        chat.set_position(position);
    }

    fn set_action(&mut self, chat: ChatId, sender: Sender, action: Option<ChatAction>) {
        let actions = self.actions.entry(chat).or_default();
        actions.retain(|(who, _)| *who != sender);
        if let Some(action) = action {
            actions.push((sender, action));
        }
        if actions.is_empty() {
            self.actions.remove(&chat);
        }
    }
}

impl Change {
    pub(crate) fn from_update(update: Update) -> Result<Self, Update> {
        Ok(match update {
            Update::NewChat(update) => Self::Chat(Box::new(Chat::from(*update.chat))),
            Update::ChatTitle(update) => Self::Title {
                chat: ChatId(update.chat_id),
                title: update.title,
            },
            Update::ChatPhoto(update) => Self::Photo {
                chat: ChatId(update.chat_id),
                photo: update.photo.map(|photo| chat::photo_of(*photo)),
            },
            Update::ChatLastMessage(update) => Self::LastMessage {
                chat: ChatId(update.chat_id),
                message: update
                    .last_message
                    .map(|message| Box::new(Message::from(*message))),
                positions: update.positions.into_iter().map(Position::from).collect(),
            },
            Update::ChatPosition(update) => Self::Position {
                chat: ChatId(update.chat_id),
                position: Position::from(*update.position),
            },
            Update::ChatReadInbox(update) => Self::ReadInbox {
                chat: ChatId(update.chat_id),
                last_read: MessageId(update.last_read_inbox_message_id),
                unread_count: update.unread_count,
            },
            Update::ChatReadOutbox(update) => Self::ReadOutbox {
                chat: ChatId(update.chat_id),
                last_read: MessageId(update.last_read_outbox_message_id),
            },
            Update::MessageMentionRead(update) => Self::MentionRead {
                chat: ChatId(update.chat_id),
                message: MessageId(update.message_id),
                count: update.unread_mention_count,
            },
            Update::MessageUnreadReactions(update) => Self::MessageReactions {
                chat: ChatId(update.chat_id),
                message: MessageId(update.message_id),
                unread: update
                    .unread_reactions
                    .into_iter()
                    .map(|reaction| Sender::from(*reaction.sender_id))
                    .collect(),
                count: update.unread_reaction_count,
            },
            Update::ChatUnreadMentionCount(update) => Self::Mentions {
                chat: ChatId(update.chat_id),
                count: update.unread_mention_count,
            },
            Update::ChatUnreadReactionCount(update) => Self::Reactions {
                chat: ChatId(update.chat_id),
                count: update.unread_reaction_count,
            },
            Update::ChatActionBar(update) => Self::ActionBar {
                chat: ChatId(update.chat_id),
                bar: update.action_bar.and_then(|bar| ActionBar::from_td(*bar)),
            },
            Update::ChatIsMarkedAsUnread(update) => Self::MarkedAsUnread {
                chat: ChatId(update.chat_id),
                is_marked: update.is_marked_as_unread,
            },
            Update::ChatHasScheduledMessages(update) => Self::HasScheduled {
                chat: ChatId(update.chat_id),
                has: update.has_scheduled_messages,
            },
            Update::ChatHasProtectedContent(update) => Self::ProtectedContent {
                chat: ChatId(update.chat_id),
                enabled: update.has_protected_content,
            },
            Update::ChatMessageAutoDeleteTime(update) => Self::AutoDeleteTime {
                chat: ChatId(update.chat_id),
                seconds: update.message_auto_delete_time,
            },
            Update::ChatNotificationSettings(update) => Self::Mute {
                chat: ChatId(update.chat_id),
                mute_for: update.notification_settings.mute_for,
                uses_default: update.notification_settings.use_default_mute_for,
            },
            Update::ScopeNotificationSettings(update) => Self::DefaultMute {
                scope: match *update.scope {
                    NotificationSettingsScope::PrivateChats(_) => MuteScope::Private,
                    NotificationSettingsScope::GroupChats(_) => MuteScope::Group,
                    NotificationSettingsScope::ChannelChats(_) => MuteScope::Channel,
                },
                mute_for: update.notification_settings.mute_for,
            },
            Update::ChatDraftMessage(update) => Self::Draft {
                chat: ChatId(update.chat_id),
                draft: update
                    .draft_message
                    .and_then(|draft| chat::draft_of(*draft)),
                positions: update.positions.into_iter().map(Position::from).collect(),
            },
            Update::MessageContent(update) => Self::MessageContent {
                chat: ChatId(update.chat_id),
                message: MessageId(update.message_id),
                content: Box::new(Content::from(*update.new_content)),
            },
            Update::Poll(update) => Self::Poll(Box::new(crate::poll::Poll::from(*update.poll))),
            Update::MessageContentOpened(update) => Self::ContentOpened {
                chat: ChatId(update.chat_id),
                message: MessageId(update.message_id),
            },
            Update::MessageSendSucceeded(update) => Self::MessageSent {
                message: Box::new(Message::from(*update.message)),
                old: MessageId(update.old_message_id),
            },
            Update::ChatAction(update) if update.topic_id.is_none() => Self::Action {
                chat: ChatId(update.chat_id),
                sender: Sender::from(*update.sender_id),
                action: ChatAction::from_td(*update.action),
            },
            Update::ChatFolders(update) => {
                Self::Folders(update.chat_folders.into_iter().map(Folder::from).collect())
            }
            Update::UnreadChatCount(update) => Self::UnreadChats {
                list: ChatList::from(*update.chat_list),
                unread: Unread {
                    chats: update.unread_count,
                    unmuted_chats: update.unread_unmuted_count,
                },
            },
            Update::User(update) => Self::User(Box::new(User::from(*update.user))),
            Update::BasicGroup(update) => Self::Group {
                group: BasicGroupId(update.basic_group.id),
                count: update.basic_group.member_count,
                status: MemberStatus::from(*update.basic_group.status),
            },
            Update::Supergroup(update) => Self::Supergroup {
                supergroup: SupergroupId(update.supergroup.id),
                is_forum: update.supergroup.is_forum,
                count: update.supergroup.member_count,
                status: MemberStatus::from(*update.supergroup.status),
            },
            Update::ChatPermissions(update) => Self::Permissions {
                chat: ChatId(update.chat_id),
                permissions: Permissions::from(*update.permissions),
            },
            Update::ChatBlockList(update) => Self::Blocked {
                chat: ChatId(update.chat_id),
                is_blocked: update.block_list.is_some(),
            },
            Update::UserStatus(update) => Self::UserStatus {
                user: UserId(update.user_id),
                status: UserStatus::from(*update.status),
            },
            Update::File(update) => Self::File(File::from(*update.file)),
            other => return Err(other),
        })
    }
}

impl ChatAction {
    /// `None` for `chatActionCancel`.
    fn from_td(action: TdChatAction) -> Option<Self> {
        Some(match action {
            TdChatAction::Typing(_) => Self::Typing,
            TdChatAction::RecordingVideo(_) => Self::RecordingVideo,
            TdChatAction::UploadingVideo(_) => Self::UploadingVideo,
            TdChatAction::RecordingVoiceNote(_) => Self::RecordingVoice,
            TdChatAction::UploadingVoiceNote(_) => Self::UploadingVoice,
            TdChatAction::UploadingPhoto(_) => Self::UploadingPhoto,
            TdChatAction::UploadingDocument(_) => Self::UploadingDocument,
            TdChatAction::ChoosingSticker(_) => Self::ChoosingSticker,
            TdChatAction::ChoosingLocation(_) => Self::ChoosingLocation,
            TdChatAction::ChoosingContact(_) => Self::ChoosingContact,
            TdChatAction::StartPlayingGame(_) => Self::PlayingGame,
            TdChatAction::RecordingVideoNote(_) => Self::RecordingVideoNote,
            TdChatAction::UploadingVideoNote(_) => Self::UploadingVideoNote,
            TdChatAction::WatchingAnimations(action) => Self::WatchingAnimations(action.emoji),
            TdChatAction::Cancel(_) => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chat(id: i64, order: i64) -> Change {
        Change::Chat(Box::new(Chat {
            positions: vec![Position {
                list: ChatList::Main,
                order,
                is_pinned: false,
            }],
            ..Chat::new(
                ChatId(id),
                ChatKind::Private { user: UserId(id) },
                format!("chat {id}"),
            )
        }))
    }

    fn photo_file(id: i32, path: Option<&str>) -> File {
        File {
            id: FileId(id),
            path: path.map(str::to_owned),
            is_downloading: false,
            downloaded: 0,
            size: 0,
            uploaded: 0,
            is_uploading: false,
            prefix: crate::file::Prefix::default(),
        }
    }

    #[test]
    fn a_supergroup_can_enable_and_disable_topics() {
        let mut chats = Chats::default();
        let supergroup = SupergroupId(5);
        let id = ChatId(4);
        chats.apply(Change::Chat(Box::new(Chat::new(
            id,
            ChatKind::Supergroup {
                supergroup,
                is_channel: false,
            },
            "test",
        ))));
        for is_forum in [false, true, false] {
            chats.apply(Change::Supergroup {
                supergroup,
                is_forum,
                count: 5,
                status: MemberStatus::Member,
            });
            assert_eq!(chats.directory().is_forum(id), is_forum);
        }
    }

    #[test]
    fn file_trim_keeps_active_transfers() {
        let mut chats = Chats::default();
        for id in 0..5000 {
            let mut file = photo_file(id, None);
            file.is_downloading = id == 1;
            chats.apply(Change::File(file));
        }
        chats.trim_files();
        assert!(chats.file(FileId(1)).is_some());
        assert!(chats.files.len() < 5000);
    }

    #[test]
    fn a_userpic_downloaded_before_is_known_without_update_file() {
        let mut chats = Chats::default();
        let Change::Chat(mut with_photo) = chat(1, 10) else {
            unreachable!("chat() builds a Change::Chat");
        };
        with_photo.photo = Some(Photo {
            small: photo_file(5, Some("/cache/small.jpg")),
            big: photo_file(6, None),
            minithumbnail: None,
        });
        // An update that already said the big one is on disk stays.
        chats.apply(Change::File(photo_file(6, Some("/cache/big.jpg"))));
        chats.apply(Change::Chat(with_photo));
        let path = |id| chats.file(FileId(id)).and_then(|file| file.path.clone());
        assert_eq!(path(5).as_deref(), Some("/cache/small.jpg"));
        assert_eq!(path(6).as_deref(), Some("/cache/big.jpg"));
    }

    fn main_list(chats: &Chats) -> Vec<i64> {
        chats.list(ChatList::Main).map(|id| id.0).collect()
    }

    fn position(chat: i64, order: i64) -> Change {
        Change::Position {
            chat: ChatId(chat),
            position: Position {
                list: ChatList::Main,
                order,
                is_pinned: false,
            },
        }
    }

    #[test]
    fn orders_by_descending_order_and_moves_on_updates() {
        let mut chats = Chats::default();
        chats.apply(chat(1, 10));
        chats.apply(chat(2, 30));
        chats.apply(chat(3, 20));
        assert_eq!(main_list(&chats), [2, 3, 1]);

        chats.apply(position(1, 40));
        assert_eq!(main_list(&chats), [1, 2, 3]);

        // Order 0 takes the chat out of the list.
        chats.apply(position(2, 0));
        assert_eq!(main_list(&chats), [1, 3]);
        assert_eq!(chats.chat(ChatId(2)).map(|c| c.positions.len()), Some(0));
    }

    #[test]
    fn a_new_last_message_reorders_with_its_positions() {
        let mut chats = Chats::default();
        chats.apply(chat(1, 10));
        chats.apply(chat(2, 20));
        chats.apply(Change::LastMessage {
            chat: ChatId(1),
            message: None,
            positions: vec![Position {
                list: ChatList::Main,
                order: 30,
                is_pinned: false,
            }],
        });
        assert_eq!(main_list(&chats), [1, 2]);
        assert_eq!(chats.list_len(ChatList::Main), 2);
    }

    #[test]
    fn default_mute_applies_by_chat_type() {
        let mut chats = Chats::default();
        chats.apply(chat(1, 10));
        let muted = |chats: &Chats| chats.is_muted(chats.chat(ChatId(1)).expect("chat 1 exists"));
        assert!(!muted(&chats));
        chats.apply(Change::DefaultMute {
            scope: MuteScope::Private,
            mute_for: i32::MAX,
        });
        assert!(muted(&chats));
        chats.apply(Change::Mute {
            chat: ChatId(1),
            mute_for: 0,
            uses_default: false,
        });
        assert!(!muted(&chats));
    }

    #[test]
    fn a_cancelled_action_is_removed() {
        let mut chats = Chats::default();
        let sender = Sender::User(UserId(5));
        chats.apply(Change::Action {
            chat: ChatId(1),
            sender,
            action: Some(ChatAction::Typing),
        });
        assert_eq!(chats.actions(ChatId(1)), [(sender, ChatAction::Typing)]);
        chats.apply(Change::Action {
            chat: ChatId(1),
            sender,
            action: None,
        });
        assert!(chats.actions(ChatId(1)).is_empty());
    }
}
