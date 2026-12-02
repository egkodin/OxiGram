//! Navigation and shared services made available to a settings page.

use std::rc::Rc;

use gpui::{App, Entity, Window};
use i18n::{Key, key};
use model::ChatId;

use crate::boxes::Callback;
use crate::dialogs::OpenDownloads;
use crate::links::Targets;
use crate::{Layers, Store};

/// The pages of Settings (`Settings::Type`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum PageId {
    Main,
    Information,
    Notifications,
    Privacy,
    Blocked,
    Sessions,
    Websites,
    GlobalTtl,
    Chat,
    Folders,
    Advanced,
    Storage,
    Calls,
    Premium,
    Credits,
    Business,
    Oxigram,
}

impl PageId {
    pub(super) fn title(self) -> Key {
        match self {
            Self::Main => key::lng_menu_settings,
            Self::Information => key::lng_settings_section_info,
            Self::Notifications => key::lng_settings_section_notify,
            Self::Privacy => key::lng_settings_section_privacy,
            Self::Blocked => key::lng_settings_blocked_users,
            Self::Sessions => key::lng_settings_sessions_title,
            Self::Websites => key::lng_settings_connected_title,
            Self::GlobalTtl => key::lng_settings_ttl_title,
            Self::Chat => key::lng_settings_section_chat_settings,
            Self::Folders => key::lng_filters_title,
            Self::Advanced => key::lng_settings_advanced,
            Self::Storage => key::lng_local_storage_title,
            Self::Calls => key::lng_settings_section_devices,
            Self::Premium | Self::Business => key::lng_premium_summary_title,
            Self::Credits => key::lng_credits_summary_title,
            Self::Oxigram => key::oxigram_settings_title,
        }
    }

    pub(super) fn parent(self) -> Option<Self> {
        match self {
            Self::Main => None,
            Self::Blocked | Self::Sessions | Self::Websites | Self::GlobalTtl => {
                Some(Self::Privacy)
            }
            Self::Storage => Some(Self::Advanced),
            _ => Some(Self::Main),
        }
    }

    /// How many pages lie above it (`CalculateDepth`).
    pub(super) fn depth(self) -> usize {
        self.parent().map_or(0, |parent| parent.depth() + 1)
    }
}

type OpenPage = Rc<dyn Fn(PageId, &mut Window, &mut App)>;

/// A page can request navigation without owning the layer or its view stack.
#[derive(Clone)]
pub(crate) struct Env {
    targets: Targets,
    pub on_logout: Callback,
    open_page: OpenPage,
}

impl Env {
    pub(super) fn new(
        targets: Targets,
        on_logout: Callback,
        open_page: impl Fn(PageId, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            targets,
            on_logout,
            open_page: Rc::new(open_page),
        }
    }

    pub(super) fn store(&self) -> &Entity<Store> {
        &self.targets.store
    }

    pub(super) fn layers(&self) -> &Entity<Layers> {
        &self.targets.layers
    }

    pub(super) fn open_profile(&self, chat: ChatId, window: &mut Window, cx: &mut App) {
        crate::info::show_above(self.targets.clone(), chat, window, cx);
    }

    pub(super) fn open_downloads(&self, window: &mut Window, cx: &mut App) {
        self.layers()
            .update(cx, |layers, cx| layers.close_all(window, cx));
        self.targets
            .dialogs
            .update(cx, |_, cx| cx.emit(OpenDownloads));
    }

    pub(super) fn open_chat(&self, chat: ChatId, window: &mut Window, cx: &mut App) {
        self.layers()
            .update(cx, |layers, cx| layers.close_all(window, cx));
        self.targets
            .dialogs
            .update(cx, |dialogs, cx| dialogs.select(chat, cx));
    }

    pub(crate) fn open(&self, page: PageId, window: &mut Window, cx: &mut App) {
        (self.open_page)(page, window, cx);
    }
}
