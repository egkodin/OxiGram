//! Poll commands and the corresponding context menu entries.

use std::rc::Rc;

use gpui::{Context, Window};
use i18n::key;
use model::MessageId;
use model::message::{Content, Message};
use model::message_actions::Abilities;
use model::poll::PollKind;

use crate::boxes::{self, ConfirmArgs};
use crate::history::HistoryView;
use crate::lang::tr;
use crate::peer_menu::send;

use super::Item;

impl HistoryView {
    /// Votes for `options`; none takes the vote back.
    pub(in crate::history) fn send_votes(
        &self,
        id: MessageId,
        options: Vec<i32>,
        cx: &mut Context<Self>,
    ) {
        let session = self.store.read(cx).session().clone();
        send(
            session.set_poll_answer(self.chat, id, options),
            "poll vote",
            cx,
        );
    }

    /// "If you stop this poll now...", then the poll closes for everyone.
    pub(in crate::history) fn confirm_stop_poll(
        &self,
        id: MessageId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut args = ConfirmArgs::new(ui::Markup::plain(
            tr(cx, key::lng_polls_stop_warning).to_string(),
        ));
        args.confirm_text = Some(tr(cx, key::lng_polls_stop_sure));
        args.cancel_text = Some(tr(cx, key::lng_cancel));
        let weak = cx.weak_entity();
        args.confirmed = Some(Rc::new(move |_, cx| {
            let _ = weak.update(cx, |this, cx| {
                let session = this.store.read(cx).session().clone();
                send(session.stop_poll(this.chat, id), "stop poll", cx);
            });
        }));
        boxes::confirm(&self.layers, args, window, cx);
    }
}

/// Retract vote and Stop poll (`AddPollActions`).
pub(in crate::history) fn items(message: &Message, abilities: &[Abilities]) -> Vec<Item> {
    let Content::Poll(poll) = &message.content else {
        return Vec::new();
    };
    if poll.is_closed {
        return Vec::new();
    }
    let is_quiz = matches!(poll.kind, PollKind::Quiz { .. });
    let retract =
        (poll.is_voted() && !is_quiz && poll.allows_revoting).then_some(Item::RetractVote);
    // TDLib lets the poll stop where the message can be edited.
    let can_stop = message.is_outgoing && abilities.iter().all(|a| a.can_be_edited);
    let stop = (can_stop && !abilities.is_empty()).then_some(Item::StopPoll);
    retract.into_iter().chain(stop).collect()
}

#[cfg(test)]
mod tests {
    use model::message::Sender;
    use model::poll::Poll;
    use model::{ChatId, UserId};

    use crate::history::poll::tests::{poll, quiz};

    use super::*;

    #[test]
    fn menu_offers_retract_for_a_voted_poll_and_stop_to_its_author() {
        let message = |poll: Poll, is_outgoing: bool| Message {
            is_outgoing,
            ..Message::new(
                MessageId(1),
                ChatId(1),
                Sender::User(UserId(1)),
                Content::Poll(Box::new(poll)),
            )
        };
        let editable = [Abilities {
            can_be_edited: true,
            ..Abilities::default()
        }];
        let voted = message(poll(PollKind::Regular, 1), true);
        assert_eq!(
            items(&voted, &editable),
            [Item::RetractVote, Item::StopPoll]
        );
        assert_eq!(items(&voted, &[]), [Item::RetractVote]);
        // A quiz answer is final.
        assert!(items(&message(poll(quiz(), 1), false), &editable).is_empty());
    }
}
