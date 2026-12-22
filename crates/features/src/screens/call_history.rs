//! Account-scoped call history from TDLib's call-message search.

use jiff::ZonedDateTime;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use std::{collections::HashSet, rc::Rc};

use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, KeyDownEvent, ListAlignment, ListState, ParentElement,
    Render, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, WeakEntity,
    Window, div, list, prelude::FluentBuilder as _, px,
};
use i18n::{Key, Strings, key};
use model::message::{Content, Message};
use model::{ChatId, MessageId};
use style::boxes::CONTACTS_STATUS_FONT;
use style::calls::{CALL_ARROW_IN, CALL_ARROW_MISSED, CALL_ARROW_OUT, CALL_ARROW_SKIP};
use style::color::{ColorId, ColorRef};
use style::icons::Icon;
use style::layers::{BOX_WIDE_WIDTH, DEFAULT_BOX};
use style::widgets::DEFAULT_PEER_LIST_ITEM;
use ui::{BoxFrame, RoundButton, Userpic, UserpicSource, color, font, font_height, icon};

use crate::dialogs::photo_userpic;
use crate::file_sizes::duration_text;
use crate::lang::{strings, tr};
use crate::layers::{Dismiss, Layers};
use crate::presentation::date_format;
use crate::{Store, peer_list, px_of};

type OpenMessage = Rc<dyn Fn(ChatId, MessageId, &mut Window, &mut App)>;

enum Page {
    Ready(String),
    Loading,
    Failed(String),
    End,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Direction {
    Incoming,
    Outgoing,
    Missed,
}

impl Direction {
    fn of(outgoing: bool, missed: bool) -> Self {
        match (outgoing, missed) {
            (true, _) => Self::Outgoing,
            (false, true) => Self::Missed,
            (false, false) => Self::Incoming,
        }
    }

    fn arrow(self) -> Icon {
        match self {
            Self::Incoming => CALL_ARROW_IN,
            Self::Outgoing => CALL_ARROW_OUT,
            Self::Missed => CALL_ARROW_MISSED,
        }
    }
}

struct Row {
    chat: ChatId,
    id: MessageId,
    date: i32,
    day: Option<Date>,
    direction: Direction,
    is_video: bool,
    is_group: bool,
    duration: i32,
    count: usize,
}

impl Row {
    fn label(&self) -> Key {
        match (self.is_group, self.is_video, self.direction) {
            (true, _, Direction::Missed) => key::lng_call_group_missed,
            (true, _, Direction::Outgoing) => key::lng_call_group_outgoing,
            (true, _, Direction::Incoming) => key::lng_call_group_incoming,
            (false, true, Direction::Missed) => key::lng_call_video_missed,
            (false, true, Direction::Outgoing) => key::lng_call_video_outgoing,
            (false, true, Direction::Incoming) => key::lng_call_video_incoming,
            (false, false, Direction::Missed) => key::lng_call_missed,
            (false, false, Direction::Outgoing) => key::lng_call_outgoing,
            (false, false, Direction::Incoming) => key::lng_call_incoming,
        }
    }

    fn status(&self, strings: &Strings, now: &ZonedDateTime) -> String {
        let today = now.date();
        let time = date_format::time(self.date, now.time_zone());
        let date = match self.day {
            Some(day) if day == today => i18n::fill(
                strings.text(key::lng_call_box_status_today),
                &[("time", &time)],
            ),
            Some(day) if day.tomorrow().ok() == Some(today) => i18n::fill(
                strings.text(key::lng_call_box_status_yesterday),
                &[("time", &time)],
            ),
            Some(day) => {
                let date = date_format::date_badge(strings, day, now);
                i18n::fill(
                    strings.text(key::lng_call_box_status_date),
                    &[("date", &date), ("time", &time)],
                )
            }
            None => time,
        };
        if self.count > 1 {
            i18n::fill(
                strings.text(key::lng_call_box_status_group),
                &[("amount", &self.count.to_string()), ("status", &date)],
            )
        } else if self.duration > 0 {
            i18n::fill(
                strings.text(key::lng_call_duration_info),
                &[("time", &date), ("duration", &duration_text(self.duration))],
            )
        } else {
            date
        }
    }
}

#[derive(Default)]
struct History {
    rows: Vec<Row>,
    seen: HashSet<(ChatId, MessageId)>,
}

impl History {
    fn len(&self) -> usize {
        self.rows.len()
    }

    fn row(&self, index: usize) -> Option<&Row> {
        self.rows.get(index)
    }

    fn append(&mut self, messages: impl IntoIterator<Item = Message>, tz: &TimeZone) {
        for message in messages {
            let Content::Call {
                is_video,
                is_group,
                is_missed,
                duration,
            } = message.content
            else {
                continue;
            };
            if !self.seen.insert((message.chat, message.id)) {
                continue;
            }
            let direction = Direction::of(message.is_outgoing, is_missed);
            let day = date_format::day(message.date, tz);
            if let Some(last) = self.rows.last_mut().filter(|last| {
                last.chat == message.chat
                    && last.direction == direction
                    && last.is_video == is_video
                    && last.is_group == is_group
                    && last.day == day
            }) {
                last.count += 1;
            } else {
                self.rows.push(Row {
                    chat: message.chat,
                    id: message.id,
                    date: message.date,
                    day,
                    direction,
                    is_video,
                    is_group,
                    duration,
                    count: 1,
                });
            }
        }
    }
}

struct Calls {
    store: Entity<Store>,
    layers: WeakEntity<Layers>,
    focus: FocusHandle,
    history: History,
    list: ListState,
    selected: Option<usize>,
    page: Page,
    loaded_offsets: HashSet<String>,
    open_message: OpenMessage,
    _store_subscription: Subscription,
}

pub(crate) fn show(
    store: &Entity<Store>,
    layers: &Entity<Layers>,
    open_message: OpenMessage,
    window: &mut Window,
    cx: &mut App,
) {
    let calls = cx.new(|cx| {
        let client = store.read(cx).session().client_id();
        let store_subscription = cx.observe(store, move |this: &mut Calls, store, cx| {
            if store.read(cx).session().client_id() != client {
                this.history = History::default();
                this.list.reset(1);
                this.selected = None;
                this.page = Page::End;
            }
            cx.notify();
        });
        let mut calls = Calls {
            store: store.clone(),
            layers: layers.downgrade(),
            focus: cx.focus_handle(),
            history: History::default(),
            list: ListState::new(1, ListAlignment::Top, px(0.0)),
            selected: None,
            page: Page::Ready(String::new()),
            loaded_offsets: HashSet::new(),
            open_message,
            _store_subscription: store_subscription,
        };
        calls.load(cx);
        calls
    });
    layers.update(cx, |layers, cx| {
        layers.show(calls, Dismiss::Allowed, None, window, cx);
    });
}

impl Focusable for Calls {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Calls {
    fn load(&mut self, cx: &mut Context<Self>) {
        let (Page::Ready(offset) | Page::Failed(offset)) = &self.page else {
            return;
        };
        let offset = offset.clone();
        let session = self.store.read(cx).session();
        let client = session.client_id();
        self.page = Page::Loading;
        let task = crate::store::spawn(session.search_calls(&offset, 50), cx);
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.store.read(cx).session().client_id() != client {
                    return;
                }
                this.page = match result {
                    Ok(page) => {
                        let old = this.history.len();
                        this.history.append(page.messages, &TimeZone::system());
                        this.list.splice(old..old, this.history.len() - old);
                        this.loaded_offsets.insert(offset);
                        match page
                            .next_offset
                            .filter(|next| !this.loaded_offsets.contains(next))
                        {
                            Some(next) => Page::Ready(next),
                            None => Page::End,
                        }
                    }
                    Err(error) => {
                        tracing::warn!(%error, "loading calls failed");
                        Page::Failed(offset)
                    }
                };
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn close(&self, window: &mut Window, cx: &mut Context<Self>) {
        let _ = self
            .layers
            .update(cx, |layers, cx| layers.close(window, cx));
    }

    fn open_row(&self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(row) = self.history.row(index) {
            self.close(window, cx);
            (self.open_message)(row.chat, row.id, window, cx);
        }
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.focus.is_focused(window) {
            return;
        }
        let Some(last) = self.history.len().checked_sub(1) else {
            return;
        };
        let next = match event.keystroke.key.as_str() {
            "up" => self.selected.map_or(last, |index| index.saturating_sub(1)),
            "down" => self.selected.map_or(0, |index| (index + 1).min(last)),
            "enter" => {
                if let Some(index) = self.selected {
                    self.open_row(index, window, cx);
                    cx.stop_propagation();
                }
                return;
            }
            _ => return,
        };
        self.selected = Some(next);
        self.list.scroll_to_reveal_item(next);
        cx.stop_propagation();
        cx.notify();
    }

    fn item(
        &self,
        index: usize,
        now: &ZonedDateTime,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(row) = self.history.row(index) else {
            return self.footer(window, cx);
        };
        let chats = self.store.read(cx).state().chats();
        let label = tr(cx, row.label());
        let (title, userpic) = match chats.chat(row.chat).filter(|chat| !chat.title.is_empty()) {
            Some(chat) => {
                let title = SharedString::from(chat.title.clone());
                let (userpic, file) =
                    photo_userpic(chats, chat.photo.as_ref(), chat.accent_color, &chat.title);
                if let Some(file) = file {
                    self.store
                        .update(cx, |store, cx| store.load_userpic(file, 1, cx));
                }
                (title, userpic)
            }
            None => (
                label.clone(),
                UserpicSource::Empty {
                    color_index: 0,
                    name: label.clone(),
                },
            ),
        };
        let date = row.status(strings(cx), now);
        let detail = if title == label {
            date
        } else {
            format!("{date} · {label}")
        };
        let st = &DEFAULT_PEER_LIST_ITEM;
        let name_font = st.name_style.font;
        let status_font = CONTACTS_STATUS_FONT;
        let hover = color(cx, ColorRef::Palette(ColorId::WindowBgOver));
        let selected = self.selected == Some(index) && self.focus.is_focused(window);
        div()
            .id(("call-row", index))
            .flex()
            .items_center()
            .w_full()
            .h(px_of(st.height))
            .px(px_of(st.photo_position.x))
            .gap(px_of(st.name_position.x) - px_of(st.photo_position.x) - px_of(st.photo_size))
            .when(selected, |row| row.bg(hover))
            .hover(move |row| row.bg(hover))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, window, cx| this.open_row(index, window, cx)))
            .child(
                div()
                    .flex_none()
                    .child(Userpic::new(px_of(st.photo_size), userpic)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .font(font(name_font))
                            .text_size(px_of(name_font.size))
                            .line_height(font_height(name_font))
                            .text_color(color(cx, st.name_fg))
                            .truncate()
                            .child(title),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px_of(CALL_ARROW_SKIP))
                            .font(font(status_font))
                            .text_size(px_of(status_font.size))
                            .line_height(font_height(status_font))
                            .text_color(color(cx, st.status_fg))
                            .child(div().flex_none().child(icon(row.direction.arrow())))
                            .child(div().min_w_0().truncate().child(detail)),
                    ),
            )
            .into_any_element()
    }

    fn footer(&self, window: &mut Window, cx: &Context<Self>) -> AnyElement {
        let key = match self.page {
            Page::Ready(_) => {
                // The virtual list only draws the footer when it reaches the viewport.
                let weak = cx.weak_entity();
                window.on_next_frame(move |_, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        if matches!(this.page, Page::Ready(_)) {
                            this.load(cx);
                        }
                    });
                });
                key::lng_contacts_loading
            }
            Page::Loading => key::lng_contacts_loading,
            Page::Failed(_) => key::lng_passkey_cable_error_title,
            Page::End if self.history.len() == 0 => key::lng_call_box_about,
            Page::End => return div().into_any_element(),
        };
        div()
            .w_full()
            .h(px_of(style::basic::NO_CONTACTS_HEIGHT))
            .px(px(20.0))
            .flex()
            .items_center()
            .justify_center()
            .text_center()
            .font(font(CONTACTS_STATUS_FONT))
            .text_size(px_of(CONTACTS_STATUS_FONT.size))
            .text_color(color(cx, DEFAULT_PEER_LIST_ITEM.status_fg))
            .child(tr(cx, key))
            .into_any_element()
    }
}

impl Render for Calls {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let failed = matches!(self.page, Page::Failed(_));
        let has_footer = !matches!(self.page, Page::End) || self.history.len() == 0;
        let count = u32::try_from(self.history.len()).unwrap_or(u32::MAX);
        #[expect(clippy::cast_precision_loss, reason = "viewport height is capped")]
        let height = px_of(DEFAULT_PEER_LIST_ITEM.height) * count as f32
            + if has_footer {
                px_of(style::basic::NO_CONTACTS_HEIGHT)
            } else {
                px(0.0)
            };
        let width =
            px_of(BOX_WIDE_WIDTH).min((window.viewport_size().width - px(16.0)).max(px(0.0)));
        let weak = cx.weak_entity();
        let now = ZonedDateTime::now();
        let list = list(self.list.clone(), move |index, window, cx| {
            weak.update(cx, |this, cx| this.item(index, &now, window, cx))
                .unwrap_or_else(|_| div().into_any_element())
        })
        .h(height.min(peer_list::list_height(window)))
        .w_full();
        let box_frame = BoxFrame::new("call-history", &DEFAULT_BOX)
            .width(width)
            .title(tr(cx, key::lng_call_box_title))
            .row(list)
            .button(
                RoundButton::new("calls-close", &DEFAULT_BOX.button, tr(cx, key::lng_close))
                    .on_click(cx.listener(|this, _, window, cx| this.close(window, cx))),
            )
            .when(failed, |frame| {
                frame.left_button(
                    RoundButton::new(
                        "calls-retry",
                        &DEFAULT_BOX.button,
                        tr(cx, key::lng_bot_download_retry),
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.load(cx))),
                )
            });
        div()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .child(box_frame)
    }
}

#[cfg(test)]
mod tests {
    use model::{UserId, message::Sender};

    use super::*;

    fn call(chat: i64, id: i64, date: i32, outgoing: bool, video: bool, missed: bool) -> Message {
        Message {
            date,
            is_outgoing: outgoing,
            ..Message::new(
                MessageId(id),
                ChatId(chat),
                Sender::User(UserId(chat)),
                Content::Call {
                    is_video: video,
                    is_group: false,
                    is_missed: missed,
                    duration: 0,
                },
            )
        }
    }

    #[test]
    fn groups_adjacent_calls_across_pages_without_counting_duplicates() {
        let local = jiff::tz::offset(3).to_time_zone();
        let midnight = 21 * 3600;
        let mut history = History::default();
        let newest = call(1, 6, midnight + 60, false, false, true);
        history.append([newest.clone()], &local);
        history.append(
            [
                newest,
                call(1, 5, midnight + 30, false, false, true),
                call(1, 4, midnight + 20, true, false, true),
                call(2, 4, midnight + 10, true, false, true),
                call(2, 3, midnight + 5, true, true, true),
                call(2, 2, midnight - 1, true, true, true),
            ],
            &local,
        );
        let rows: Vec<_> = history
            .rows
            .iter()
            .map(|row| (row.id.0, row.count, row.label()))
            .collect();
        assert_eq!(
            rows,
            [
                (6, 2, key::lng_call_missed),
                (4, 1, key::lng_call_outgoing),
                (4, 1, key::lng_call_outgoing),
                (3, 1, key::lng_call_video_outgoing),
                (2, 1, key::lng_call_video_outgoing),
            ]
        );
    }

    #[test]
    fn formats_today_yesterday_and_older_calls() {
        let strings = Strings::english();
        let now = jiff::civil::datetime(2026, 12, 6, 13, 30, 0, 0)
            .to_zoned_datetime(TimeZone::UTC)
            .unwrap();
        let date = i32::try_from(now.timestamp().as_second()).unwrap();
        let mut history = History::default();
        history.append(
            [
                call(1, 4, date, false, true, false),
                call(1, 3, date - 1, false, true, false),
                call(1, 2, date - 86_400, false, true, false),
                call(1, 1, date - 172_800, false, true, false),
            ],
            &TimeZone::UTC,
        );
        let rows = &history.rows;
        assert_eq!(rows[0].label(), key::lng_call_video_incoming);
        assert_eq!(rows[0].status(&strings, &now), "(2) 13:30");
        assert_eq!(rows[1].status(&strings, &now), "yesterday at 13:30");
        assert_eq!(rows[2].status(&strings, &now), "December 4 at 13:30");
    }
}
