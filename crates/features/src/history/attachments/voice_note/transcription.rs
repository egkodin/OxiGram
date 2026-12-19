//! Voice and video note transcription controls. Only an explicit request uses TDLib.
use std::collections::HashSet;
use std::rc::Rc;

use gpui::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement as _, MouseButton,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, div,
};
use i18n::key;
use model::message::{Content, Message, SpeechError, Transcript};
use model::{ChatId, ClientId, MessageId, Session};
use style::chat::{HISTORY_TRANSCRIBE_RADIUS, HISTORY_TRANSCRIBE_SIZE};
use style::chat_style as icons;
use style::color::ColorRef;

use crate::history::{HistoryView, OnClick};
use crate::lang::{tr, tr_with};
use crate::px_of;
use crate::store::spawn;

type RequestKey = (ClientId, ChatId, MessageId);

#[derive(Default)]
pub(in crate::history) struct State {
    collapsed: HashSet<RequestKey>,
    requesting: HashSet<RequestKey>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Action {
    Request,
    Wait,
    Expand,
    Collapse,
}

impl State {
    fn action(&self, id: RequestKey, transcript: Option<&Transcript>) -> Action {
        if matches!(transcript, Some(Transcript::Pending(_))) {
            Action::Wait
        } else if transcript.is_none_or(Transcript::can_retry) {
            if self.requesting.contains(&id) {
                Action::Wait
            } else {
                Action::Request
            }
        } else if self.collapsed.contains(&id) {
            Action::Expand
        } else {
            Action::Collapse
        }
    }
}

pub(in crate::history) struct Button {
    action: Action,
    click: OnClick,
}

impl Button {
    pub(in crate::history) fn collapsed(&self) -> bool {
        self.action == Action::Expand
    }

    pub(in crate::history) fn element(self, id: u64, accent: ColorRef, cx: &App) -> AnyElement {
        let tint = ui::color(cx, accent);
        let glyph = match self.action {
            Action::Wait => div().text_color(tint).child("…").into_any_element(),
            Action::Collapse => ui::icon(icons::HISTORY_TRANSCRIBE_IN_HIDE)
                .color(accent)
                .into_any_element(),
            Action::Request | Action::Expand => ui::icon(icons::HISTORY_TRANSCRIBE_IN_ICON)
                .color(accent)
                .into_any_element(),
        };
        div()
            .id(("voice-transcription", id))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .w(px_of(HISTORY_TRANSCRIBE_SIZE.width))
            .h(px_of(HISTORY_TRANSCRIBE_SIZE.height))
            .rounded(px_of(HISTORY_TRANSCRIBE_RADIUS))
            .bg(tint.opacity(0.12))
            .hover(move |style| style.bg(tint.opacity(0.22)))
            .cursor_pointer()
            .child(glyph)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(move |event, window, cx| {
                cx.stop_propagation();
                (self.click)(event, window, cx);
            })
            .into_any_element()
    }
}

pub(in crate::history) fn eligible(message: &Message) -> bool {
    matches!(
        message.content,
        Content::Voice { .. } | Content::VideoNote { .. }
    ) && message.sending.is_none()
        && message.schedule.is_none()
        && message.self_destruct.is_none()
}

impl HistoryView {
    pub(in crate::history) fn transcription_button(
        &self,
        message: &Message,
        cx: &Context<Self>,
    ) -> Option<Button> {
        if !eligible(message) {
            return None;
        }
        let id = message.id;
        let key = (self.store.read(cx).session().client_id(), self.chat, id);
        let action = self
            .transcriptions
            .action(key, message.content.transcript());
        let weak = cx.weak_entity();
        Some(Button {
            action,
            click: Rc::new(move |_, _, cx| {
                let _ = weak.update(cx, |this, cx| match action {
                    Action::Request => this.transcribe(id, cx),
                    Action::Wait => (),
                    Action::Collapse | Action::Expand => {
                        if action == Action::Collapse {
                            this.transcriptions.collapsed.insert(key);
                        } else {
                            this.transcriptions.collapsed.remove(&key);
                        }
                        if let Some(index) = this.shown.iter().position(|message| message.id == id)
                        {
                            this.list.remeasure_items(index..index + 1);
                        }
                        cx.notify();
                    }
                });
            }),
        })
    }

    pub(in crate::history) fn transcribe(&mut self, id: MessageId, cx: &mut Context<Self>) {
        let session = self.store.read(cx).session().clone();
        let chat = self.chat;
        let client = session.client_id();
        let key = (client, chat, id);
        if !self.transcriptions.requesting.insert(key) {
            return;
        }
        cx.notify();
        let executor = cx.background_executor().clone();
        let request = spawn(
            async move {
                let first = recognize(&session, chat, id).await;
                if needs_retry(&first) {
                    executor.timer(std::time::Duration::from_secs(2)).await;
                    recognize(&session, chat, id).await
                } else {
                    first
                }
            },
            cx,
        );
        cx.spawn(async move |this, cx| {
            let result = request.await;
            let _ = this.update(cx, |this, cx| {
                this.transcriptions.requesting.remove(&key);
                if this.chat != chat || this.store.read(cx).session().client_id() != client {
                    return;
                }
                cx.notify();
                let Some(current) = this
                    .store
                    .read(cx)
                    .state()
                    .history(this.key())
                    .and_then(|history| history.message(id))
                else {
                    return;
                };
                if !eligible(current)
                    || matches!(
                        current.content.transcript(),
                        Some(Transcript::Ready(_) | Transcript::Empty)
                    )
                {
                    return;
                }
                let transcript = match result {
                    Ok(Some(transcript)) => transcript,
                    Ok(None) => return,
                    Err(reason) => Transcript::Failed(reason),
                };
                if let Some(content) = current.content.with_completed_transcript(transcript) {
                    this.store.update(cx, |store, cx| {
                        store.apply(
                            model::Event::Chats(model::chats::Change::MessageContent {
                                chat,
                                message: id,
                                content: Box::new(content),
                            }),
                            cx,
                        );
                    });
                }
            });
        })
        .detach();
    }
}

// TDLib can resolve recognizeSpeech with ok even when the message contains an error.
async fn recognize(
    session: &Session,
    chat: ChatId,
    id: MessageId,
) -> Result<Option<Transcript>, SpeechError> {
    let ability = session.message_abilities(chat, id).await?;
    if ability.can_recognize_speech {
        session.recognize_speech(chat, id).await?;
    }
    // A failed local refresh must not resubmit a successful recognition.
    let Ok(fresh) = session.message(chat, id).await else {
        return if ability.can_recognize_speech {
            Ok(None)
        } else {
            Err(SpeechError::Unavailable)
        };
    };
    match fresh.content.transcript() {
        Some(text @ (Transcript::Ready(_) | Transcript::Empty | Transcript::Failed(_))) => {
            Ok(Some(text.clone()))
        }
        _ if !ability.can_recognize_speech => Err(SpeechError::Unavailable),
        other => Ok(other.cloned()),
    }
}

fn needs_retry(result: &Result<Option<Transcript>, SpeechError>) -> bool {
    matches!(
        result,
        Err(SpeechError::Temporary) | Ok(Some(Transcript::Failed(SpeechError::Temporary)))
    )
}

pub(in crate::history) fn error_text(reason: SpeechError, cx: &App) -> String {
    let label = match reason {
        SpeechError::TooLong => key::lng_audio_transcribe_long,
        SpeechError::Premium => key::oxigram_speech_premium,
        SpeechError::RateLimited => key::lng_flood_error,
        SpeechError::Unavailable => key::oxigram_speech_unavailable,
        SpeechError::Temporary => key::oxigram_speech_busy,
        SpeechError::Other(code) => {
            return tr_with(
                cx,
                key::oxigram_speech_error,
                &[("code", &code.to_string())],
            );
        }
    };
    tr(cx, label).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_temporary_failures_are_retried() {
        assert!(needs_retry(&Err(SpeechError::Temporary)));
        assert!(needs_retry(&Ok(Some(Transcript::Failed(
            SpeechError::Temporary
        )))));
        for error in [
            SpeechError::RateLimited,
            SpeechError::Premium,
            SpeechError::Unavailable,
            SpeechError::TooLong,
            SpeechError::Other(400),
        ] {
            assert!(!needs_retry(&Err(error)));
            assert!(!needs_retry(&Ok(Some(Transcript::Failed(error)))));
        }
        assert!(!needs_retry(&Ok(Some(Transcript::Empty))));
        assert!(!needs_retry(&Ok(Some(Transcript::Pending(String::new())))));
    }

    #[test]
    fn showing_a_saved_transcript_does_not_request_it_again() {
        let mut state = State::default();
        let id = (ClientId(1), ChatId(1), MessageId(1));
        let text = Transcript::Ready("Example".into());
        assert_eq!(state.action(id, Some(&text)), Action::Collapse);
        state.collapsed.insert(id);
        assert_eq!(state.action(id, Some(&text)), Action::Expand);
        assert_eq!(
            state.action((id.0, id.1, MessageId(2)), Some(&text)),
            Action::Collapse
        );
    }

    #[test]
    fn pending_requests_cannot_be_submitted_twice_and_errors_can_retry() {
        let mut state = State::default();
        let id = (ClientId(1), ChatId(1), MessageId(1));
        assert_eq!(state.action(id, None), Action::Request);
        state.requesting.insert(id);
        assert_eq!(state.action(id, None), Action::Wait);
        assert_eq!(
            state.action((ClientId(2), id.1, id.2), None),
            Action::Request
        );
        state.requesting.remove(&id);
        assert_eq!(
            state.action(id, Some(&Transcript::Pending(String::new()))),
            Action::Wait
        );
        assert_eq!(
            state.action(id, Some(&Transcript::Failed(SpeechError::Temporary))),
            Action::Request
        );
    }
}
