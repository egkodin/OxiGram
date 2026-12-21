//! An open chat's messages (`HistoryWidget` / `HistoryInner`): a list
//! pinned to the bottom that loads older and newer pages as the user
//! scrolls toward them.

mod actions;
mod attachments;
mod browsing;
mod contact_status;
mod jump;
pub(crate) mod layout;
mod picker;
mod rows;
mod seen;
mod spoiler;
mod sync;
mod text;
mod waveform;
mod writing;

use actions::{
    gestures, reacting, reaction_motion, reactions, reactions_box, read_date, selection,
    userpics_row, who_reacted,
};
use attachments::{
    animated, documents, file_row, inline_video, media_video, media_view, picture, round_seek,
    transcription, video, view_once,
};
use browsing::{
    calendar, chat_search, dates, pinned, pinned_section, pull_next, scroll_date, thread_section,
    unread,
};
use bubble::special;
use layout::{grouped_layout, headers, pills, reaction_icon, top_bar};
use picker::EmojiPanel;
use picture::cache as picture_cache;
use rows::content::{checklist, contact, poll};
use rows::{
    album, authors, body, bubble, comments, inline_emoji, large_emoji, location, photo, sponsored,
    web_page,
};
use writing::{attach, drafts, drop_area, field_bar, schedule_box, send_menu, voice};

pub use actions::preset_message_abilities;
pub(crate) use layout::short_count;
pub(crate) use media_view::{Entry as MediaEntry, Kind as MediaKind, open as open_media};
pub(crate) use picture_cache::init as init_picture_cache;
pub(crate) use text::Link;
pub use voice::preset_voice_samples;

use crate::dialogs::photo_userpic;
use crate::presentation::date_format;
use jiff::ZonedDateTime;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    Anchor, AnyElement, App, ClickEvent, Context, DismissEvent, Entity, EventEmitter, FocusHandle,
    Focusable as _, InteractiveElement as _, IntoElement, ListAlignment, ListState, ParentElement,
    Pixels, Point, Render, SharedString, Styled, Subscription, Window, div, list, px,
};
use model::history::Page;
use model::message::{Content, Message, Sender, Service, Topic};
use model::thread::Key;
use model::{ChatId, FileId, MessageId, State};
use style::color::{ColorId, ColorRef};
use ui::{PopupMenu, color};

use self::authors::sender_color;
use self::bubble::{Item, Run};
use crate::Store;
use crate::lang::strings;
use crate::layers::Layers;
use crate::message_presentation::{Replied, service};

pub(crate) fn release_window_caches(cx: &mut gpui::App) {
    picture_cache::init(cx);
    media_video::release_window_cache(cx);
}

/// A sender's name, color and userpic, with the photo file to download.
pub(in crate::history) fn sender_face(
    chats: model::chats::ChatDirectory<'_>,
    sender: Sender,
) -> Option<(String, i32, (ui::UserpicSource, Option<FileId>))> {
    match sender {
        Sender::User(id) => {
            let user = chats.user(id)?;
            let name = user.name();
            let userpic = photo_userpic(chats, user.photo.as_ref(), user.accent_color, &name);
            Some((name, user.accent_color, userpic))
        }
        Sender::Chat(id) => {
            let chat = chats.chat(id)?;
            let userpic = photo_userpic(chats, chat.photo.as_ref(), chat.accent_color, &chat.title);
            Some((chat.title.clone(), chat.accent_color, userpic))
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Section {
    Comments(Box<model::thread::Thread>),
    Forum {
        chat: model::ChatId,
        topic: i32,
        title: String,
        target: Option<model::MessageId>,
    },
}

type OnClick = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

type OnLink = Rc<dyn Fn(Link, &mut Window, &mut App)>;

/// Pixels of content the list lays out past each edge.
const OVERDRAW: f32 = 1000.0;
/// Within this many messages of an end the next page loads.
const PRELOAD: usize = 20;
const TOAST_DURATION: std::time::Duration = std::time::Duration::from_millis(1500);

/// The same as the chat list's (`kUserpicPriority`).
const USERPIC_PRIORITY: i32 = 1;

/// What the chat asks of the window around it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum HistoryEvent {
    /// The top bar's back arrow.
    Close,
    /// A link in a message other than a spoiler, which reveals in place.
    Link(Link),
    /// A topic or discussion displayed over the current history.
    OpenSection(Section),
    /// Another chat to open in place of this one.
    OpenChat(ChatId),
    /// The chat's profile (`Window::SessionController::showPeerInfo`).
    OpenProfile(ChatId),
}

impl EventEmitter<HistoryEvent> for HistoryView {}

/// Whether the chat fills the window, so its top bar leads back.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Placement {
    #[default]
    BesideList,
    Alone,
}

pub(crate) struct HistoryView {
    store: Entity<Store>,
    layers: Entity<Layers>,
    chat: ChatId,
    /// The thread or topic shown, if not the whole chat.
    topic: Option<Topic>,
    placement: Placement,
    list: ListState,
    /// What the list's items stand for, to diff against the store.
    shown: Vec<Arc<Message>>,
    synced_revision: Option<u64>,
    loading: Option<Page>,
    /// Set when items changed, so the ends are checked once laid out.
    needs_preload_check: bool,
    /// Messages reported in view this time the chat is open.
    viewed: HashSet<MessageId>,
    requested_files: HashSet<FileId>,
    maps: location::Maps,
    poll_picks: poll::Picks,
    player: Entity<crate::player::Player>,
    inline: inline_video::Inline,
    /// A drag on a round's seek ring.
    round_seek: Option<round_seek::Seeking>,
    /// Messages whose spoilers the user clicked open.
    revealed_spoilers: HashSet<MessageId>,
    transcriptions: transcription::State,
    /// Replied and pinned messages asked for, and those that are gone.
    requested_references: HashSet<(ChatId, MessageId)>,
    missing_references: HashSet<(ChatId, MessageId)>,
    /// The last read message when the chat opened; the unread bar goes
    /// over the first one after it.
    unread_bar: Option<MessageId>,
    /// The first incoming message after it, which the bar goes over.
    unread_bar_index: Option<usize>,
    /// Where to scroll once the awaited messages are shown.
    target: Option<jump::Target>,
    /// Replies the user jumped from, newest last.
    returns: Vec<MessageId>,
    is_down_shown: bool,
    /// Counts reloads, so a page asked for before one is dropped.
    generation: u64,
    selection: selection::Selection,
    drag: Option<selection::Drag>,
    /// The open message menu, at the window point it opened.
    menu: Option<actions::OpenMenu>,
    pins: pinned::Pins,
    /// The message jumped to, shaded for a moment.
    highlight: Option<MessageId>,
    scroll_date: scroll_date::ScrollDate,
    section: pinned_section::Section,
    search: Option<chat_search::ChatSearch>,
    pull: pull_next::Pull,
    gestures: gestures::ChatGestures,
    /// Set in a post's comments.
    forum: Option<thread_section::Forum>,
    forum_title: Option<String>,
    thread: Option<thread_section::ThreadHead>,
    /// The ad after the last post, its item after the messages.
    ad: sponsored::Ad,
    compose: writing::Compose,
    emoji: EmojiPanel,
    drop_zones: Option<drop_area::DropZones>,
    camera_preview: Option<Arc<gpui::RenderImage>>,
    video_mode: bool,
    voice: voice::Voice,
    focus: FocusHandle,
    _subscription: Subscription,
    _player_subscription: Subscription,
    _reaction_subscription: Subscription,
    _activation_subscription: Subscription,
    _field_subscription: Subscription,
    _lottie_subscription: Subscription,
    motions: reaction_motion::Motions,
}

impl std::fmt::Debug for HistoryView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HistoryView")
            .field("chat", &self.chat)
            .finish_non_exhaustive()
    }
}

pub(crate) fn bind_keys(cx: &mut gpui::App) {
    actions::bind_delete_keys(cx);
    media_view::bind_keys(cx);
    field_bar::bind_keys(cx);
}

impl HistoryView {
    /// `focus` is the window's main view, which takes keys such as Ctrl+C
    /// once the chat is clicked.
    pub(crate) fn new(
        store: Entity<Store>,
        layers: Entity<Layers>,
        key: Key,
        focus: FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        store.update(cx, |store, cx| store.open_chat(key, cx));
        let placeholder = writing::placeholder(store.read(cx).state(), key, cx);
        let draft = drafts::Draft::load(store.read(cx).state(), key);
        let compose = writing::Compose::new(placeholder, draft, window, cx);
        let field_subscription = cx.subscribe(&compose.field, |view, _, event, cx| {
            use ui::TextAreaEvent;
            match event {
                TextAreaEvent::Submitted => view.send(model::send::SendOptions::default(), cx),
                TextAreaEvent::Changed => {
                    view.draft_changed(cx);
                    cx.notify();
                }
                TextAreaEvent::Focused | TextAreaEvent::Blurred => {}
            }
        });
        cx.on_release(move |this, cx| {
            this.clear_camera_preview(cx);
            this.save_draft(cx);
            this.store.update(cx, |store, cx| store.close_chat(key, cx));
        })
        .detach();
        let subscription = cx.observe(&store, |this, _, cx| {
            if this.forum.is_some() {
                this.observe_forum(cx);
                cx.notify();
                return;
            }
            this.clear_read_bar(cx);
            let revision = this
                .store
                .read(cx)
                .state()
                .history(this.key())
                .map(|h| h.revision());
            if this.synced_revision != revision {
                this.sync(cx);
            } else {
                this.place_ad(cx);
                cx.notify();
            }
            this.sync_draft(cx);
            this.take_forwarding(cx);
        });
        let reaction_subscription = cx.subscribe(
            &store,
            |this, _, reaction: &crate::store::UnreadReaction, cx| {
                if reaction.0 == this.chat {
                    this.viewed.remove(&reaction.1);
                    this.needs_preload_check = true;
                    cx.notify();
                }
            },
        );
        let activation_subscription = cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.needs_preload_check = true;
                cx.notify();
            }
        });
        let player = crate::player::Player::global(cx);
        let player_subscription = cx.observe(&player, |_, _, cx| cx.notify());
        let list = ListState::new(0, ListAlignment::Bottom, px(OVERDRAW));
        let weak = cx.weak_entity();
        list.set_scroll_handler(move |_, _, cx| {
            // Deferred: the list calls this with its state borrowed, and
            // both steps read it.
            let weak = weak.clone();
            cx.defer(move |cx| {
                // The view is gone once its chat closed; nothing to load then.
                let _ = weak.update(cx, |this, cx| {
                    this.preload(cx);
                    this.update_down_button(cx);
                    this.on_scroll_pins(cx);
                    this.on_scroll_date(cx);
                    this.view_ad(cx);
                });
            });
        });
        let mut view = Self {
            store,
            layers,
            chat: key.chat,
            topic: key.topic,
            placement: Placement::default(),
            list,
            shown: Vec::new(),
            synced_revision: None,
            loading: None,
            needs_preload_check: false,
            viewed: HashSet::new(),
            requested_files: HashSet::new(),
            maps: location::Maps::default(),
            poll_picks: poll::Picks::default(),
            player,
            inline: inline_video::Inline::default(),
            round_seek: None,
            revealed_spoilers: HashSet::new(),
            transcriptions: transcription::State::default(),
            requested_references: HashSet::new(),
            missing_references: HashSet::new(),
            unread_bar: None,
            unread_bar_index: None,
            target: None,
            returns: Vec::new(),
            is_down_shown: false,
            generation: 0,
            selection: selection::Selection::None,
            drag: None,
            menu: None,
            pins: pinned::Pins::default(),
            highlight: None,
            scroll_date: scroll_date::ScrollDate::default(),
            section: pinned_section::Section::Chat,
            search: None,
            pull: pull_next::Pull::default(),
            gestures: gestures::ChatGestures::default(),
            forum: None,
            forum_title: None,
            thread: None,
            ad: sponsored::Ad::default(),
            compose,
            emoji: EmojiPanel::new(),
            drop_zones: None,
            camera_preview: None,
            video_mode: false,
            voice: voice::Voice::default(),
            focus,
            _subscription: subscription,
            _player_subscription: player_subscription,
            _reaction_subscription: reaction_subscription,
            _activation_subscription: activation_subscription,
            _field_subscription: field_subscription,
            _lottie_subscription: crate::lottie::observe(cx),
            motions: reaction_motion::Motions::default(),
        };
        if key.topic.is_none() && view.store.read(cx).state().chats().is_forum(key.chat) {
            view.forum = Some(thread_section::Forum::default());
            view.refresh_forum(cx);
            return view;
        }
        // shortcut: threads open at their newest reply, not the first unread; with the thread's read state (M4).
        let page = match key.topic {
            None => view.first_page(cx),
            Some(_) => Page::Newest,
        };
        view.sync(cx);
        view.load(page, cx);
        if key.topic.is_none() {
            view.load_pins(cx);
        }
        view.request_ad(cx);
        view.take_forwarding(cx);
        view
    }

    pub(crate) fn key(&self) -> Key {
        Key {
            chat: self.chat,
            topic: self.topic,
        }
    }

    pub(crate) fn set_placement(&mut self, placement: Placement, cx: &mut Context<Self>) {
        if self.placement != placement {
            self.placement = placement;
            cx.notify();
        }
    }

    /// Hides the bar until a newer message is pinned.
    // shortcut: hidden until oxigram restarts; tdesktop keeps it in the session settings, which come with M7.
    fn hide_pinned_bar(&mut self, cx: &mut Context<Self>) {
        let history = self.store.read(cx).state().history(self.key());
        self.pins
            .hide(history.and_then(|history| history.pinned().last().copied()));
        cx.notify();
    }

    /// Brings the list in line with the store's history.
    fn sync(&mut self, cx: &mut Context<Self>) {
        let key = self.key();
        if self.section == pinned_section::Section::Chat
            && self
                .store
                .read(cx)
                .state()
                .history(key)
                .is_some_and(|h| h.messages().len() > model::history::PAGE_WINDOW)
            && let Some(message) = self
                .shown
                .get(self.list.logical_scroll_top().item_ix)
                .or_else(|| self.shown.last())
        {
            self.store
                .update(cx, |store, _| store.trim_history(key, message.id));
        }
        let Some(history) = self.store.read(cx).state().history(key) else {
            return;
        };
        self.synced_revision = Some(history.revision());
        let pinned;
        let thread;
        let scheduled;
        let messages = if self.section == pinned_section::Section::Chat {
            match self.with_starters(history.messages(), history.has_oldest()) {
                Some(messages) => {
                    thread = messages;
                    &thread
                }
                None => history.messages(),
            }
        } else if let pinned_section::Section::Scheduled { .. } = self.section {
            let Some(messages) = self.scheduled_list(cx) else {
                self.close_section(cx);
                return;
            };
            scheduled = messages;
            &scheduled
        } else {
            pinned = history.pinned_list(self.chat);
            if pinned.is_empty() {
                self.close_section(cx);
                return;
            }
            &pinned
        };
        let messages = dates::with_dates(messages, &self.shown, strings(cx), &ZonedDateTime::now());
        if sync::apply(&self.list, &self.shown, &messages) {
            self.shown = messages.into_owned();
            let is_chat = self.section == pinned_section::Section::Chat;
            self.unread_bar_index = self.unread_bar.filter(|_| is_chat).and_then(|after| {
                let start = self.shown.partition_point(|message| message.id <= after);
                (start..self.shown.len()).find(|&index| !self.shown[index].is_outgoing)
            });
            self.needs_preload_check = true;
            self.land();
            cx.notify();
        }
        self.place_ad(cx);
    }

    /// Loads the next page when the user nears an end that has more.
    fn preload(&mut self, cx: &mut Context<Self>) {
        let Some(history) = self.store.read(cx).state().history(self.key()) else {
            return;
        };
        // The pinned section shows every pin TDLib gave at once.
        if self.section != pinned_section::Section::Chat {
            return;
        }
        let count = self.list.item_count();
        // The last row, not one past it, when fewer than PRELOAD are loaded.
        let top_probe = PRELOAD.min(count.saturating_sub(1));
        // Rows that fit the view need older ones; `scroll_to_end` anchors
        // past the last row, so the probe alone calls them all above.
        let fits = self.list.max_offset_for_scrollbar().y <= px(0.0);
        let near_top = fits || self.list.item_is_above_viewport(top_probe) == Some(false);
        let near_bottom = count
            .checked_sub(PRELOAD + 1)
            .is_none_or(|index| self.list.item_is_below_viewport(index) == Some(false));
        let page = near_top
            .then(|| history.older_page())
            .flatten()
            .or_else(|| near_bottom.then(|| history.newer_page()).flatten());
        if let Some(page) = page {
            self.load(page, cx);
        }
    }

    fn load(&mut self, page: Page, cx: &mut Context<Self>) {
        if self.forum.is_some() || self.loading.is_some() {
            return;
        }
        self.loading = Some(page);
        let key = self.key();
        let generation = self.generation;
        let task = crate::store::spawn(self.store.read(cx).session().history_page(key, page), cx);
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.generation != generation {
                    return;
                }
                this.loading = None;
                match result {
                    Ok(messages) => this.store.update(cx, |store, cx| {
                        store.add_history_page(key, page, messages, cx);
                    }),
                    Err(error) => tracing::warn!(%error, "loading history failed"),
                }
            });
        })
        .detach();
    }

    fn item(&mut self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let album = self.album_rows(index);
        let face = match &album {
            Some(rows) if rows.start != index => return div().into_any_element(),
            Some(rows) => self.album_face(rows),
            None => index,
        };
        let last = album.as_ref().map_or(index, |rows| rows.end - 1);
        let Some(message) = self.shown.get(face).cloned() else {
            return self.ad_item(cx);
        };
        // Stories and unknown chats have no message to fetch.
        if let Some(reply_to) = message.reply_to.as_ref().filter(|r| r.message.0 != 0) {
            self.ensure_reference(reply_to.chat, reply_to.message, cx);
        }
        let previous = index.checked_sub(1).and_then(|i| self.shown.get(i));
        let next = self.shown.get(last + 1);
        let now = ZonedDateTime::now();
        let tz = now.time_zone();
        let day = date_format::day(message.date, tz);
        let date_badge = (previous.and_then(|p| date_format::day(p.date, tz)) != day)
            .then_some(day)
            .flatten()
            .map(|day| self.date_badge(&message, day, &now, cx));
        let has_unread_bar = self.has_unread_bar(index);
        if let Content::Service(service) = &message.content {
            return self.service_item(&message, service, date_badge, has_unread_bar, cx);
        }
        let run = Run {
            is_attached_to_previous: !has_unread_bar
                && previous.is_some_and(|p| layout::is_attached(p, &message, tz)),
            is_attached_to_next: !self.has_unread_bar(last + 1)
                && next.is_some_and(|n| layout::is_attached(&message, n, tz)),
        };
        let state = self.store.read(cx).state();
        let author = self.author(state, &message);
        let on_author = author
            .as_ref()
            .map(|(author, _)| self.on_sender(author.sender, false, cx));
        let is_read = state.chats()
            .chat(self.chat)
            .is_some_and(|chat| chat.last_read_outbox >= message.id)
            // Nobody has read what is not sent yet.
            && message.schedule.is_none();
        let time = match message.schedule {
            Some(model::message::Schedule::WhenOnline) => String::new(),
            _ => date_format::time(message.date, tz),
        };
        let color_index = sender_color(state, &message);
        let reply = message.reply_to.as_ref().map(|reply_to| {
            let replied = self.replied(state, reply_to.chat, reply_to.message);
            headers::reply(strings(cx), state.chats(), reply_to, replied, |replied| {
                sender_color(state, replied)
            })
        });
        let forward = self.forward_header(&message, state, cx);
        let via = message
            .via_bot
            .and_then(|bot| headers::via(strings(cx), state.chats(), bot));
        let comments = self.comments(&message, cx);
        // An album's reactions are its first message's, as tdesktop shows.
        let reacted = album
            .as_ref()
            .and_then(|rows| self.shown.get(rows.start).cloned())
            .unwrap_or_else(|| message.clone());
        let reactions = self.reaction_buttons(&reacted, cx);
        let text = match &message.content {
            Content::Text { text, .. } => Some(text),
            _ => bubble::caption(&message),
        };
        let emoji = self.emoji_pictures(text, cx);
        let (file, photo) = self.media(album, &message, cx);
        let preview_photo = match &message.content {
            Content::Text {
                preview: Some(preview),
                ..
            } => preview.image.as_ref().map(|image| {
                let mut photo = self.still(image.file.as_ref(), image, cx);
                if !preview.show_large_media {
                    (photo.width, photo.height) = (72, 72);
                }
                photo
            }),
            _ => None,
        };
        if let Some((_, Some(file))) = &author {
            let file = *file;
            self.request_file(file, cx);
        }
        if let Some((_, Some(file))) = &forward {
            self.request_file(*file, cx);
        }
        let id = message.id;
        bubble::element(
            Item {
                message: &message,
                date_badge,
                run,
                author: author.map(|(author, _)| author),
                is_read,
                time,
                color_index,
                transcription: self.transcription_button(&message, cx),
                is_spoiler_revealed: self.revealed_spoilers.contains(&message.id),
                on_link: self.on_link(message.id, cx),
                emoji,
                reply,
                on_reply: self.on_reply(&message, cx),
                on_author,
                forward: forward.map(|(header, _)| header),
                via,
                has_unread_bar,
                is_selected: self.selection.is_message_selected(message.id),
                is_highlighted: self.highlight == Some(message.id),
                selected_text: self.selection.text_range(message.id),
                on_pointer: self.on_pointer_at(index, cx),
                comments,
                reactions,
                file,
                photo,
                preview_photo,
                special: self.special(&message, cx),
                after: self.thread_divider(index, cx),
            },
            self.gestures.reply_progress(id),
            cx,
        )
        .on_scroll({
            let weak = cx.weak_entity();
            move |event, _, cx| {
                if event.touch_phase == gpui::TouchPhase::Started {
                    let _ = weak.update(cx, |this, _| this.begin_row_swipe(id));
                }
            }
        })
        .into_any_element()
    }

    fn on_pointer_at(&self, index: usize, cx: &Context<Self>) -> selection::OnPointer {
        let weak = cx.weak_entity();
        Rc::new(move |pointer, window, cx| {
            let _ = weak.update(cx, |this, cx| this.on_pointer(index, pointer, window, cx));
        })
    }

    /// Whether the unread bar goes over item `index`.
    fn has_unread_bar(&self, index: usize) -> bool {
        self.unread_bar_index == Some(index)
    }

    /// A click on the reply box jumps to the replied message in this chat.
    // shortcut: replies to other chats and stories do not open them; with chat switching from the history (M8) and stories (M11).
    /// Escape: drops the selection, else closes the search, else cancels
    /// the reply or edit, else leaves the section (`HistoryWidget::escape`);
    /// `false` when there was none of them.
    pub(crate) fn escape(&mut self, cx: &mut Context<Self>) -> bool {
        self.clear_selection(cx)
            || self.close_search(cx)
            || self.cancel_field_bar(cx)
            || self.close_section(cx)
    }

    fn set_section(&mut self, section: pinned_section::Section, cx: &mut Context<Self>) {
        self.section = section;
        self.clear_selection(cx);
        self.shown.clear();
        self.list.reset(0);
        self.unread_bar_index = None;
        self.sync(cx);
        cx.notify();
    }

    fn schedule_swipe_reply(
        &mut self,
        id: MessageId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::Task<()> {
        let generation = self.generation;
        let abilities = self.abilities_of(&[id], cx);
        cx.spawn_in(window, async move |this, cx| {
            if abilities.await.first().is_some_and(|a| a.can_be_replied) {
                let _ = this.update_in(cx, |this, window, cx| {
                    if generation == this.generation
                        && this.can_swipe_reply(cx)
                        && this.shown.iter().any(|message| message.id == id)
                    {
                        this.reply_to(id, window, cx);
                    }
                });
            }
        })
    }

    fn present_menu(
        &mut self,
        menu: Entity<PopupMenu>,
        position: Point<Pixels>,
        corner: Anchor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if menu.read(cx).is_empty() {
            return;
        }
        menu.update(cx, |menu, _| menu.use_parent_dismissal());
        let subscription = cx.subscribe(&menu, |this, _, _: &DismissEvent, cx| {
            this.menu = None;
            cx.notify();
        });
        menu.read(cx).focus_handle(cx).focus(window, cx);
        self.menu = Some(actions::OpenMenu::new(menu, position, corner, subscription));
        cx.notify();
    }

    fn show_forward_destination(&mut self, chat: ChatId, cx: &mut Context<Self>) {
        self.clear_selection(cx);
        cx.emit(HistoryEvent::OpenChat(chat));
    }

    fn on_reply(&self, message: &Message, cx: &Context<Self>) -> Option<OnClick> {
        let reply_to = message
            .reply_to
            .as_ref()
            .filter(|r| r.chat == self.chat && r.message.0 != 0)?;
        let (from, to) = (message.id, reply_to.message);
        let weak = cx.weak_entity();
        Some(Rc::new(move |_, _, cx| {
            let _ = weak.update(cx, |this, cx| this.open_reply(from, to, cx));
        }))
    }

    fn on_link(&self, message: MessageId, cx: &Context<Self>) -> OnLink {
        let weak = cx.weak_entity();
        Rc::new(move |link, window, cx| {
            let _ = weak.update(cx, |this, cx| match link {
                Link::Spoiler => {
                    this.revealed_spoilers.insert(message);
                    cx.notify();
                }
                Link::Phone(phone) => this.open_phone_menu(phone, window, cx),
                Link::BankCard(number) => this.open_bank_card_menu(number, window, cx),
                Link::Date(unix_time) => this.show_date_menu(unix_time, window, cx),
                Link::Code(code) => this.copy_code(code, cx),
                Link::CustomEmoji(id) => this.open_emoji_set(id, window, cx),
                link => cx.emit(HistoryEvent::Link(link)),
            });
        })
    }

    fn service_item(
        &mut self,
        message: &Message,
        service: &Service,
        date_badge: Option<pills::DateBadge>,
        has_unread_bar: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Service::Pinned(id) = service {
            self.ensure_reference(self.chat, *id, cx);
        }
        let state = self.store.read(cx).state();
        let pinned = match service {
            Service::Pinned(id) => self.replied(state, self.chat, *id),
            _ => Replied::Loading,
        };
        let text = state.chats().chat(self.chat).and_then(|chat| {
            service::text(strings(cx), state.chats(), chat, message, service, pinned)
        });
        bubble::service_element(date_badge, has_unread_bar, text.map(SharedString::from), cx)
    }

    fn replied<'s>(&self, state: &'s State, chat: ChatId, id: MessageId) -> Replied<'s> {
        match state
            .history(self.key())
            .and_then(|history| history.find(chat, id))
        {
            Some(message) => Replied::Loaded(message),
            None if state
                .history(self.key())
                .is_some_and(|h| h.was_deleted(chat, id))
                || self.missing_references.contains(&(chat, id)) =>
            {
                Replied::Deleted
            }
            None => Replied::Loading,
        }
    }

    /// Fetches a replied or pinned message that is not loaded, once.
    fn ensure_reference(&mut self, chat: ChatId, id: MessageId, cx: &mut Context<Self>) {
        let state = self.store.read(cx).state();
        let is_known = state.history(self.key()).is_some_and(|history| {
            history.was_deleted(chat, id) || history.find(chat, id).is_some()
        });
        if is_known || !self.requested_references.insert((chat, id)) {
            return;
        }
        self.store
            .update(cx, |store, _| store.request_reference(self.key(), chat, id));
        let task = crate::store::spawn(self.store.read(cx).session().message(chat, id), cx);
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| match result {
                Ok(message) => {
                    this.requested_references.remove(&(chat, id));
                    let history = this.key();
                    this.store
                        .update(cx, |store, cx| store.add_reference(history, message, cx));
                }
                Err(error) => {
                    tracing::debug!(%error, "a referenced message is gone");
                    this.missing_references.insert((chat, id));
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

impl Render for HistoryView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(list) = &self.forum {
            return self.forum_view(list, cx);
        }
        self.gestures.feedback.animate(window);
        self.tick_voice(window, cx);
        self.tick_inline(window, cx);
        self.emoji.tick_preview(window, cx);
        media_video::drop_retired(window, cx);
        crate::lottie::drop_retired(window, cx);
        if std::mem::take(&mut self.needs_preload_check) {
            // New items are measured only by this frame's layout.
            let weak = cx.weak_entity();
            window.on_next_frame(move |_, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.preload(cx);
                    this.update_pins(cx);
                    this.update_down_button(cx);
                    this.view_ad(cx);
                });
            });
        }
        let on_back = (self.placement == Placement::Alone).then(|| {
            let weak = cx.weak_entity();
            let on_back: top_bar::OnBack = Box::new(move |_, _, cx| {
                let _ = weak.update(cx, |_, cx| cx.emit(HistoryEvent::Close));
            });
            on_back
        });
        let is_chat = self.section == pinned_section::Section::Chat;
        let bar = if self.selection.selected_count() > 0 {
            self.selection_bar(cx)
        } else if matches!(self.section, pinned_section::Section::Scheduled { .. }) {
            self.scheduled_bar(cx)
        } else if !is_chat {
            self.pinned_section_bar(cx)
        } else if let Some(bar) = self.search_bar(cx).or_else(|| self.thread_bar(cx)) {
            bar
        } else {
            let weak = cx.weak_entity();
            let on_menu: top_bar::OnBack = Box::new(move |_, window, cx| {
                let _ = weak.update(cx, |this, cx| this.show_chat_menu(window, cx));
            });
            let weak = cx.weak_entity();
            let on_search: top_bar::OnBack = Box::new(move |_, window, cx| {
                let _ = weak.update(cx, |this, cx| this.open_search(window, cx));
            });
            let (weak, chat) = (cx.weak_entity(), self.chat);
            let on_info: top_bar::OnBack = Box::new(move |_, _, cx| {
                let _ = weak.update(cx, |_, cx| cx.emit(HistoryEvent::OpenProfile(chat)));
            });
            let actions = top_bar::Actions {
                on_back,
                on_search,
                on_menu,
                on_info,
            };
            top_bar::top_bar(self.store.read(cx).state(), self.chat, actions, cx)
        };
        let weak = cx.weak_entity();
        let seen = seen::Frame::default();
        let focus = self.focus.clone();
        // shortcut: a plain color instead of the chat wallpaper, which comes with backgrounds in M6.
        let has_field = is_chat && self.search.is_none();
        let buttons = if is_chat {
            self.corner_buttons(cx)
        } else {
            Vec::new()
        };
        let can_attach = has_field
            && self.store.read(cx).state().chats().writing(self.chat)
                == model::rights::Writing::Field;
        div()
            .relative()
            .when(can_attach, |view| {
                view.on_drag_move(cx.listener(
                    |this, event: &gpui::DragMoveEvent<gpui::ExternalPaths>, _, cx| {
                        this.drag_moved(event, cx)
                    },
                ))
                .on_drop(cx.listener(
                    |this, paths: &gpui::ExternalPaths, window, cx| this.dropped(paths, window, cx),
                ))
            })
            .size_full()
            .min_w_0()
            .flex()
            .flex_col()
            .bg(color(cx, ColorRef::Palette(ColorId::WindowBgOver)))
            .capture_any_mouse_down(move |_, window, cx| focus.focus(window, cx))
            .child(bar)
            .children(is_chat.then(|| self.pinned_bar(cx)).flatten())
            .children(
                (is_chat && self.topic.is_none())
                    .then(|| self.contact_status(cx))
                    .flatten(),
            )
            .child(
                div()
                    .h(px(1.0))
                    .flex_none()
                    .bg(color(cx, ColorRef::Palette(ColorId::ShadowFg))),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .on_scroll(cx.listener(|this, event, window, cx| {
                        this.on_history_scroll(event, Self::schedule_swipe_reply, window, cx);
                    }))
                    .child(
                        list(self.list.clone(), move |index, _, cx: &mut App| {
                            weak.update(cx, |this, cx| this.tracked_item(index, &seen, cx))
                                .unwrap_or_else(|_| div().into_any_element())
                        })
                        .size_full()
                        .pb(crate::px_of(style::chat::HISTORY_PADDING_BOTTOM) + self.pull_shift()),
                    )
                    .children(crate::swipe::back_badge(self.gestures.feedback.value(), cx))
                    .children(self.pull_indicator(window, cx))
                    .children(self.floating_date(cx))
                    .children({
                        let weak = cx.weak_entity();
                        self.round_float(
                            move |id, cx| {
                                let _ = weak.update(cx, |this, cx| this.jump_to(id, cx));
                            },
                            cx,
                        )
                    })
                    // shortcut: no down button in the pinned section; it comes with the section stack (M8).
                    .children(buttons),
            )
            .children(self.pinned_section_button(cx))
            .children(self.search_results_bar(cx))
            .children(has_field.then(|| self.compose_bar(window, |cx| self.emoji_button(cx), cx)))
            .children(has_field.then(|| self.emoji_panel(window, cx)).flatten())
            .children(can_attach.then(|| self.drop_area(cx)).flatten())
            .children(can_attach.then(|| self.voice_overlay(cx)).flatten())
            .children(self.menu_overlay(window, cx))
            .into_any_element()
    }
}

impl HistoryView {
    /// A Premium feature's title and what it gives, for a user without it.
    // shortcut: a plain box instead of the Premium preview with its video and subscribe button; with Premium (M13).
    pub(in crate::history) fn show_premium_feature(
        &self,
        (title, about): (i18n::Key, i18n::Key),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::{
            boxes::{self, ConfirmArgs},
            lang::tr,
        };
        let mut args = ConfirmArgs::new(ui::Markup::plain(tr(cx, about)));
        args.title = Some(tr(cx, title));
        boxes::confirm(&self.layers, args, window, cx);
    }
}
