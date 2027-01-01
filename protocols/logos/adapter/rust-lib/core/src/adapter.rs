use crate::chat::{self, Chat, Fail};
use crate::pieces::{self, About, Cut, Picture, Piece, Pieces};
use crate::saved::{now_ms, File, Saved};
use base64::prelude::{Engine, BASE64_STANDARD};
use hurdling_cats_interface::contract::*;
use hurdling_cats_interface::{Body, Message, Older, Sender, Sent, Size, Window};
use serde::Serialize;
use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::sync::mpsc::{self, channel, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The delivery networks a person may choose from. The first needs no RLN membership.
pub const PRESETS: [&str; 2] = ["logos.dev", "logos.test"];
/// How often chat_module is read even if it reported nothing: events can be lost.
const TICK: Duration = Duration::from_secs(5);
/// Every so many ticks, messages are read again even where the counts did not move.
const FULL: u32 = 12;
/// How soon to ask again while chat_module does not answer. Logos refuses a module's calls for a moment
/// after loading it.
const AGAIN: Duration = Duration::from_secs(1);
const RESTART_AFTER: Duration = Duration::from_secs(60);
/// The hub reads the list of a connected adapter at least twice in this time.
const HUB_READS: Duration = Duration::from_secs(75);
/// For how long after a picture was sent to ask who has it. chat_module tells only for groups.
const DELIVERY: Duration = Duration::from_secs(600);
const SECURITY: &str = "End-to-end encrypted";
const RESTARTED: &str = "Logos Chat restarted. What they write here can't reach you until you send a message.";
const CUT_OFF: &str = "Older messages from here are no longer available.";
const STOPPED: &str = "Logos Chat is stopped. Start it again in Logos Chat Settings.";

/// How long to wait. Shorter in tests.
#[derive(Clone, Copy)]
pub struct Waits {
    /// Between starting a chat and the first message in it. chat_module loses what is sent before the
    /// other side listens in the new chat, and can't say when it does: that took 0.9 s when measured.
    pub first_message: Duration,
    /// Until "offline" is said. chat_module calls itself online when its node has started, and offline
    /// until it has found others, which takes up to a minute and a half. Messages do go through then.
    pub offline: Duration,
}

impl Default for Waits {
    fn default() -> Waits {
        Waits { first_message: Duration::from_secs(5), offline: Duration::from_secs(120) }
    }
}

/// The contract's events, and the settings app's.
pub trait Events: Send + Sync + 'static {
    fn accounts_changed(&self);
    fn conversations_changed(&self, account: &str);
    fn changed(&self, account: &str, conversation: &str);
    fn settings_changed(&self);
}

/// What the settings app shows.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Settings {
    pub address: Option<String>,
    /// The name others see.
    pub name: Option<String>,
    /// Whether Hurdling Cats is reading our chats.
    pub in_hub: bool,
    /// How many chats a restart ended.
    pub ended: u32,
    pub preset: Option<String>,
    pub presets: Vec<String>,
    /// Whether chat_module has been started, by us or by another app.
    pub running: bool,
    pub connection: AccountState,
    pub busy: bool,
    /// Why the last thing asked for did not work.
    pub error: Option<String>,
}

/// A conversation of chat_module. The next restart ends it, so a chat with somebody is a series of these.
#[derive(Default)]
struct Session {
    info: chat::Conversation,
    messages: Vec<chat::Message>,
    members: Vec<chat::Member>,
    /// In the order in which their first pieces came.
    shots: Vec<Shot>,
    /// The last typed message read.
    seq: i64,
    /// Its typed messages were read once.
    seen: bool,
    /// chat_module has listed it. Until then, its absence from the list means nothing.
    listed: bool,
    /// Its messages are read for the counts in `info`.
    loaded: bool,
    /// From `State::stamp`, so in the order in which they were first seen.
    created_ms: u64,
    /// When a message from the other side was last seen to arrive, from `State::stamp`. 0 if none has.
    heard: u64,
    /// When we started this one with somebody.
    opened: Option<Instant>,
}

/// A picture, or as much of it as came.
struct Shot {
    set: String,
    key: String,
    from_self: bool,
    sender: Option<String>,
    /// When its first piece came.
    timestamp_ms: u64,
    pieces: Pieces,
    /// Pieces that nobody is known to have received.
    undelivered: BTreeSet<i64>,
}

impl Shot {
    /// A picture that somebody else sent can have the same name as ours only if it is a copy.
    fn key(m: &chat::Typed, name: &str) -> String {
        match &m.sender {
            Some(sender) if !m.from_self => format!("i-{name}-{}", sender.get(..16).unwrap_or(sender)),
            _ => format!("i-{name}"),
        }
    }
}

/// The chat that a conversation of chat_module belongs to: the one with that person, or itself.
fn chat_id(c: &chat::Conversation) -> String {
    match &c.peer {
        Some(peer) if !c.group => with(peer),
        _ => c.id.clone(),
    }
}

/// The id of the chat with this person.
fn with(peer: &str) -> String {
    format!("p-{peer}")
}

impl Session {
    fn live(&self) -> bool {
        !self.info.history_only
    }

    fn add(&mut self, m: chat::Typed) {
        self.seq = self.seq.max(m.seq);
        if m.content_type != pieces::TYPE {
            return;
        }
        let Some(piece) = BASE64_STANDARD.decode(&m.payload_base64).ok().and_then(|b| Piece::read(&b)) else { return };
        let set = piece.set();
        let same = |s: &&mut Shot| s.set == set && s.from_self == m.from_self && s.sender == m.sender;
        if let Some(shot) = self.shots.iter_mut().find(same) {
            shot.pieces.add(piece);
            if m.delivered {
                shot.undelivered.remove(&m.seq);
            } else {
                shot.undelivered.insert(m.seq);
            }
            return;
        }
        let mut pieces = Pieces::new(&piece);
        pieces.add(piece);
        let key = Shot::key(&m, &pieces.name());
        let undelivered = (!m.delivered).then_some(m.seq).into_iter().collect();
        self.shots.push(Shot { set, key, from_self: m.from_self, sender: m.sender, timestamp_ms: m.timestamp_ms, pieces, undelivered });
    }

    /// chat_module reads back only the newest messages after a restart.
    fn cut_off(&self) -> bool {
        self.info.message_count > self.messages.len() as u64
    }
}

/// What the contract calls a conversation.
struct Talk<'a> {
    id: String,
    /// Never empty. In the order in which they began.
    sessions: Vec<&'a Session>,
}

impl<'a> Talk<'a> {
    fn new(id: String, mut sessions: Vec<&'a Session>) -> Talk<'a> {
        let first =
            |c: &Session| c.messages.first().map(|m| m.timestamp_ms).into_iter().chain(c.shots.first().map(|s| s.timestamp_ms)).min();
        sessions.sort_by_key(|c| (first(c).unwrap_or(u64::MAX), c.created_ms, &c.info.id));
        Talk { id, sessions }
    }

    fn info(&self) -> &'a chat::Conversation {
        &self.sessions[0].info
    }

    fn group(&self) -> bool {
        self.info().group
    }

    fn peer(&self) -> Option<&'a String> {
        self.info().peer.as_ref().filter(|_| !self.group())
    }

    /// Where a message goes. If the other side restarted, only what they wrote since shows where they listen now.
    fn live(&self) -> Option<&'a Session> {
        // By order of arrival first: the clock may have been set back in between.
        let said = |c: &Session| {
            let shown = c.shots.iter().filter(|s| !s.from_self).map(|s| s.timestamp_ms);
            c.messages.iter().filter(|m| !m.from_self).map(|m| m.timestamp_ms).chain(shown).max()
        };
        self.sessions.iter().copied().filter(|c| c.live()).max_by_key(|c| (c.heard, said(c), c.created_ms, c.info.last_activity_ms))
    }

    /// Its pictures, each once: one that was sent again after a restart can have pieces in two sessions.
    fn shots(&self) -> Vec<(&'a Session, &'a Shot)> {
        let mut all: Vec<(&Session, &Shot)> = Vec::new();
        for (c, s) in self.sessions.iter().flat_map(|c| c.shots.iter().map(move |s| (*c, s))) {
            match all.iter_mut().find(|(_, have)| have.key == s.key) {
                Some(have) if have.1.pieces.progress() < s.pieces.progress() => *have = (c, s),
                Some(_) => {}
                None => all.push((c, s)),
            }
        }
        all
    }

    fn ended(&self) -> bool {
        self.peer().is_none() && self.live().is_none()
    }
}

struct Row {
    message: Message,
    read: bool,
    /// The session it is recorded in.
    session: Option<String>,
}

#[derive(Clone, Copy, PartialEq)]
enum Out {
    Queued,
    Handed,
    Failed { retry: bool },
}

/// A message sent through this adapter. Its key outlives the queue.
struct Outgoing {
    key: String,
    conversation: String,
    text: String,
    /// Sent in place of `text`, which is its caption. Its key names it here and there, so sending a piece twice is harmless.
    picture: Option<(Picture, Cut)>,
    request: String,
    queued_ms: u64,
    state: Out,
    /// The conversation of chat_module that it was handed to.
    session: Option<String>,
    /// It didn't answer, so the message may or may not have gone.
    unsure: bool,
    /// chat_module's id for it, once found in its history.
    id: Option<String>,
}

impl Outgoing {
    fn sent(&self) -> Sent {
        match self.state {
            Out::Queued => Sent::Queued,
            Out::Handed => Sent::HandedOff,
            Out::Failed { retry } => Sent::Failed { retry },
        }
    }

    /// It has not been handed to chat_module.
    fn waits(&self) -> bool {
        self.state == Out::Queued && self.session.is_none()
    }
}

struct State {
    saved: Saved,
    /// For as long as the outbox is remembered.
    run: String,
    address: Option<String>,
    delivery: chat::Status,
    offline_since: Option<Instant>,
    /// Offline for longer than it takes to find others.
    offline_long: bool,
    reachable: bool,
    /// By chat_module's id.
    sessions: HashMap<String, Session>,
    /// Left since chat_module was last asked for its list, which may still have them.
    left: HashSet<String>,
    /// Those a session is being started with, or whose chat is being left. Messages to them wait.
    claimed: HashSet<String>,
    /// Ids that chats had before chat_module knew who they are with. A reader may still use them.
    former: HashSet<String>,
    outbox: Vec<Outgoing>,
    names: HashMap<String, String>,
    busy: u32,
    error: Option<String>,
    /// When the hub last read the chats.
    hub_read: Option<Instant>,
}

enum Job {
    Sync,
    /// Read one conversation again, whatever its counts say.
    Read(String),
    /// Send the next message that waits in this chat.
    Send(String),
    Start(String),
    SetName(String),
    DeleteEnded,
    Named(String, String),
}

struct Inner {
    chat: Arc<dyn Chat>,
    events: Arc<dyn Events>,
    file: File,
    waits: Waits,
    state: Mutex<State>,
    jobs: mpsc::Sender<Job>,
}

/// Keeps others from starting a session with this person. Lets the messages to them go on when dropped.
struct Claim<'a> {
    inner: &'a Inner,
    peer: String,
}

impl Drop for Claim<'_> {
    fn drop(&mut self) {
        let mut s = self.inner.lock();
        s.claimed.remove(&self.peer);
        // While locked, so that what is written next comes after these.
        for o in s.outbox.iter().filter(|o| o.waits() && o.conversation == with(&self.peer)) {
            let _ = self.inner.jobs.send(Job::Send(o.conversation.clone()));
        }
    }
}

pub struct Adapter {
    inner: Arc<Inner>,
}

fn failed(fail: Fail) -> Error {
    match fail {
        Fail::Refused(why) => Error::new(Code::Failed, why),
        Fail::Unreachable => Error::new(Code::Unavailable, "chat_module did not answer"),
    }
}

fn why(fail: Fail) -> String {
    failed(fail).message
}

fn not_found(what: &str) -> Error {
    Error::new(Code::NotFound, format!("no such {what}"))
}

fn not_possible(why: impl Into<String>) -> Error {
    Error::new(Code::NotPossible, why)
}

/// An account address is the hex of its 32-byte key.
fn address(typed: &str) -> Result<String> {
    let a = typed.trim().to_ascii_lowercase();
    if a.len() == 64 && a.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(a)
    } else {
        Err(Error::new(Code::Invalid, "a Logos address is 64 letters and digits, 0-9 and a-f"))
    }
}

/// Where a queued message goes.
enum Route {
    Into(String),
    /// Nothing is open with this person.
    Open(String),
}

/// A key per message, in `messages`' order. chat_module gives received messages no id, so sender,
/// time and text name them, and a count tells apart two that agree on all three.
fn keys(messages: &[&chat::Message], outbox: &HashMap<&str, &str>) -> Vec<String> {
    let mut seen: HashMap<u64, u32> = HashMap::new();
    messages
        .iter()
        .map(|m| match &m.message_id {
            Some(id) => outbox.get(id.as_str()).map_or_else(|| format!("m-{id}"), |key| key.to_string()),
            None => {
                let mut h = DefaultHasher::new();
                (m.from_self, &m.sender, m.timestamp_ms, &m.content).hash(&mut h);
                let hash = h.finish();
                let n = seen.entry(hash).or_default();
                *n += 1;
                format!("r-{hash:016x}-{n}")
            }
        })
        .collect()
}

impl State {
    /// A time for what happens now, later than all it gave before.
    fn stamp(&self) -> u64 {
        let last = self.sessions.values().map(|c| c.created_ms.max(c.heard)).max().unwrap_or_default();
        now_ms().max(last + 1)
    }

    fn claim(&mut self, peer: &str) -> bool {
        self.claimed.insert(peer.into())
    }

    fn running(&self) -> bool {
        !matches!(self.delivery.delivery_state.as_str(), "" | "stopped")
    }

    /// Whether something can be sent. chat_module takes it before its network node has started too, but
    /// then loses it and says it went well.
    fn can_send(&self) -> Result<()> {
        match self.delivery.delivery_state.as_str() {
            "" | "stopped" => Err(not_possible(STOPPED)),
            "initialising" => Err(not_possible("Logos Chat is still connecting to the network. Try again in a moment.")),
            "error" => Err(not_possible("Logos Chat could not connect to the network. Start it again in Logos Chat Settings.")),
            _ => Ok(()),
        }
    }

    fn connection(&self) -> AccountState {
        let detail = &self.delivery.detail;
        let offline = |or: &str| AccountState::Offline(if detail.is_empty() { or.into() } else { detail.clone() });
        if !self.reachable {
            return AccountState::Offline("chat_module is not answering".into());
        }
        match self.delivery.delivery_state.as_str() {
            "online" => AccountState::Online,
            "initialising" => AccountState::Connecting,
            "offline" if !self.offline_long => AccountState::Connecting,
            "offline" => offline("no connection to the network"),
            "error" => offline("the network could not be started"),
            _ => AccountState::Attention(STOPPED.into()),
        }
    }

    fn account(&self, id: &str) -> Result<()> {
        if self.address.as_deref() == Some(id) {
            Ok(())
        } else {
            Err(not_found("account"))
        }
    }

    fn talks(&self) -> Vec<Talk<'_>> {
        let mut by_id: HashMap<String, Vec<&Session>> = HashMap::new();
        for c in self.sessions.values() {
            by_id.entry(chat_id(&c.info)).or_default().push(c);
        }
        by_id.into_iter().map(|(id, sessions)| Talk::new(id, sessions)).collect()
    }

    /// Also by the id that a chat had before chat_module knew who it is with.
    fn talk(&self, id: &str) -> Option<Talk<'_>> {
        let id = self.sessions.get(id).map_or_else(|| id.into(), |c| chat_id(&c.info));
        let sessions: Vec<&Session> = self.sessions.values().filter(|c| chat_id(&c.info) == id).collect();
        (!sessions.is_empty()).then(|| Talk::new(id, sessions))
    }

    fn conv(&self, account: &str, id: &str) -> Result<Talk<'_>> {
        self.account(account)?;
        self.talk(id).ok_or_else(|| not_found("conversation"))
    }

    fn name(&self, address: &str) -> Option<String> {
        self.names.get(address).filter(|n| !n.is_empty()).cloned()
    }

    fn sender(&self, address: &str) -> Sender {
        let me = self.address.as_deref() == Some(address);
        Sender { address: address.into(), name: self.name(address), me }
    }

    fn title(&self, t: &Talk) -> String {
        if let Some(n) = t.sessions.iter().rev().find_map(|c| c.info.nickname.clone().filter(|n| !n.is_empty())) {
            return n;
        }
        match t.peer() {
            Some(peer) => self.name(peer),
            None => t.info().name.clone().filter(|_| t.group()),
        }
        .unwrap_or_default()
    }

    fn state_of(&self, t: &Talk) -> ConversationState {
        if t.ended() {
            let next = if t.group() { "Ask a member to invite you again." } else { "Whoever started this one has to start another." };
            ConversationState::Ended(format!("Logos Chat restarted, which ends its {}. {next}", if t.group() { "groups" } else { "chats" }))
        } else {
            ConversationState::Joined
        }
    }

    /// The time up to which the person has read this session.
    fn read(&self, c: &Session) -> u64 {
        self.saved.read.get(&c.info.id).copied().unwrap_or(self.saved.since)
    }

    fn message(&self, key: String, m: &chat::Message) -> Message {
        let me = self.address.clone().unwrap_or_default();
        let from = if m.from_self { me } else { m.sender.clone().unwrap_or_else(|| "unknown".into()) };
        Message {
            key,
            sender: Sender { name: self.name(&from), address: from, me: m.from_self },
            timestamp_ms: m.timestamp_ms,
            body: Body::text(&m.content),
            reply_to: None,
            edited: false,
            reactions: vec![],
            sent: m.from_self.then_some(if m.delivered { Sent::Delivered } else { Sent::HandedOff }),
            thread: None,
            can: vec![],
        }
    }

    /// A picture as chat_module has it. `sending` is what we know of it, if we sent it since we started.
    fn shown(&self, s: &Shot, sending: Option<&Outgoing>) -> Message {
        let said = chat::Message { from_self: s.from_self, timestamp_ms: s.timestamp_ms, sender: s.sender.clone(), ..Default::default() };
        let mut m = self.message(s.key.clone(), &said);
        let sent = sending.and_then(|o| o.picture.as_ref()).map(|(picture, _)| picture);
        let (have, all) = s.pieces.progress();
        m.body = match s.pieces.picture().or(sent) {
            Some(picture) => body(picture),
            None if s.pieces.broken() => Body::Unsupported("a picture that can't be read".into()),
            None => Body::Media { kind: "image".into(), name: format!("{have} of {all} parts arrived"), caption: None, image: None },
        };
        if s.from_self {
            m.sent = Some(match sending.map(Outgoing::sent) {
                Some(sent) if sent != Sent::HandedOff => sent,
                // We stopped in between, and no longer have the rest.
                None if s.pieces.picture().is_none() => Sent::Failed { retry: false },
                _ if s.undelivered.is_empty() => Sent::Delivered,
                _ => Sent::HandedOff,
            });
        }
        m
    }

    /// What the adapter itself has to say in a chat. Ours, so that nobody takes it for a new message.
    fn notice(&self, key: String, text: &str, timestamp_ms: u64) -> Message {
        let said = chat::Message { from_self: true, delivered: true, timestamp_ms, ..Default::default() };
        Message { body: Body::Notice(text.into()), ..self.message(key, &said) }
    }

    /// The chat as shown: chat_module's history, then what it has not recorded.
    fn timeline(&self, t: &Talk) -> Vec<Row> {
        let mine: Vec<&Outgoing> = self.outbox.iter().filter(|o| o.conversation == t.id).collect();
        let by_id = mine.iter().filter_map(|o| Some((o.id.as_deref()?, o.key.as_str()))).collect();
        // Sessions can overlap. Each keeps its own order, also when the clock was set back in between.
        let mut said: Vec<(u64, &Session, std::result::Result<&chat::Message, &Shot>)> = Vec::new();
        for c in &t.sessions {
            let mut at = 0;
            said.extend(c.messages.iter().map(|m| {
                at = at.max(m.timestamp_ms);
                (at, *c, Ok(m))
            }));
        }
        said.extend(t.shots().into_iter().map(|(c, s)| (s.timestamp_ms, c, Err(s))));
        said.sort_by_key(|(at, ..)| *at);
        let mut named = keys(&said.iter().filter_map(|(_, _, m)| m.ok()).collect::<Vec<_>>(), &by_id).into_iter();
        let keys: Vec<String> =
            said.iter().map(|(_, _, m)| m.map_or_else(|s| s.key.clone(), |_| named.next().unwrap_or_default())).collect();
        let known: HashSet<String> = keys.iter().cloned().collect();
        let mut all: Vec<Row> = Vec::with_capacity(said.len());
        let mut begun: HashSet<&str> = t.sessions.first().map(|c| c.info.id.as_str()).into_iter().collect();
        for (key, (_, c, m)) in keys.into_iter().zip(&said) {
            let timestamp_ms = m.map_or_else(|s| s.timestamp_ms, |m| m.timestamp_ms);
            let read = timestamp_ms <= self.read(c);
            if begun.insert(&c.info.id) && c.cut_off() {
                let read = all.last().is_some_and(|r| r.read);
                all.push(Row { message: self.notice(format!("cut-{}", c.info.id), CUT_OFF, timestamp_ms), read, session: None });
            }
            let message = match m {
                Ok(m) => self.message(key, m),
                Err(s) => self.shown(s, mine.iter().find(|o| o.key == key).copied()),
            };
            all.push(Row { message, read, session: Some(c.info.id.clone()) });
        }
        if let (None, Some(_), Some(last)) = (t.live(), t.peer(), all.last()) {
            let (at, read) = (last.message.timestamp_ms, last.read);
            // The UI remembers what was read by key, so another restart needs another one.
            let key = format!("restarted-{}", last.message.key);
            all.push(Row { message: self.notice(key, RESTARTED, at), read, session: None });
        }
        // Our own, so there is nothing to read in them.
        let read = all.last().is_none_or(|r| r.read);
        for o in mine.iter().filter(|o| !known.contains(&o.key)) {
            let unrecorded = chat::Message { from_self: true, content: o.text.clone(), timestamp_ms: o.queued_ms, ..Default::default() };
            let mut m = self.message(o.key.clone(), &unrecorded);
            if let Some((picture, _)) = &o.picture {
                m.body = body(picture);
            }
            m.sent = Some(o.sent());
            all.push(Row { message: m, read, session: None });
        }
        all
    }

    fn unread(&self, t: &Talk) -> u32 {
        let new = |c: &&Session| c.messages.iter().filter(|m| !m.from_self && m.timestamp_ms > self.read(c)).count() as u32;
        let pictures = t.shots().into_iter().filter(|(c, s)| !s.from_self && s.timestamp_ms > self.read(c)).count() as u32;
        t.sessions.iter().map(new).sum::<u32>() + pictures
    }

    fn conversation(&self, t: &Talk) -> Conversation {
        let timeline = self.timeline(t);
        let preview = timeline.iter().rev().find_map(|r| match &r.message.body {
            Body::Text { plain, .. } => Some(plain.lines().next().unwrap_or_default().chars().take(160).collect()),
            Body::Media { name, caption, .. } => {
                Some(caption.as_ref().unwrap_or(name).lines().next().unwrap_or_default().chars().take(160).collect())
            }
            _ => None,
        });
        let ended = t.ended();
        // chat_module names whoever started a chat only with their first message, which it can lose.
        let lost = timeline.is_empty() && !t.group() && !ended && t.peer().is_none();
        let preview = preview.or_else(|| lost.then(|| "Somebody started this chat, but nothing arrived yet".into()));
        let newest = timeline.last().map_or(0, |r| r.message.timestamp_ms);
        let mut activity_ms = t.sessions.iter().map(|c| c.info.last_activity_ms).fold(newest, u64::max);
        if activity_ms == 0 {
            activity_ms = t.live().map_or(0, |c| c.created_ms);
        }
        let unread = self.unread(t);
        Conversation {
            id: t.id.clone(),
            name: self.title(t),
            peer: t.peer().cloned(),
            kind: if t.group() { Kind::Group } else { Kind::Direct },
            state: self.state_of(t),
            security: SECURITY.into(),
            unread,
            mentions: if t.group() { 0 } else { unread },
            unread_threads: 0,
            marked_unread: false,
            activity_ms,
            preview,
            invites: if t.group() && !ended { Invites::Addresses } else { Invites::None },
        }
    }

    fn rows(&self) -> Vec<Conversation> {
        let mut rows: Vec<Conversation> = self.talks().iter().map(|t| self.conversation(t)).collect();
        rows.sort_by(|a, b| b.activity_ms.cmp(&a.activity_ms).then_with(|| a.id.cmp(&b.id)));
        rows
    }

    fn accounts(&self) -> Vec<Account> {
        self.address
            .iter()
            .map(|a| Account {
                id: a.clone(),
                address: a.clone(),
                name: self.name(a),
                state: self.connection(),
                new_groups: Invites::Addresses,
                sends_images: true,
                run: self.run.clone(),
            })
            .collect()
    }

    fn settings(&self) -> Settings {
        Settings {
            address: self.address.clone(),
            name: self.address.as_deref().and_then(|a| self.name(a)),
            in_hub: self.hub_read.is_some_and(|at| at.elapsed() < HUB_READS),
            ended: self.talks().iter().filter(|t| t.ended()).count() as u32,
            preset: self.saved.preset.clone(),
            presets: PRESETS.map(String::from).to_vec(),
            running: self.running(),
            connection: self.connection(),
            busy: self.busy > 0,
            error: self.error.clone(),
        }
    }

    /// Ties messages chat_module has recorded to the ones we asked it to send.
    /// `fresh` says its history was just read: a message we are unsure of that isn't there has not gone.
    fn bind(&mut self, session: &str, fresh: bool) {
        let Some(c) = self.sessions.get(session) else { return };
        let mut taken: HashSet<String> = self.outbox.iter().filter_map(|o| o.id.clone()).collect();
        for o in &mut self.outbox {
            let settled = o.picture.is_some() || o.id.is_some() || !o.unsure && matches!(o.state, Out::Failed { .. });
            if settled || o.session.as_deref() != Some(session) {
                continue;
            }
            let found = c.messages.iter().find(|m| {
                m.from_self
                    && m.content == o.text
                    && m.timestamp_ms >= o.queued_ms
                    && m.message_id.as_ref().is_some_and(|id| !taken.contains(id))
            });
            if let Some(m) = found {
                o.id = m.message_id.clone();
                o.state = Out::Handed;
                taken.extend(o.id.clone());
            } else if o.unsure && fresh {
                o.state = Out::Failed { retry: true };
            }
        }
    }
}

impl Inner {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Changes the state and raises the events for whatever now reads differently.
    fn update<T>(&self, touched: &[&str], change: impl FnOnce(&mut State) -> T) -> T {
        let see = |s: &State| {
            let window = |t: Talk| (s.timeline(&t).into_iter().map(|r| r.message).collect(), members(s, &t));
            let windows: Vec<(Vec<Message>, Vec<Sender>)> = touched.iter().map(|id| s.talk(id).map(window).unwrap_or_default()).collect();
            (s.accounts(), s.rows(), s.settings(), windows)
        };
        let mut s = self.lock();
        let before = see(&s);
        let out = change(&mut s);
        let after = see(&s);
        let account = s.address.clone().unwrap_or_default();
        let former: Vec<(String, String)> = s.former.iter().filter_map(|was| Some((was.clone(), s.talk(was)?.id))).collect();
        drop(s);
        if before.0 != after.0 {
            self.events.accounts_changed();
        }
        if before.1 != after.1 {
            self.events.conversations_changed(&account);
        }
        for (id, (b, a)) in touched.iter().zip(before.3.iter().zip(&after.3)) {
            let row = |rows: &[Conversation]| rows.iter().find(|c| c.id == *id).cloned();
            if b != a || row(&before.1) != row(&after.1) {
                self.events.changed(&account, id);
                former.iter().filter(|(_, now)| now == id).for_each(|(was, _)| self.events.changed(&account, was));
            }
        }
        if before.2 != after.2 {
            self.events.settings_changed();
        }
        out
    }

    /// Reads chat_module. `force` names a session to read whatever its counts say.
    fn sync(&self, force: Option<&str>, all: bool) {
        let status = match self.chat.status() {
            Ok(status) => status,
            Err(_) => return self.update(&[], |s| s.reachable = false),
        };
        let stopped = status.delivery_state == "stopped";
        self.update(&[], |s| {
            s.reachable = true;
            s.delivery = status;
            s.offline_since = (s.delivery.delivery_state == "offline").then(|| s.offline_since.unwrap_or_else(Instant::now));
            s.offline_long = s.offline_since.is_some_and(|t| t.elapsed() >= self.waits.offline);
        });
        // A stopped module lists nothing, which says nothing about what there is.
        if stopped {
            return;
        }
        let Ok(address) = self.chat.address() else { return };
        self.lock().left.clear();
        let Ok(mut list) = self.chat.conversations() else { return };
        if address.is_empty() {
            return;
        }

        let stale: Vec<chat::Conversation> = {
            let s = self.lock();
            list.iter()
                .filter(|c| {
                    // What a restart ended doesn't change any more.
                    all && !c.history_only
                        || force == Some(c.id.as_str())
                        || s.sessions.get(&c.id).is_none_or(|have| {
                            !have.loaded
                                || (have.info.message_count, have.info.last_activity_ms, have.info.history_only)
                                    != (c.message_count, c.last_activity_ms, c.history_only)
                        })
                })
                .cloned()
                .collect()
        };
        let mut read = HashMap::new();
        let mut unread = HashSet::new();
        for c in stale {
            match self.chat.messages(&c.id) {
                Ok(messages) => drop(read.insert(c.id, messages)),
                Err(_) => drop(unread.insert(c.id)),
            }
        }
        let mut typed = HashMap::new();
        for c in &list {
            let after = {
                let s = self.lock();
                match s.sessions.get(&c.id) {
                    Some(have) if have.seen => {
                        let since = now_ms().saturating_sub(DELIVERY.as_millis() as u64);
                        let asked = |s: &&Shot| c.group && s.from_self && s.timestamp_ms > since;
                        let first = have.shots.iter().filter(asked).filter_map(|s| s.undelivered.first()).min();
                        match first {
                            Some(first) if all => Some(first - 1),
                            _ => (all && !c.history_only || force == Some(c.id.as_str())).then_some(have.seq),
                        }
                    }
                    _ => Some(0),
                }
            };
            if let Some(messages) = after.and_then(|after| self.typed(&c.id, after)) {
                typed.insert(c.id.clone(), messages);
            }
        }
        let mut rosters = HashMap::new();
        for c in list.iter().filter(|c| c.group && !c.history_only) {
            if let Ok(members) = self.chat.members(&c.id) {
                rosters.insert(c.id.clone(), members);
            }
        }
        let mut addresses: HashSet<String> = list.iter().filter_map(|c| c.peer.clone()).collect();
        addresses.extend(rosters.values().flatten().map(|m| m.address.clone()));
        addresses.extend(read.values().flatten().filter_map(|m| m.sender.clone()));
        addresses.extend(typed.values().flatten().filter_map(|m| m.sender.clone()));
        addresses.insert(address.clone());
        addresses.retain(|a| self.lock().name(a).is_none());
        let names: Vec<(String, String)> =
            addresses.into_iter().filter_map(|a| Some((self.chat.display_name(&a).ok()?, a)).map(|(n, a)| (a, n))).collect();

        // A chat's id changes when chat_module learns who it is with.
        let mut touched: HashSet<String> = self.lock().sessions.values().map(|c| chat_id(&c.info)).collect();
        touched.extend(list.iter().map(chat_id));
        let touched: Vec<&str> = touched.iter().map(String::as_str).collect();
        self.update(&touched, |s| {
            s.address = Some(address);
            s.names.extend(names);
            list.retain(|c| !s.left.contains(&c.id));
            let listed: HashSet<&str> = list.iter().map(|c| c.id.as_str()).collect();
            s.sessions.retain(|id, c| !c.listed || listed.contains(id.as_str()));
            let now = s.stamp();
            for c in &list {
                if s.sessions.get(&c.id).is_some_and(|have| chat_id(&have.info) != chat_id(c)) {
                    s.former.insert(c.id.clone());
                }
                let have = s.sessions.entry(c.id.clone()).or_insert_with(|| Session { created_ms: now, ..Session::default() });
                have.listed = true;
                let fresh = read.contains_key(&c.id);
                match read.remove(&c.id) {
                    Some(messages) => {
                        let theirs = |all: &[chat::Message]| all.iter().filter(|m| !m.from_self).count();
                        if theirs(&messages) > theirs(&have.messages) {
                            have.heard = now;
                        }
                        have.messages = messages;
                        have.info = c.clone();
                        have.loaded = true;
                    }
                    None => {
                        let (n, at) = (have.info.message_count, have.info.last_activity_ms);
                        have.info = c.clone();
                        // Counts are kept only with the messages they belong to.
                        (have.info.message_count, have.info.last_activity_ms) = (n, at);
                        have.loaded &= !unread.contains(&c.id);
                    }
                }
                if let Some(messages) = typed.remove(&c.id) {
                    if messages.iter().any(|m| !m.from_self && m.seq > have.seq) {
                        have.heard = now;
                    }
                    messages.into_iter().for_each(|m| have.add(m));
                    have.seen = true;
                }
                if let Some(members) = rosters.remove(&c.id) {
                    have.members = members;
                }
                s.bind(&c.id, fresh);
            }
            let mut outbox = std::mem::take(&mut s.outbox);
            outbox.retain_mut(|o| s.talk(&o.conversation).map(|t| o.conversation = t.id).is_some());
            for o in outbox.iter_mut().filter(|o| o.unsure && o.state == Out::Queued) {
                if o.session.as_ref().is_some_and(|id| !s.sessions.contains_key(id)) {
                    // Its history is gone, so nothing can say whether sending it again would repeat it.
                    o.state = Out::Failed { retry: false };
                }
            }
            s.outbox = outbox;
        });
    }

    /// All typed messages after this one.
    fn typed(&self, session: &str, mut after: i64) -> Option<Vec<chat::Typed>> {
        let mut read = Vec::new();
        loop {
            let more = self.chat.typed(session, after).ok()?;
            match more.last() {
                Some(last) if last.seq > after => after = last.seq,
                _ => return Some(read),
            }
            read.extend(more);
        }
    }

    fn start(&self, preset: &str) -> std::result::Result<(), String> {
        self.chat.init(preset).map_err(why)
    }

    /// Deletes a chat with all its sessions. Those that are gone stay gone if one fails.
    fn delete(&self, conversation: &str) -> chat::Result<()> {
        let _claim = {
            let mut s = self.lock();
            match s.talk(conversation).and_then(|t| t.peer().cloned()) {
                Some(peer) if !s.claim(&peer) => {
                    return Err(Fail::Refused("A message to them is still being sent. Try again in a minute.".into()));
                }
                peer => peer.map(|peer| Claim { inner: self, peer }),
            }
        };
        let ids = || -> Vec<String> {
            let s = self.lock();
            s.talk(conversation).map(|t| t.sessions.iter().map(|c| c.info.id.clone()).collect()).unwrap_or_default()
        };
        for id in ids() {
            self.chat.delete(&id)?;
            self.update(&[conversation], |s| {
                let was = s.talk(conversation).map(|t| t.id);
                s.sessions.remove(&id);
                s.left.insert(id.clone());
                if was.as_deref().is_some_and(|was| s.talk(was).is_none()) {
                    s.outbox.retain(|o| Some(&o.conversation) != was.as_ref());
                }
                if s.saved.read.remove(&id).is_some() {
                    self.file.write(&s.saved);
                }
            });
        }
        Ok(())
    }

    /// Starts a session with somebody who is claimed.
    fn open(&self, peer: &str) -> Result<String> {
        self.lock().can_send()?;
        let id = self.chat.create_direct(peer).map_err(failed)?;
        self.update(&[&with(peer)], |s| {
            let info = chat::Conversation { id: id.clone(), peer: Some(peer.into()), ..Default::default() };
            let created_ms = s.stamp();
            let c = s.sessions.entry(id.clone()).or_insert_with(|| Session { info, created_ms, ..Session::default() });
            c.opened = Some(Instant::now());
        });
        Ok(id)
    }

    /// The next message that waits in this chat, and where it goes as things are now.
    /// None too while it has to wait for a claim to end.
    fn next(&self, chat: &str) -> Option<(String, Route)> {
        let mut s = self.lock();
        let t = s.talk(chat)?;
        let key = s.outbox.iter().find(|o| o.waits() && (o.conversation == t.id || o.conversation == chat))?.key.clone();
        let (peer, live) = (t.peer().cloned(), t.live().map(|c| c.info.id.clone()));
        let own = t.info().id.clone();
        match (live, peer) {
            (_, Some(peer)) if s.claimed.contains(&peer) => None,
            (None, Some(peer)) => {
                s.claim(&peer);
                Some((key, Route::Open(peer)))
            }
            (live, _) => Some((key, Route::Into(live.unwrap_or(own)))),
        }
    }

    /// Starts a session for the messages that wait for one with this person, who is claimed.
    fn open_for_waiting(&self, peer: String) {
        let claim = Claim { inner: self, peer };
        if self.open(&claim.peer).is_err() {
            // Nothing was handed over, so sending them again can't repeat them.
            let id = with(&claim.peer);
            self.update(&[&id], |s| {
                let waiting = s.outbox.iter_mut().filter(|o| o.waits() && o.conversation == id);
                waiting.for_each(|o| o.state = Out::Failed { retry: true });
            });
        }
    }

    /// Runs what the settings app asked for, and shows how it went.
    fn asked(&self, work: impl FnOnce() -> std::result::Result<(), String>) {
        let result = work();
        self.sync(None, false);
        self.update(&[], |s| {
            s.busy = s.busy.saturating_sub(1);
            s.error = result.err();
        });
    }

    fn send(self: &Arc<Self>, chat: &str) {
        let (key, session) = match self.next(chat) {
            None => return,
            Some((key, Route::Into(id))) => (key, id),
            Some((_, Route::Open(peer))) => {
                // Can take most of a minute, and nothing else should wait for it.
                let inner = self.clone();
                std::thread::spawn(move || inner.open_for_waiting(peer));
                return;
            }
        };
        let opened = self.lock().sessions.get(&session).and_then(|c| c.opened);
        // Here and not in a thread of its own, so that messages keep their order.
        if let Some(opened) = opened {
            std::thread::sleep(self.waits.first_message.saturating_sub(opened.elapsed()));
        }
        let Some((conversation, text, pieces)) = ({
            let mut s = self.lock();
            s.outbox.iter_mut().find(|o| o.key == key && o.state == Out::Queued).map(|o| {
                o.session = Some(session.clone());
                (o.conversation.clone(), o.text.clone(), o.picture.as_ref().map(|(_, cut)| cut.pieces.clone()))
            })
        }) else {
            return;
        };
        let picture = pieces.is_some();
        let result = match pieces {
            None => self.chat.send(&session, &text),
            Some(pieces) => pieces.iter().try_for_each(|p| self.chat.send_typed(&session, pieces::TYPE, &BASE64_STANDARD.encode(p))),
        };
        self.update(&[&conversation], |s| {
            let gone = s.talk(&conversation).is_none_or(|t| t.ended());
            let Some(o) = s.outbox.iter_mut().find(|o| o.key == key) else { return };
            match result {
                Ok(()) => o.state = Out::Handed,
                Err(Fail::Refused(_)) => o.state = Out::Failed { retry: !gone },
                Err(Fail::Unreachable) if picture => o.state = Out::Failed { retry: !gone },
                // Its history will say.
                Err(Fail::Unreachable) => o.unsure = true,
            }
        });
        self.sync(Some(&session), false);
    }

    fn run(self: &Arc<Self>, job: Job) {
        match job {
            Job::Sync => self.sync(None, false),
            Job::Read(id) => self.sync(Some(&id), false),
            Job::Send(chat) => self.send(&chat),
            Job::Start(preset) => self.asked(|| self.start(&preset)),
            Job::SetName(name) => self.asked(|| {
                self.chat.set_display_name(&name).map_err(why)?;
                self.update(&[], |s| s.address.clone().map(|me| s.names.insert(me, name)));
                Ok(())
            }),
            Job::DeleteEnded => self.asked(|| {
                let ended: Vec<String> = {
                    let s = self.lock();
                    s.talks().into_iter().filter(Talk::ended).map(|t| t.id).collect()
                };
                ended.iter().try_for_each(|id| self.delete(id)).map_err(why)
            }),
            Job::Named(address, name) => self.update(&[], |s| drop(s.names.insert(address, name))),
        }
    }
}

fn body(picture: &Picture) -> Body {
    let about = &picture.about;
    Body::Media {
        kind: "image".into(),
        name: about.name.clone(),
        caption: Some(about.caption.clone()).filter(|c| !c.is_empty()),
        image: Some(Size { width: about.width, height: about.height }),
    }
}

/// Makes a picture ready to go.
fn picture(image: NewImage, caption: &str) -> Result<(Picture, Cut)> {
    let small = pieces::shrink(image).map_err(not_possible)?;
    let id = format!("{:x}", SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos()));
    let about = About { name: small.name, mime: small.mime, width: small.width, height: small.height, caption: caption.into(), id };
    let picture = Picture { about, file: small.data };
    let cut = pieces::cut(&picture).ok_or_else(|| not_possible("this picture and its text are too large for Logos Chat"))?;
    Ok((picture, cut))
}

fn members(s: &State, t: &Talk) -> Vec<Sender> {
    let me = s.address.clone().unwrap_or_default();
    let mut out = vec![s.sender(&me)];
    let others: Vec<(String, bool)> = if !t.group() {
        t.peer().into_iter().map(|p| (p.clone(), false)).collect()
    } else if let Some(c) = t.live() {
        c.members.iter().map(|m| (m.address.clone(), m.pending)).collect()
    } else {
        t.sessions.iter().flat_map(|c| &c.messages).filter_map(|m| Some((m.sender.clone()?, false))).collect()
    };
    for (address, pending) in others {
        if out.iter().any(|m| m.address == address) {
            continue;
        }
        let mut sender = s.sender(&address);
        if pending {
            sender.name = Some(format!("{}(joining, takes about two minutes)", sender.name.map(|n| n + " ").unwrap_or_default()));
        }
        out.push(sender);
    }
    out
}

impl Adapter {
    /// `dir` is where the adapter's own state goes. Returns at once; chat_module is read behind.
    pub fn open(dir: &Path, chat: Arc<dyn Chat>, events: Arc<dyn Events>, waits: Waits) -> Adapter {
        let (file, saved) = File::open(dir);
        let preset = saved.preset.clone();
        let (jobs, todo) = channel();
        let inner = Arc::new(Inner {
            chat,
            events,
            file,
            waits,
            state: Mutex::new(State {
                saved,
                run: new_run(),
                address: None,
                delivery: chat::Status::default(),
                offline_since: None,
                offline_long: false,
                reachable: true,
                sessions: HashMap::new(),
                outbox: Vec::new(),
                names: HashMap::new(),
                left: HashSet::new(),
                claimed: HashSet::new(),
                former: HashSet::new(),
                busy: 0,
                error: None,
                hub_read: None,
            }),
            jobs,
        });
        let weak: Weak<Inner> = Arc::downgrade(&inner);
        std::thread::spawn(move || {
            // Start again what was started here before, unless someone else already has.
            let mut start = preset;
            let mut tried: Option<Instant> = None;
            let mut tick = Instant::now();
            let mut ticks = 0u32;
            let mut first = true;
            let mut wait = TICK;
            loop {
                let job = todo.recv_timeout(if first { Duration::ZERO } else { wait.saturating_sub(tick.elapsed()) });
                let Some(inner) = weak.upgrade() else { return };
                match job {
                    Ok(job) => inner.run(job),
                    Err(RecvTimeoutError::Disconnected) => return,
                    Err(RecvTimeoutError::Timeout) => {}
                }
                if first || tick.elapsed() >= wait {
                    tick = Instant::now();
                    ticks = ticks.wrapping_add(1);
                    inner.sync(None, ticks.is_multiple_of(FULL));
                    let reachable = inner.lock().reachable;
                    wait = if reachable { TICK } else { AGAIN };
                    if reachable && start.is_some() && tried.is_none_or(|t| t.elapsed() >= RESTART_AFTER) {
                        tried = Some(Instant::now());
                        if inner.lock().running() {
                            start = None;
                        } else if let Some(preset) = start.clone() {
                            match inner.start(&preset) {
                                Ok(()) => start = None,
                                Err(why) => inner.update(&[], |s| s.error = Some(why)),
                            }
                            inner.sync(None, false);
                        }
                    }
                    first = false;
                }
            }
        });
        Adapter { inner }
    }

    fn job(&self, job: Job) {
        let _ = self.inner.jobs.send(job);
    }

    /// chat_module reported something about this conversation, or about all of them.
    pub fn changed(&self, conversation: Option<&str>) {
        self.job(conversation.map_or(Job::Sync, |c| Job::Read(c.into())));
    }

    pub fn renamed(&self, address: &str, name: &str) {
        self.job(Job::Named(address.into(), name.into()));
    }

    pub fn settings(&self) -> Settings {
        self.inner.lock().settings()
    }

    fn ask(&self, job: Job) {
        self.inner.update(&[], |s| {
            s.busy += 1;
            s.error = None;
        });
        self.job(job);
    }

    pub fn start(&self, preset: &str) -> Result<()> {
        if !PRESETS.contains(&preset) {
            return Err(Error::new(Code::Invalid, "no such network"));
        }
        self.inner.update(&[], |s| {
            s.saved.preset = Some(preset.into());
            self.inner.file.write(&s.saved);
        });
        self.ask(Job::Start(preset.into()));
        Ok(())
    }

    pub fn set_name(&self, name: &str) -> Result<()> {
        if !self.inner.lock().running() {
            return Err(not_possible("start the account first"));
        }
        self.ask(Job::SetName(name.trim().into()));
        Ok(())
    }

    pub fn delete_ended(&self) -> Result<()> {
        self.ask(Job::DeleteEnded);
        Ok(())
    }

    /// The hub read our chats, so it is connected.
    pub fn hub_reads(&self) {
        self.inner.update(&[], |s| s.hub_read = Some(Instant::now()));
    }
}

impl Provider for Adapter {
    fn info(&self) -> Result<Info> {
        Ok(Info {
            contract: VERSION.into(),
            protocol: "Logos Chat".into(),
            settings_app: "hurdling_cats_logos_ui".into(),
            address_hint: "64 letters and digits, 0-9 and a-f".into(),
            address_is_key: true,
        })
    }

    fn accounts(&self) -> Result<Vec<Account>> {
        Ok(self.inner.lock().accounts())
    }

    fn conversations(&self, account: &str) -> Result<Vec<Conversation>> {
        let s = self.inner.lock();
        s.account(account)?;
        Ok(s.rows())
    }

    /// Logos Chat has none.
    fn spaces(&self, account: &str) -> Result<Vec<Space>> {
        self.inner.lock().account(account)?;
        Ok(vec![])
    }

    fn threads(&self, account: &str, conversation: &str) -> Result<Vec<Message>> {
        self.inner.lock().conv(account, conversation).map(|_| vec![])
    }

    fn members(&self, account: &str, conversation: &str) -> Result<Vec<Sender>> {
        let s = self.inner.lock();
        Ok(members(&s, &s.conv(account, conversation)?))
    }

    fn window(&self, account: &str, conversation: &str, before: Option<&str>, limit: u32) -> Result<Window> {
        let s = self.inner.lock();
        let t = s.conv(account, conversation)?;
        let mut all = s.timeline(&t);
        let gone = t.sessions[0].cut_off();
        if let Some(before) = before {
            let at = all.iter().position(|r| r.message.key == before).ok_or_else(|| not_found("message"))?;
            all.truncate(at);
        }
        let from = all.len().saturating_sub(limit.min(MAX_WINDOW) as usize);
        let older = match () {
            _ if from > 0 => Older::More,
            _ if gone => Older::Gone,
            _ => Older::Start,
        };
        let shown = all.split_off(from);
        let read_to = shown.iter().rev().find(|r| r.read).map(|r| r.message.key.clone());
        let messages = shown.into_iter().map(|r| r.message).collect();
        Ok(Window { messages, older, read_to })
    }

    fn image(&self, account: &str, conversation: &str, key: &str) -> Result<String> {
        let s = self.inner.lock();
        let t = s.conv(account, conversation)?;
        if let Some((picture, _)) = s.outbox.iter().find(|o| o.conversation == t.id && o.key == key).and_then(|o| o.picture.as_ref()) {
            return Ok(picture.file.clone());
        }
        let shot = t.shots().into_iter().find(|(_, shot)| shot.key == key);
        match shot {
            Some((_, shot)) => {
                shot.pieces.picture().map(|p| p.file.clone()).ok_or_else(|| not_possible("this picture hasn't arrived whole"))
            }
            None if s.timeline(&t).iter().any(|r| r.message.key == key) => Err(not_possible("this message has no picture")),
            None => Err(not_found("message")),
        }
    }

    fn act(&self, account: &str, conversation: &str, action: Action) -> Result<Option<String>> {
        let (id, found, state, again, can_send) = {
            let s = self.inner.lock();
            action.meant_for(&s.run)?;
            let t = s.conv(account, conversation)?;
            let key = match &action {
                Action::Send { reply_to, .. } => reply_to.as_ref(),
                Action::Retry { key } | Action::Edit { key, .. } | Action::Delete { key } => Some(key),
                Action::React { key, .. } | Action::MarkRead { key } | Action::Thread { key } => Some(key),
                Action::MarkUnread { .. } => None,
            };
            let found =
                key.map(|k| s.timeline(&t).into_iter().map(|r| r.message).find(|m| m.key == *k).ok_or_else(|| not_found("message")));
            let again = match &action {
                Action::Send { request, .. } => {
                    s.outbox.iter().find(|o| o.conversation == t.id && o.request == *request).map(|o| o.key.clone())
                }
                _ => None,
            };
            (t.id.clone(), found.transpose(), s.state_of(&t), again, s.can_send())
        };
        let conversation = id.as_str();
        if again.is_some() {
            return Ok(again);
        }
        found?;
        let writable = || match &state {
            ConversationState::ReadOnly(why) | ConversationState::Ended(why) => Err(not_possible(why.clone())),
            _ => can_send.clone(),
        };
        match action {
            Action::MarkRead { key } => {
                self.inner.update(&[conversation], |s| {
                    let Some(t) = s.talk(conversation) else { return };
                    let rows = s.timeline(&t);
                    let Some(at) = rows.iter().position(|r| r.message.key == key) else { return };
                    // Each session up to its last message above this one. Times can't be compared across
                    // sessions: the clock may have been set back in between.
                    let mut to: HashMap<String, u64> = HashMap::new();
                    for r in rows.into_iter().take(at + 1) {
                        if let Some(session) = r.session {
                            to.insert(session, r.message.timestamp_ms);
                        }
                    }
                    to.retain(|id, at| s.sessions.get(id).is_some_and(|c| *at > s.read(c)));
                    if !to.is_empty() {
                        s.saved.read.extend(to);
                        self.inner.file.write(&s.saved);
                    }
                });
                Ok(None)
            }
            Action::Send { text, reply_to, request, image, .. } => {
                writable()?;
                if reply_to.is_some() {
                    return Err(not_possible("Logos Chat has no replies"));
                }
                if text.is_empty() && image.is_none() {
                    return Err(Error::new(Code::Invalid, "nothing to send"));
                }
                let picture = image.map(|i| picture(i, &text)).transpose()?;
                let (key, new) = self.inner.update(&[conversation], |s| {
                    // Looked at again under the same lock as the push, so one request is one message.
                    if let Some(o) = s.outbox.iter().find(|o| o.conversation == conversation && o.request == request) {
                        return (o.key.clone(), false);
                    }
                    let queued_ms = now_ms();
                    let key = match &picture {
                        Some((_, cut)) => format!("i-{}", cut.name),
                        None => format!("s-{queued_ms}-{}", s.outbox.len()),
                    };
                    s.outbox.push(Outgoing {
                        key: key.clone(),
                        conversation: conversation.into(),
                        text,
                        picture,
                        request,
                        queued_ms,
                        state: Out::Queued,
                        session: None,
                        unsure: false,
                        id: None,
                    });
                    (key, true)
                });
                if new {
                    self.job(Job::Send(conversation.into()));
                }
                Ok(Some(key))
            }
            Action::Retry { key } => {
                writable()?;
                let queued = self.inner.update(&[conversation], |s| {
                    let o = s.outbox.iter_mut().find(|o| o.key == key && o.state == Out::Failed { retry: true });
                    o.map(|o| {
                        o.state = Out::Queued;
                        (o.session, o.unsure) = (None, false);
                        o.queued_ms = now_ms();
                    })
                });
                queued.ok_or_else(|| not_possible("that message did not fail"))?;
                self.job(Job::Send(conversation.into()));
                Ok(None)
            }
            Action::Edit { .. } | Action::Delete { .. } | Action::React { .. } => {
                Err(not_possible("Logos Chat cannot change or react to messages"))
            }
            Action::MarkUnread { .. } | Action::Thread { .. } => Err(not_possible("Logos Chat has no such thing")),
        }
    }

    fn open_chat(&self, account: &str, typed: &str) -> Result<String> {
        self.inner.lock().account(account)?;
        let peer = address(typed)?;
        if peer == account {
            return Err(Error::new(Code::Invalid, "that is your own address"));
        }
        let id = with(&peer);
        let _claim = {
            let mut s = self.inner.lock();
            if s.talk(&id).is_some() {
                return Ok(id);
            }
            if !s.claim(&peer) {
                return Err(not_possible("This chat is already being started. Try again in a minute."));
            }
            Claim { inner: &self.inner, peer: peer.clone() }
        };
        self.inner.open(&peer)?;
        self.job(Job::Sync);
        Ok(id)
    }

    fn create_group(&self, account: &str, name: &str) -> Result<String> {
        self.inner.lock().account(account)?;
        let name = name.trim();
        if name.is_empty() {
            return Err(Error::new(Code::Invalid, "a group needs a name"));
        }
        self.inner.lock().can_send()?;
        let id = self.inner.chat.create_group(name).map_err(failed)?;
        self.inner.update(&[&id], |s| {
            let info = chat::Conversation { id: id.clone(), group: true, name: Some(name.into()), ..Default::default() };
            let created_ms = s.stamp();
            s.sessions.entry(id.clone()).or_insert_with(|| Session { info, created_ms, ..Session::default() });
        });
        self.job(Job::Sync);
        Ok(id)
    }

    fn invite(&self, account: &str, conversation: &str, addresses: &[String]) -> Result<()> {
        let missing = {
            let s = self.inner.lock();
            let t = s.conv(account, conversation)?;
            if s.conversation(&t).invites != Invites::Addresses {
                return Err(not_possible("nobody can be invited to this chat"));
            }
            let mut missing = Vec::new();
            for typed in addresses {
                let peer = address(typed).map_err(|e| Error::new(e.code, format!("{typed} can't be invited: {e}")))?;
                if peer == account {
                    return Err(Error::new(Code::Invalid, format!("{typed} can't be invited: that is your own address")));
                }
                // Those who are still joining are among the members too.
                if !t.sessions[0].members.iter().any(|m| m.address == peer) {
                    missing.push(peer);
                }
            }
            s.can_send()?;
            missing
        };
        if !missing.is_empty() {
            self.inner.chat.add_members(conversation, &missing).map_err(failed)?;
            self.job(Job::Sync);
        }
        Ok(())
    }

    fn invite_link(&self, account: &str, conversation: &str) -> Result<InviteLink> {
        self.inner.lock().conv(account, conversation)?;
        Err(not_possible("Logos Chat has no invitation links: invite people by address"))
    }

    fn accept_invite(&self, account: &str, conversation: &str) -> Result<()> {
        self.inner.lock().conv(account, conversation)?;
        Err(not_possible("Logos Chat has no invites to accept: chats are joined by themselves"))
    }

    fn leave(&self, account: &str, conversation: &str) -> Result<()> {
        self.inner.lock().conv(account, conversation)?;
        self.inner.delete(conversation).map_err(failed)
    }
}
