//! The folder tabs above the list (`ChatsFiltersTabs` with
//! `chatsFiltersTabs`): "All chats" and each folder, with unread counters.

use gpui::{
    AnyElement, App, AppContext as _, Context, Div, IntoElement, MouseButton, MouseDownEvent,
    ParentElement, Pixels, Point, Render, SharedString, Stateful, Styled, Window, div, prelude::*,
};
use i18n::key;
use model::chat::ChatList;
use model::chats::{ChatDirectory, Unread};
use style::color::{ColorId, ColorRef};
use style::dialogs::CHATS_FILTERS_TABS;
use ui::{color, font, font_height};

use super::Dialogs;
use super::pinned::reordered;
use super::row::{Lit, unread_badge};
use crate::lang::tr;
use crate::peer_menu::send;
use crate::px_of;

/// Between a tab's name and its counter (`st::lineWidth * 5`).
const UNREAD_SKIP: f32 = 5.0;

/// The counter a tab shows, if any, and whether it is grey: all of its
/// unread chats are muted. Muted chats count, as `includeMutedCounterFolders`
/// does by default.
pub(super) fn counter(unread: Unread) -> Option<(SharedString, bool)> {
    if unread.chats <= 0 {
        return None;
    }
    let text = if unread.chats > 999 {
        "99+".to_owned()
    } else {
        unread.chats.to_string()
    };
    Some((text.into(), unread.unmuted_chats == 0))
}

/// The tabs in order: the main list first, then the folders.
// shortcut: "All chats" always leads; TDLib's `main_chat_list_position` (Premium) is ignored until M13.
pub(super) fn tabs(chats: ChatDirectory<'_>) -> Vec<ChatList> {
    std::iter::once(ChatList::Main)
        .chain(chats.folder_ids().map(ChatList::Folder))
        .collect()
}

/// One tab of a [`tab_strip`].
pub(super) struct Tab {
    pub label: SharedString,
    pub counter: Option<(SharedString, bool)>,
    pub is_active: bool,
    /// Whether it can be dragged and dropped onto (`addPinnedInterval`).
    pub is_movable: bool,
}

#[derive(Clone, Copy)]
pub(super) enum TabStrip {
    Folders,
    Suggestions,
}

pub(super) enum TabAction {
    Open(usize),
    Menu(usize, Point<Pixels>),
    Drop { from: usize, to: usize },
}

/// The tab being dragged.
#[derive(Debug, Clone)]
pub(super) struct DraggedTab {
    pub index: usize,
    pub label: SharedString,
}

/// The dragged tab's name following the pointer.
// shortcut: the other tabs do not slide aside as in `ChatsFiltersTabsReorder`; upgrade with the list animations in M8.
pub(super) struct TabGhost(pub SharedString);

impl Render for TabGhost {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let st = &CHATS_FILTERS_TABS;
        let label_font = st.label_style.font;
        div()
            .px(px_of(st.strict_skip) / 2.0)
            .pt(px_of(st.label_top))
            .h(px_of(st.height))
            .whitespace_nowrap()
            .font(font(label_font))
            .text_size(px_of(label_font.size))
            .line_height(font_height(label_font))
            .text_color(color(cx, st.label_fg_active))
            .bg(color(cx, ColorRef::Palette(ColorId::DialogsBg)))
            .child(self.0.clone())
    }
}

/// A row of tabs with the active one underlined.
pub(super) fn tab_strip(
    kind: TabStrip,
    tabs: Vec<Tab>,
    cx: &App,
    on_action: impl Fn(TabAction, &mut Window, &mut App) + Clone + 'static,
) -> AnyElement {
    let id = match kind {
        TabStrip::Folders => "folder-tab",
        TabStrip::Suggestions => "suggestions-tab",
    };
    let sections = tabs.into_iter().enumerate().map(|(index, tab)| {
        let open = on_action.clone();
        section(id, index, tab, cx)
            .on_click(move |_, window, cx| open(TabAction::Open(index), window, cx))
            .when(matches!(kind, TabStrip::Folders), |section| {
                let menu = on_action.clone();
                let drop = on_action.clone();
                section
                    .on_mouse_down(
                        MouseButton::Right,
                        move |event: &MouseDownEvent, window, cx| {
                            menu(TabAction::Menu(index, event.position), window, cx);
                        },
                    )
                    .on_drop(move |dragged: &DraggedTab, window, cx| {
                        drop(
                            TabAction::Drop {
                                from: dragged.index,
                                to: index,
                            },
                            window,
                            cx,
                        );
                    })
            })
    });
    div()
        .id(id)
        .flex()
        .flex_none()
        .px(px_of(CHATS_FILTERS_TABS.padding))
        .overflow_x_scroll()
        .bg(color(cx, ColorRef::Palette(ColorId::DialogsBg)))
        .children(sections)
        .into_any_element()
}

fn section(id: &'static str, index: usize, tab: Tab, cx: &App) -> Stateful<Div> {
    let st = &CHATS_FILTERS_TABS;
    let label_font = st.label_style.font;
    let half_skip = px_of(st.strict_skip) / 2.0;
    let bar_overhang = px_of(st.bar_stroke) / 2.0;
    let fg = if tab.is_active {
        st.label_fg_active
    } else {
        st.label_fg
    };
    let dragged = tab.is_movable.then(|| DraggedTab {
        index,
        label: tab.label.clone(),
    });
    div()
        .id((id, index))
        .relative()
        .flex_none()
        .h(px_of(st.height))
        .px(half_skip)
        .pt(px_of(st.label_top))
        .overflow_hidden()
        .child(
            div()
                .flex()
                .items_start()
                .gap(gpui::px(UNREAD_SKIP))
                .whitespace_nowrap()
                .font(font(label_font))
                .text_size(px_of(label_font.size))
                .line_height(font_height(label_font))
                .text_color(color(cx, fg))
                .child(tab.label)
                .children(
                    tab.counter
                        .map(|(text, is_muted)| unread_badge(text, is_muted, Lit::Normal, cx)),
                ),
        )
        .when(tab.is_active, |tab| {
            tab.child(
                div()
                    .absolute()
                    .left(half_skip - bar_overhang)
                    .right(half_skip - bar_overhang)
                    .top(px_of(st.bar_top))
                    .h(px_of(st.bar_stroke))
                    .rounded(px_of(st.bar_radius))
                    .bg(color(cx, st.bar_fg_active)),
            )
        })
        .when_some(dragged, |tab, dragged| {
            tab.on_drag(dragged, |dragged, _, _, cx| {
                cx.new(|_| TabGhost(dragged.label.clone()))
            })
        })
}

impl Dialogs {
    /// The folder tabs, shown while there are folders, the sidebar is not
    /// shown and the list is not the archive, a search or the search
    /// suggestions.
    pub(super) fn tabs_strip(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let chats = self.store.read(cx).state().chats();
        // shortcut: the narrow list drops the tabs; tdesktop's folder icons sidebar is a later M2 step.
        if !chats.has_folders()
            || self.list == ChatList::Archive
            || self.search.is_some()
            || self.suggestions.is_some()
            || self.narrow
        {
            return None;
        }
        let lists = tabs(chats);
        let shown: Vec<Tab> = lists
            .iter()
            .map(|&list| Tab {
                label: match list {
                    ChatList::Folder(id) => chats
                        .folder(id)
                        .map(|folder| folder.name.text.clone().into())
                        .unwrap_or_default(),
                    ChatList::Main | ChatList::Archive => tr(cx, key::lng_filters_all_short),
                },
                counter: counter(chats.unread(list)),
                is_active: self.list == list,
                is_movable: list != ChatList::Main,
            })
            .collect();
        let dialogs = cx.weak_entity();
        Some(tab_strip(
            TabStrip::Folders,
            shown,
            cx,
            move |action, window, cx| {
                let _ = dialogs.update(cx, |dialogs, cx| match action {
                    TabAction::Open(index) => {
                        if let Some(list) = lists.get(index) {
                            dialogs.open_list(*list, cx);
                        }
                    }
                    TabAction::Menu(index, position) => {
                        if let Some(list) = lists.get(index) {
                            dialogs.show_folder_menu(*list, position, window, cx);
                        }
                    }
                    TabAction::Drop { from, to } => dialogs.drop_tab(from, to, cx),
                });
            },
        ))
    }
}

impl Dialogs {
    /// Moves the folder of tab `from` to where tab `to` is
    /// (`ChatsFiltersTabs` `applyReorder`).
    pub(super) fn drop_tab(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        let chats = self.store.read(cx).state().chats();
        let lists = tabs(chats);
        let (Some(ChatList::Folder(moved)), Some(ChatList::Folder(target))) =
            (lists.get(from), lists.get(to))
        else {
            return;
        };
        let folders: Vec<_> = chats.folder_ids().collect();
        let Some(order) = reordered(&folders, *moved, *target) else {
            return;
        };
        let task = self.store.read(cx).session().reorder_folders(&order);
        send(task, "reorder folders", cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counter_hides_zero_caps_and_greys_all_muted() {
        let unread = |chats, unmuted_chats| Unread {
            chats,
            unmuted_chats,
        };
        assert_eq!(counter(unread(0, 0)), None);
        assert_eq!(counter(unread(3, 1)), Some(("3".into(), false)));
        assert_eq!(counter(unread(2, 0)), Some(("2".into(), true)));
        assert_eq!(counter(unread(1000, 5)), Some(("99+".into(), false)));
    }
}
