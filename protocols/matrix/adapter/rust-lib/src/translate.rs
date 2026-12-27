//! The Matrix SDK's timeline to the common model.

use hurdling_cats_interface::*;
use matrix_sdk::ruma::{UserId, events::room::message::MessageType};
use matrix_sdk_ui::timeline::{
    EventSendState, MsgLikeKind, TimelineDetails, TimelineItem, TimelineItemContent,
};
use std::sync::Arc;

pub fn window<'a>(items: impl Iterator<Item = &'a Arc<TimelineItem>> + Clone, me: &UserId) -> Window {
    let mut older = Older::More;
    let mut messages = Vec::new();
    for item in items.clone() {
        if item.is_timeline_start() {
            older = Older::Start;
        }
        // Date dividers and read markers are the UI's to draw.
        let Some(ev) = item.as_event() else { continue };
        let (body, edited) = body(ev.content());
        let reply_to = ev.content().in_reply_to().map(|r| {
            let (sender, preview) = match &r.event {
                TimelineDetails::Ready(e) => (Some(e.sender.to_string()), preview(&e.content)),
                _ => (None, None),
            };
            let key = items.clone()
                .find(|i| i.as_event().and_then(|e| e.event_id()) == Some(&*r.event_id))
                .map(|i| i.unique_id().0.clone());
            Quote { key, sender, preview }
        });
        let reactions = ev.reactions().iter()
            .map(|(emoji, who)| Reaction { emoji: emoji.clone(), count: who.len() as u32, mine: who.contains_key(me) })
            .collect();
        let mut can = Vec::new();
        if ev.can_be_replied_to() {
            can.push(Can::Reply);
        }
        if ev.event_id().is_some() && !matches!(body, Body::Deleted | Body::Notice(_)) {
            can.push(Can::React);
            // Moderators may delete other people's too; that needs the room's power levels.
            if ev.is_own() {
                can.push(Can::Delete);
            }
        }
        if ev.is_editable() {
            can.push(Can::Edit);
        }
        messages.push(Message {
            key: item.unique_id().0.clone(),
            sender: Sender {
                address: ev.sender().to_string(),
                name: match ev.sender_profile() {
                    TimelineDetails::Ready(p) => p.display_name.clone(),
                    _ => None,
                },
                me: ev.is_own(),
            },
            timestamp_ms: ev.timestamp().0.into(),
            body,
            reply_to,
            edited,
            reactions,
            sent: ev.is_own().then(|| match ev.send_state() {
                Some(EventSendState::NotSentYet { .. }) => Sent::Queued,
                Some(EventSendState::SendingFailed { is_recoverable, .. }) => Sent::Failed { retry: *is_recoverable },
                Some(EventSendState::Sent { .. }) | None => Sent::Accepted,
            }),
            can,
        });
    }
    Window { messages, older }
}

fn body(content: &TimelineItemContent) -> (Body, bool) {
    let unsupported = |what: &str| Body::Unsupported(what.to_string());
    let body = match content {
        TimelineItemContent::MsgLike(m) => match &m.kind {
            MsgLikeKind::Message(m) => {
                let media = |kind: &str| Body::Media { kind: kind.into(), name: m.body().into(), media: String::new() };
                let body = match m.msgtype() {
                    MessageType::Text(t) => Body::Text { plain: t.body.clone(), html: t.formatted.as_ref().map(|f| f.body.clone()) },
                    MessageType::Notice(t) => Body::text(&t.body),
                    MessageType::Emote(t) => Body::Notice(t.body.clone()),
                    MessageType::Image(_) => media("image"),
                    MessageType::Video(_) => media("video"),
                    MessageType::Audio(_) => media("audio"),
                    MessageType::File(_) => media("file"),
                    other => Body::Unsupported(format!("{}: {}", other.msgtype(), other.body())),
                };
                return (body, m.is_edited());
            }
            MsgLikeKind::Redacted => Body::Deleted,
            MsgLikeKind::UnableToDecrypt(_) => Body::Locked,
            MsgLikeKind::Sticker(s) => Body::Media { kind: "sticker".into(), name: s.content().body.clone(), media: String::new() },
            MsgLikeKind::Poll(_) => unsupported("a poll"),
            MsgLikeKind::LiveLocation(_) => unsupported("a live location"),
            MsgLikeKind::Other(_) => unsupported("a custom event"),
        },
        TimelineItemContent::MembershipChange(c) => Body::Notice(format!("{}: {}", c.user_id(),
            c.change().map_or("membership changed".into(), |c| format!("{c:?}")))),
        TimelineItemContent::ProfileChange(c) => Body::Notice(format!("{} changed their profile", c.user_id())),
        TimelineItemContent::OtherState(s) => Body::Notice(format!("room setting changed: {}", s.content().event_type())),
        TimelineItemContent::CallInvite | TimelineItemContent::RtcNotification { .. } => unsupported("a call"),
        TimelineItemContent::FailedToParseMessageLike { event_type, .. } => Body::Unsupported(event_type.to_string()),
        TimelineItemContent::FailedToParseState { event_type, .. } => Body::Unsupported(event_type.to_string()),
    };
    (body, false)
}

fn preview(content: &TimelineItemContent) -> Option<String> {
    match body(content).0 {
        Body::Text { plain, .. } => Some(plain),
        Body::Media { name, .. } => Some(name),
        _ => None,
    }
}
