//! oxigram's screens. Each follows a Telegram Desktop screen and reads the
//! model through the [`Store`]; none of them sees a TDLib type.

mod account;
pub use account::{accounts, store};
mod chat_list;
pub mod settings;
pub(crate) use chat_list::{contacts_box, dialogs, recipients_box};
mod overlay;
pub use overlay::{boxes, layers, toast};
pub(crate) use overlay::{connecting, launch, payments, peer_list, peer_menu};
mod playback;
pub(crate) use playback::{player, speed};
mod media_support;
pub(crate) use media_support::{playback_preferences, power_saving, streaming};
mod screens;
pub(crate) use screens::{call_history, downloads, info, links};
mod presentation;
pub use presentation::lang;
pub(crate) use presentation::{
    currency, file_sizes, hashtags, lottie, message_presentation, ranked, status,
};
mod window;
pub use window::title_bar;
pub(crate) use window::{create_chat, main_menu, main_view, presence, root};
mod columns;
mod history;
mod intro;
mod settings_screen;
mod swipe;

/// What the app calls itself in its title bar and menu footer.
pub const APP_NAME: &str = "OxiGram";

use gpui::{App, Pixels, px};

pub use accounts::{AccountId, Accounts};
pub use history::{preset_message_abilities, preset_voice_samples};
pub use lang::Lang;
pub use layers::Layers;
pub use lottie::{Stats as LottieStats, stats as lottie_stats};
pub use root::Root;
pub use settings_screen::preset_premium_offer;
pub use store::{Store, StoreEvent};

gpui::actions!(
    oxigram,
    [
        /// Quits as the Quit item does, then starts oxigram again (`Core::Restart`).
        RestartApp
    ]
);

/// Installs the screens' globals and key bindings. Call after `ui::init`.
pub fn init(cx: &mut App) {
    cx.set_global(Lang::default());
    history::init_picture_cache(cx);
    layers::bind_keys(cx);
    boxes::bind_keys(cx);
    history::bind_keys(cx);
    intro::bind_keys(cx);
    main_view::bind_keys(cx);
}

/// Releases render history after the last window and its GPU atlas are gone.
/// Account state, network connections and active audio are not render caches.
pub fn release_closed_window_caches(cx: &mut App) {
    if cx.windows().is_empty() {
        history::release_window_caches(cx);
        lottie::release_window_cache(cx);
        ui::release_window_caches(cx);
    }
}

/// A style length in window pixels.
pub(crate) fn px_of(value: style::geometry::Px) -> Pixels {
    #[expect(clippy::cast_precision_loss, reason = "style sizes are small")]
    px(value.0 as f32)
}

/// Focuses a focusable view.
pub(crate) fn focus<V: gpui::Focusable>(
    view: &gpui::Entity<V>,
    window: &mut gpui::Window,
    cx: &mut App,
) {
    let handle = view.read(cx).focus_handle(cx);
    handle.focus(window, cx);
}
