//! Signal's messages into what the chat history understands, and back. Pure: no store, no network.

use crate::interface::{
    Body, Can, Size,
    contract::{MAX_IMAGE, NewImage},
};
use presage::{
    libsignal_service::{
        content::{ContentBody, sync_message},
        prelude::{Content, GroupMasterKey, GroupSecretParams, Uuid},
        protocol::{Aci, ServiceId},
    },
    proto::{
        AddressableMessage, AttachmentPointer, BodyRange, ConversationIdentifier, DataMessage, EditMessage, GroupContextV2, ReceiptMessage,
        SyncMessage,
        addressable_message::Author,
        body_range::AssociatedValue,
        conversation_identifier::Identifier,
        data_message::{self, Delete, Flags, Quote, Reaction},
        receipt_message,
    },
    store::Thread,
};
use serde::{Deserialize, Serialize};

const DAY_MS: u64 = 24 * 60 * 60 * 1000;
/// Signal's apps refuse later ones.
const MAX_REVISIONS: u32 = 10;
/// The newest kind of message this understands: polls and everything before them.
const PROTOCOL: u32 = data_message::ProtocolVersion::Polls as u32;

/// A message as others name it: who sent it, and when by their clock.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Name {
    pub author: String,
    pub ts: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Quoted {
    pub name: Name,
    pub text: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Message(Box<New>),
    Edit {
        by: String,
        target: u64,
        revision: u64,
        text: String,
    },
    React {
        by: String,
        target: Name,
        emoji: Option<String>,
    },
    /// Whoever wrote it takes it back.
    Delete {
        target: Name,
    },
    /// The admin of a group takes away somebody's message.
    AdminDelete {
        by: String,
        target: Name,
    },
    /// Someone's app has these messages of ours.
    Delivered {
        stamps: Vec<u64>,
    },
    /// Read on another device of ours.
    Read {
        messages: Vec<Name>,
        at: u64,
    },
    /// Removed on another device of ours, for us alone.
    Forget {
        messages: Vec<Name>,
    },
    /// The whole chat, up to these messages.
    ForgetChat {
        newest: Vec<Name>,
    },
    /// Our contacts or groups changed.
    People,
}

#[derive(Clone, Debug, PartialEq)]
pub struct New {
    pub name: Name,
    /// The first is what can be answered; the rest are its further attachments.
    pub parts: Vec<Part>,
    pub quote: Option<Quoted>,
    pub mentions_me: bool,
    /// Seconds from being read, or sent, until it disappears.
    pub expire: Option<u32>,
    /// When that began, if it has.
    pub expire_from: Option<u64>,
    /// Whether it counts as unread.
    pub news: bool,
}

/// What a message shows as one row.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub body: Body,
    /// Set where the body has an `image`.
    pub picture: Option<Picture>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    /// Where Signal has the file and how to decrypt it. Of ours it only describes the file, until that is uploaded.
    pub pointer: AttachmentPointer,
    /// `None` until it was fetched.
    pub file: Option<Vec<u8>>,
}

impl From<Body> for Part {
    fn from(body: Body) -> Self {
        Part { body, picture: None }
    }
}

/// How long messages stay in a chat with one person, which each of them says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Timer {
    pub person: String,
    /// 0 if they don't disappear.
    pub seconds: u32,
    pub version: Option<u32>,
}

/// What a message says of its chat's timer.
pub fn timer(content: &Content, me: &str) -> Option<Timer> {
    let m = match &content.body {
        ContentBody::DataMessage(m) => m,
        ContentBody::SynchronizeMessage(SyncMessage { content: Some(sync_message::Content::Sent(sent)), .. })
            if content.metadata.sender.service_id_string() == me =>
        {
            sent.message.as_ref()?
        }
        _ => return None,
    };
    // These carry none, or not the chat's.
    let other = m.group_v2.is_some()
        || m.delete.is_some()
        || m.reaction.is_some()
        || m.story_context.is_some()
        || m.flags.unwrap_or(0) & Flags::ProfileKeyUpdate as u32 != 0;
    let Thread::Contact(person) = Thread::try_from(content).ok().filter(|_| !other)? else { return None };
    Some(Timer {
        person: person.service_id_string(),
        seconds: m.expire_timer.unwrap_or(0),
        version: m.expire_timer_version.filter(|&v| v > 0),
    })
}

/// Asks the phone for its contacts, and with them the timers.
pub fn ask_for_contacts() -> SyncMessage {
    let r#type = Some(sync_message::request::Type::Contacts.into());
    SyncMessage { content: Some(sync_message::Content::Request(sync_message::Request { r#type })), ..Default::default() }
}

/// The conversation's id. A group's key opens the group, so only what is derived from it is shown.
pub fn chat_id(thread: &Thread) -> String {
    match thread {
        Thread::Contact(person) => person.service_id_string(),
        Thread::Group(key) => group_id(&GroupSecretParams::derive_from_master_key(GroupMasterKey::new(*key)).get_group_identifier()),
    }
}

fn group_id(id: &[u8]) -> String {
    format!("group-{}", hex::encode(id))
}

fn id(aci: Aci) -> String {
    ServiceId::from(aci).service_id_string()
}

/// What arrived, and the chats it belongs to. `name_of` gives the people mentioned their names.
pub fn arrived(content: &Content, me: &str, name_of: &dyn Fn(&str) -> Option<String>) -> Vec<(String, Event)> {
    let from = content.metadata.sender.service_id_string();
    let ts = content.metadata.client_timestamp.timestamp_millis().max(0) as u64;
    let Ok(chat) = Thread::try_from(content).map(|t| chat_id(&t)) else { return vec![] };
    let read = Reading { me, name_of };
    match &content.body {
        ContentBody::DataMessage(m) => read.message(m, from, ts, None).map(|e| (chat, e)).into_iter().collect(),
        ContentBody::EditMessage(e) => read.edit(e, from, ts).map(|e| (chat, e)).into_iter().collect(),
        ContentBody::ReceiptMessage(r) => vec![(chat, Event::Delivered { stamps: r.timestamp.clone() })],
        ContentBody::CallMessage(c) if c.offer.is_some() => {
            let new = New {
                name: Name { author: from, ts },
                parts: vec![Body::Notice("Called you. Calls only work in Signal itself.".into()).into()],
                quote: None,
                mentions_me: false,
                expire: None,
                expire_from: None,
                news: true,
            };
            vec![(chat, Event::Message(new.into()))]
        }
        // Only our own devices may say what we did.
        ContentBody::SynchronizeMessage(s) if from == me => read.sync(s, chat, ts),
        _ => vec![],
    }
}

pub(crate) struct Reading<'a> {
    pub me: &'a str,
    pub name_of: &'a dyn Fn(&str) -> Option<String>,
}

impl Reading<'_> {
    fn sync(&self, s: &SyncMessage, chat: String, at: u64) -> Vec<(String, Event)> {
        if !s.read.is_empty() {
            let messages = s.read.iter().filter_map(|r| Some(Name { author: id(r.parse_sender_aci()?), ts: r.timestamp? })).collect();
            return vec![(String::new(), Event::Read { messages, at })];
        }
        match &s.content {
            Some(sync_message::Content::Sent(sent)) => {
                let ts = sent.timestamp.unwrap_or(at);
                match (&sent.message, &sent.edit_message) {
                    (Some(m), _) => self.message(m, self.me.into(), ts, Some(sent.expiration_start_timestamp.unwrap_or(ts))),
                    (None, Some(e)) => self.edit(e, self.me.into(), ts),
                    _ => None,
                }
                .map(|e| (chat, e))
                .into_iter()
                .collect()
            }
            Some(sync_message::Content::DeleteForMe(d)) => {
                let messages = d
                    .message_deletes
                    .iter()
                    .filter_map(|m| Some((conversation(m.conversation.as_ref()?)?, Event::Forget { messages: names(&m.messages) })));
                let chats = d.conversation_deletes.iter().filter_map(|c| {
                    Some((conversation(c.conversation.as_ref()?)?, Event::ForgetChat { newest: names(&c.most_recent_messages) }))
                });
                messages.chain(chats).collect()
            }
            Some(sync_message::Content::FetchLatest(_) | sync_message::Content::Blocked(_) | sync_message::Content::Contacts(_)) => {
                vec![(String::new(), Event::People)]
            }
            _ => vec![],
        }
    }

    fn edit(&self, e: &EditMessage, by: String, revision: u64) -> Option<Event> {
        let m = e.data_message.as_ref()?;
        Some(Event::Edit { by, target: e.target_sent_timestamp?, revision, text: self.text(m.body.as_deref()?, &m.body_ranges) })
    }

    pub fn message(&self, m: &DataMessage, author: String, ts: u64, expire_from: Option<u64>) -> Option<Event> {
        if let Some(d) = &m.delete {
            return Some(Event::Delete { target: Name { author, ts: d.target_sent_timestamp? } });
        }
        if let Some(d) = &m.admin_delete {
            let target = Uuid::from_slice(d.target_author_aci_binary.as_deref()?).ok()?;
            return Some(Event::AdminDelete { by: author, target: Name { author: id(target.into()), ts: d.target_sent_timestamp? } });
        }
        if let Some(r) = &m.reaction
            && m.story_context.is_none()
        {
            let target = Name { author: id(r.parse_target_author_aci()?), ts: r.target_sent_timestamp? };
            let emoji = r.emoji.clone().filter(|e| !r.remove.unwrap_or(false) && !e.is_empty());
            return Some(Event::React { by: author, target, emoji });
        }
        let (parts, news) = self.parts(m)?;
        let quote = m.quote.as_ref().and_then(|q| {
            Some(Quoted {
                name: Name { author: id(q.parse_author_aci()?), ts: q.id? },
                text: q
                    .text
                    .as_deref()
                    .filter(|t| !t.is_empty())
                    .map(|t| self.text(t, &q.body_ranges))
                    .or_else(|| q.attachments.first().map(|_| "Attachment".into())),
            })
        });
        Some(Event::Message(Box::new(New {
            name: Name { author, ts },
            parts,
            quote,
            news,
            mentions_me: m.body_ranges.iter().any(|r| mentioned(r).as_deref() == Some(self.me)),
            expire: m.expire_timer.filter(|&s| s > 0),
            expire_from,
        })))
    }

    /// What a message shows, and whether it counts as unread. `None` for what only machines read.
    fn parts(&self, m: &DataMessage) -> Option<(Vec<Part>, bool)> {
        let flag = |f: Flags| m.flags.unwrap_or(0) & f as u32 != 0;
        let other = |what: &str| Some((vec![Body::Unsupported(what.into()).into()], true));
        let notice = |what: String| Some((vec![Body::Notice(what).into()], false));
        if flag(Flags::ExpirationTimerUpdate) {
            return notice(match m.expire_timer.unwrap_or(0) {
                0 => "Messages no longer disappear.".into(),
                s => format!("Messages now disappear {} after they are read.", span(s)),
            });
        }
        if flag(Flags::ProfileKeyUpdate) {
            return None;
        }
        // Never the name of what is meant to be seen once.
        if m.is_view_once.unwrap_or(false) {
            return other("a photo or video that can be viewed once, on your phone");
        }
        if m.required_protocol_version.unwrap_or(0) > PROTOCOL {
            return other("a new kind of message, which Signal on your phone may show");
        }
        if m.story_context.is_some() {
            return other("an answer to a story");
        }
        if let Some(p) = &m.poll_create {
            return other(&format!("a poll: {}", p.question.as_deref().unwrap_or("?")));
        }
        if let Some(s) = &m.sticker {
            let name = s.emoji.clone().unwrap_or("Sticker".into());
            return Some((vec![Body::Media { kind: "sticker".into(), name, caption: None, image: None, file: None }.into()], true));
        }
        if !m.contact.is_empty() {
            return other("a shared contact");
        }
        if m.payment.is_some() {
            return other("a payment");
        }
        if m.gift_badge.is_some() {
            return other("a gift");
        }
        if m.group_call_update.is_some() {
            return notice("A group call. Calls only work in Signal itself.".into());
        }
        if m.pin_message.is_some() || m.unpin_message.is_some() || m.poll_vote.is_some() || m.poll_terminate.is_some() {
            return None;
        }
        let text = m.body.as_deref().filter(|b| !b.is_empty()).map(|b| Body::text(self.text(b, &m.body_ranges)).into());
        // A long text travels as a file too, which presage has already read.
        let files = m.attachments.iter().filter(|a| a.content_type() != "text/x-signal-plain").map(file);
        let parts: Vec<Part> = text.into_iter().chain(files).collect();
        if !parts.is_empty() {
            return Some((parts, true));
        }
        match &m.group_v2 {
            Some(g) if g.group_change.is_some() => notice("The group was changed.".into()),
            // Carries only a key, or nothing.
            _ => None,
        }
    }

    /// Puts names where Signal has a placeholder and a range that says who.
    fn text(&self, body: &str, ranges: &[BodyRange]) -> String {
        let mut mentions: Vec<(usize, usize, String)> =
            ranges.iter().filter_map(|r| Some((r.start.unwrap_or(0) as usize, r.length.unwrap_or(0) as usize, mentioned(r)?))).collect();
        if mentions.is_empty() {
            return body.into();
        }
        mentions.sort();
        let units: Vec<u16> = body.encode_utf16().collect();
        let (mut out, mut done) = (String::new(), 0);
        for (start, length, who) in mentions {
            let Some(end) = start.checked_add(length).filter(|&e| start >= done && e <= units.len()) else { continue };
            out += &String::from_utf16_lossy(&units[done..start]);
            out += &format!("@{}", (self.name_of)(&who).unwrap_or(who));
            done = end;
        }
        out + &String::from_utf16_lossy(&units[done..])
    }
}

fn mentioned(r: &BodyRange) -> Option<String> {
    match r.associated_value.as_ref()? {
        AssociatedValue::MentionAci(aci) => Some(id(Uuid::parse_str(aci).ok()?.into())),
        AssociatedValue::MentionAciBinary(aci) => Some(id(Uuid::from_slice(aci).ok()?.into())),
        AssociatedValue::Style(_) => None,
    }
}

fn file(a: &AttachmentPointer) -> Part {
    let picture = (a.content_type().starts_with("image/") && fetchable(a)).then(|| Picture { pointer: a.clone(), file: None });
    Part { body: media(a, picture.is_some()), picture }
}

/// Whether it says where the file is and how to decrypt it, and doesn't claim to be too large.
fn fetchable(a: &AttachmentPointer) -> bool {
    a.attachment_identifier.is_some() && a.key().len() == 64 && a.digest.is_some() && (1..=MAX_IMAGE).contains(&(a.size() as usize))
}

/// A picture of ours.
pub fn picture(image: NewImage, file: Vec<u8>) -> Part {
    let pointer = AttachmentPointer {
        content_type: Some(image.mime),
        file_name: Some(image.name).filter(|n| !n.is_empty()),
        width: Some(image.width),
        height: Some(image.height),
        size: Some(file.len() as u32),
        ..Default::default()
    };
    Part { body: media(&pointer, true), picture: Some(Picture { pointer, file: Some(file) }) }
}

fn media(a: &AttachmentPointer, picture: bool) -> Body {
    let kind = a.content_type().split('/').next().filter(|k| matches!(*k, "image" | "video" | "audio")).unwrap_or("file");
    let name = a.file_name.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| match kind {
        "image" => "Photo".into(),
        "video" => "Video".into(),
        "audio" => "Voice message".into(),
        _ => "File".into(),
    });
    let image = picture.then(|| Size { width: a.width(), height: a.height() });
    Body::Media { kind: kind.into(), name, caption: None, image, file: None }
}

fn conversation(c: &ConversationIdentifier) -> Option<String> {
    match c.identifier.as_ref()? {
        Identifier::ThreadServiceId(s) => ServiceId::parse_from_service_id_string(s).map(|s| s.service_id_string()),
        Identifier::ThreadServiceIdBinary(b) => ServiceId::parse_from_service_id_binary(b).map(|s| s.service_id_string()),
        Identifier::ThreadGroupId(g) => Some(group_id(g)),
        Identifier::ThreadE164(_) => None,
    }
}

fn names(messages: &[AddressableMessage]) -> Vec<Name> {
    messages
        .iter()
        .filter_map(|m| {
            let author = match m.author.as_ref()? {
                Author::AuthorServiceId(s) => ServiceId::parse_from_service_id_string(s)?,
                Author::AuthorServiceIdBinary(b) => ServiceId::parse_from_service_id_binary(b)?,
                Author::AuthorE164(_) => return None,
            };
            Some(Name { author: author.service_id_string(), ts: m.sent_timestamp? })
        })
        .collect()
}

fn span(seconds: u32) -> String {
    let (n, unit) = match seconds {
        s if s % 604_800 == 0 => (s / 604_800, "week"),
        s if s % 86_400 == 0 => (s / 86_400, "day"),
        s if s % 3600 == 0 => (s / 3600, "hour"),
        s if s % 60 == 0 => (s / 60, "minute"),
        s => (s, "second"),
    };
    format!("{n} {unit}{}", if n == 1 { "" } else { "s" })
}

/// What can be done to a message, in a chat that can be written to.
pub fn can(body: &Body, mine: bool, first: bool, failed: bool, revisions: u32, ts: u64, now: u64) -> Vec<Can> {
    if !first || !matches!(body, Body::Text { .. } | Body::Media { .. } | Body::Unsupported(_)) {
        return vec![];
    }
    if failed {
        return vec![Can::Delete];
    }
    let mut can = vec![Can::Reply, Can::React];
    if mine && now < ts + DAY_MS {
        can.push(Can::Delete);
        if matches!(body, Body::Text { .. }) && revisions < MAX_REVISIONS {
            can.push(Can::Edit);
        }
    }
    can
}

pub fn preview(body: &Body) -> String {
    match body {
        Body::Text { plain, .. } => plain.lines().next().unwrap_or_default().to_owned(),
        Body::Media { kind, name, .. } => format!("{kind}: {name}"),
        Body::Notice(t) => t.clone(),
        Body::Deleted => "Deleted".into(),
        Body::Locked => "Can't be decrypted".into(),
        Body::Unsupported(what) => format!("Not shown here: {what}"),
    }
}

// What we send.

pub fn message(text: Option<String>, attachments: Vec<AttachmentPointer>, quote: Option<&Quoted>, ts: u64) -> DataMessage {
    DataMessage {
        body: text,
        attachments,
        timestamp: Some(ts),
        quote: quote.map(|q| Quote {
            id: Some(q.name.ts),
            author_aci: Some(q.name.author.clone()),
            author_aci_binary: binary(&q.name.author),
            text: q.text.clone(),
            r#type: Some(data_message::quote::Type::Normal.into()),
            ..Default::default()
        }),
        ..Default::default()
    }
}

/// `attachments` are those it had: an edit replaces the whole message. `timer` and `group` are what presage adds to a new
/// message, but not to an edit.
pub fn edit(
    target: u64,
    text: String,
    attachments: Vec<AttachmentPointer>,
    ts: u64,
    timer: Option<(u32, u32)>,
    group: Option<GroupContextV2>,
) -> EditMessage {
    EditMessage {
        target_sent_timestamp: Some(target),
        data_message: Some(DataMessage {
            body: Some(text),
            attachments,
            timestamp: Some(ts),
            expire_timer: timer.map(|t| t.0).filter(|&t| t > 0),
            expire_timer_version: timer.map(|t| t.1),
            group_v2: group,
            ..Default::default()
        }),
    }
}

pub fn delete(target: u64) -> DataMessage {
    DataMessage { delete: Some(Delete { target_sent_timestamp: Some(target) }), ..Default::default() }
}

pub fn reaction(target: &Name, emoji: String, remove: bool) -> DataMessage {
    DataMessage {
        reaction: Some(Reaction {
            emoji: Some(emoji),
            remove: Some(remove),
            target_author_aci: Some(target.author.clone()),
            target_author_aci_binary: binary(&target.author),
            target_sent_timestamp: Some(target.ts),
        }),
        required_protocol_version: Some(data_message::ProtocolVersion::Reactions as u32),
        ..Default::default()
    }
}

pub fn read_receipt(stamps: Vec<u64>) -> ReceiptMessage {
    ReceiptMessage { r#type: Some(receipt_message::Type::Read.into()), timestamp: stamps }
}

pub fn read_elsewhere(messages: &[Name]) -> SyncMessage {
    SyncMessage {
        read: messages
            .iter()
            .map(|m| sync_message::Read { sender_aci: Some(m.author.clone()), sender_aci_binary: binary(&m.author), timestamp: Some(m.ts) })
            .collect(),
        ..Default::default()
    }
}

fn binary(author: &str) -> Option<Vec<u8>> {
    Uuid::parse_str(author).ok().map(|u| u.into_bytes().to_vec())
}
