//! A forum opens on the list of topics. Each child owns its history key.
use crate::history::{HistoryEvent, HistoryView, Section, top_bar};
use crate::lang::{strings, tr};
use crate::message_presentation::preview;
use gpui::{
    AnyElement, Context, InteractiveElement as _, IntoElement as _, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, px,
};
use i18n::key;
use model::thread::{ForumOffset, ForumTopic};
use style::color::{ColorId, ColorRef};
use ui::color;

#[derive(Default)]
pub(in crate::history) struct Forum {
    topics: Vec<ForumTopic>,
    next: Option<ForumOffset>,
    loading: bool,
    failed: bool,
    last_message: Option<model::MessageId>,
}

impl HistoryView {
    pub(in crate::history) fn observe_forum(&mut self, cx: &mut Context<Self>) {
        let Some(list) = &mut self.forum else { return };
        let Some(message) = self
            .store
            .read(cx)
            .state()
            .chats()
            .chat(self.chat)
            .and_then(|chat| chat.last_message.as_ref())
        else {
            return;
        };
        if list.last_message == Some(message.id) {
            return;
        }
        list.last_message = Some(message.id);
        let Some(model::message::Topic::Forum(id)) = message.topic else {
            return;
        };
        if let Some(topic) = list.topics.iter_mut().find(|t| t.id == id) {
            if topic.last.as_deref().is_none_or(|old| old.id < message.id) {
                topic.last = Some(Box::new(message.clone()));
            }
        } else if !list.loading && list.next.is_none() && !list.failed {
            self.refresh_forum(cx);
        }
    }

    pub(crate) fn refresh_forum(&mut self, cx: &mut Context<Self>) {
        if self.forum.is_some() {
            self.fetch_topics(ForumOffset::default(), cx);
        }
    }

    fn fetch_topics(&mut self, offset: ForumOffset, cx: &mut Context<Self>) {
        let Some(list) = self.forum.as_mut() else {
            return;
        };
        if list.loading {
            return;
        }
        list.loading = true;
        list.failed = false;
        cx.notify();
        let task = crate::store::spawn(
            self.store
                .read(cx)
                .session()
                .forum_topics(self.chat, offset),
            cx,
        );
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                let Some(list) = this.forum.as_mut() else {
                    return;
                };
                list.loading = false;
                match result {
                    Ok(page) => {
                        if offset == ForumOffset::default() {
                            list.topics.clear();
                        }
                        list.topics
                            .retain(|old| !page.topics.iter().any(|t| t.id == old.id));
                        list.topics.extend(page.topics);
                        list.topics.sort_by_key(|t| std::cmp::Reverse(t.order));
                        list.next = page.next;
                    }
                    Err(_) => {
                        list.failed = true;
                        list.next = Some(offset);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::history) fn forum_view(
        &self,
        list: &Forum,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = |id| color(cx, ColorRef::Palette(id));
        let secondary = palette(ColorId::WindowSubTextFg);
        let bg = palette(ColorId::WindowBg);
        let fg = palette(ColorId::WindowFg);
        let over = palette(ColorId::WindowBgOver);
        let accent = palette(ColorId::WindowBgActive);
        let title = self
            .store
            .read(cx)
            .state()
            .chats()
            .chat(self.chat)
            .map(|c| c.title.clone())
            .unwrap_or_default();
        let weak = cx.weak_entity();
        let bar = top_bar::section_bar(
            title.into(),
            Box::new(move |_, _, cx| {
                let _ = weak.update(cx, |_, cx| cx.emit(HistoryEvent::Close));
            }),
            cx,
        );
        let mut rows = div().id("topics").flex_1().min_h_0().overflow_y_scroll();
        for topic in &list.topics {
            let mut badges = String::new();
            if topic.mentions > 0 {
                badges.push_str(&format!("@{}  ", topic.mentions));
            }
            if topic.reactions > 0 {
                badges.push_str(&format!("♥{}  ", topic.reactions));
            }
            if topic.unread > 0 {
                badges.push_str(&topic.unread.to_string());
            }
            let icon = if topic.closed {
                "🔒"
            } else if topic.pinned {
                "📌"
            } else {
                "#"
            };
            let id = topic.id;
            let subtitle = topic.last.as_deref().and_then(|message| {
                let chats = self.store.read(cx).state().chats();
                let chat = chats.chat(self.chat)?;
                let sender = preview::sender(strings(cx), chats, chat, message);
                let text = preview::message(strings(cx), sender.as_deref(), message)
                    .0
                    .hiding_spoilers();
                Some(div().truncate().text_sm().text_color(secondary).child(text))
            });
            rows = rows.child(
                div()
                    .id(("topic", id as u64))
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_4()
                    .py_3()
                    .cursor_pointer()
                    .hover(move |s| s.bg(over))
                    .child(div().w(px(24.)).text_color(accent).child(icon))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(div().truncate().child(topic.name.clone()))
                            .children(subtitle),
                    )
                    .child(div().text_color(accent).child(badges))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(topic) = this
                            .forum
                            .as_ref()
                            .and_then(|list| list.topics.iter().find(|t| t.id == id))
                        {
                            cx.emit(HistoryEvent::OpenSection(Section::Forum {
                                chat: this.chat,
                                topic: id,
                                title: topic.name.clone(),
                                target: None,
                            }));
                        }
                    })),
            );
        }
        if list.loading {
            rows = rows.child(div().p_4().child(tr(cx, key::lng_community_chat_loading)));
        } else if list.next.is_some() || list.topics.is_empty() {
            let text = if list.failed {
                key::lng_bot_download_retry
            } else if list.next.is_some() {
                key::lng_channels_your_more
            } else {
                key::lng_topics_not_found
            };
            let offset = list.next.unwrap_or_default();
            rows = rows.child(
                div()
                    .id("more-topics")
                    .p_4()
                    .cursor_pointer()
                    .text_color(accent)
                    .child(tr(cx, text))
                    .on_click(cx.listener(move |this, _, _, cx| this.fetch_topics(offset, cx))),
            );
        }
        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(bg)
            .text_color(fg)
            .child(bar)
            .child(rows)
            .into_any_element()
    }
}
