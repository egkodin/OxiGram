//! The folder tabs' context menu.

use std::rc::Rc;

use gpui::{App, Context, Pixels, Point, Window};
use i18n::key;
use model::FolderId;
use model::chat::ChatList;
use style::menu_icons::MENU_ICON_DELETE_ATTENTION;
use ui::{MenuTone, PopupMenu};

use super::Dialogs;
use crate::boxes::{self, Callback};
use crate::lang::tr;
use crate::peer_menu::send;

impl Dialogs {
    /// The menu of the tab showing `list`.
    // shortcut: no Edit folder / Edit folders items until folder settings exist (M6).
    pub(super) fn show_folder_menu(
        &mut self,
        list: ChatList,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_menu(position, window, cx, move |this, menu, cx| {
            crate::peer_menu::add_mark_read(menu, &this.store, &this.layers, list, cx);
            if let ChatList::Folder(folder) = list {
                this.add_remove_folder(menu, folder, cx);
            }
        });
    }

    fn add_remove_folder(&self, menu: &mut PopupMenu, folder: FolderId, cx: &App) {
        let has_links = self
            .store
            .read(cx)
            .state()
            .chats()
            .folder(folder)
            .is_some_and(|known| known.has_my_invite_links);
        let (text, button) = if has_links {
            (key::lng_filters_delete_sure, key::lng_box_delete)
        } else {
            (key::lng_filters_remove_sure, key::lng_filters_remove_yes)
        };
        let session = self.store.read(cx).session().clone();
        let layers = self.layers.clone();
        menu.action(
            tr(cx, key::lng_filters_context_remove),
            MENU_ICON_DELETE_ATTENTION,
            MenuTone::Attention,
            move |window, cx| {
                let session = session.clone();
                let remove: Callback = Rc::new(move |_, cx| {
                    send(session.delete_folder(folder), "remove folder", cx);
                });
                boxes::confirm_attention(
                    &layers,
                    tr(cx, text).to_string(),
                    tr(cx, button),
                    remove,
                    window,
                    cx,
                );
            },
        );
    }
}
