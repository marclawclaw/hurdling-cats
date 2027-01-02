//! The archive of old chats that the phone makes for a device it links, into what the chat history understands. Signal's
//! own reader checks and decrypts it. Only in memory: no store, no network.

use crate::{
    interface::{Body, Sent},
    secrets::Key,
    translate::{Event, Name, New, Reading, Timer, chat_id},
};
use futures_util::io::Cursor;
use libsignal_account_keys::BackupKey;
use libsignal_message_backup::{
    frame::{CursorFactory, FramesReader},
    key::MessageBackupKey,
    parse::VarintDelimitedReader,
    proto::backup::{
        BackupInfo, BodyRange, Chat, ChatItem, Contact, FilePointer, Frame, Group, Quote, Reaction, SendStatus, StandardMessage,
        body_range::AssociatedValue, chat_item::DirectionalDetails, chat_item::Item, file_pointer::locator_info::IntegrityCheck,
        frame::Item as FrameItem, group::group_attribute_blob::Content as Blob, recipient::Destination, send_status::DeliveryStatus,
    },
};
use presage::{
    libsignal_service::{
        prelude::{AttachmentIdentifier, Uuid},
        protocol::{Aci, Pni, ServiceId},
    },
    proto::{
        self, AttachmentPointer, DataMessage,
        data_message::{self, PollCreate, StoryContext},
    },
    store::Thread,
};
use protobuf::Message as _;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

const VERSION: u64 = 1;

/// What became of the chats from before this device was linked.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum History {
    /// It was linked by a version that didn't ask for them.
    NotAsked,
    /// The phone is still to send them, or they are being read.
    Coming,
    Here,
    /// There are none, and why.
    Missing(String),
}

/// The archive isn't what Signal's apps make.
#[derive(Debug, PartialEq, Eq)]
pub struct Broken;

/// What a part of the archive adds.
#[derive(Clone, Debug, PartialEq)]
pub enum Past {
    Person { id: String, name: String },
    Group { id: String, name: String, left: bool },
    Timer(Timer),
    Message(Box<Old>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Old {
    pub chat: String,
    /// Of a group.
    pub master_key: Option<Key>,
    /// `news` if the phone says that it wasn't read.
    pub new: New,
    /// The timestamps of its later versions.
    pub revisions: Vec<u64>,
    pub reactions: Vec<(String, String)>,
    /// Of ours, how far it got.
    pub sent: Option<Sent>,
}

pub struct Archive<'a> {
    me: &'a str,
    frames: VarintDelimitedReader<FramesReader<Cursor<&'a [u8]>>>,
    /// Whom and which chat the numbers in the archive mean.
    recipients: HashMap<u64, (String, Option<Key>)>,
    chats: HashMap<u64, (String, Option<Key>)>,
    names: HashMap<String, String>,
}

impl<'a> Archive<'a> {
    /// Checks the whole archive first. Nothing of one that was damaged or that has another key is read.
    pub async fn open(archive: &'a [u8], key: Key, me: &'a str) -> Result<Self, Broken> {
        let key: BackupKey = BackupKey(key);
        let id = key.derive_backup_id(&Aci::from(Uuid::parse_str(me).map_err(|_| Broken)?));
        let key = MessageBackupKey::derive(&key, &id, None);
        let frames = FramesReader::new(&key, CursorFactory::new(archive)).await.map_err(|_| Broken)?;
        let mut frames = VarintDelimitedReader::new(frames);
        let info = frames.read_next().await.ok().flatten().ok_or(Broken)?;
        if BackupInfo::parse_from_bytes(&info).map_err(|_| Broken)?.version != VERSION {
            return Err(Broken);
        }
        Ok(Self { me, frames, recipients: HashMap::new(), chats: HashMap::new(), names: HashMap::new() })
    }

    pub async fn next(&mut self) -> Result<Option<Frame>, Broken> {
        let frame = self.frames.read_next().await.map_err(|_| Broken)?;
        frame.map(|f| Frame::parse_from_bytes(&f).map_err(|_| Broken)).transpose()
    }

    /// Frames come in an order in which each names only what came before.
    pub fn read(&mut self, frame: Frame, now: u64) -> Option<Past> {
        match frame.item? {
            FrameItem::Account(a) => {
                let name = full_name(&a.givenName, &a.familyName)?;
                self.names.insert(self.me.into(), name);
                None
            }
            FrameItem::Recipient(r) => match r.destination? {
                Destination::Self_(_) => {
                    self.recipients.insert(r.id, (self.me.into(), None));
                    None
                }
                Destination::Contact(c) => {
                    let id = person(&c)?;
                    self.recipients.insert(r.id, (id.clone(), None));
                    let name = name(&c)?;
                    self.names.insert(id.clone(), name.clone());
                    Some(Past::Person { id, name })
                }
                Destination::Group(g) => {
                    let key = Key::try_from(&*g.masterKey).ok()?;
                    let id = chat_id(&Thread::Group(key));
                    self.recipients.insert(r.id, (id.clone(), Some(key)));
                    let Some(Blob::Title(name)) = &g.snapshot.title.content else { return None };
                    Some(Past::Group { id, name: name.clone(), left: self.left(&g) })
                }
                _ => None,
            },
            FrameItem::Chat(c) => self.chat(&c),
            FrameItem::ChatItem(m) => self.message(m, now).map(|m| Past::Message(m.into())),
            _ => None,
        }
    }

    fn left(&self, g: &Group) -> bool {
        let Ok(me) = Uuid::parse_str(self.me) else { return false };
        let invited = g.snapshot.membersPendingProfileKey.iter().any(|m| m.member.userId == me.as_bytes());
        !invited && !g.snapshot.members.iter().any(|m| m.userId == me.as_bytes())
    }

    fn chat(&mut self, c: &Chat) -> Option<Past> {
        let (id, key) = self.recipients.get(&c.recipientId)?;
        // Someone who is only a number here can't be written to.
        if id.starts_with('+') {
            return None;
        }
        self.chats.insert(c.id, (id.clone(), *key));
        key.is_none().then(|| {
            Past::Timer(Timer {
                person: id.clone(),
                seconds: seconds(c.expirationTimerMs.unwrap_or(0)),
                version: Some(c.expireTimerVersion.max(1)),
            })
        })
    }

    fn message(&self, m: ChatItem, now: u64) -> Option<Old> {
        let (chat, master_key) = self.chats.get(&m.chatId)?.clone();
        let (author, sent, unread, had) = match m.directionalDetails? {
            DirectionalDetails::Incoming(i) => (self.recipients.get(&m.authorId)?.0.clone(), None, !i.read, i.dateReceived),
            // One that the phone has still to send comes from there once it is.
            DirectionalDetails::Outgoing(o) => (self.me.to_owned(), Some(sent(&o.sendStatus, chat == self.me)?), false, m.dateSent),
            _ => return None,
        };
        let expire = m.expiresInMs.map(seconds).filter(|&s| s > 0);
        let begun = !unread && !matches!(sent, Some(Sent::Failed { .. }));
        let expire_from = m.expireStartDate.filter(|&d| d > 0).or(begun.then_some(had));
        if expire.zip(expire_from).is_some_and(|(s, from)| from.saturating_add(u64::from(s) * 1000) <= now) {
            return None;
        }
        let (body, reactions) = self.body(m.item?)?;
        // Others name an edited message by its first version.
        let mut stamps: Vec<u64> = m.revisions.iter().map(|r| r.dateSent).chain([m.dateSent]).collect();
        stamps.sort();
        stamps.dedup();
        let name = Name { author, ts: stamps.remove(0) };
        let new = match body {
            Some(body) => {
                let body = DataMessage { expire_timer: expire, ..body };
                let read = Reading { me: self.me, name_of: &|id| self.names.get(id).cloned() };
                let Event::Message(new) = read.message(&body, name.author, name.ts, expire_from)? else { return None };
                New { news: unread, ..*new }
            }
            None => New { name, parts: vec![Body::Deleted.into()], quote: None, mentions_me: false, expire, expire_from, news: false },
        };
        let reactions = self.reactions(reactions);
        Some(Old { chat, master_key, new, revisions: stamps, reactions, sent })
    }

    /// As it would have arrived, and its reactions. Without the message if that was deleted; `None` for what isn't one.
    fn body(&self, item: Item) -> Option<(Option<DataMessage>, Vec<Reaction>)> {
        let empty = DataMessage::default;
        let (body, reactions) = match item {
            Item::StandardMessage(mut m) => {
                let reactions = std::mem::take(&mut m.reactions);
                (self.text(m), reactions)
            }
            Item::StickerMessage(m) => {
                let sticker = data_message::Sticker { emoji: m.sticker.emoji.clone(), ..Default::default() };
                (DataMessage { sticker: Some(sticker), ..empty() }, m.reactions)
            }
            Item::ContactMessage(m) => (DataMessage { contact: vec![Default::default()], ..empty() }, m.reactions),
            // Nothing of what was meant to be seen once.
            Item::ViewOnceMessage(m) => (DataMessage { is_view_once: Some(true), ..empty() }, m.reactions),
            Item::DirectStoryReplyMessage(m) => (DataMessage { story_context: Some(StoryContext::default()), ..empty() }, m.reactions),
            Item::Poll(m) => {
                let poll = PollCreate { question: Some(m.question), ..Default::default() };
                (DataMessage { poll_create: Some(poll), ..empty() }, m.reactions)
            }
            Item::PaymentNotification(_) => (DataMessage { payment: Some(Default::default()), ..empty() }, vec![]),
            Item::GiftBadge(_) => (DataMessage { gift_badge: Some(Default::default()), ..empty() }, vec![]),
            Item::RemoteDeletedMessage(_) | Item::AdminDeletedMessage(_) => return Some((None, vec![])),
            _ => return None,
        };
        Some((Some(body), reactions))
    }

    fn text(&self, m: StandardMessage) -> DataMessage {
        DataMessage {
            body: Some(m.text.body.clone()),
            body_ranges: m.text.bodyRanges.iter().map(range).collect(),
            attachments: m.attachments.iter().map(|a| file(&a.pointer)).collect(),
            quote: m.quote.as_ref().and_then(|q| self.quote(q)),
            ..Default::default()
        }
    }

    fn quote(&self, q: &Quote) -> Option<data_message::Quote> {
        let (author, _) = self.recipients.get(&q.authorId)?;
        Some(data_message::Quote {
            // 0, which no message has, if the phone didn't have the message either.
            id: Some(q.targetSentTimestamp.unwrap_or(0)),
            author_aci: Some(author.clone()),
            text: Some(q.text.body.clone()),
            body_ranges: q.text.bodyRanges.iter().map(range).collect(),
            attachments: q.attachments.iter().map(|_| Default::default()).collect(),
            ..Default::default()
        })
    }

    fn reactions(&self, mut reactions: Vec<Reaction>) -> Vec<(String, String)> {
        reactions.sort_by_key(|r| r.sortOrder);
        reactions.into_iter().filter_map(|r| Some((self.recipients.get(&r.authorId)?.0.clone(), r.emoji))).collect()
    }
}

fn person(c: &Contact) -> Option<String> {
    let uuid = |id: &Option<Vec<u8>>| Uuid::from_slice(id.as_deref()?).ok();
    let id = uuid(&c.aci).map(|u| ServiceId::from(Aci::from(u))).or_else(|| uuid(&c.pni).map(|u| ServiceId::from(Pni::from(u))));
    id.map(|id| id.service_id_string()).or_else(|| c.e164.map(|n| format!("+{n}")))
}

/// In the order in which Signal's apps prefer them.
fn name(c: &Contact) -> Option<String> {
    full_name(&c.nickname.given, &c.nickname.family)
        .or_else(|| full_name(&c.systemGivenName, &c.systemFamilyName))
        .or_else(|| full_name(c.profileGivenName.as_deref()?, c.profileFamilyName.as_deref().unwrap_or_default()))
}

fn full_name(given: &str, family: &str) -> Option<String> {
    Some(format!("{given} {family}").trim().to_owned()).filter(|n| !n.is_empty())
}

fn seconds(ms: u64) -> u32 {
    ms.div_ceil(1000).try_into().unwrap_or(u32::MAX)
}

/// How far a message got with the one who has it furthest, as receipts are shown. `None` if it hasn't left the phone.
fn sent(to: &[SendStatus], note: bool) -> Option<Sent> {
    let any = |is: fn(&DeliveryStatus) -> bool| to.iter().filter_map(|s| s.deliveryStatus.as_ref()).any(is);
    if note {
        Some(Sent::Accepted)
    } else if any(|s| matches!(s, DeliveryStatus::Delivered(_) | DeliveryStatus::Read(_) | DeliveryStatus::Viewed(_))) {
        Some(Sent::Delivered)
    } else if any(|s| matches!(s, DeliveryStatus::Sent(_))) {
        Some(Sent::Accepted)
    } else if any(|s| matches!(s, DeliveryStatus::Failed(_))) {
        Some(Sent::Failed { retry: false })
    } else if any(|s| matches!(s, DeliveryStatus::Pending(_))) {
        None
    } else {
        Some(Sent::Accepted)
    }
}

fn range(r: &BodyRange) -> proto::BodyRange {
    let mention = match &r.associatedValue {
        Some(AssociatedValue::MentionAci(aci)) => Some(proto::body_range::AssociatedValue::MentionAciBinary(aci.clone())),
        _ => None,
    };
    proto::BodyRange { start: Some(r.start), length: Some(r.length), associated_value: mention }
}

/// Signal's servers have it for some weeks. One that the phone describes only by its decrypted contents has no digest,
/// and shows as its name.
fn file(f: &FilePointer) -> AttachmentPointer {
    let at = &f.locatorInfo;
    AttachmentPointer {
        attachment_identifier: at.transitCdnKey.clone().map(AttachmentIdentifier::CdnKey),
        cdn_number: at.transitCdnNumber,
        key: Some(at.key.clone()),
        digest: match &at.integrityCheck {
            Some(IntegrityCheck::EncryptedDigest(digest)) => Some(digest.clone()),
            _ => None,
        },
        size: Some(at.size),
        content_type: f.contentType.clone(),
        file_name: f.fileName.clone(),
        width: f.width,
        height: f.height,
        ..Default::default()
    }
}
