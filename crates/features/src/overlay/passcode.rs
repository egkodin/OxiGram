//! Optional local UI lock, independent of the TDLib key in the OS vault.
use crate::account::lock::{Action, Lock, begin, enabled, finish};
use crate::{Layers, lang::tr};
use gpui::{
    App, AppContext as _, Context, Entity, FocusHandle, Focusable, IntoElement, ParentElement,
    Render, SharedString, Styled, WeakEntity, Window, div, px,
};
use i18n::key;
use model::Secret;
use style::{layers::DEFAULT_BOX, widgets::DEFAULT_INPUT_FIELD};
use ui::{BoxFrame, InputEvent, InputField, InputMode, RoundButton};

pub(crate) struct Form {
    action: Action,
    field: Entity<InputField>,
    repeat: Option<Entity<InputField>>,
    layers: Option<WeakEntity<Layers>>,
    error: Option<SharedString>,
}
impl Focusable for Form {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.field.focus_handle(cx)
    }
}

pub(crate) fn configure(layers: &Entity<Layers>, window: &mut Window, cx: &mut App) {
    if !cx.has_global::<Lock>() {
        return;
    }
    let action = if enabled(cx) {
        Action::Remove
    } else {
        Action::Create
    };
    let form = cx.new(|cx| Form::new(action, Some(layers.downgrade()), window, cx));
    layers.update(cx, |layers, cx| layers.show_above(form, window, cx));
}
pub(crate) fn unlock_form(window: &mut Window, cx: &mut App) -> Entity<Form> {
    let form = cx.new(|cx| Form::new(Action::Unlock, None, window, cx));
    window.focus(&form.focus_handle(cx), cx);
    form
}

impl Form {
    fn new(
        action: Action,
        layers: Option<WeakEntity<Layers>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut input = |placeholder| {
            cx.new(|cx| {
                InputField::new(&DEFAULT_INPUT_FIELD, tr(cx, placeholder), window, cx)
                    .with_mode(InputMode::Password)
            })
        };
        let field = input(if action == Action::Create {
            key::lng_passcode_enter_new
        } else {
            key::lng_passcode_enter
        });
        let repeat = (action == Action::Create).then(|| input(key::lng_passcode_confirm_new));
        for entry in std::iter::once(&field).chain(repeat.iter()) {
            cx.subscribe_in(entry, window, |this, _, event, window, cx| {
                if matches!(event, InputEvent::Submitted) {
                    this.submit(window, cx);
                }
            })
            .detach();
        }
        Self {
            action,
            field,
            repeat,
            layers,
            error: None,
        }
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let password = Secret::new(self.field.read(cx).text());
        if let Some(confirm) = &self.repeat {
            if password.expose().chars().count() < 8 {
                self.error = Some(tr(cx, key::lng_passcode_strength_advice_short));
                cx.notify();
                return;
            }
            if confirm.read(cx).text() != password.expose() {
                self.error = Some(tr(cx, key::lng_passcode_differ));
                cx.notify();
                return;
            }
        }
        let action = self.action;
        let Some(check) = begin(action, password, cx) else {
            return;
        };
        let form = cx.weak_entity();
        let handle = window.window_handle();
        cx.spawn(async move |_, cx| {
            let result = check.await;
            cx.update(|cx| {
                finish(
                    action,
                    matches!(result, Ok(true)),
                    form.upgrade().is_some(),
                    cx,
                )
            });
            let _ = handle.update(cx, |_, window, cx| {
                let _ = form.update(cx, |this, cx| {
                    match result {
                        Ok(true) => {
                            if let Some(layers) = this.layers.as_ref().and_then(WeakEntity::upgrade)
                            {
                                layers.update(cx, |layers, cx| layers.close(window, cx));
                            }
                        }
                        Ok(false) => this.error = Some(tr(cx, key::lng_passcode_wrong)),
                        Err(_) => {
                            this.error = Some("Cannot read or save the local passcode.".into())
                        }
                    }
                    cx.notify();
                });
            });
        })
        .detach();
    }
}
impl Render for Form {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (title, button) = match self.action {
            Action::Create => (
                key::lng_passcode_create_title,
                key::lng_passcode_create_button,
            ),
            Action::Remove => (key::lng_passcode_remove, key::lng_passcode_remove_button),
            Action::Unlock => (key::lng_passcode_check_title, key::lng_passcode_submit),
        };
        let fields = div()
            .flex()
            .flex_col()
            .p(px(20.))
            .gap(px(10.))
            .child(self.field.clone())
            .children(self.repeat.clone())
            .children(self.error.clone());
        let form = cx.entity();
        BoxFrame::new("local-lock", &DEFAULT_BOX)
            .title(tr(cx, title))
            .row(fields)
            .button(
                RoundButton::new("lock-submit", &DEFAULT_BOX.button, tr(cx, button)).on_click(
                    move |_, window, cx| form.update(cx, |this, cx| this.submit(window, cx)),
                ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::account::lock;

    #[gpui::test]
    fn keyboard_submission_enables_then_unlocks_the_profile(cx: &mut gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lock");
        cx.update(|cx| {
            ui::init(cx).unwrap();
            crate::init(cx);
            lock::init(path.clone(), cx);
        });
        let (form, window) =
            cx.add_window_view(|window, cx| Form::new(Action::Create, None, window, cx));
        window.update(|window, cx| window.focus(&form.focus_handle(cx), cx));
        window.simulate_input("test-only");
        window.update(|window, cx| {
            window.focus(&form.read(cx).repeat.as_ref().unwrap().focus_handle(cx), cx)
        });
        window.simulate_input("test-only");
        window.simulate_keystrokes("enter");
        assert!(path.exists());
        window.update(|window, cx| {
            assert!(lock::enabled(cx));
            lock::lock(cx);
            window.remove_window();
        });
        let (form, window) =
            cx.add_window_view(|window, cx| Form::new(Action::Unlock, None, window, cx));
        window.update(|window, cx| window.focus(&form.focus_handle(cx), cx));
        window.simulate_input("test-only");
        window.simulate_keystrokes("enter");
        window.update(|_, cx| assert!(!lock::locked(cx)));
    }
}
