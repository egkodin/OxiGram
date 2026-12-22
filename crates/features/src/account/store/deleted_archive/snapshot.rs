//! Serializable copies of message content for the local deleted-message
//! archive. Media files and formatting entities are not kept; captions,
//! metadata and text are.

use i18n::{Strings, key};
use model::UserId;
use model::chats::ChatDirectory;
use model::checklist::Checklist;
use model::message::{Content, Expired, Service};
use model::poll::{Poll, PollKind};
use serde::{Deserialize, Serialize};

use crate::file_sizes::duration_text;
use crate::lang::format_phone;
use crate::lang::{call_length, names, ttl};
use crate::message_presentation::service::user_name;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(super) enum Snapshot {
    Text {
        text: String,
    },
    Photo {
        caption: String,
    },
    Video {
        caption: String,
        duration: i32,
    },
    Animation {
        caption: String,
        duration: i32,
    },
    Document {
        name: String,
        caption: String,
    },
    Audio {
        name: String,
        duration: i32,
        caption: String,
    },
    Voice {
        caption: String,
        duration: i32,
    },
    VideoNote {
        duration: i32,
    },
    Sticker {
        emoji: String,
    },
    Emoji {
        emoji: String,
    },
    Contact {
        name: String,
        phone: String,
        user: Option<i64>,
    },
    Location {
        latitude: String,
        longitude: String,
    },
    LiveLocation {
        latitude: String,
        longitude: String,
    },
    Venue {
        latitude: String,
        longitude: String,
        title: String,
        address: String,
    },
    Poll {
        poll: PollSnapshot,
    },
    Checklist {
        checklist: ChecklistSnapshot,
    },
    Game {
        title: String,
    },
    Invoice {
        title: String,
    },
    Story,
    Call {
        is_video: bool,
        is_group: bool,
        is_missed: bool,
        duration: i32,
    },
    Service {
        service: ServiceSnapshot,
    },
    Unsupported,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct PollSnapshot {
    pub(super) id: i64,
    pub(super) question: String,
    pub(super) options: Vec<PollOptionSnapshot>,
    pub(super) total_voters: i32,
    pub(super) is_anonymous: bool,
    pub(super) allows_multiple_answers: bool,
    pub(super) is_closed: bool,
    pub(super) kind: PollKindSnapshot,
}

impl PollSnapshot {
    fn shows_results(&self) -> bool {
        self.is_closed || self.options.iter().any(|option| option.is_chosen)
    }

    fn bytes(&self) -> usize {
        self.question.len()
            + self
                .options
                .iter()
                .map(|option| option.text.len() + 16)
                .sum::<usize>()
            + match &self.kind {
                PollKindSnapshot::Regular => 0,
                PollKindSnapshot::Quiz { explanation } => explanation.len(),
            }
    }

    fn describe(&self, strings: &Strings) -> String {
        let is_quiz = matches!(self.kind, PollKindSnapshot::Quiz { .. });
        let subtitle = match (self.is_closed, is_quiz, self.is_anonymous) {
            (true, ..) => key::lng_polls_closed,
            (false, true, true) => key::lng_polls_anonymous_quiz,
            (false, true, false) => key::lng_polls_public_quiz,
            (false, false, true) => key::lng_polls_anonymous,
            (false, false, false) => key::lng_polls_public,
        };
        let shows_results = self.shows_results();
        let mut lines = vec![self.question.clone(), strings.text(subtitle).to_owned()];
        for option in &self.options {
            let mark = if shows_results && (option.is_chosen || option.is_correct) {
                "✓"
            } else {
                "•"
            };
            let mut line = format!("{mark} {}", option.text);
            if shows_results {
                let voters = i64::from(option.voters);
                let votes = i18n::fill(
                    strings.plural(key::lng_polls_votes_count, voters),
                    &[("count", &voters.to_string())],
                );
                line.push_str(&format!(" — {}% ({votes})", option.percentage));
            }
            lines.push(line);
        }
        let total = if self.total_voters == 0 {
            strings
                .text(if is_quiz {
                    key::lng_polls_answers_none
                } else {
                    key::lng_polls_votes_none
                })
                .to_owned()
        } else {
            let count = i64::from(self.total_voters);
            i18n::fill(
                strings.plural(
                    if is_quiz {
                        key::lng_polls_answers_count
                    } else {
                        key::lng_polls_votes_count
                    },
                    count,
                ),
                &[("count", &count.to_string())],
            )
        };
        lines.push(total);
        if let PollKindSnapshot::Quiz { explanation } = &self.kind
            && !explanation.is_empty()
        {
            lines.push(format!(
                "{}: {explanation}",
                strings.text(key::lng_polls_solution_title)
            ));
        }
        lines.join("\n")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct PollOptionSnapshot {
    pub(super) text: String,
    pub(super) is_chosen: bool,
    pub(super) is_correct: bool,
    pub(super) percentage: i32,
    pub(super) voters: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(super) enum PollKindSnapshot {
    Regular,
    Quiz { explanation: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct ChecklistSnapshot {
    pub(super) title: String,
    pub(super) tasks: Vec<ChecklistTaskSnapshot>,
}

impl ChecklistSnapshot {
    fn done_count(&self) -> usize {
        self.tasks.iter().filter(|task| task.completed).count()
    }

    fn bytes(&self) -> usize {
        self.title.len()
            + self
                .tasks
                .iter()
                .map(|task| task.text.len() + 8)
                .sum::<usize>()
    }

    fn describe(&self, strings: &Strings) -> String {
        let mut lines = vec![
            self.title.clone(),
            strings.text(key::lng_todo_title).to_owned(),
        ];
        for task in &self.tasks {
            let mark = if task.completed { "☑" } else { "☐" };
            lines.push(format!("{mark} {}", task.text));
        }
        let total = self.tasks.len().to_string();
        let done = self.done_count();
        let status = if done == 0 {
            i18n::fill(
                strings.text(key::lng_todo_completed_none),
                &[("total", &total)],
            )
        } else {
            let count = done.to_string();
            i18n::fill(
                strings.plural(
                    key::lng_todo_completed,
                    i64::try_from(done).unwrap_or(i64::MAX),
                ),
                &[("count", &count), ("total", &total)],
            )
        };
        lines.push(status);
        lines.join("\n")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct ChecklistTaskSnapshot {
    pub(super) text: String,
    pub(super) completed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(super) enum ServiceSnapshot {
    GroupCreated { title: String },
    SupergroupCreated { title: String },
    TitleChanged { title: String },
    PhotoChanged,
    PhotoDeleted,
    MembersAdded { users: Vec<i64> },
    JoinedByLink,
    JoinedByRequest,
    MemberRemoved { user: i64 },
    Upgraded,
    Pinned { message: i64 },
    ScreenshotTaken,
    ContactRegistered,
    AutoDelete { seconds: i32 },
    VideoChatStarted,
    VideoChatEnded { seconds: i32 },
    Custom { text: String },
    Expired { kind: ExpiredSnapshot },
    Other,
}

impl ServiceSnapshot {
    fn bytes(&self) -> usize {
        match self {
            Self::GroupCreated { title }
            | Self::SupergroupCreated { title }
            | Self::TitleChanged { title } => title.len(),
            Self::MembersAdded { users } => users.len().saturating_mul(8),
            Self::Custom { text } => text.len(),
            Self::PhotoChanged
            | Self::PhotoDeleted
            | Self::JoinedByLink
            | Self::JoinedByRequest
            | Self::MemberRemoved { .. }
            | Self::Upgraded
            | Self::Pinned { .. }
            | Self::ScreenshotTaken
            | Self::ContactRegistered
            | Self::AutoDelete { .. }
            | Self::VideoChatStarted
            | Self::VideoChatEnded { .. }
            | Self::Expired { .. }
            | Self::Other => 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum ExpiredSnapshot {
    Photo,
    Video,
    VideoNote,
    VoiceNote,
}

pub(super) fn is_expired_placeholder(content: &Content) -> bool {
    matches!(content, Content::Service(Service::Expired(_)))
}

impl Snapshot {
    /// The stored text-and-caption payload, used for the archive's byte budgets.
    pub(super) fn bytes(&self) -> usize {
        match self {
            Self::Text { text } => text.len(),
            Self::Photo { caption } => caption.len(),
            Self::Video { caption, .. } | Self::Animation { caption, .. } => caption.len(),
            Self::Document { name, caption } | Self::Audio { name, caption, .. } => {
                name.len() + caption.len()
            }
            Self::Voice { caption, .. } => caption.len(),
            Self::VideoNote { .. } => 0,
            Self::Sticker { emoji } | Self::Emoji { emoji } => emoji.len(),
            Self::Contact { name, phone, .. } => name.len() + phone.len(),
            Self::Location {
                latitude,
                longitude,
            }
            | Self::LiveLocation {
                latitude,
                longitude,
            } => latitude.len() + longitude.len(),
            Self::Venue {
                latitude,
                longitude,
                title,
                address,
            } => latitude.len() + longitude.len() + title.len() + address.len(),
            Self::Poll { poll } => poll.bytes(),
            Self::Checklist { checklist } => checklist.bytes(),
            Self::Game { title } | Self::Invoice { title } => title.len(),
            Self::Story | Self::Call { .. } | Self::Unsupported => 0,
            Self::Service { service } => service.bytes(),
        }
    }

    /// The message content as shown in the local archive.
    pub(super) fn describe(
        &self,
        strings: &Strings,
        chats: ChatDirectory<'_>,
        from: &str,
    ) -> String {
        match self {
            Self::Text { text } => text.clone(),
            Self::Photo { caption } => {
                with_caption(strings.text(key::lng_in_dlg_photo), None, caption)
            }
            Self::Video { caption, duration } => with_caption(
                strings.text(key::lng_in_dlg_video),
                duration_detail(*duration),
                caption,
            ),
            Self::Animation { caption, duration } => {
                with_caption("GIF", duration_detail(*duration), caption)
            }
            Self::Document { name, caption } => with_caption(
                if name.is_empty() {
                    strings.text(key::lng_in_dlg_file)
                } else {
                    name
                },
                None,
                caption,
            ),
            Self::Audio {
                name,
                duration,
                caption,
            } => with_caption(
                if name.is_empty() {
                    strings.text(key::lng_in_dlg_audio_file)
                } else {
                    name
                },
                duration_detail(*duration),
                caption,
            ),
            Self::Voice { caption, duration } => with_caption(
                strings.text(key::lng_in_dlg_audio),
                duration_detail(*duration),
                caption,
            ),
            Self::VideoNote { duration } => with_caption(
                strings.text(key::lng_in_dlg_video_message),
                duration_detail(*duration),
                "",
            ),
            Self::Sticker { emoji } if emoji.is_empty() => {
                strings.text(key::lng_in_dlg_sticker).to_owned()
            }
            Self::Sticker { emoji } => i18n::fill(
                strings.text(key::lng_in_dlg_sticker_emoji),
                &[("emoji", emoji)],
            ),
            Self::Emoji { emoji } => emoji.clone(),
            Self::Contact { name, phone, .. } => {
                let phone = format_phone(phone);
                match (name.is_empty(), phone.is_empty()) {
                    (true, true) => strings.text(key::lng_in_dlg_contact).to_owned(),
                    (true, false) => phone,
                    (false, true) => name.clone(),
                    (false, false) => format!("{name}\n{phone}"),
                }
            }
            Self::Location {
                latitude,
                longitude,
            } => format!(
                "{}\n{latitude}, {longitude}",
                strings.text(key::lng_maps_point)
            ),
            Self::LiveLocation {
                latitude,
                longitude,
            } => format!(
                "{}\n{latitude}, {longitude}",
                strings.text(key::lng_live_location)
            ),
            Self::Venue {
                latitude,
                longitude,
                title,
                address,
            } => {
                let mut lines = vec![if title.is_empty() {
                    strings.text(key::lng_maps_point).to_owned()
                } else {
                    title.clone()
                }];
                if !address.is_empty() {
                    lines.push(address.clone());
                }
                if !latitude.is_empty() || !longitude.is_empty() {
                    lines.push(format!("{latitude}, {longitude}"));
                }
                lines.join("\n")
            }
            Self::Poll { poll } => poll.describe(strings),
            Self::Checklist { checklist } => checklist.describe(strings),
            Self::Game { title } => match title.is_empty() {
                true => strings.text(key::lng_game_tag).to_owned(),
                false => format!("{}: {title}", strings.text(key::lng_game_tag)),
            },
            Self::Invoice { title } => {
                let label = strings.text(key::lng_payments_invoice_label);
                if title.is_empty() {
                    label.to_owned()
                } else {
                    format!("{label}: {title}")
                }
            }
            Self::Story => strings.text(key::lng_in_dlg_story).to_owned(),
            Self::Call {
                is_video,
                is_group,
                is_missed,
                duration,
            } => {
                // The archive keeps incoming messages only, so a completed
                // call is incoming rather than outgoing.
                let label = match (*is_group, *is_video, *is_missed) {
                    (true, _, true) => key::lng_call_group_missed,
                    (true, _, false) => key::lng_call_group_incoming,
                    (false, true, true) => key::lng_call_video_missed,
                    (false, true, false) => key::lng_call_video_incoming,
                    (false, false, true) => key::lng_call_missed,
                    (false, false, false) => key::lng_call_incoming,
                };
                with_caption(strings.text(label), duration_detail(*duration), "")
            }
            Self::Service { service } => describe_service(service, strings, chats, from),
            Self::Unsupported => strings.text(key::oxigram_deleted_unsupported).to_owned(),
        }
    }
}

fn duration_detail(duration: i32) -> Option<String> {
    (duration > 0).then(|| duration_text(duration))
}

fn with_caption(label: &str, detail: Option<String>, caption: &str) -> String {
    let mut heading = label.to_owned();
    if let Some(detail) = detail {
        heading.push_str(" · ");
        heading.push_str(&detail);
    }
    if caption.is_empty() {
        heading
    } else {
        format!("{heading}\n{caption}")
    }
}

fn describe_service(
    service: &ServiceSnapshot,
    strings: &Strings,
    chats: ChatDirectory<'_>,
    from: &str,
) -> String {
    let fill = |key, args: &[(&str, &str)]| i18n::fill(strings.text(key), args);
    let user_label = |id: i64| {
        let name = user_name(strings, chats, UserId(id));
        if name.is_empty() {
            format!("#{id}")
        } else {
            name
        }
    };
    match service {
        ServiceSnapshot::GroupCreated { title } | ServiceSnapshot::SupergroupCreated { title } => {
            fill(
                key::lng_action_created_chat,
                &[("from", from), ("title", title)],
            )
        }
        ServiceSnapshot::TitleChanged { title } => fill(
            key::lng_action_changed_title,
            &[("from", from), ("title", title)],
        ),
        ServiceSnapshot::PhotoChanged => fill(key::lng_action_changed_photo, &[("from", from)]),
        ServiceSnapshot::PhotoDeleted => fill(key::lng_action_removed_photo, &[("from", from)]),
        ServiceSnapshot::MembersAdded { users } => {
            if users.is_empty() {
                return strings.text(key::oxigram_deleted_service).to_owned();
            }
            let added: Vec<String> = users.iter().map(|&id| user_label(id)).collect();
            if added.len() == 1 && added[0] == from {
                fill(key::lng_action_user_joined, &[("from", from)])
            } else {
                let key = if added.len() == 1 {
                    key::lng_action_add_user
                } else {
                    key::lng_action_add_users_many
                };
                let list = names(strings, &added);
                fill(key, &[("from", from), ("user", &list), ("users", &list)])
            }
        }
        ServiceSnapshot::JoinedByLink => {
            fill(key::lng_action_user_joined_by_link, &[("from", from)])
        }
        ServiceSnapshot::JoinedByRequest => {
            fill(key::lng_action_user_joined_by_request, &[("from", from)])
        }
        ServiceSnapshot::MemberRemoved { user } => {
            let name = user_label(*user);
            if name == from {
                fill(key::lng_action_user_left, &[("from", from)])
            } else {
                fill(
                    key::lng_action_kick_user,
                    &[("from", from), ("user", &name)],
                )
            }
        }
        ServiceSnapshot::Upgraded => strings.text(key::oxigram_deleted_upgraded_group).to_owned(),
        ServiceSnapshot::Pinned { .. } => i18n::fill(
            strings.text(key::oxigram_deleted_pinned_message),
            &[("from", from)],
        ),
        ServiceSnapshot::ScreenshotTaken => {
            fill(key::lng_action_took_screenshot, &[("from", from)])
        }
        ServiceSnapshot::ContactRegistered => {
            fill(key::lng_action_user_registered, &[("from", from)])
        }
        ServiceSnapshot::AutoDelete { seconds: 0 } => {
            fill(key::lng_action_ttl_removed, &[("from", from)])
        }
        ServiceSnapshot::AutoDelete { seconds } => {
            let duration = ttl(strings, *seconds);
            fill(
                key::lng_action_ttl_changed,
                &[("from", from), ("duration", &duration)],
            )
        }
        ServiceSnapshot::VideoChatStarted => {
            fill(key::lng_action_group_call_started_group, &[("from", from)])
        }
        ServiceSnapshot::VideoChatEnded { seconds } => {
            let duration = call_length(strings, *seconds);
            fill(
                key::lng_action_group_call_finished_group,
                &[("from", from), ("duration", &duration)],
            )
        }
        ServiceSnapshot::Custom { text } => text.clone(),
        ServiceSnapshot::Expired { kind } => strings
            .text(match kind {
                ExpiredSnapshot::Photo => key::lng_ttl_photo_expired,
                ExpiredSnapshot::Video => key::lng_ttl_video_expired,
                ExpiredSnapshot::VideoNote => key::lng_ttl_round_expired,
                ExpiredSnapshot::VoiceNote => key::lng_ttl_voice_expired,
            })
            .to_owned(),
        ServiceSnapshot::Other => strings.text(key::oxigram_deleted_service).to_owned(),
    }
}

impl From<&Content> for Snapshot {
    fn from(content: &Content) -> Self {
        match content {
            Content::Text { text, .. } => Self::Text {
                text: text.text.clone(),
            },
            Content::Photo(media) => Self::Photo {
                caption: media.caption.text.clone(),
            },
            Content::Video(media) => Self::Video {
                caption: media.caption.text.clone(),
                duration: media.duration,
            },
            Content::Animation(media) => Self::Animation {
                caption: media.caption.text.clone(),
                duration: media.duration,
            },
            Content::Document { name, media } => Self::Document {
                name: name.clone(),
                caption: media.caption.text.clone(),
            },
            Content::Audio {
                name,
                caption,
                music,
            } => Self::Audio {
                name: music.name(name),
                duration: music.duration,
                caption: caption.text.clone(),
            },
            Content::Voice { caption, note } => Self::Voice {
                caption: caption.text.clone(),
                duration: note.duration,
            },
            Content::VideoNote { media, .. } => Self::VideoNote {
                duration: media.duration,
            },
            Content::Sticker { emoji, .. } => Self::Sticker {
                emoji: emoji.clone(),
            },
            Content::Emoji { emoji, .. } => Self::Emoji {
                emoji: emoji.clone(),
            },
            Content::Contact(contact) => Self::Contact {
                name: contact.name(),
                phone: contact.phone.expose().to_owned(),
                user: contact.user.map(|user| user.0),
            },
            Content::Location(point) => Self::Location {
                latitude: coordinate(point.latitude()),
                longitude: coordinate(point.longitude()),
            },
            Content::LiveLocation(point) => Self::LiveLocation {
                latitude: coordinate(point.latitude()),
                longitude: coordinate(point.longitude()),
            },
            Content::Venue {
                point,
                title,
                address,
            } => Self::Venue {
                latitude: coordinate(point.latitude()),
                longitude: coordinate(point.longitude()),
                title: title.clone(),
                address: address.clone(),
            },
            Content::Poll(poll) => Self::Poll {
                poll: PollSnapshot::from(poll.as_ref()),
            },
            Content::Checklist(checklist) => Self::Checklist {
                checklist: ChecklistSnapshot::from(checklist.as_ref()),
            },
            Content::Game { title } => Self::Game {
                title: title.clone(),
            },
            Content::Invoice { title } => Self::Invoice {
                title: title.clone(),
            },
            Content::Story => Self::Story,
            Content::Call {
                is_video,
                is_group,
                is_missed,
                duration,
            } => Self::Call {
                is_video: *is_video,
                is_group: *is_group,
                is_missed: *is_missed,
                duration: *duration,
            },
            Content::Service(service) => Self::Service {
                service: ServiceSnapshot::from(service),
            },
            Content::Unsupported => Self::Unsupported,
            _ => Self::Unsupported,
        }
    }
}

fn coordinate(degrees: f64) -> String {
    format!("{degrees:.6}")
}

impl From<&Poll> for PollSnapshot {
    fn from(poll: &Poll) -> Self {
        let correct: &[i32] = match &poll.kind {
            PollKind::Regular => &[],
            PollKind::Quiz { correct, .. } => correct,
        };
        let options = poll
            .options
            .iter()
            .map(|option| PollOptionSnapshot {
                text: option.text.text.clone(),
                is_chosen: option.is_chosen,
                is_correct: correct.contains(&option.index),
                percentage: option.percentage,
                voters: option.voters,
            })
            .collect();
        let kind = match &poll.kind {
            PollKind::Regular => PollKindSnapshot::Regular,
            PollKind::Quiz { explanation, .. } => PollKindSnapshot::Quiz {
                explanation: explanation.text.clone(),
            },
        };
        Self {
            id: poll.id,
            question: poll.question.text.clone(),
            options,
            total_voters: poll.total_voters,
            is_anonymous: poll.is_anonymous,
            allows_multiple_answers: poll.allows_multiple_answers,
            is_closed: poll.is_closed,
            kind,
        }
    }
}

impl From<&Checklist> for ChecklistSnapshot {
    fn from(checklist: &Checklist) -> Self {
        Self {
            title: checklist.title.text.clone(),
            tasks: checklist
                .tasks
                .iter()
                .map(|task| ChecklistTaskSnapshot {
                    text: task.text.text.clone(),
                    completed: task.completed_by.is_some(),
                })
                .collect(),
        }
    }
}

impl From<&Service> for ServiceSnapshot {
    fn from(service: &Service) -> Self {
        match service {
            Service::GroupCreated { title } => Self::GroupCreated {
                title: title.clone(),
            },
            Service::SupergroupCreated { title } => Self::SupergroupCreated {
                title: title.clone(),
            },
            Service::TitleChanged { title } => Self::TitleChanged {
                title: title.clone(),
            },
            Service::PhotoChanged => Self::PhotoChanged,
            Service::PhotoDeleted => Self::PhotoDeleted,
            Service::MembersAdded(users) => Self::MembersAdded {
                users: users.iter().map(|user| user.0).collect(),
            },
            Service::JoinedByLink => Self::JoinedByLink,
            Service::JoinedByRequest => Self::JoinedByRequest,
            Service::MemberRemoved(user) => Self::MemberRemoved { user: user.0 },
            Service::Upgraded => Self::Upgraded,
            Service::Pinned(message) => Self::Pinned { message: message.0 },
            Service::ScreenshotTaken => Self::ScreenshotTaken,
            Service::ContactRegistered => Self::ContactRegistered,
            Service::AutoDelete { seconds } => Self::AutoDelete { seconds: *seconds },
            Service::VideoChatStarted => Self::VideoChatStarted,
            Service::VideoChatEnded { seconds } => Self::VideoChatEnded { seconds: *seconds },
            Service::Custom(text) => Self::Custom { text: text.clone() },
            Service::Expired(kind) => Self::Expired {
                kind: match kind {
                    Expired::Photo => ExpiredSnapshot::Photo,
                    Expired::Video => ExpiredSnapshot::Video,
                    Expired::VideoNote => ExpiredSnapshot::VideoNote,
                    Expired::VoiceNote => ExpiredSnapshot::VoiceNote,
                },
            },
            Service::Other => Self::Other,
            _ => Self::Other,
        }
    }
}
