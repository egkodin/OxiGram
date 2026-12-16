//! A chat's saved copies, shown outside its Telegram history.

use std::rc::Rc;

use gpui::{
    App, AppContext as _, Context, Entity, FocusHandle, Focusable, IntoElement, ParentElement,
    Pixels, Render, Styled, Subscription, WeakEntity, Window, div, prelude::*, px,
};
use i18n::key;
use jiff::ZonedDateTime;
use model::chat::Chat;
use model::thread::Key;
use style::layers::{BOX_LABEL, BOX_MAX_LIST_HEIGHT, BOX_PADDING, BOX_WIDTH, DEFAULT_BOX};
use ui::{BoxFrame, FlatLabel, Markup, RoundButton};

use crate::lang::tr;
use crate::layers::{Dismiss, Layers};
use crate::store::ArchiveStatus;
use crate::store::deleted_archive::Entry;
use crate::{Store, boxes, px_of};

struct DeletedMessagesBox {
    store: Entity<Store>,
    layers: WeakEntity<Layers>,
    key: Key,
    focus: FocusHandle,
    _store_changed: Subscription,
}

impl Focusable for DeletedMessagesBox {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

pub(super) fn show(
    store: &Entity<Store>,
    layers: &Entity<Layers>,
    key: Key,
    window: &mut Window,
    cx: &mut App,
) {
    let view = cx.new(|cx| DeletedMessagesBox {
        store: store.clone(),
        layers: layers.downgrade(),
        key,
        focus: cx.focus_handle(),
        _store_changed: cx.observe(store, |_, _, cx| cx.notify()),
    });
    layers.update(cx, |layers, cx| {
        layers.show(view, Dismiss::Allowed, None, window, cx);
    });
}

impl DeletedMessagesBox {
    fn clear(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(layers) = self.layers.upgrade() else {
            return;
        };
        let store = self.store.clone();
        let key = self.key;
        let archive_layers = layers.clone();
        let action: boxes::Callback = Rc::new(move |window, cx| {
            store.update(cx, |store, cx| store.clear_deleted_archive(key.chat, cx));
            show(&store, &archive_layers, key, window, cx);
        });
        boxes::confirm_attention(
            &layers,
            tr(cx, key::oxigram_deleted_clear_confirm).to_string(),
            tr(cx, key::oxigram_deleted_clear),
            action,
            window,
            cx,
        );
    }
}

fn row(index: usize, entry: &Entry, width: Pixels) -> impl IntoElement {
    let date = crate::presentation::date_format::at(
        i64::from(entry.date),
        ZonedDateTime::now().time_zone(),
    )
    .map(|date| date.strftime("%Y-%m-%d %H:%M").to_string())
    .unwrap_or_default();
    let heading = if entry.author.is_empty() {
        date
    } else {
        format!("{} · {date}", entry.author)
    };
    div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(div().text_sm().child(heading))
        .child(
            FlatLabel::new(
                ("deleted-text", index),
                &BOX_LABEL,
                Markup::plain(entry.text.clone()),
            )
            .width(width),
        )
}

impl Render for DeletedMessagesBox {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let store = self.store.read(cx);
        let archive = store.deleted_archive();
        let status = store.archive_status();
        let allowed = store
            .state()
            .chats()
            .chat(self.key.chat)
            .is_some_and(Chat::allows_deleted_archive);
        let watching = archive.is_some_and(|archive| archive.watching(self.key.chat));
        let box_width = px_of(BOX_WIDTH).min(window.viewport_size().width - px(24.0));
        let text_width = box_width - px_of(BOX_PADDING.left) * 2.0;
        let rows: Vec<_> = archive
            .into_iter()
            .filter(|_| allowed)
            .flat_map(|archive| archive.entries(self.key.chat))
            .enumerate()
            .map(|(index, entry)| row(index, entry, text_width))
            .collect();
        let has_entries = !rows.is_empty();
        let height = px_of(BOX_MAX_LIST_HEIGHT)
            .min(window.viewport_size().height - px(200.0))
            .max(px(80.0));
        let about = tr(
            cx,
            if allowed {
                key::oxigram_deleted_about
            } else {
                key::oxigram_deleted_unavailable
            },
        );
        let list = div()
            .id("deleted-messages-list")
            .flex()
            .flex_col()
            .gap(px(12.0))
            .max_h(height)
            .overflow_y_scroll()
            .children(rows)
            .children(
                (allowed && !has_entries && status != ArchiveStatus::ReadFailed)
                    .then(|| div().child(tr(cx, key::oxigram_deleted_empty))),
            );
        let entity = cx.entity();
        let controls = div()
            .flex()
            .flex_wrap()
            .gap(px(6.0))
            .children((status == ArchiveStatus::WriteFailed).then(|| {
                let entity = entity.clone();
                RoundButton::new(
                    "deleted-retry",
                    &DEFAULT_BOX.button,
                    tr(cx, key::oxigram_deleted_retry),
                )
                .on_click(move |_, _, cx| {
                    entity.update(cx, |this, cx| {
                        this.store
                            .update(cx, |store, cx| store.retry_archive_write(cx));
                    });
                })
            }))
            .children(
                (archive.is_some()
                    && (allowed || watching)
                    && (watching
                        || !matches!(
                            status,
                            ArchiveStatus::WritePending
                                | ArchiveStatus::WriteFailed
                                | ArchiveStatus::Clearing { .. }
                        )))
                .then(|| {
                    let entity = entity.clone();
                    let label = if watching {
                        key::oxigram_deleted_disable
                    } else {
                        key::oxigram_deleted_enable
                    };
                    RoundButton::new(
                        "deleted-messages-toggle",
                        &DEFAULT_BOX.button,
                        tr(cx, label),
                    )
                    .on_click(move |_, _, cx| {
                        entity.update(cx, |this, cx| {
                            this.store.update(cx, |store, cx| {
                                store.set_archive_watching(this.key, !watching, cx);
                            });
                        });
                    })
                }),
            )
            .children(
                (has_entries
                    && !matches!(
                        status,
                        ArchiveStatus::Clearing { .. }
                            | ArchiveStatus::WritePending
                            | ArchiveStatus::WriteFailed
                    ))
                .then(|| {
                    RoundButton::new(
                        "deleted-messages-clear",
                        &DEFAULT_BOX.button,
                        tr(cx, key::oxigram_deleted_clear),
                    )
                    .on_click(move |_, window, cx| {
                        entity.update(cx, |this, cx| this.clear(window, cx));
                    })
                }),
            );
        let layers = self.layers.clone();
        BoxFrame::new("deleted-messages", &DEFAULT_BOX)
            .width(box_width)
            .title(tr(cx, key::oxigram_deleted_messages))
            .row(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .px(px_of(BOX_PADDING.left))
                    .child(
                        FlatLabel::new(
                            "deleted-messages-about",
                            &BOX_LABEL,
                            Markup::plain(about.to_string()),
                        )
                        .width(text_width),
                    )
                    .child(controls)
                    .children(match status {
                        ArchiveStatus::Clearing { chat, .. } if chat == self.key.chat => {
                            Some(div().child(tr(cx, key::oxigram_deleted_clearing)))
                        }
                        ArchiveStatus::ClearFailed(chat) if chat == self.key.chat => {
                            Some(div().child(tr(cx, key::oxigram_deleted_clear_failed)))
                        }
                        ArchiveStatus::WritePending => {
                            Some(div().child(tr(cx, key::oxigram_deleted_saving)))
                        }
                        ArchiveStatus::WriteFailed => {
                            Some(div().child(tr(cx, key::oxigram_deleted_write_failed)))
                        }
                        ArchiveStatus::ReadFailed => {
                            Some(div().child(tr(cx, key::oxigram_deleted_read_failed)))
                        }
                        _ => None,
                    })
                    .child(list),
            )
            .button(
                RoundButton::new(
                    "deleted-messages-close",
                    &DEFAULT_BOX.button,
                    tr(cx, key::lng_close),
                )
                .on_click(move |_, window, cx| {
                    if let Some(layers) = layers.upgrade() {
                        layers.update(cx, |layers, cx| layers.close(window, cx));
                    }
                }),
            )
    }
}
