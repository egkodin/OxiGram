//! Report rows actually painted in the active chat. A bottom-anchored list's
//! logical scroll top can be one past the last item, even with rows on screen.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{
    AnyElement, Bounds, Context, IntoElement as _, ParentElement as _, Pixels, Styled as _, canvas,
    div,
};
use model::MessageId;

use super::{HistoryView, pinned_section};
use crate::store::spawn;

#[derive(Default)]
pub(super) struct Frame(Rc<RefCell<Vec<MessageId>>>);

fn visible(bounds: Bounds<Pixels>, viewport: Bounds<Pixels>) -> bool {
    !bounds.is_empty() && !viewport.is_empty() && bounds.intersects(&viewport)
}

impl HistoryView {
    pub(super) fn tracked_item(
        &mut self,
        index: usize,
        frame: &Frame,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let row = self.item(index, cx);
        if self.section != pinned_section::Section::Chat || index >= self.shown.len() {
            return row;
        }
        let rows = self.album_rows(index).unwrap_or(index..index + 1);
        if index != rows.start {
            return row;
        }
        let ids: Vec<_> = self.shown[rows]
            .iter()
            .filter(|message| {
                message.schedule.is_none() && message.id.0 > 0 && !self.viewed.contains(&message.id)
            })
            .map(|message| message.id)
            .collect();
        if ids.is_empty() {
            return row;
        }
        let batch = frame.0.clone();
        let weak = cx.weak_entity();
        let marker = canvas(
            |_, _, _| (),
            move |bounds, (), window, cx| {
                if !window.is_window_active() || !visible(bounds, window.content_mask().bounds) {
                    return;
                }
                let first = batch.borrow().is_empty();
                batch.borrow_mut().extend_from_slice(&ids);
                if first {
                    let batch = batch.clone();
                    let weak = weak.clone();
                    cx.defer(move |cx| {
                        let _ = weak.update(cx, |this, cx| this.report_visible(batch.take(), cx));
                    });
                }
            },
        )
        .absolute()
        .inset_0();
        div()
            .relative()
            .w_full()
            .child(row)
            .child(marker)
            .into_any_element()
    }

    fn report_visible(&mut self, mut ids: Vec<MessageId>, cx: &mut Context<Self>) {
        if self.section != pinned_section::Section::Chat {
            return;
        }
        ids.retain(|id| self.viewed.insert(*id));
        if ids.is_empty() {
            return;
        }
        let request = self
            .store
            .read(cx)
            .session()
            .view_messages(self.key(), ids.clone());
        let task = spawn(request, cx);
        cx.spawn(async move |this, cx| {
            if task.await.is_err() {
                let _ = this.update(cx, |this, _| {
                    for id in ids {
                        this.viewed.remove(&id);
                    }
                });
                tracing::warn!("reporting messages in view failed");
            }
        })
        .detach();
    }

    pub(super) fn clear_read_bar(&mut self, cx: &mut Context<Self>) {
        if self.unread_bar.is_none()
            || !self
                .store
                .read(cx)
                .state()
                .chats()
                .chat(self.chat)
                .is_some_and(|chat| chat.unread_count == 0)
        {
            return;
        }
        self.unread_bar = None;
        if self.target == Some(super::jump::Target::FirstUnread) {
            self.target = None;
        }
        if let Some(index) = self.unread_bar_index.take() {
            self.list
                .remeasure_items(index.saturating_sub(1)..index + 1);
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, px, size};

    #[test]
    fn bottom_aligned_short_history_reports_only_visible_rows() {
        let rect = |top, height| Bounds::new(point(px(0.), px(top)), size(px(300.), px(height)));
        let viewport = rect(50., 400.);
        assert!(visible(rect(390., 60.), viewport));
        assert!(visible(rect(40., 20.), viewport));
        assert!(!visible(rect(450., 60.), viewport));
        assert!(!visible(rect(0., 50.), viewport));
        assert!(!visible(rect(200., 0.), viewport));
        assert!(!visible(rect(0., 500.), rect(50., 0.)));
    }
}
