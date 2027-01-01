//! The Matrix SDK's timeline to the common model.

use crate::interface::{contract::MAX_IMAGE, *};
use matrix_sdk::ruma::{
    EventId, OwnedEventId, UInt, UserId,
    events::room::{MediaSource, message::MessageType},
};
use matrix_sdk_ui::timeline::{
    EventSendState, EventTimelineItem, MembershipChange, MsgLikeKind, Profile, TimelineDetails, TimelineItem, TimelineItemContent,
};
use std::{collections::HashMap, sync::Arc};

/// Message keys. A message we send is named before it has a Matrix id, and keeps that name after.
#[derive(Default)]
pub struct Keys(HashMap<OwnedEventId, String>);

impl Keys {
    /// Must see every state an item goes through: only a sent local echo has both ids.
    pub fn learn(&mut self, item: &TimelineItem) {
        let Some(ev) = item.as_event() else { return };
        if let (Some(event), Some(local)) = (ev.event_id(), ev.transaction_id()) {
            self.0.insert(event.to_owned(), local.to_string());
        }
    }

    pub fn of(&self, ev: &EventTimelineItem) -> String {
        match ev.event_id() {
            Some(id) => self.of_event(id),
            None => ev.transaction_id().map(|t| t.to_string()).unwrap_or_default(),
        }
    }

    fn of_event(&self, id: &EventId) -> String {
        self.0.get(id).cloned().unwrap_or_else(|| id.to_string())
    }
}

/// What the account may do in the room.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rights {
    pub write: bool,
    pub delete_others: bool,
    /// Whether messages here can have threads: those in a thread can't.
    pub threads: bool,
}

/// The messages among `items[range]`, or only those that `thread` finds one for.
pub fn messages<'a, I>(
    items: I,
    range: std::ops::Range<usize>,
    keys: &Keys,
    me: &UserId,
    rights: Rights,
    threads_only: bool,
    thread: &dyn Fn(&EventTimelineItem) -> Option<Thread>,
) -> Vec<Message>
where
    I: DoubleEndedIterator<Item = &'a Arc<TimelineItem>> + ExactSizeIterator + Clone,
{
    let mut messages = Vec::new();
    // A receipt covers everything before it.
    let mut seen = false;
    for (i, item) in items.clone().enumerate().rev() {
        if i < range.start {
            break;
        }
        // Date dividers and read markers are the UI's to draw.
        let Some(ev) = item.as_event() else { continue };
        seen |= ev.read_receipts().keys().any(|who| who != me);
        if !range.contains(&i) {
            continue;
        }
        let thread = thread(ev);
        if threads_only && thread.is_none() {
            continue;
        }
        let (body, edited) = body(ev.content());
        let reply_to = ev.content().in_reply_to().map(|r| {
            let (sender, preview) = match &r.event {
                TimelineDetails::Ready(e) => (Some(e.sender.to_string()), preview(&e.content)),
                _ => (None, None),
            };
            let held = items
                .clone()
                .filter_map(|i| i.as_event())
                // What a thread hangs from isn't in it.
                .any(|e| e.event_id() == Some(&*r.event_id) && (rights.threads || e.content().thread_root().is_some()));
            Quote { key: held.then(|| keys.of_event(&r.event_id)), sender, preview }
        });
        let reactions = ev
            .reactions()
            .iter()
            .map(|(emoji, who)| Reaction { emoji: emoji.clone(), count: who.len() as u32, mine: who.contains_key(me) })
            .collect();
        messages.push(Message {
            key: keys.of(ev),
            sender: Sender { address: ev.sender().to_string(), name: name(ev.sender_profile(), ev.sender()), me: ev.is_own() },
            timestamp_ms: ev.timestamp().0.into(),
            body,
            reply_to,
            edited,
            reactions,
            sent: ev.is_own().then(|| match ev.send_state() {
                // The adapter sends these again by itself.
                Some(EventSendState::NotSentYet { .. } | EventSendState::SendingFailed { is_recoverable: true, .. }) => Sent::Queued,
                Some(EventSendState::SendingFailed { .. }) => Sent::Failed { retry: true },
                Some(EventSendState::Sent { .. }) | None if seen => Sent::Delivered,
                Some(EventSendState::Sent { .. }) | None => Sent::Accepted,
            }),
            thread,
            can: can(ev, rights),
            disappears: None,
        });
    }
    messages.reverse();
    messages
}

pub fn can(ev: &EventTimelineItem, rights: Rights) -> Vec<Can> {
    let body = body(ev.content()).0;
    let mut can = Vec::new();
    if !rights.write || matches!(body, Body::Deleted | Body::Notice(_)) && !is_emote(ev) {
        return can;
    }
    let sent = ev.event_id().is_some();
    if sent && ev.can_be_replied_to() {
        can.push(Can::Reply);
        if rights.threads {
            can.push(Can::Thread);
        }
    }
    if sent {
        can.push(Can::React);
    }
    if ev.is_own() || sent && rights.delete_others {
        can.push(Can::Delete);
    }
    if ev.is_editable() && ev.content().as_message().is_some_and(|m| matches!(m.msgtype(), MessageType::Text(_))) {
        can.push(Can::Edit);
    }
    can
}

fn is_emote(ev: &EventTimelineItem) -> bool {
    ev.content().as_message().is_some_and(|m| matches!(m.msgtype(), MessageType::Emote(_)))
}

pub fn name(profile: &TimelineDetails<Profile>, of: &UserId) -> Option<String> {
    match profile {
        TimelineDetails::Ready(p) => real_name(p.display_name.as_deref(), of),
        _ => None,
    }
}

/// Some servers give those without a name their address as one.
pub fn real_name(name: Option<&str>, of: &UserId) -> Option<String> {
    name.filter(|n| !n.trim().is_empty() && *n != of).map(Into::into)
}

pub(crate) fn body(content: &TimelineItemContent) -> (Body, bool) {
    let unsupported = |what: &str| Body::Unsupported(what.to_string());
    let body = match content {
        TimelineItemContent::MsgLike(m) => match &m.kind {
            MsgLikeKind::Message(m) => {
                let media = |kind: &str, name: &str, caption: Option<&str>| Body::Media {
                    kind: kind.into(),
                    name: name.into(),
                    caption: caption.filter(|c| !c.trim().is_empty()).map(Into::into),
                    image: picture(content).map(|p| p.1),
                    file: None,
                };
                let body = match m.msgtype() {
                    MessageType::Text(t) => Body::Text { plain: t.body.clone(), html: t.formatted.as_ref().map(|f| f.body.clone()) },
                    MessageType::Notice(t) => Body::text(&t.body),
                    MessageType::Emote(t) => Body::Notice(t.body.clone()),
                    MessageType::Image(m) => media("image", m.filename(), m.caption()),
                    MessageType::Video(m) => media("video", m.filename(), m.caption()),
                    MessageType::Audio(m) => media("audio", m.filename(), m.caption()),
                    MessageType::File(m) => media("file", m.filename(), m.caption()),
                    MessageType::Location(l) => Body::Unsupported(format!("a location: {}", l.body)),
                    MessageType::VerificationRequest(_) => unsupported("a request to verify a device"),
                    other => Body::Unsupported(format!("{}: {}", other.msgtype(), other.body())),
                };
                return (body, m.is_edited());
            }
            MsgLikeKind::Redacted => Body::Deleted,
            MsgLikeKind::UnableToDecrypt(_) => Body::Locked,
            MsgLikeKind::Sticker(s) => Body::Media {
                kind: "sticker".into(),
                name: s.content().body.clone(),
                caption: None,
                image: picture(content).map(|p| p.1),
                file: None,
            },
            MsgLikeKind::Poll(_) => unsupported("a poll"),
            MsgLikeKind::LiveLocation(_) => unsupported("a live location"),
            MsgLikeKind::Other(_) => unsupported("a custom event"),
        },
        TimelineItemContent::MembershipChange(c) => {
            let who = c.display_name().unwrap_or_else(|| c.user_id().to_string());
            Body::Notice(format!("{who} {}", membership(c.change())))
        }
        TimelineItemContent::ProfileChange(c) => Body::Notice(format!("{} changed their name or picture", c.user_id())),
        TimelineItemContent::OtherState(s) => Body::Notice(setting(&s.content().event_type().to_string())),
        TimelineItemContent::CallInvite | TimelineItemContent::RtcNotification { .. } => unsupported("a call"),
        TimelineItemContent::FailedToParseMessageLike { event_type, .. } => Body::Unsupported(event_type.to_string()),
        TimelineItemContent::FailedToParseState { event_type, .. } => Body::Unsupported(event_type.to_string()),
    };
    (body, false)
}

/// Where the file of a message's picture is, and the picture's size. `None` too if the sender says it is too large.
pub fn picture(content: &TimelineItemContent) -> Option<(MediaSource, Size)> {
    let TimelineItemContent::MsgLike(m) = content else { return None };
    let (source, info) = match &m.kind {
        MsgLikeKind::Message(m) => match m.msgtype() {
            MessageType::Image(i) => (i.source.clone(), i.info.as_deref()),
            _ => return None,
        },
        MsgLikeKind::Sticker(s) => (s.content().source.clone().into(), Some(&s.content().info)),
        _ => return None,
    };
    if info.and_then(|i| i.size).is_some_and(|size| u64::from(size) > MAX_IMAGE as u64) {
        return None;
    }
    let pixels = |n: Option<UInt>| n.and_then(|n| n.try_into().ok()).unwrap_or(0);
    Some((source, Size { width: pixels(info.and_then(|i| i.width)), height: pixels(info.and_then(|i| i.height)) }))
}

fn membership(change: Option<MembershipChange>) -> &'static str {
    use MembershipChange::*;
    match change {
        Some(Joined | InvitationAccepted | KnockAccepted) => "joined",
        Some(Left) => "left",
        Some(Banned | KickedAndBanned) => "was banned",
        Some(Unbanned) => "is no longer banned",
        Some(Kicked) => "was removed",
        Some(Invited) => "was invited",
        Some(InvitationRejected) => "declined the invite",
        Some(InvitationRevoked) => "is no longer invited",
        Some(Knocked) => "asked to join",
        Some(KnockRetracted) => "no longer asks to join",
        Some(KnockDenied) => "was not let in",
        Some(None | Error | NotImplemented) | Option::None => "changed their membership",
    }
}

fn setting(event_type: &str) -> String {
    match event_type {
        "m.room.create" => "The room was created".into(),
        "m.room.name" => "The room's name changed".into(),
        "m.room.topic" => "The room's topic changed".into(),
        "m.room.avatar" => "The room's picture changed".into(),
        "m.room.encryption" => "Messages are encrypted from here on".into(),
        "m.room.power_levels" => "Who may do what changed".into(),
        "m.room.join_rules" => "Who can join changed".into(),
        "m.room.history_visibility" => "Who can read earlier messages changed".into(),
        "m.room.guest_access" => "Whether guests can join changed".into(),
        "m.room.tombstone" => "The room moved to another one".into(),
        other => format!("Room setting changed: {other}"),
    }
}

/// One line saying what a message is.
pub fn preview(content: &TimelineItemContent) -> Option<String> {
    let line = match body(content).0 {
        Body::Text { plain, .. } => plain,
        Body::Media { kind, name, caption, .. } => format!("{kind}: {}", caption.unwrap_or(name)),
        Body::Notice(what) | Body::Unsupported(what) => what,
        Body::Deleted => "Message deleted".into(),
        Body::Locked => return None,
    };
    Some(line.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(200).collect())
}
