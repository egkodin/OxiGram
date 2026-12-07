//! Native calls are run off the UI thread, in the same order as TDLib updates.

use super::Banner;

#[cfg(target_os = "linux")]
mod sys {
    use super::Banner;

    pub(super) struct Backend;

    impl Backend {
        pub(super) fn new() -> Option<Self> {
            Some(Self)
        }

        pub(super) fn show(
            &mut self,
            _id: u64,
            banner: Banner,
        ) -> Option<notify_rust::NotificationHandle> {
            let mut notification = notify_rust::Notification::new();
            notification
                .appname("OxiGram")
                .summary(&banner.title)
                .body(&super::xml_text(&banner.body))
                .icon("oxigram")
                .hint(notify_rust::Hint::SuppressSound(banner.silent));
            notification.show().ok()
        }

        pub(super) fn close(&mut self, handle: notify_rust::NotificationHandle) {
            handle.close();
        }
    }
}

#[cfg(target_os = "macos")]
mod sys {
    use std::sync::mpsc;
    use std::time::Duration;

    use block2::RcBlock;
    use objc2::rc::{Retained, autoreleasepool};
    use objc2::runtime::Bool;
    use objc2_foundation::{NSArray, NSBundle, NSError, NSString};
    use objc2_user_notifications::{
        UNAuthorizationOptions, UNMutableNotificationContent, UNNotificationRequest,
        UNNotificationSound, UNUserNotificationCenter,
    };

    use super::Banner;

    pub(super) struct Backend(Retained<UNUserNotificationCenter>);

    impl Backend {
        pub(super) fn new() -> Option<Self> {
            autoreleasepool(|_| {
                // UserNotifications requires a real .app bundle.
                NSBundle::mainBundle().bundleIdentifier()?;
                let center = UNUserNotificationCenter::currentNotificationCenter();
                center.removeAllPendingNotificationRequests();
                center.removeAllDeliveredNotifications();
                center.requestAuthorizationWithOptions_completionHandler(
                    UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound,
                    &RcBlock::new(|_: Bool, _: *mut NSError| {}),
                );
                Some(Self(center))
            })
        }

        pub(super) fn show(&mut self, id: u64, banner: Banner) -> Option<String> {
            autoreleasepool(|_| {
                let key = format!("oxigram-{id}");
                let identifier = NSString::from_str(&key);
                let content = UNMutableNotificationContent::new();
                content.setTitle(&NSString::from_str(&banner.title));
                content.setBody(&NSString::from_str(&banner.body));
                if !banner.silent {
                    content.setSound(Some(&UNNotificationSound::defaultSound()));
                }
                let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
                    &identifier,
                    &content,
                    None,
                );
                let (send, received) = mpsc::sync_channel(1);
                let done = RcBlock::new(move |error: *mut NSError| {
                    let _ = send.try_send(error.is_null());
                });
                self.0
                    .addNotificationRequest_withCompletionHandler(&request, Some(&done));
                // Wait for submission before processing the next removal.
                // Keep the ID on timeout too, so both pending and delivered
                // requests can still be removed by the read event.
                (received.recv_timeout(Duration::from_secs(2)) != Ok(false)).then_some(key)
            })
        }

        pub(super) fn close(&mut self, handle: String) {
            autoreleasepool(|_| {
                let id = NSString::from_str(&handle);
                let ids = NSArray::from_slice(&[&*id]);
                self.0
                    .removePendingNotificationRequestsWithIdentifiers(&ids);
                self.0.removeDeliveredNotificationsWithIdentifiers(&ids);
            });
        }
    }
}

#[cfg(target_os = "windows")]
mod sys {
    use windows::Data::Xml::Dom::XmlDocument;
    use windows::UI::Notifications::{ToastNotification, ToastNotificationManager, ToastNotifier};
    use windows::core::HSTRING;

    use super::Banner;

    const APP_ID: &str = "OxiGram.Desktop";
    const GROUP: &str = "OxiGram";

    pub(super) struct Backend(ToastNotifier);

    impl Backend {
        pub(super) fn new() -> Option<Self> {
            // Register a display identity for the unpackaged executable.
            windows_registry::CURRENT_USER
                .create(format!("Software\\Classes\\AppUserModelId\\{APP_ID}"))
                .ok()?
                .set_string("DisplayName", "OxiGram")
                .ok()?;
            let id = HSTRING::from(APP_ID);
            let backend = ToastNotificationManager::CreateToastNotifierWithId(&id).ok()?;
            if let Ok(history) = ToastNotificationManager::History() {
                let _ = history.ClearWithId(&id);
            }
            Some(Self(backend))
        }

        pub(super) fn show(
            &mut self,
            id: u64,
            banner: Banner,
        ) -> Option<(HSTRING, ToastNotification)> {
            let title = super::xml_text(&banner.title);
            let body = super::xml_text(&banner.body);
            let sound = if banner.silent {
                r#"<audio silent="true"/>"#
            } else {
                ""
            };
            let document = XmlDocument::new().ok()?;
            document.LoadXml(&HSTRING::from(format!(
                r#"<toast><visual><binding template="ToastGeneric"><text>{title}</text><text>{body}</text></binding></visual>{sound}</toast>"#,
            ))).ok()?;
            let toast = ToastNotification::CreateToastNotification(&document).ok()?;
            let tag = HSTRING::from(format!("{id:x}"));
            toast.SetTag(&tag).ok()?;
            toast.SetGroup(&HSTRING::from(GROUP)).ok()?;
            self.0.Show(&toast).ok()?;
            Some((tag, toast))
        }

        pub(super) fn close(&mut self, handle: (HSTRING, ToastNotification)) {
            let (tag, toast) = handle;
            let _ = self.0.Hide(&toast);
            if let Ok(history) = ToastNotificationManager::History() {
                let _ = history.RemoveGroupedTagWithId(
                    &tag,
                    &HSTRING::from(GROUP),
                    &HSTRING::from(APP_ID),
                );
            }
        }
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
mod sys {
    use super::Banner;

    pub(super) struct Backend;

    impl Backend {
        pub(super) fn new() -> Option<Self> {
            None
        }
        pub(super) fn show(&mut self, _: u64, _: Banner) -> Option<()> {
            None
        }
        pub(super) fn close(&mut self, _: ()) {}
    }
}

pub(super) struct Backend(sys::Backend);

impl Backend {
    pub(super) fn new() -> Option<Self> {
        sys::Backend::new().map(Self)
    }

    pub(super) fn show(&mut self, id: u64, banner: Banner) -> Option<Handle> {
        self.0.show(id, banner).map(Handle)
    }

    pub(super) fn close(&mut self, handle: Handle) {
        self.0.close(handle.0);
    }
}

pub(super) struct Handle(NativeHandle);

#[cfg(target_os = "linux")]
type NativeHandle = notify_rust::NotificationHandle;
#[cfg(target_os = "macos")]
type NativeHandle = String;
#[cfg(target_os = "windows")]
type NativeHandle = (
    windows::core::HSTRING,
    windows::UI::Notifications::ToastNotification,
);
#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
type NativeHandle = ();

#[cfg(any(target_os = "linux", target_os = "windows"))]
fn xml_text(value: &str) -> String {
    let mut escaped = String::new();
    for ch in value.chars() {
        match ch {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '\t' | '\r' | '\n' => escaped.push(ch),
            ch if !ch.is_control() && !matches!(ch, '\u{fffe}' | '\u{ffff}') => escaped.push(ch),
            _ => {}
        }
    }
    escaped
}
