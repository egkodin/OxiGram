//! The chat list column (`Dialogs::InnerWidget`): the chats of one list in
//! TDLib's order, loaded page by page as the user scrolls.

mod action;
mod archive;
mod date;
mod download_bar;
mod folder_menu;
mod hashtag_results;
mod menu;
mod pinned;
pub(crate) mod row;
mod search;
mod sidebar;
mod suggestions;
mod tabs;

pub(crate) use self::action::action_text;
pub(crate) use self::row::{Lit, unread_badge};
pub(crate) use self::search::CompleteQuery;
pub(crate) use self::sidebar::OnMainMenu;

use jiff::ZonedDateTime;
use std::ops::Range;

use gpui::{
    AnyElement, App, Context, DragMoveEvent, ElementId, Entity, EventEmitter, FocusHandle,
    IntoElement, MouseButton, MouseDownEvent, ParentElement, Pixels, Point, Render, ScrollEvent,
    SharedString, Styled, Subscription, UniformListScrollHandle, Window, div, prelude::*,
    uniform_list,
};
use i18n::{Key, Strings, key};
use model::chat::{Chat, ChatKind, ChatList};
use model::chats::ChatDirectory;
use model::message::Message;
use model::search::MessageFilter;
use model::user::{Badge, Photo, UserKind};
use model::{ChatId, FileId, ListLoad, State};
use style::color::{ColorId, ColorRef};
use style::dialogs::{
    DIALOGS_CHANNEL_ICON, DIALOGS_CHAT_ICON, DIALOGS_RECEIVED_ICON, DIALOGS_SENT_ICON,
};
use style::dialogs_layout::DIALOGS_BOT_ICON;
use ui::{PopupMenu, UserpicSource, color};

use self::date::DialogDate;
use self::pinned::{DragGhost, DraggedPinned};
use self::preview::Preview;
use self::row::{Badges, NameBadge, NarrowRow, Row, RowText};
use self::search::Search;
use self::suggestions::Suggestions;
use crate::Store;
use crate::lang::strings;
use crate::layers::Layers;
use crate::message_presentation::{Replied, preview, service};
use crate::swipe::{Direction, Feedback, Scroll, Swipe};
use crate::{columns, settings};

/// Whether the folders show as the sidebar: there are folders, the user did
/// not put them on top, and the window has room
/// (`SessionController::enoughSpaceForFilters`).
pub(crate) fn is_sidebar_shown(chats: ChatDirectory<'_>, window: &Window, cx: &App) -> bool {
    let room = f32::from(
        crate::px_of(style::window::WINDOW_MIN_WIDTH)
            + crate::px_of(style::window::WINDOW_FILTERS_WIDTH),
    );
    chats.has_folders()
        && settings::folders_placement(cx) == settings::FoldersPlacement::Sidebar
        && f32::from(window.viewport_size().width) >= room
}

/// Chats asked from TDLib at a time.
const PAGE: i32 = 50;
/// After a failed page, the wait before the list asks again: every frame
/// would ask otherwise.
const LOAD_RETRY: std::time::Duration = std::time::Duration::from_secs(2);
/// Load the next page when this few loaded rows are left below the view.
const PRELOAD_ROWS: usize = 10;
/// Userpic downloads go before media but after what the user opened.
const USERPIC_PRIORITY: i32 = 8;

/// How the archive shows at the top of the main list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ArchivePlace {
    /// A full row, like a chat.
    Row,
    /// Collapsed to a bar with its name and counter.
    Bar,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Loading {
    Idle,
    Requested,
    Complete,
}

/// Which row the pointer is over; a chat can show in several search rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RowKey {
    Archive,
    Chat(ChatId),
    Global(ChatId),
    Found(usize),
    /// A recent hashtag over the search results.
    Hashtag(usize),
    /// In the frequent contacts strip.
    Top(ChatId),
    /// In a suggestions list.
    Suggested(ChatId),
}

impl RowKey {
    fn element_id(self) -> ElementId {
        let (name, id) = match self {
            Self::Archive => ("archive", 0),
            Self::Chat(chat) => ("dialog", u64::from_ne_bytes(chat.0.to_ne_bytes())),
            Self::Global(chat) => ("global", u64::from_ne_bytes(chat.0.to_ne_bytes())),
            Self::Found(index) => ("found", index as u64),
            Self::Hashtag(index) => ("hashtag", index as u64),
            Self::Top(chat) => ("top", u64::from_ne_bytes(chat.0.to_ne_bytes())),
            Self::Suggested(chat) => ("suggested", u64::from_ne_bytes(chat.0.to_ne_bytes())),
        };
        (name, id).into()
    }
}

/// The user chose a chat to open (`Dialogs::Widget::chosenRow`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct OpenChat(pub ChatId);

impl EventEmitter<OpenChat> for Dialogs {}

/// Opens a chat at a message: the download bar's "View in chat".
pub(crate) struct OpenMessage(pub ChatId, pub model::MessageId);

impl EventEmitter<OpenMessage> for Dialogs {}

/// The chat is gone (deleted for everyone): close it if it is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CloseChat(pub ChatId);

impl EventEmitter<CloseChat> for Dialogs {}

/// The download bar's click with several files: the downloads section.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct OpenDownloads;
impl EventEmitter<OpenDownloads> for Dialogs {}

pub(crate) struct Dialogs {
    store: Entity<Store>,
    layers: Entity<Layers>,
    /// Takes focus from the search field once a suggestion is chosen.
    main_focus: FocusHandle,
    list: ChatList,
    swipe: Swipe,
    swipe_feedback: Feedback,
    scroll: UniformListScrollHandle,
    loading: Loading,
    search: Option<Search>,
    /// Kept while the user types new queries, as tdesktop's search state.
    message_filter: MessageFilter,
    /// Shown while the search field is focused and empty.
    suggestions: Option<Suggestions>,
    hovered: Option<RowKey>,
    active: Option<ChatId>,
    /// Userpics only, as the list is too narrow for names.
    narrow: bool,
    /// The open context menu, where it was asked for.
    menu: Option<(Point<Pixels>, Entity<PopupMenu>, Subscription)>,
    _subscription: Subscription,
}

impl std::fmt::Debug for Dialogs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Dialogs").finish_non_exhaustive()
    }
}

impl Dialogs {
    pub(crate) fn new(
        store: Entity<Store>,
        layers: Entity<Layers>,
        main_focus: FocusHandle,
        cx: &mut Context<Self>,
    ) -> Self {
        let subscription = cx.observe(&store, |_, _, cx| cx.notify());
        let mut dialogs = Self {
            store,
            layers,
            main_focus,
            list: ChatList::Main,
            swipe: Swipe::default(),
            swipe_feedback: Feedback::default(),
            scroll: UniformListScrollHandle::new(),
            loading: Loading::Idle,
            search: None,
            message_filter: MessageFilter::default(),
            suggestions: None,
            hovered: None,
            active: None,
            narrow: false,
            menu: None,
            _subscription: subscription,
        };
        dialogs.load_more(cx);
        dialogs.load_archive(cx);
        dialogs
    }

    pub(crate) fn list(&self) -> ChatList {
        self.list
    }

    /// Shows the chats of `list`, as opening the archive does.
    pub(crate) fn open_list(&mut self, list: ChatList, cx: &mut Context<Self>) {
        if self.list == list {
            return;
        }
        self.list = list;
        self.swipe = Swipe::default();
        self.swipe_feedback = Feedback::default();
        self.loading = Loading::Idle;
        self.hovered = None;
        self.scroll = UniformListScrollHandle::new();
        self.load_more(cx);
        cx.notify();
    }

    /// The first archived chats, so the main list knows to show the
    /// archive row.
    fn load_archive(&self, cx: &mut Context<Self>) {
        let task = crate::store::spawn(
            self.store
                .read(cx)
                .session()
                .load_chats(ChatList::Archive, PAGE),
            cx,
        );
        cx.spawn(async move |_, _| {
            if let Err(error) = task.await {
                tracing::warn!(%error, "loading archived chats failed");
            }
        })
        .detach();
    }

    /// Whether the archive row leads the list.
    // shortcut: always expanded; collapsing it and moving it to the main menu come with the archive context menu later in M2.
    /// Where the archive shows in this list, if at all.
    fn archive_place(&self, state: &State, cx: &App) -> Option<ArchivePlace> {
        if self.list != ChatList::Main
            || state.chats().list_len(ChatList::Archive) == 0
            || settings::is_archive_in_main_menu(cx)
        {
            None
        } else if settings::is_archive_collapsed(cx) {
            Some(ArchivePlace::Bar)
        } else {
            Some(ArchivePlace::Row)
        }
    }

    /// Whether the archive is the list's first row.
    fn shows_archive(&self, state: &State, cx: &App) -> bool {
        self.archive_place(state, cx) == Some(ArchivePlace::Row)
    }

    fn row_count(&self, state: &State, cx: &App) -> usize {
        state.chats().list_len(self.list) + usize::from(self.shows_archive(state, cx))
    }

    /// Lights `chat` as the open one and asks the main view to open it.
    pub(crate) fn select(&mut self, chat: ChatId, cx: &mut Context<Self>) {
        self.active = Some(chat);
        cx.emit(OpenChat(chat));
        cx.notify();
    }

    /// Unlights the closed chat.
    pub(crate) fn deselect(&mut self, cx: &mut Context<Self>) {
        self.active = None;
        cx.notify();
    }

    fn load_more(&mut self, cx: &mut Context<Self>) {
        if self.loading != Loading::Idle {
            return;
        }
        self.loading = Loading::Requested;
        let task = crate::store::spawn(
            self.store.read(cx).session().load_chats(self.list, PAGE),
            cx,
        );
        cx.spawn(async move |this, cx| {
            let result = task.await;
            if let Err(error) = &result {
                tracing::warn!(%error, "loading chats failed");
                cx.background_executor().timer(LOAD_RETRY).await;
            }
            this.update(cx, |this, cx| {
                this.loading = match result {
                    Ok(ListLoad::HasMore) | Err(_) => Loading::Idle,
                    Ok(ListLoad::Complete) => Loading::Complete,
                };
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn download(&mut self, file: FileId, cx: &mut Context<Self>) {
        self.store.update(cx, |store, cx| {
            store.load_userpic(file, USERPIC_PRIORITY, cx)
        });
    }

    fn rows(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let state = self.store.read(cx).state();
        if range.end + PRELOAD_ROWS >= self.row_count(state, cx) {
            self.load_more(cx);
        }
        let state = self.store.read(cx).state();
        let archive = usize::from(self.shows_archive(state, cx));
        let leads = archive == 1 && range.start == 0;
        let ids: Vec<ChatId> = state
            .chats()
            .list(self.list)
            .skip(range.start.saturating_sub(archive))
            .take(range.len() - usize::from(leads))
            .collect();
        let mut rows = Vec::with_capacity(range.len());
        if leads {
            rows.push(self.archive_element(cx));
        }
        rows.extend(
            ids.into_iter()
                .map(|id| self.row_element(RowKey::Chat(id), id, None, cx)),
        );
        rows
    }

    /// Row `key` for chat `id`, showing `found` instead of the last message
    /// when given, with its hover and click handlers.
    fn row_element(
        &mut self,
        key: RowKey,
        id: ChatId,
        found: Option<usize>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let lit = if self.active == Some(id) && found.is_none() {
            Lit::Active
        } else if self.hovered == Some(key) {
            Lit::Over
        } else {
            Lit::Normal
        };
        let found = found.and_then(|index| {
            self.search
                .as_ref()
                .and_then(|search| search.message(index))
        });
        let state = self.store.read(cx).state();
        let (row, download) = build_row(
            state,
            strings(cx),
            id,
            self.list,
            found,
            lit,
            &ZonedDateTime::now(),
        );
        if let Some(file) = download {
            self.download(file, cx);
        }
        // Chats picked from search results join the recent searches.
        let is_found_chat = matches!(key, RowKey::Global(_))
            || (matches!(key, RowKey::Chat(_)) && self.search.is_some());
        let is_found_message = matches!(key, RowKey::Found(_));
        let choose = move |this: &mut Self, cx: &mut Context<Self>| {
            if is_found_chat {
                this.remember_found(id, cx);
            }
            if is_found_message {
                this.save_found_hashtags(cx);
            }
            this.select(id, cx);
        };
        if self.narrow {
            return self.wrap_row(key, NarrowRow(row), cx, choose);
        }
        self.wrap_row(key, row, cx, choose)
    }

    /// Lights `key` while the pointer is over it.
    fn track_hover(&mut self, key: RowKey, hovered: bool, cx: &mut Context<Self>) {
        let next = if hovered {
            Some(key)
        } else if self.hovered == Some(key) {
            None
        } else {
            self.hovered
        };
        if self.hovered != next {
            self.hovered = next;
            cx.notify();
        }
    }

    /// `row` with the hover tracking for `key` and `on_click`.
    fn wrap_row(
        &mut self,
        key: RowKey,
        row: impl IntoElement,
        cx: &mut Context<Self>,
        on_click: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let draggable =
            chat_of(key).filter(|chat| self.search.is_none() && self.pinned(cx).contains(chat));
        div()
            .id(key.element_id())
            .cursor_pointer()
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                this.track_hover(key, *hovered, cx);
            }))
            .on_click(cx.listener(move |this, _, _, cx| on_click(this, cx)))
            .when_some(chat_of(key), |row, chat| {
                row.on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                        this.show_menu(chat, event.position, window, cx);
                    }),
                )
            })
            .when(key == RowKey::Archive, |row| {
                row.on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|this, event: &MouseDownEvent, window, cx| {
                        this.show_archive_menu(event.position, window, cx);
                    }),
                )
            })
            .when_some(draggable, |row, chat| {
                row.on_drag(DraggedPinned(chat), |_, _, _, cx| cx.new(|_| DragGhost))
                    // Hover does not track during a drag; light the row under the pointer.
                    .on_drag_move(cx.listener(
                        move |this, event: &DragMoveEvent<DraggedPinned>, _, cx| {
                            if event.bounds.contains(&event.event.position)
                                && this.hovered != Some(key)
                            {
                                this.hovered = Some(key);
                                cx.notify();
                            }
                        },
                    ))
                    .on_drop(cx.listener(move |this, dragged: &DraggedPinned, _, cx| {
                        this.drop_pinned(dragged.0, chat, cx);
                    }))
            })
            .child(row)
            .into_any_element()
    }
}

/// The chat a row's context menu acts on; search rows have none yet.
fn chat_of(key: RowKey) -> Option<ChatId> {
    match key {
        RowKey::Chat(chat) => Some(chat),
        RowKey::Archive
        | RowKey::Global(_)
        | RowKey::Found(_)
        | RowKey::Hashtag(_)
        | RowKey::Top(_)
        | RowKey::Suggested(_) => None,
    }
}

impl Render for Dialogs {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let layout = columns::layout(
            f32::from(window.viewport_size().width),
            settings::dialogs_width_ratio(cx),
        );
        self.narrow = layout == columns::Layout::Narrow;
        self.swipe_feedback.animate(window);
        div()
            .size_full()
            .flex()
            .flex_col()
            .children(
                (!is_sidebar_shown(self.store.read(cx).state().chats(), window, cx))
                    .then(|| self.tabs_strip(cx))
                    .flatten(),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .on_scroll(cx.listener(Self::on_list_scroll))
                    .child(self.body(cx))
                    .children(crate::swipe::back_badge(self.swipe_feedback.value(), cx)),
            )
            .children(self.download_bar(cx))
            .children(self.menu_overlay())
    }
}

impl Dialogs {
    fn on_list_scroll(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.list == ChatList::Main
            || self.search.is_some()
            || self.suggestions.is_some()
            || self.menu.is_some()
        {
            self.swipe = Swipe::default();
            if self.swipe_feedback.finish() {
                cx.notify();
            }
            return;
        }
        let action = self.swipe.scroll(event);
        let progress = self.swipe.progress();
        if action == Scroll::Released(Direction::Right) {
            let last_progress = self.swipe_feedback.value();
            self.open_list(ChatList::Main, cx);
            self.swipe_feedback.set(last_progress);
            self.swipe_feedback.finish();
            return;
        }
        let changed = if progress > 0.0 {
            self.swipe_feedback.set(progress)
        } else {
            self.swipe_feedback.finish()
        };
        if changed {
            cx.notify();
        }
    }

    fn body(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let count = self.row_count(self.store.read(cx).state(), cx);
        let background = color(cx, ColorRef::Palette(ColorId::DialogsBg));
        if self.search.is_none()
            && let Some(suggestions) = self.suggestions_view(cx)
        {
            return suggestions;
        }
        if let Some(search) = &self.search {
            return div()
                .size_full()
                .bg(background)
                .child(self.search_list(search, cx))
                .into_any_element();
        }
        // `InnerWidget::refreshEmpty`.
        // shortcut: no "Add contact" / "Edit folder" links until those boxes exist (M6).
        let empty_text = match (self.loading, self.list) {
            (Loading::Complete, ChatList::Folder(_)) => key::lng_no_chats_filter,
            (Loading::Complete, ChatList::Main | ChatList::Archive) => key::lng_no_chats,
            (Loading::Idle | Loading::Requested, _) => key::lng_contacts_loading,
        };
        if count == 0 {
            return div()
                .size_full()
                .bg(background)
                .flex()
                .justify_center()
                .pt(crate::px_of(style::dialogs::DIALOGS_EMPTY_SKIP))
                .child(ui::FlatLabel::new(
                    "dialogs-empty",
                    &style::dialogs::DIALOGS_EMPTY_LABEL,
                    ui::Markup::plain(crate::lang::tr(cx, empty_text).to_string()),
                ))
                .into_any_element();
        }
        let list = uniform_list(
            "dialogs",
            count,
            cx.processor(|this, range: Range<usize>, _, cx| this.rows(range, cx)),
        )
        .track_scroll(&self.scroll)
        .size_full()
        .bg(background);
        let state = self.store.read(cx).state();
        if self.archive_place(state, cx) != Some(ArchivePlace::Bar) {
            return list.into_any_element();
        }
        // shortcut: the bar stays put instead of scrolling with the list; uniform_list needs equal rows.
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(background)
            .child(self.archive_bar(cx))
            .child(div().flex_1().min_h_0().child(list))
            .into_any_element()
    }
}

/// The row for chat `id`, and a userpic to download if it is missing.
fn build_row(
    state: &State,
    strings: &Strings,
    id: ChatId,
    list: ChatList,
    found: Option<&Message>,
    lit: Lit,
    now: &ZonedDateTime,
) -> (Row, Option<FileId>) {
    let chats = state.chats();
    let Some(chat) = chats.chat(id) else {
        return (empty_row(lit), None);
    };
    let user = chat.user().and_then(|user| chats.user(user));
    let is_self = chat.user().is_some_and(|user| Some(user) == state.me)
        && matches!(chat.kind, ChatKind::Private { .. });
    let (userpic, download) = userpic(chats, chat, is_self);
    let name: SharedString = if is_self {
        strings.text(key::lng_saved_messages).into()
    } else if user.is_some_and(|user| user.kind == UserKind::Deleted) {
        strings.text(key::lng_deleted).into()
    } else {
        chat.title.clone().into()
    };
    let type_icon = match chat.kind {
        ChatKind::Supergroup {
            is_channel: true, ..
        } => Some(&DIALOGS_CHANNEL_ICON),
        ChatKind::Group { .. }
        | ChatKind::Supergroup {
            is_channel: false, ..
        } => Some(&DIALOGS_CHAT_ICON),
        ChatKind::Private { .. } | ChatKind::Secret { .. } => user
            .filter(|user| user.kind == UserKind::Bot)
            .map(|_| &DIALOGS_BOT_ICON),
    };
    // shortcut: group and channel badges need supergroup updates; they land with profiles in M6.
    let name_badge = user.filter(|_| !is_self).and_then(|user| match user.badge {
        Badge::Verified => Some(NameBadge::Verified),
        Badge::Scam => Some(NameBadge::Scam),
        Badge::Fake => Some(NameBadge::Fake),
        Badge::None => user.is_premium.then_some(NameBadge::Premium),
    });
    let scam_text: SharedString = match name_badge {
        Some(NameBadge::Fake) => strings.text(key::lng_fake_badge).into(),
        _ => strings.text(key::lng_scam_badge).into(),
    };
    let is_muted = chats.is_muted(chat);
    let badges = if found.is_some() {
        Badges::default()
    } else {
        Badges {
            unread: (chat.unread_count > 0)
                .then(|| SharedString::from(chat.unread_count.to_string()))
                .or_else(|| chat.is_marked_as_unread.then(SharedString::default)),
            is_muted,
            has_mention: chat.unread_mentions > 0,
            has_reaction: chat.unread_reactions > 0,
        }
    };
    let message = found.or(chat.last_message.as_ref());
    // A draft shows unless unread messages wait (`RowPainter::Paint`).
    let draft = chat
        .draft
        .as_ref()
        .filter(|_| found.is_none() && (message.is_none() || badges.unread.is_none()));
    let date = draft
        .map(|draft| draft.date)
        .into_iter()
        .chain(message.map(|message| message.date))
        .max()
        .filter(|date| *date > 0)
        .map(|date| date_text(strings, date, now));
    let send_state = message
        .filter(|message| message.is_outgoing && draft.is_none() && !is_self)
        .map(|message| {
            if message.id > chat.last_read_outbox {
                &DIALOGS_SENT_ICON
            } else {
                &DIALOGS_RECEIVED_ICON
            }
        });
    let action = found
        .is_none()
        .then(|| action_text(strings, chats, chat))
        .flatten();
    let text = if let Some(action) = action {
        RowText::Action(action.into())
    } else if let Some(draft) = draft {
        RowText::Draft(preview::draft(strings, draft))
    } else if let Some(message) = message {
        let (preview, thumbnail) = match &message.content {
            // Service texts name their people themselves, so no sender prefix.
            model::message::Content::Service(service) => {
                let text = service::text(strings, chats, chat, message, service, Replied::Loading);
                (preview::service(&text.unwrap_or_default()), None)
            }
            _ => {
                let sender = preview::sender(strings, chats, chat, message);
                preview::message(strings, sender.as_deref(), message)
            }
        };
        RowText::Message {
            preview,
            thumbnail: thumbnail.map(|thumbnail| ui::jpeg_image(thumbnail.jpeg.clone())),
        }
    } else {
        RowText::Empty
    };
    let is_pinned = found.is_none()
        && chat
            .position(list)
            .is_some_and(|position| position.is_pinned);
    let is_online = !is_self
        && user.is_some_and(|user| {
            user.is_online(i32::try_from(now.timestamp().as_second()).unwrap_or(i32::MAX))
        });
    (
        Row {
            userpic,
            is_online,
            name,
            type_icon,
            name_badge,
            scam_text,
            date,
            send_state,
            text,
            badges,
            is_pinned,
            lit,
        },
        download,
    )
}

fn empty_row(lit: Lit) -> Row {
    Row {
        userpic: UserpicSource::Empty {
            color_index: 0,
            name: SharedString::default(),
        },
        is_online: false,
        name: SharedString::default(),
        type_icon: None,
        name_badge: None,
        scam_text: SharedString::default(),
        date: None,
        send_state: None,
        text: RowText::Message {
            preview: Preview::default(),
            thumbnail: None,
        },
        badges: Badges::default(),
        is_pinned: false,
        lit,
    }
}

fn userpic(
    chats: ChatDirectory<'_>,
    chat: &Chat,
    is_self: bool,
) -> (UserpicSource, Option<FileId>) {
    if is_self {
        return (UserpicSource::SavedMessages, None);
    }
    photo_userpic(chats, chat.photo.as_ref(), chat.accent_color, &chat.title)
}

/// The userpic for `photo`: the downloaded file, else its blurred preview
/// with the file to download, else initials on the accent color.
pub(crate) fn photo_userpic(
    chats: ChatDirectory<'_>,
    photo: Option<&Photo>,
    accent_color: i32,
    name: &str,
) -> (UserpicSource, Option<FileId>) {
    let initials = || UserpicSource::Empty {
        color_index: accent_color,
        name: name.to_owned().into(),
    };
    let Some(photo) = photo else {
        return (initials(), None);
    };
    if let Some(path) = chats
        .file(photo.small.id)
        .and_then(|file| file.path.clone())
    {
        return (UserpicSource::File(path.into()), None);
    }
    let source = match &photo.minithumbnail {
        Some(thumbnail) => UserpicSource::Jpeg(ui::jpeg_image(thumbnail.jpeg.clone())),
        None => initials(),
    };
    (source, Some(photo.small.id))
}

pub(crate) fn date_text(strings: &Strings, date: i32, now: &ZonedDateTime) -> SharedString {
    match date::format(i64::from(date), now) {
        DialogDate::Time(text) | DialogDate::Date(text) => text.into(),
        DialogDate::Weekday(day) => strings.text(weekday_key(day)).into(),
    }
}

pub(crate) fn weekday_key(day: u32) -> Key {
    match day {
        1 => key::lng_weekday1,
        2 => key::lng_weekday2,
        3 => key::lng_weekday3,
        4 => key::lng_weekday4,
        5 => key::lng_weekday5,
        6 => key::lng_weekday6,
        _ => key::lng_weekday7,
    }
}
