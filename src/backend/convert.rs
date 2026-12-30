//! Turns SDK timeline items into the plain rows the interface draws.
use crate::i18n::{t, tf};
use crate::model::*;
use matrix_sdk::ruma::{UserId, events::{room::{MediaSource, message::{FormattedBody, MessageFormat, MessageType}}, rtc::notification::CallIntent}};
use matrix_sdk_ui::timeline::{
    EventSendState, EventTimelineItem, MembershipChange, MsgLikeKind, TimelineDetails, TimelineEventShieldState, TimelineEventShieldStateCode as Code,
    TimelineItem, TimelineItemContent, TimelineItemKind, VirtualTimelineItem,
};

pub fn row(item: &TimelineItem, me: &UserId) -> Row {
    match item.kind() {
        TimelineItemKind::Virtual(VirtualTimelineItem::DateDivider(ts)) => Row::Day(ts.0.into()),
        TimelineItemKind::Virtual(VirtualTimelineItem::ReadMarker) => Row::Unread,
        TimelineItemKind::Virtual(VirtualTimelineItem::TimelineStart) => Row::Start,
        TimelineItemKind::Event(event) => Row::Message(Box::new(message(item.unique_id().0.clone(), event, me))),
    }
}

fn message(key: String, e: &EventTimelineItem, me: &UserId) -> Message {
    let (sender_name, sender_avatar) = match e.sender_profile() {
        TimelineDetails::Ready(p) => (p.display_name.clone().unwrap_or_else(|| e.sender().to_string()), p.avatar_url.as_ref().map(|u| u.to_string())),
        _ => (e.sender().to_string(), None),
    };
    let content = e.content();
    let reply = content.in_reply_to().map(|r| match &r.event {
        TimelineDetails::Ready(q) => Reply {
            event_id: r.event_id.to_string(),
            sender: match &q.sender_profile {
                TimelineDetails::Ready(p) => p.display_name.clone().unwrap_or_else(|| q.sender.to_string()),
                _ => q.sender.to_string(),
            },
            text: summary(&q.content, q.sender.as_str(), me),
        },
        _ => Reply { event_id: r.event_id.to_string(), sender: String::new(), text: String::new() },
    });
    let body = body(content, &sender_name, me);
    let sort = match content {
        TimelineItemContent::MembershipChange(_) => Sort::Joins,
        TimelineItemContent::ProfileChange(c) => if c.displayname_change().is_some() { Sort::Name } else { Sort::Picture },
        TimelineItemContent::OtherState(s) if !KNOWN.contains(&s.content().event_type().to_string().as_str()) => Sort::Hidden,
        TimelineItemContent::MsgLike(m) if matches!(m.kind, MsgLikeKind::Other(_)) => Sort::Hidden,
        _ => Sort::Usual,
    };
    let effect = match (&body, content.as_message()) { (Body::Text { plain, .. }, Some(m)) => effect(m.msgtype().msgtype(), plain), _ => None };
    let link = match &body { Body::Text { plain, .. } => first_link(plain), _ => None };
    let note = note(content, e.sender(), &sender_name, sender_avatar.as_deref());
    Message {
        key, link, note,
        event_id: e.event_id().map(ToString::to_string),
        body, sort, effect,
        sender: e.sender().to_string(),
        sender_name,
        sender_avatar,
        time_ms: e.timestamp().0.into(),
        mine: e.is_own(),
        editable: e.is_editable(),
        edited: content.as_message().is_some_and(|m| m.is_edited()),
        highlighted: e.is_highlighted(),
        reply,
        thread_root: content.thread_root().map(|id| id.to_string()),
        thread_replies: content.thread_summary().map_or(0, |t| t.num_replies),
        reactions: e.reactions().iter().map(|(key, senders)| Reaction {
            key: key.clone(),
            count: senders.len(),
            mine: senders.contains_key(me),
            who: senders.keys().map(ToString::to_string).collect(),
        }).collect(),
        read_by: e.read_receipts().keys().filter(|u| *u != me).map(ToString::to_string).collect(),
        delivery: match e.send_state() {
            Some(EventSendState::NotSentYet { .. }) => Delivery::Sending,
            Some(EventSendState::SendingFailed { .. }) => Delivery::Failed,
            _ => Delivery::Sent,
        },
        warning: match e.get_shield(false) {
            TimelineEventShieldState::None => None,
            TimelineEventShieldState::Red { code: Code::SentInClear } | TimelineEventShieldState::Grey { code: Code::SentInClear } => Some("This message wasn't encrypted".into()),
            TimelineEventShieldState::Red { .. } => Some("The sender of this message could not be confirmed".into()),
            TimelineEventShieldState::Grey { .. } => Some("This message came from a device that isn't verified".into()),
        },
    }
}

/// Changes that everybody is told about. Others only show up for developers.
const KNOWN: [&str; 8] = ["m.room.name", "m.room.topic", "m.room.avatar", "m.room.create", "m.room.encryption", "m.room.pinned_events", "m.room.power_levels", "m.room.tombstone"];

fn note(content: &TimelineItemContent, sender: &UserId, name: &str, avatar: Option<&str>) -> Option<Box<Note>> {
    let own = |change| Note { change, user: sender.to_string(), name: name.to_owned(), avatar: avatar.map(str::to_owned) };
    Some(Box::new(match content {
        TimelineItemContent::MembershipChange(c) => Note {
            change: match c.change() {
                Some(MembershipChange::Joined | MembershipChange::InvitationAccepted) => Change::Joined,
                Some(MembershipChange::Left) => Change::Left,
                Some(MembershipChange::Invited) => Change::Invited,
                Some(MembershipChange::InvitationRejected) => Change::Declined,
                Some(MembershipChange::InvitationRevoked) => Change::Withdrawn,
                Some(MembershipChange::Knocked) => Change::Asked,
                Some(MembershipChange::KnockAccepted) => Change::LetIn,
                Some(MembershipChange::KnockRetracted) => Change::Retracted,
                Some(MembershipChange::KnockDenied) => Change::Denied,
                Some(MembershipChange::Banned | MembershipChange::KickedAndBanned) => Change::Banned,
                Some(MembershipChange::Unbanned) => Change::Unbanned,
                Some(MembershipChange::Kicked) => Change::Removed,
                _ => Change::Nothing,
            },
            user: c.user_id().to_string(), name: c.display_name().unwrap_or_else(|| c.user_id().to_string()), avatar: c.avatar_url().map(|u| u.to_string()),
        },
        TimelineItemContent::ProfileChange(c) => own(if c.displayname_change().is_some() { Change::Name } else { Change::Picture }),
        TimelineItemContent::OtherState(s) => own(match s.content().event_type().to_string().as_str() {
            "m.room.create" => Change::Created,
            "m.room.pinned_events" => Change::Pins,
            kind if KNOWN.contains(&kind) => Change::Setup,
            _ => Change::Hidden,
        }),
        TimelineItemContent::MsgLike(m) if matches!(m.kind, MsgLikeKind::Other(_)) => own(Change::Hidden),
        _ => return None,
    }))
}

/// Element names these in the kind of the message, or takes them from what is written.
fn effect(kind: &str, text: &str) -> Option<Effect> {
    let any = |list: &[&str]| list.iter().any(|e| text.contains(e));
    Some(match kind {
        "nic.custom.confetti" => Effect::Confetti, "nic.custom.fireworks" => Effect::Fireworks, "io.element.effect.rainfall" => Effect::Rain,
        "io.element.effect.snowfall" => Effect::Snow, "io.element.effects.space_invaders" => Effect::Invaders, "io.element.effect.hearts" => Effect::Hearts,
        _ if any(&["🎊", "🎉"]) => Effect::Confetti, _ if any(&["🎆"]) => Effect::Fireworks, _ if any(&["🌧", "⛈", "🌦"]) => Effect::Rain,
        _ if any(&["❄", "🌨"]) => Effect::Snow, _ if any(&["👾", "🌌"]) => Effect::Invaders, _ if any(&["💝"]) => Effect::Hearts,
        _ => return None,
    })
}

/// The page a preview is shown for; quoted replies don't count.
fn first_link(text: &str) -> Option<String> {
    text.lines().filter(|l| !l.starts_with('>')).flat_map(str::split_whitespace)
        .map(|w| w.trim_matches(|c: char| matches!(c, '<' | '>' | '(' | ')' | '[' | ']' | '"' | '.' | ',' | '!' | ';' | ':')))
        .find(|w| (w.starts_with("https://") || w.starts_with("http://")) && w.len() > 10 && !w.starts_with("https://matrix.to/")).map(str::to_owned)
}

fn html(f: &Option<FormattedBody>) -> Option<String> {
    f.as_ref().filter(|f| f.format == MessageFormat::Html).map(|f| f.body.clone())
}

fn body(content: &TimelineItemContent, sender: &str, me: &UserId) -> Body {
    match content {
        TimelineItemContent::MsgLike(m) => match &m.kind {
            MsgLikeKind::Message(m) => message_body(m.msgtype()),
            MsgLikeKind::Sticker(s) => {
                let c = s.content();
                let source: MediaSource = c.source.clone().into();
                Body::Media {
                    media: Media {
                        kind: Attachment::Image, source: encode(&source), name: c.body.clone(),
                        mime: c.info.mimetype.clone().unwrap_or_default(), size: c.info.size.map_or(0, Into::into),
                        width: c.info.width.map_or(0, dim), height: c.info.height.map_or(0, dim), duration_ms: 0, waveform: Vec::new(), thumbnail: c.info.thumbnail_source.as_ref().map(encode),
                    },
                    caption: None,
                }
            }
            MsgLikeKind::Poll(p) => {
                let r = p.results();
                Body::Poll(Poll {
                    question: r.question,
                    secret: r.kind != matrix_sdk::ruma::events::poll::start::PollKind::Disclosed,
                    max: r.max_selections as usize,
                    closed: r.end_time.is_some(),
                    answers: r.answers.into_iter().map(|a| {
                        let votes = r.votes.get(&a.id);
                        PollAnswer { votes: votes.map_or(0, Vec::len), mine: votes.is_some_and(|v| v.iter().any(|u| u == me)), id: a.id, text: a.text }
                    }).collect(),
                })
            }
            MsgLikeKind::Redacted => Body::Redacted,
            MsgLikeKind::UnableToDecrypt(_) => Body::Undecryptable,
            MsgLikeKind::LiveLocation(l) => Body::Location {
                text: if l.is_live() { "Sharing live location".into() } else { "Live location ended".into() },
                geo: l.latest_location().map(|b| b.geo_uri().to_owned()).unwrap_or_default(),
            },
            MsgLikeKind::Other(o) => Body::Status(format!("{sender} sent an event of type {}", o.event_type())),
        },
        TimelineItemContent::MembershipChange(c) => {
            let who = c.display_name().unwrap_or_else(|| c.user_id().to_string());
            Body::Status(match c.change() {
                Some(MembershipChange::Joined | MembershipChange::InvitationAccepted) => tf("{} joined", &[&who]),
                Some(MembershipChange::Left) => tf("{} left", &[&who]),
                Some(MembershipChange::Invited) => tf("{} invited {}", &[sender, &who]),
                Some(MembershipChange::KnockAccepted) => tf("{} let {} in", &[sender, &who]),
                Some(MembershipChange::Kicked) => tf("{} removed {}", &[sender, &who]),
                Some(MembershipChange::Banned | MembershipChange::KickedAndBanned) => tf("{} banned {}", &[sender, &who]),
                Some(MembershipChange::Unbanned) => tf("{} unbanned {}", &[sender, &who]),
                Some(MembershipChange::InvitationRejected) => tf("{} declined the invitation", &[&who]),
                Some(MembershipChange::InvitationRevoked) => tf("{} withdrew the invitation for {}", &[sender, &who]),
                Some(MembershipChange::Knocked) => tf("{} asked to join", &[&who]),
                Some(MembershipChange::KnockRetracted) => tf("{} no longer asks to join", &[&who]),
                Some(MembershipChange::KnockDenied) => tf("{} turned down {}'s request", &[sender, &who]),
                _ => tf("{}'s membership was updated", &[&who]),
            })
        }
        TimelineItemContent::ProfileChange(c) => Body::Status(match c.displayname_change() {
            Some(n) => match (&n.old, &n.new) {
                (_, Some(new)) => tf("{} is now called {}", &[n.old.as_deref().unwrap_or(c.user_id().as_str()), new]),
                (Some(old), None) => tf("{} removed their display name", &[old]),
                _ => tf("{} updated their profile", &[c.user_id().as_str()]),
            },
            None => tf("{} changed their picture", &[sender]),
        }),
        TimelineItemContent::OtherState(s) => Body::Status(match s.content().event_type().to_string().as_str() {
            "m.room.name" => tf("{} renamed the room", &[sender]),
            "m.room.topic" => tf("{} changed the topic", &[sender]),
            "m.room.avatar" => tf("{} changed the room picture", &[sender]),
            "m.room.create" => tf("{} created this room", &[sender]),
            "m.room.encryption" => t("Messages here are end-to-end encrypted from now on").into(),
            "m.room.pinned_events" => tf("{} changed the pinned messages", &[sender]),
            "m.room.power_levels" => tf("{} changed permissions", &[sender]),
            "m.room.tombstone" => tf("{} replaced this room with a newer one", &[sender]),
            other => tf("{} updated {}", &[sender, other]),
        }),
        TimelineItemContent::FailedToParseMessageLike { event_type, .. } => Body::Status(tf("{} sent an unreadable {} event", &[sender, &event_type.to_string()])),
        TimelineItemContent::FailedToParseState { event_type, .. } => Body::Status(tf("{} set an unreadable {} event", &[sender, &event_type.to_string()])),
        TimelineItemContent::CallInvite => Body::Call { video: false },
        TimelineItemContent::RtcNotification { call_intent, .. } => Body::Call { video: matches!(call_intent, Some(CallIntent::Video)) },
    }
}

fn dim(v: matrix_sdk::ruma::UInt) -> u32 { u64::from(v).min(u32::MAX.into()) as u32 }

fn encode(source: &MediaSource) -> String { serde_json::to_string(source).unwrap_or_default() }

fn message_body(kind: &MessageType) -> Body {
    macro_rules! media {
        ($kind:expr, $c:expr, $w:expr, $h:expr, $d:expr) => { media!($kind, $c, $w, $h, $d, Vec::new(), None) };
        ($kind:expr, $c:expr, $w:expr, $h:expr, $d:expr, $wave:expr, $small:expr) => {{
            let info = $c.info.as_deref();
            Body::Media {
                media: Media {
                    kind: $kind, source: encode(&$c.source), name: $c.filename().to_owned(),
                    mime: info.and_then(|i| i.mimetype.clone()).unwrap_or_default(),
                    size: info.and_then(|i| i.size).map_or(0, Into::into), width: $w, height: $h, duration_ms: $d, waveform: $wave, thumbnail: $small,
                },
                caption: $c.caption().map(str::to_owned),
            }
        }};
    }
    match kind {
        MessageType::Text(t) => Body::Text { plain: t.body.clone(), html: html(&t.formatted), emote: false, notice: false },
        MessageType::Emote(t) => Body::Text { plain: t.body.clone(), html: html(&t.formatted), emote: true, notice: false },
        MessageType::Notice(t) => Body::Text { plain: t.body.clone(), html: html(&t.formatted), emote: false, notice: true },
        MessageType::Image(c) => media!(Attachment::Image, c, c.info.as_ref().and_then(|i| i.width).map_or(0, dim), c.info.as_ref().and_then(|i| i.height).map_or(0, dim), 0, Vec::new(), c.info.as_ref().and_then(|i| i.thumbnail_source.as_ref()).map(encode)),
        MessageType::Video(c) => media!(Attachment::Video, c, c.info.as_ref().and_then(|i| i.width).map_or(0, dim), c.info.as_ref().and_then(|i| i.height).map_or(0, dim), c.info.as_ref().and_then(|i| i.duration).map_or(0, |d| d.as_millis() as u64), Vec::new(), c.info.as_ref().and_then(|i| i.thumbnail_source.as_ref()).map(encode)),
        MessageType::Audio(c) => media!(if c.voice.is_some() { Attachment::Voice } else { Attachment::Audio }, c, 0, 0, c.info.as_ref().and_then(|i| i.duration).map_or(0, |d| d.as_millis() as u64), c.audio.as_ref().map(|a| a.waveform.iter().map(|v| u64::from(v.get()) as f32 / 1024.0).collect()).unwrap_or_default(), None),
        MessageType::File(c) => media!(Attachment::File, c, 0, 0, 0),
        MessageType::Location(l) => Body::Location { text: l.body.clone(), geo: l.geo_uri.clone() },
        other => Body::Text { plain: other.body().to_owned(), html: None, emote: false, notice: true },
    }
}

/// One line describing an event, for reply quotes.
pub fn summary(content: &TimelineItemContent, sender: &str, me: &UserId) -> String {
    match body(content, sender, me) {
        Body::Text { plain, .. } => plain,
        Body::Media { media, caption } => caption.unwrap_or(media.name),
        Body::Location { text, .. } | Body::Status(text) => text,
        Body::Call { .. } => tf("{} started a call", &[sender]),
        Body::Poll(p) => tf("Poll: {}", &[&p.question]),
        Body::Redacted => t("Message deleted").into(),
        Body::Undecryptable => t("Can't decrypt this message").into(),
    }
}
