use crate::changes::{self, Pending, What};
use crate::chat::{self, Chat, Fail, Progress};
use crate::community::{self, Preview};
use crate::joining::{self, Invitation};
use crate::pieces::{self, About, Cut, Kind as Sort, Picture, Piece, Pieces};
use crate::saved::{now_ms, File, Saved};
use base64::prelude::{Engine, BASE64_STANDARD};
use hurdling_cats_interface::contract::*;
use hurdling_cats_interface::{self as model, Body, Can, Disappears, Message, Older, Quote, Reaction, Sender, Sent, Size, Window};
use serde::Serialize;
use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, HashMap, HashSet};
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
/// For how long after a picture was sent to ask what became of its pieces, also if chat_module reported nothing.
const DELIVERY: Duration = Duration::from_secs(600);
/// How chat_module records that somebody chose how long messages stay.
const CHOICE: &str = "text/x-disappearing";
const SECURITY: &str = "End-to-end encrypted";
const RESTARTED: &str = "Only the history of this chat is left. What they write can't reach you until you send a message.";
/// Goes on from "You can only read this chat: ".
const HISTORY_OF_GROUP: &str =
    "only its history is here. If you started to use this identity on this computer lately, the others let it in \
     by themselves, usually within a quarter of an hour. Otherwise, ask a member to invite you again.";
const CUT_OFF: &str = "Older messages from here are no longer available.";
const STOPPED: &str = "Logos Chat is stopped. Start it again in Logos Chat Settings.";
const RESTART_FIRST: &str = "Basecamp has to restart to go to the network that you chose";
const NO_MIX: &str = "a private network can't hide where you write from. Switch that off first, and then join";
const NO_MIX_HERE: &str = "a private network can't hide where you write from, as that takes computers of others";
const NOT_SAVED: &str = "that can't be saved on this computer";
const HIDE_LATER: &str =
    "Hiding where you write from starts when you restart Basecamp. Until then, what you write in Logos Chat isn't sent.";
/// After why a message couldn't be sent again.
const INSTEAD: &str = " If trying once more doesn't help, copy it into a new message. Anyone who did get this one then sees both.";
/// The same for a picture or a file.
const INSTEAD_PICTURE: &str = " If trying once more doesn't help, attach it to a new message. Anyone who did get this one then sees both.";
const TEXT_ONLY: &str = "their chat app can't show anything but text";
/// All apps share one network node, which keeps what it was made with.
const OPEN_NODE: &str = "another app started the network first, without it";
const REMOVED_HERE: &str =
    "This computer was removed from this identity on another one. Its chats can be read here. To write again, go to Logos Chat Settings.";
const LEAVING: &str = "You're leaving this group. That can take a few minutes.";

/// How long to wait. Shorter in tests.
#[derive(Clone, Copy)]
pub struct Waits {
    /// Between starting a chat and the first message in it. chat_module loses what is sent before the
    /// other side listens in the new chat, and can't say when it does: that took 0.9 s when measured.
    pub first_message: Duration,
    /// Until "offline" is said. chat_module calls itself online when its node has started, and offline
    /// until it has found others, which takes up to a minute and a half. Messages do go through then.
    pub offline: Duration,
    /// Until a change to a group is given up on. chat_module makes one after about two minutes, unless another comes first.
    pub change: Duration,
    /// Between two tries to let in somebody who used a link. Each looks them up in Logos' directory.
    pub let_in: Duration,
    /// Until "not answering" is said of a chat_module that is starting. Logos refuses a module's calls for
    /// a moment after loading it, and a start can take a while.
    pub answer: Duration,
}

impl Default for Waits {
    fn default() -> Waits {
        Waits {
            first_message: Duration::from_secs(5),
            offline: Duration::from_secs(120),
            change: Duration::from_secs(300),
            let_in: Duration::from_secs(60),
            answer: Duration::from_secs(60),
        }
    }
}

/// The contract's events, and the settings app's.
pub trait Events: Send + Sync + 'static {
    fn accounts_changed(&self);
    fn conversations_changed(&self, account: &str);
    fn changed(&self, account: &str, conversation: &str);
    fn settings_changed(&self);
}

/// Whether messages go out through the mix network only. Says what the network node really does.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum Hiding {
    Off,
    On,
    /// Switched on, and the network node hasn't started yet.
    Starting,
    /// Switched on, and the network node that runs was made without it. It keeps that until Basecamp restarts.
    AfterRestart,
    /// Switched on, and the network node can't, and why.
    Failed(String),
    /// Switched off, and the network node still does it until Basecamp restarts.
    StillOn,
}

/// What the settings app shows.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Settings {
    pub identities: Vec<Identity>,
    /// Whether there are identities on this computer, also when chat_module doesn't say so now.
    pub known: bool,
    /// Whether Hurdling Cats is reading our chats.
    pub in_hub: bool,
    /// How many chats are only there to be read.
    pub ended: u32,
    pub preset: Option<String>,
    pub presets: Vec<String>,
    pub networks: Networks,
    /// Whether chat_module has been started, by us or by another app.
    pub running: bool,
    pub connection: AccountState,
    /// Whether the switch is on.
    pub hide: bool,
    pub hiding: Hiding,
    pub busy: bool,
    /// Why the last thing asked for did not work.
    pub error: Option<String>,
    /// The file of the backup that was saved last, until something else is asked for.
    pub backed_up: Option<String>,
    /// Where the key of what is on this computer is, "keyring" or "file", once chat_module runs.
    pub key_in: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Identity {
    pub address: String,
    /// The name others see.
    pub name: Option<String>,
    /// The first one, which can't be removed.
    pub primary: bool,
    pub temporary: bool,
    /// Another computer took this one off it.
    pub removed: bool,
    /// The computers it runs on, this one too. Empty while that isn't known.
    pub computers: Vec<Computer>,
    /// Why it isn't running.
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Computer {
    pub id: String,
    /// The one we are on.
    pub here: bool,
}

/// A conversation of chat_module. A chat with somebody can be a series of these: one begins when the other side lost theirs in a
/// restart, and those from before chat_module kept its own are history only.
#[derive(Default)]
struct Session {
    info: chat::Conversation,
    messages: Vec<chat::Message>,
    members: Vec<chat::Member>,
    /// In the order in which their first pieces came.
    shots: Vec<Shot>,
    /// The other typed messages that are shown, by `seq`.
    others: BTreeMap<i64, Other>,
    /// In the order in which they came.
    asks: Vec<Ask>,
    /// The last typed message read. 0 before the first time.
    seq: i64,
    /// The first typed message that chat_module reported a change of since.
    stale: Option<i64>,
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
    /// It refuses what we send, see `Fail::Revoked`.
    shut: bool,
    /// When something last happened. Messages that disappear don't take it back.
    active_ms: u64,
}

/// A picture that was deleted, or somebody's choice of how long messages stay.
struct Other {
    key: String,
    id: Option<String>,
    from_self: bool,
    sender: Option<String>,
    timestamp_ms: u64,
    progress: Progress,
    disappears: Option<Disappears>,
    /// The choice, in seconds.
    chose: Option<u32>,
}

/// Its time is up, and chat_module is about to erase it.
fn expired(disappears: Option<Disappears>, now_ms: u64) -> bool {
    disappears.and_then(|d| d.at_ms).is_some_and(|at| at <= now_ms)
}

/// A message that asks to be let into a group, with a link.
struct Ask {
    seq: i64,
    id: Option<String>,
    from_self: bool,
    sender: Option<String>,
    /// The name of its code.
    code: String,
    timestamp_ms: u64,
    progress: Progress,
    /// Only for those of ours: whoever gets one may have to try for long.
    disappears: Option<Disappears>,
}

/// A picture or a file, or as much of it as came.
struct Shot {
    set: String,
    key: String,
    from_self: bool,
    sender: Option<String>,
    /// When its first piece came.
    timestamp_ms: u64,
    pieces: Pieces,
    /// The messages that its pieces came in, by `seq`. A piece that was sent twice has two.
    parts: BTreeMap<i64, Part>,
    /// Some of it is deleted or has disappeared, and the rest is about to.
    going: bool,
}

/// One message with a piece of a picture.
struct Part {
    index: u32,
    id: Option<String>,
    progress: Progress,
    reply_to: Option<String>,
    reactions: Vec<chat::Reaction>,
    disappears: Option<Disappears>,
}

impl Shot {
    /// A picture that somebody else sent can have the same name as ours only if it is a copy.
    fn key(m: &chat::Typed, name: &str) -> String {
        match &m.sender {
            Some(sender) if !m.from_self => format!("i-{name}-{}", sender.get(..16).unwrap_or(sender)),
            _ => format!("i-{name}"),
        }
    }

    /// Of the first piece that came. Grows from one picture to the next.
    fn seq(&self) -> u64 {
        self.parts.keys().next().map_or(0, |seq| seq.unsigned_abs())
    }

    /// The message that stands for the picture where it is answered or reacted to: its first piece, which everybody gets.
    fn first(&self) -> Option<&Part> {
        self.parts.values().find(|p| p.index == 0 && p.id.is_some())
    }

    /// The one to take a reaction back from, or else to give it to.
    fn to_react(&self, emoji: &str) -> Option<&Part> {
        let ours = |p: &&Part| p.reactions.iter().any(|r| r.from_self && r.emoji == emoji);
        self.parts.values().find(ours).or_else(|| self.first())
    }

    /// How far each piece went: where it was sent twice, the better of the two. None for one that was never sent.
    fn progress(&self) -> Vec<Option<(Progress, &Part)>> {
        let far = |p: Progress| match p {
            Progress::Failed => 0,
            Progress::Sending => 1,
            Progress::Sent => 2,
            Progress::Delivered => 3,
        };
        let mut all: Vec<Option<(Progress, &Part)>> = vec![None; self.pieces.progress().1];
        for p in self.parts.values() {
            if let Some(best) = all.get_mut(p.index as usize) {
                if best.is_none_or(|(have, _)| far(have) < far(p.progress)) {
                    *best = Some((p.progress, p));
                }
            }
        }
        all
    }

    /// As its first piece does: a person reads all of it at once.
    fn disappears(&self) -> Option<Disappears> {
        self.parts.values().find_map(|p| p.disappears)
    }

    fn gone(&self, now_ms: u64) -> bool {
        self.going || self.parts.values().any(|p| expired(p.disappears, now_ms))
    }

    /// The ids of its pieces that failed.
    fn failed(&self) -> Vec<String> {
        self.progress().into_iter().flatten().filter(|(p, _)| *p == Progress::Failed).filter_map(|(_, p)| p.id.clone()).collect()
    }
}

/// The chat that a conversation of chat_module belongs to: the one with that person, or itself.
fn chat_id(c: &chat::Conversation) -> String {
    match &c.peer {
        Some(peer) if !c.group => with(peer),
        _ => c.id.clone(),
    }
}

/// A chat of one of our identities, as the contract names it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct At {
    account: String,
    chat: String,
}

impl At {
    fn new(account: &str, chat: &str) -> At {
        At { account: account.into(), chat: chat.into() }
    }

    fn of(c: &chat::Conversation) -> At {
        At { account: c.account.clone(), chat: chat_id(c) }
    }
}

/// Where `Saved::read` has what was read of a session's texts.
fn texts(session: &str) -> String {
    format!("{session}/texts")
}

/// Where `Saved::read` has what was seen of a session's pictures.
fn pictures(session: &str) -> String {
    format!("{session}/pictures")
}

/// The key of our request with a link, by the name of its code.
fn asking(code: &str) -> String {
    format!("ask-{code}")
}

/// The id of the chat with this person.
fn with(peer: &str) -> String {
    format!("p-{peer}")
}

impl Session {
    fn live(&self) -> bool {
        !self.info.history_only && self.info.out.is_none() && !self.shut
    }

    /// Takes all typed messages after this one as they are now. Answers the keys of our pictures that are gone.
    fn take(&mut self, after: i64, all: Vec<chat::Typed>) -> Vec<String> {
        let listed: HashSet<i64> = all.iter().map(|m| m.seq).collect();
        let stays = |seq: &i64| *seq <= after || listed.contains(seq);
        self.others.retain(|seq, _| stays(seq));
        self.asks.retain(|a| stays(&a.seq));
        for s in &mut self.shots {
            let had = s.parts.len();
            s.parts.retain(|seq, _| stays(seq));
            s.going |= s.parts.len() < had;
        }
        all.into_iter().for_each(|m| self.add(m));
        let gone = self.shots.iter().filter(|s| s.going && s.from_self).map(|s| s.key.clone()).collect();
        self.shots.retain(|s| !s.parts.is_empty());
        gone
    }

    /// Takes a typed message that is new, or has changed.
    fn add(&mut self, m: chat::Typed) {
        self.seq = self.seq.max(m.seq);
        let chose = || {
            let chosen: serde_json::Value = serde_json::from_slice(&BASE64_STANDARD.decode(&m.payload_base64).ok()?).ok()?;
            chosen["seconds"].as_u64()?.try_into().ok()
        };
        let chose: Option<u32> = if m.content_type == CHOICE { chose() } else { None };
        if m.deleted || chose.is_some() {
            let name = m.message_id.clone().unwrap_or_else(|| m.seq.to_string());
            let was = self.shots.iter_mut().find(|s| s.parts.contains_key(&m.seq));
            let (key, timestamp_ms) = match was {
                Some(shot) => {
                    shot.going = true;
                    shot.parts.remove(&m.seq);
                    (shot.key.clone(), shot.timestamp_ms)
                }
                None => match self.others.get(&m.seq) {
                    Some(have) => (have.key.clone(), have.timestamp_ms),
                    None => (format!("t-{name}"), m.timestamp_ms),
                },
            };
            let (from_self, progress, disappears) = (m.from_self, m.progress, m.disappears);
            let other = Other { key, id: m.message_id, from_self, sender: m.sender, timestamp_ms, progress, disappears, chose };
            self.others.insert(m.seq, other);
            return;
        }
        if m.content_type == joining::TYPE {
            let Some(code) = BASE64_STANDARD.decode(&m.payload_base64).ok().and_then(|b| joining::Code::read(&b)) else { return };
            let (seq, id, from_self, timestamp_ms) = (m.seq, m.message_id, m.from_self, m.timestamp_ms);
            let (progress, disappears) = (m.progress, m.disappears);
            self.asks.retain(|a| a.seq != seq);
            let at = self.asks.partition_point(|a| a.seq < seq);
            self.asks.insert(at, Ask { seq, id, from_self, sender: m.sender, code: code.name(), timestamp_ms, progress, disappears });
            return;
        }
        let Some(kind) = Sort::of(&m.content_type) else { return };
        let Some(piece) = BASE64_STANDARD.decode(&m.payload_base64).ok().and_then(|b| Piece::read(&b)) else { return };
        let Some(index) = piece.index() else { return };
        let set = piece.set();
        let same = |s: &Shot| s.pieces.kind == kind && s.set == set && s.from_self == m.from_self && s.sender == m.sender;
        let at = self.shots.iter().position(same).unwrap_or_else(|| {
            let pieces = Pieces::new(kind, &piece);
            let key = Shot::key(&m, &pieces.name());
            let (from_self, sender, timestamp_ms) = (m.from_self, m.sender.clone(), m.timestamp_ms);
            self.shots.push(Shot { set, key, from_self, sender, timestamp_ms, pieces, parts: BTreeMap::new(), going: false });
            self.shots.len() - 1
        });
        let shot = &mut self.shots[at];
        shot.pieces.add(piece);
        shot.parts.insert(
            m.seq,
            Part { index, id: m.message_id, progress: m.progress, reply_to: m.reply_to, reactions: m.reactions, disappears: m.disappears },
        );
    }

    /// The typed message with this id of chat_module's.
    fn part(&self, id: &str) -> Option<i64> {
        let other = self.others.iter().map(|(seq, o)| (*seq, &o.id)).chain(self.asks.iter().map(|a| (a.seq, &a.id)));
        let mut other = other.filter(|(_, have)| have.as_deref() == Some(id)).map(|(seq, _)| seq);
        self.shot(id).map(|(seq, _)| seq).or_else(|| other.next())
    }

    /// The same for a part of a picture or a file, and what it is a part of.
    fn shot(&self, id: &str) -> Option<(i64, &Shot)> {
        self.shots
            .iter()
            .flat_map(|s| s.parts.iter().map(move |(seq, p)| (*seq, s, p)))
            .find(|(.., p)| p.id.as_deref() == Some(id))
            .map(|(seq, s, _)| (seq, s))
    }

    /// The first typed message that disappears.
    fn first_timed(&self) -> Option<i64> {
        let parts = self.shots.iter().flat_map(|s| &s.parts).map(|(seq, p)| (*seq, p.disappears));
        let others = self.others.iter().map(|(seq, o)| (*seq, o.disappears)).chain(self.asks.iter().map(|a| (a.seq, a.disappears)));
        parts.chain(others).filter(|(_, d)| d.is_some()).map(|(seq, _)| seq).min()
    }

    /// The time of each text, later than that of all recorded before it: one that is fetched after we were away has the time at
    /// which it was written, and the clock can be set back.
    fn times(&self) -> impl Iterator<Item = (u64, &chat::Message)> {
        let mut at = 0;
        self.messages.iter().map(move |m| {
            at = m.timestamp_ms.max(at + 1);
            (at, m)
        })
    }

    /// chat_module reads back only the newest messages after a restart.
    fn cut_off(&self) -> bool {
        self.info.message_count > self.messages.len() as u64
    }
}

/// What the contract calls a conversation.
struct Talk<'a> {
    at: At,
    /// Never empty. In the order in which they began.
    sessions: Vec<&'a Session>,
}

impl<'a> Talk<'a> {
    fn new(at: At, mut sessions: Vec<&'a Session>) -> Talk<'a> {
        let first =
            |c: &Session| c.messages.first().map(|m| m.timestamp_ms).into_iter().chain(c.shots.first().map(|s| s.timestamp_ms)).min();
        sessions.sort_by_key(|c| (first(c).unwrap_or(u64::MAX), c.created_ms, &c.info.id));
        Talk { at, sessions }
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

    /// Its pictures, each once: one that was sent again can have pieces in two sessions.
    fn shots(&self) -> Vec<(&'a Session, &'a Shot)> {
        let mut all: Vec<(&Session, &Shot)> = Vec::new();
        let now = now_ms();
        for (c, s) in self.sessions.iter().flat_map(|c| c.shots.iter().map(move |s| (*c, s))).filter(|(_, s)| !s.gone(now)) {
            match all.iter_mut().find(|(_, have)| have.key == s.key) {
                // Of two whole ones of ours, the later is the one that was sent again.
                Some(have) if (have.1.pieces.progress().0, false) < (s.pieces.progress().0, s.from_self) => *have = (c, s),
                Some(_) => {}
                None => all.push((c, s)),
            }
        }
        all
    }

    /// Whether the other side's app reads nothing but text.
    fn text_only(&self) -> bool {
        self.live().is_some_and(|c| c.info.text_only)
    }

    fn ended(&self) -> bool {
        self.peer().is_none() && self.live().is_none()
    }

    /// It has ended for good. A group that we have only the history of goes on once the others let this computer in.
    fn over(&self) -> bool {
        self.ended() && !(self.group() && self.info().history_only && self.info().out.is_none())
    }
}

struct Row {
    message: Message,
    read: bool,
    /// What to note once it is read: see `Saved::read`.
    mark: Option<(String, u64)>,
    /// The session it is recorded in.
    session: Option<String>,
    /// chat_module's id for it.
    id: Option<String>,
}

impl Row {
    /// One that chat_module hasn't recorded.
    fn ours(message: Message, read: bool) -> Row {
        Row { message, read, mark: None, session: None, id: None }
    }
}

/// What chat_module has recorded.
#[derive(Clone, Copy)]
enum Said<'a> {
    Text(&'a chat::Message),
    Shot(&'a Shot),
    Other(i64, &'a Other),
}

impl<'a> Said<'a> {
    fn id(self) -> Option<&'a String> {
        match self {
            Said::Text(m) => m.message_id.as_ref(),
            Said::Shot(s) => s.first()?.id.as_ref(),
            Said::Other(_, o) => o.id.as_ref(),
        }
    }

    fn reply_to(self) -> Option<&'a String> {
        match self {
            Said::Text(m) => m.reply_to.as_ref(),
            Said::Shot(s) => s.parts.values().find_map(|p| p.reply_to.as_ref()),
            Said::Other(..) => None,
        }
    }

    fn reactions(self) -> Vec<&'a chat::Reaction> {
        match self {
            Said::Text(m) => m.reactions.iter().collect(),
            Said::Shot(s) => s.parts.values().flat_map(|p| &p.reactions).collect(),
            Said::Other(..) => vec![],
        }
    }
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
    at: At,
    text: String,
    /// Sent in place of `text`, which is its caption. Its key names it here and there, so sending a piece twice is harmless.
    picture: Option<(Picture, Cut)>,
    /// Sent in place of `text`, to be let into a group.
    ask: Option<joining::Code>,
    /// The key of the message that it answers.
    reply_to: Option<String>,
    request: String,
    queued_ms: u64,
    state: Out,
    /// The conversation of chat_module that it was handed to.
    session: Option<String>,
    /// It didn't answer, so the message may or may not have gone.
    unsure: bool,
    /// chat_module's id for it, once found in its history.
    id: Option<String>,
    /// It was in chat_module's history and isn't any more: it was deleted, or disappeared.
    gone: bool,
}

impl Outgoing {
    /// Nothing of it is kept but its key, which answers whoever asks for it to be sent once more.
    fn forget(&mut self) {
        self.gone = true;
        self.text.clear();
        self.picture = None;
        self.ask = None;
    }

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

/// A reaction that is being given or taken away, and shows already.
struct Reacting {
    n: u64,
    at: At,
    key: String,
    emoji: String,
    on: bool,
}

/// An edit or a deletion that is being made, and shows already.
struct Revising {
    n: u64,
    at: At,
    key: String,
    /// None to delete it.
    text: Option<String>,
}

/// Something the adapter says in a chat.
struct Told {
    session: String,
    key: String,
    text: String,
    timestamp_ms: u64,
}

/// What the settings app shows of the network.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Networks {
    /// The private network that was chosen, or None for Logos' own.
    pub private: Option<Joined>,
    /// All that were joined here.
    pub joined: Vec<Joined>,
    /// Another one still runs, until Basecamp restarts.
    pub after_restart: bool,
}

/// A private network that was joined here.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Joined {
    pub id: String,
    pub name: String,
}

struct State {
    saved: Saved,
    /// The private network that runs got new addresses, which it takes when Basecamp starts next.
    readdressed: bool,
    /// For as long as the outbox is remembered.
    run: String,
    /// Our identities, the primary one first.
    accounts: Vec<chat::Account>,
    /// The computers that run each of them.
    devices: HashMap<String, Vec<chat::Device>>,
    /// As `Saved::read`, for temporary identities.
    read: HashMap<String, u64>,
    delivery: chat::Status,
    offline_since: Option<Instant>,
    /// Offline for longer than it takes to find others.
    offline_long: bool,
    reachable: bool,
    /// Hasn't answered yet since the adapter started, and may still be starting.
    starting: bool,
    /// By chat_module's id.
    sessions: HashMap<String, Session>,
    /// Left since chat_module was last asked for its list, which may still have them.
    left: HashSet<String>,
    /// Those a session is being started with, or whose chat is being left. Messages to them wait.
    claimed: HashSet<At>,
    /// Ids that chats had before chat_module knew who they are with. A reader may still use them.
    former: HashSet<String>,
    outbox: Vec<Outgoing>,
    /// Messages that failed and are being sent again, by session and chat_module's id.
    resending: HashSet<(String, String)>,
    /// Sessions that are about to be read again.
    reading: HashSet<String>,
    reacting: Vec<Reacting>,
    revising: Vec<Revising>,
    /// Messages whose time chat_module was asked to begin, by session and its id.
    begun: HashSet<(String, String)>,
    changes: Vec<Pending>,
    told: Vec<Told>,
    /// As `Saved::invitations`, and those of temporary identities.
    invitations: BTreeMap<String, Invitation>,
    /// When we last tried to let in who used these.
    let_in: HashMap<String, Instant>,
    /// Counts what needs a number of its own.
    count: u64,
    names: HashMap<String, String>,
    busy: u32,
    error: Option<String>,
    backed_up: Option<String>,
    /// When the hub last read the chats.
    hub_read: Option<Instant>,
}

enum Job {
    Sync,
    /// Read one conversation again, whatever its counts say.
    Read(String),
    /// Send the next message that waits in this chat.
    Send(At),
    /// Send again what failed: the chat, the session, and chat_module's ids, which are several for a picture.
    Resend(At, String, Vec<String>),
    React(u64),
    Revise(u64),
    Start,
    SetName(String, String),
    NewIdentity(String, bool),
    RemoveIdentity(String),
    RemoveDevice(String, String),
    Rejoin(String),
    SaveBackup(String, String, String),
    RestoreBackup(String, String),
    DeleteEnded,
    Named(String, String),
}

struct Inner {
    chat: Arc<dyn Chat>,
    events: Arc<dyn Events>,
    file: File,
    waits: Waits,
    opened: Instant,
    state: Mutex<State>,
    jobs: mpsc::Sender<Job>,
}

/// Keeps others from starting a session with this person. Lets the messages to them go on when dropped.
struct Claim<'a> {
    inner: &'a Inner,
    at: At,
}

impl Drop for Claim<'_> {
    fn drop(&mut self) {
        let mut s = self.inner.lock();
        s.claimed.remove(&self.at);
        // While locked, so that what is written next comes after these.
        for o in s.outbox.iter().filter(|o| o.waits() && o.at == self.at) {
            let _ = self.inner.jobs.send(Job::Send(o.at.clone()));
        }
    }
}

pub struct Adapter {
    inner: Arc<Inner>,
}

fn failed(fail: Fail) -> Error {
    match fail {
        Fail::Refused(why) => Error::new(Code::Failed, why),
        Fail::Revoked => Error::new(Code::Failed, REVOKED),
        Fail::Unreachable => Error::new(Code::Unavailable, "Logos Chat did not answer"),
    }
}

const REVOKED: &str = "somebody's old chat app is still in this chat and could read along. Try again in a few minutes";

fn why(fail: Fail) -> String {
    failed(fail).message
}

fn not_found(what: &str) -> Error {
    Error::new(Code::NotFound, format!("no such {what}"))
}

fn not_started(why: &str) -> String {
    format!("This identity didn't start: {}. Start it again in Logos Chat Settings.", why.trim_end_matches('.'))
}

/// As the UI shortens an address.
fn short(address: &str) -> String {
    match (address.get(..8), address.get(address.len().saturating_sub(6)..)) {
        (Some(start), Some(end)) if address.len() > 32 => format!("{start}…{end}"),
        _ => address.into(),
    }
}

/// In the largest unit that fits.
fn span(seconds: u32) -> String {
    let units = [(604_800, "week"), (86_400, "day"), (3_600, "hour"), (60, "minute"), (1, "second")];
    let (size, unit) = units.into_iter().find(|(size, _)| seconds.is_multiple_of(*size)).unwrap_or((1, "second"));
    let n = seconds / size;
    format!("{n} {unit}{}", if n == 1 { "" } else { "s" })
}

fn one_line(text: &str) -> String {
    text.lines().next().unwrap_or_default().chars().take(160).collect()
}

fn preview(m: &Message) -> Option<String> {
    match &m.body {
        Body::Text { plain, .. } => Some(one_line(plain)),
        Body::Media { caption: Some(said), .. } => Some(one_line(said)),
        Body::Media { file: Some(f), .. } if f.duration_ms.is_some() => Some("Voice message".into()),
        Body::Media { name, .. } => Some(one_line(name)),
        _ => None,
    }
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
    /// Nothing is open with the person in this chat.
    Open(At, String),
}

/// A key per message, in `messages`' order. Old received messages have no id, so sender, time and text name them, and a count
/// tells apart two that agree on all three.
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

    fn claim(&mut self, at: &At) -> bool {
        self.claimed.insert(at.clone())
    }

    fn number(&mut self) -> u64 {
        self.count += 1;
        self.count
    }

    fn running(&self) -> bool {
        !matches!(self.delivery.delivery_state.as_str(), "" | "stopped")
    }

    /// Whether something can be sent. chat_module takes it before its network node has started too, but
    /// then loses it and says it went well.
    fn can_send(&self, account: &str) -> Result<()> {
        if let Some(why) = self.identity(account).and_then(|a| a.error.as_ref()) {
            return Err(not_possible(not_started(why)));
        }
        if self.identity(account).is_some_and(|a| a.removed) {
            return Err(not_possible(REMOVED_HERE));
        }
        match self.delivery.delivery_state.as_str() {
            "" | "stopped" => Err(not_possible(STOPPED)),
            "initialising" => Err(not_possible("Logos Chat is still connecting to the network. Try again in a moment.")),
            _ if self.hide_problem().is_some() => Err(not_possible(self.hide_problem().unwrap_or_default())),
            "error" => Err(not_possible("Logos Chat could not connect to the network. Start it again in Logos Chat Settings.")),
            _ => Ok(()),
        }
    }

    fn joined(&self, id: &str) -> Option<&community::Invitation> {
        self.saved.joined.iter().find(|n| n.id == id)
    }

    /// The one to start with, once the person has chosen.
    fn network(&self) -> Option<chat::Network> {
        match &self.saved.private {
            Some(id) => self.joined(id).cloned().map(chat::Network::Private),
            None => self.saved.preset.clone().map(chat::Network::Logos),
        }
    }

    /// Whether chat_module runs on another network than the one chosen. It can't change before Basecamp restarts.
    fn elsewhere(&self) -> bool {
        self.running() && self.delivery.private_network != self.saved.private.as_deref().unwrap_or_default()
    }

    fn networks(&self) -> Networks {
        let joined = |n: &community::Invitation| Joined { id: n.id.clone(), name: n.name.clone() };
        Networks {
            private: self.saved.private.as_ref().and_then(|id| self.joined(id)).map(joined),
            joined: self.saved.joined.iter().map(joined).collect(),
            after_restart: self.elsewhere() || self.readdressed,
        }
    }

    fn hiding(&self) -> Hiding {
        match (self.saved.hide, self.delivery.anonymity == "required") {
            (true, true) => Hiding::On,
            (false, true) => Hiding::StillOn,
            (false, false) => Hiding::Off,
            (true, false) => match self.delivery.delivery_state.as_str() {
                "" | "stopped" | "initialising" => Hiding::Starting,
                "error" if matches!(self.delivery.anonymity.as_str(), "off" | "preferred") => Hiding::Failed(OPEN_NODE.into()),
                "error" => Hiding::Failed(self.delivery.detail.clone()),
                _ => Hiding::AfterRestart,
            },
        }
    }

    /// Why nothing is sent although the network is there: hiding is switched on and isn't what the network node does.
    fn hide_problem(&self) -> Option<String> {
        match self.hiding() {
            Hiding::AfterRestart => Some(HIDE_LATER.into()),
            Hiding::Failed(why) => {
                let why = if why.is_empty() { "the network could not be started" } else { why.trim_end_matches('.') };
                Some(format!("Logos Chat can't hide where you write from, so it sends nothing: {why}. Restart Basecamp to try again."))
            }
            _ => None,
        }
    }

    fn connection(&self) -> AccountState {
        let detail = &self.delivery.detail;
        let offline = |or: &str| AccountState::Offline(if detail.is_empty() { or.into() } else { detail.clone() });
        if !self.reachable {
            if self.starting && !self.kept().is_empty() {
                return AccountState::Connecting;
            }
            return AccountState::Offline("Logos Chat is not answering".into());
        }
        if self.accounts.is_empty() && !self.kept().is_empty() && !self.running() {
            return match &self.error {
                None => AccountState::Connecting,
                Some(why) => AccountState::Attention(not_started(why)),
            };
        }
        if let Some(why) = self.hide_problem() {
            return AccountState::Attention(why);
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

    /// The identities that were here when chat_module last said which there are.
    fn kept(&self) -> &[String] {
        let network = self.saved.private.as_deref().unwrap_or_default();
        self.saved.identities.get(network).map_or(&[], Vec::as_slice)
    }

    /// Notes which identities there are. Answers whether that has to be saved.
    fn keep_identities(&mut self) -> bool {
        let lasting = self.accounts.iter().filter(|a| !a.temporary).map(|a| a.address.clone()).collect();
        let network = self.delivery.private_network.clone();
        self.saved.identities.insert(network, lasting).as_ref() != self.saved.identities.get(&self.delivery.private_network)
    }

    fn identity(&self, address: &str) -> Option<&chat::Account> {
        self.accounts.iter().find(|a| a.address == address)
    }

    fn account(&self, id: &str) -> Result<()> {
        self.identity(id).map(drop).ok_or_else(|| not_found("account"))
    }

    fn talks(&self) -> Vec<Talk<'_>> {
        let mut by_id: HashMap<At, Vec<&Session>> = HashMap::new();
        for c in self.sessions.values() {
            by_id.entry(At::of(&c.info)).or_default().push(c);
        }
        by_id.into_iter().map(|(at, sessions)| Talk::new(at, sessions)).collect()
    }

    /// Also by the id that a chat had before chat_module knew who it is with.
    fn talk(&self, at: &At) -> Option<Talk<'_>> {
        let now = self.sessions.get(&at.chat).filter(|c| c.info.account == at.account);
        let at = now.map_or_else(|| at.clone(), |c| At::of(&c.info));
        let sessions: Vec<&Session> = self.sessions.values().filter(|c| At::of(&c.info) == at).collect();
        (!sessions.is_empty()).then(|| Talk::new(at, sessions))
    }

    fn conv(&self, account: &str, id: &str) -> Result<Talk<'_>> {
        self.account(account)?;
        self.talk(&At::new(account, id)).ok_or_else(|| not_found("conversation"))
    }

    fn name(&self, address: &str) -> Option<String> {
        self.names.get(address).filter(|n| !n.is_empty()).cloned()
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
        let ended = |why: &str| ConversationState::Ended(why.into());
        match t.info().out {
            Some(chat::Out::Left) => ended("You left this group."),
            Some(chat::Out::Removed) => ended("You were removed from this group."),
            _ if t.ended() && t.group() => ConversationState::ReadOnly(HISTORY_OF_GROUP.into()),
            _ if t.ended() => ended("Only the history of this chat is left. Whoever started it has to start another."),
            _ if self.pending(t).any(|w| *w == What::Leave) => ConversationState::ReadOnly(LEAVING.into()),
            _ => ConversationState::Joined,
        }
    }

    /// The changes to this group that haven't shown yet.
    fn pending<'a>(&'a self, t: &'a Talk) -> impl Iterator<Item = &'a What> {
        self.changes.iter().filter(|p| t.sessions.iter().any(|c| c.info.id == p.session)).map(|p| &p.what)
    }

    fn mark(&self, key: &str) -> Option<u64> {
        self.read.get(key).or_else(|| self.saved.read.get(key)).copied()
    }

    /// The `seq` up to which the person has read the texts of this session. Not their time: those that disappear would move that
    /// of the others, see `Session::times`.
    fn read(&self, c: &Session) -> u64 {
        self.mark(&texts(&c.info.id)).unwrap_or_default()
    }

    /// The other ids that this chat had, by which somebody may still have it open.
    fn former_of(&self, at: &At) -> Vec<String> {
        let now = |was: &&String| Some(self.talk(&At::new(&self.sessions.get(*was)?.info.account, was))?.at);
        self.former.iter().filter(|was| now(was).as_ref() == Some(at)).cloned().collect()
    }

    /// The time up to which they were read before that went by `seq`.
    fn read_before(&self, c: &Session) -> u64 {
        self.mark(&c.info.id).unwrap_or(self.saved.since)
    }

    /// Goes by `seq` in this session from now on. Answers whether that has to be saved.
    fn read_by_seq(&mut self, session: &str) -> bool {
        let Some(c) = self.sessions.get(session) else { return false };
        if c.messages.is_empty() || self.mark(&texts(session)).is_some() {
            return false;
        }
        let until = self.read_before(c);
        let last = c.times().take_while(|(at, _)| *at <= until).last().map_or(0, |(_, m)| m.seq.unsigned_abs());
        let account = c.info.account.clone();
        self.note_read(&account, HashMap::from([(texts(session), last)]))
    }

    /// Whether the person has seen this picture. Not by its time: chat_module doesn't say which texts came before it.
    fn saw(&self, c: &Session, s: &Shot) -> bool {
        self.saw_typed(c, s.seq(), s.timestamp_ms)
    }

    fn saw_typed(&self, c: &Session, seq: u64, timestamp_ms: u64) -> bool {
        match self.mark(&pictures(&c.info.id)) {
            Some(last) => seq <= last,
            // From before pictures were noted by themselves.
            None if c.info.history_only => timestamp_ms <= self.read_before(c),
            None => timestamp_ms <= self.saved.since,
        }
    }

    /// The messages of this session that the person has read and whose time has not begun.
    fn to_begin(&self, c: &Session) -> Vec<String> {
        let waits = |d: Option<Disappears>| d.is_some_and(|d| d.at_ms.is_none());
        let read = self.read(c);
        let texts = c.messages.iter().filter(|m| !m.from_self && waits(m.disappears) && m.seq.unsigned_abs() <= read);
        let shots = c.shots.iter().filter(|s| !s.from_self && self.saw(c, s));
        let parts = shots.flat_map(|s| s.parts.values()).filter(|p| waits(p.disappears));
        let ids = texts.filter_map(|m| m.message_id.clone()).chain(parts.filter_map(|p| p.id.clone()));
        ids.filter(|id| !self.begun.contains(&(c.info.id.clone(), id.clone()))).collect()
    }

    /// Forgets what was read of this session. Answers whether that has to be saved.
    fn forget(&mut self, session: &str) -> bool {
        let keys = [session.to_string(), texts(session), pictures(session)];
        self.read.retain(|k, _| !keys.contains(k));
        keys.iter().filter(|k| self.saved.read.remove(*k).is_some()).count() > 0
    }

    /// Whether we can let people into this group now, by chat_module's id.
    fn lets_in(&self, group: &str) -> bool {
        let Some(c) = self.sessions.get(group) else { return false };
        self.talk(&At::of(&c.info)).is_some_and(|t| self.invites(&t).by_address())
    }

    fn invites(&self, t: &Talk) -> Invites {
        let may = t.info().admin || t.info().inviters != Some(Inviters::Admins);
        if may && t.group() && self.state_of(t) == ConversationState::Joined {
            Invites::Either
        } else {
            Invites::None
        }
    }

    /// Takes what those of temporary identities can't be part of. Answers what to save.
    fn keep_invitations(&mut self) -> &Saved {
        let lasting = |i: &Invitation| !self.identity(&i.account).is_some_and(|a| a.temporary);
        self.saved.invitations = self.invitations.iter().filter(|(_, i)| lasting(i)).map(|(k, i)| (k.clone(), i.clone())).collect();
        &self.saved
    }

    /// Notes who was the first to use each of our links. Answers whether that has to be saved.
    fn note_asks(&mut self) -> bool {
        let (had, now) = (self.invitations.clone(), now_ms());
        self.invitations.retain(|_, i| i.works(now));
        for c in self.sessions.values().filter(|c| !c.info.group) {
            for a in c.asks.iter().filter(|a| !a.from_self) {
                let ours = self.invitations.get_mut(&a.code).filter(|i| i.account == c.info.account && i.used_by.is_none());
                if let (Some(i), Some(who)) = (ours, a.sender.as_ref().or(c.info.peer.as_ref())) {
                    i.used_by = Some(who.clone());
                }
            }
        }
        self.invitations != had
    }

    /// What a request that came or went with a link says in the chat.
    fn asked(&self, t: &Talk, a: &Ask) -> String {
        if a.from_self {
            return if a.progress == Progress::Failed { joining::UNSENT } else { joining::ASKED }.into();
        }
        let ours = self.invitations.get(&a.code).filter(|i| i.account == t.at.account);
        let group = ours.and_then(|i| self.sessions.get(&i.group)).and_then(|c| c.info.name.as_deref()).unwrap_or_default();
        let who = a.sender.as_ref().or(t.peer()).map_or("", String::as_str);
        if ours.is_none() && self.devices.get(&t.at.account).is_some_and(|all| all.len() > 1) {
            return joining::UNKNOWN_HERE.into();
        }
        joining::said(who, ours, group, ours.is_some_and(|i| self.lets_in(&i.group)))
    }

    /// Has the typed message with this id read again.
    fn reported(&mut self, session: &str, id: &str) {
        let Some(c) = self.sessions.get_mut(session) else { return };
        c.stale = c.part(id).into_iter().chain(c.stale).min();
    }

    /// Notes what was read, as `Saved::read` has it. Answers whether that has to be saved.
    fn note_read(&mut self, account: &str, to: HashMap<String, u64>) -> bool {
        if self.identity(account).is_some_and(|a| a.temporary) {
            self.read.extend(to);
            return false;
        }
        let new = !to.is_empty();
        self.saved.read.extend(to);
        new
    }

    /// What we can do with a message that has an id, in the chat as it is now.
    fn can(&self, t: &Talk, session: Option<&Session>) -> Vec<Can> {
        let live = t.live().map(|c| &c.info.id);
        match session {
            _ if self.state_of(t) != ConversationState::Joined => vec![],
            _ if t.live().is_some_and(|c| c.info.text_only) => vec![],
            // One that is still on its way goes where the next one goes.
            None => vec![Can::Reply, Can::React],
            Some(c) if live == Some(&c.info.id) => vec![Can::Reply, Can::React],
            // The other side can't find what is answered anywhere else.
            Some(c) if c.live() => vec![Can::React],
            Some(_) => vec![],
        }
    }

    /// Whether we can edit or delete this message of ours that others have: where the next one goes or not, in every session
    /// that has some of it.
    fn can_revise(&self, t: &Talk, c: &Session, m: Said) -> Vec<Can> {
        let reads = |c: &Session| c.live() && c.listed && !c.info.text_only;
        match m {
            _ if self.state_of(t) != ConversationState::Joined => vec![],
            Said::Text(m) if m.from_self && reads(c) => vec![Can::Edit, Can::Delete],
            Said::Shot(s) if s.from_self => {
                let all = |c: &&&Session| c.shots.iter().any(|have| have.key == s.key);
                if t.sessions.iter().filter(all).all(|c| reads(c)) {
                    vec![Can::Delete]
                } else {
                    vec![]
                }
            }
            _ => vec![],
        }
    }

    /// The reactions to a message, with ours that are on their way.
    fn reactions(&self, t: &Talk, key: &str, recorded: &[&chat::Reaction]) -> Vec<Reaction> {
        let mut all: Vec<Reaction> = Vec::new();
        for r in recorded {
            match all.iter_mut().find(|a| a.emoji == r.emoji) {
                Some(a) => {
                    a.count += 1;
                    a.mine |= r.from_self;
                }
                None => all.push(Reaction { emoji: r.emoji.clone(), count: 1, mine: r.from_self }),
            }
        }
        for r in self.reacting.iter().filter(|r| r.at == t.at && r.key == key) {
            match all.iter_mut().find(|a| a.emoji == r.emoji) {
                Some(a) if a.mine != r.on => {
                    a.mine = r.on;
                    a.count = if r.on { a.count + 1 } else { a.count - 1 };
                }
                None if r.on => all.push(Reaction { emoji: r.emoji.clone(), count: 1, mine: true }),
                _ => {}
            }
        }
        all.retain(|r| r.count > 0);
        all
    }

    fn message(&self, account: &str, key: String, m: &chat::Message) -> Message {
        let from = if m.from_self { account.into() } else { m.sender.clone().unwrap_or_else(|| "unknown".into()) };
        Message {
            key,
            sender: Sender { name: self.name(&from), address: from, me: m.from_self },
            timestamp_ms: m.timestamp_ms,
            body: if m.deleted { Body::Deleted } else { Body::text(&m.content) },
            reply_to: None,
            edited: m.edited,
            reactions: vec![],
            sent: m.from_self.then_some(match m.progress {
                Progress::Sending => Sent::Queued,
                Progress::Sent => Sent::HandedOff,
                Progress::Delivered => Sent::Delivered,
                Progress::Failed => Sent::Failed { retry: false },
            }),
            thread: None,
            can: vec![],
            disappears: m.disappears,
        }
    }

    /// A picture as chat_module has it. `sending` is what we know of it, if we sent it since we started.
    fn shown(&self, t: &Talk, c: &Session, s: &Shot, sending: Option<&Outgoing>) -> Message {
        let (sender, disappears) = (s.sender.clone(), s.disappears());
        let said = chat::Message { from_self: s.from_self, timestamp_ms: s.timestamp_ms, sender, disappears, ..Default::default() };
        let mut m = self.message(&t.at.account, s.key.clone(), &said);
        let sent = sending.and_then(|o| o.picture.as_ref()).map(|(picture, _)| picture);
        let (have, all) = s.pieces.progress();
        m.body = match s.pieces.picture().or(sent) {
            Some(picture) => body(picture),
            None => {
                let (what, kind) = if s.pieces.kind == Sort::Image { ("picture", "image") } else { ("file", "file") };
                match s.pieces.broken() {
                    true => Body::Unsupported(format!("a {what} that can't be read")),
                    false => {
                        let name = format!("{have} of {all} parts arrived");
                        Body::Media { kind: kind.into(), name, caption: None, image: None, file: None }
                    }
                }
            }
        };
        if s.from_self {
            m.sent = Some(self.sent(t, c, s, sending));
        }
        m
    }

    /// How far a picture of ours went.
    fn sent(&self, t: &Talk, c: &Session, s: &Shot, sending: Option<&Outgoing>) -> Sent {
        let pieces = s.progress();
        let Some(pieces) = pieces.into_iter().collect::<Option<Vec<_>>>().filter(|_| sending.is_none_or(|o| o.state != Out::Queued)) else {
            // Without us knowing it, we stopped in between, and no longer have the rest.
            return sending.map_or(Sent::Failed { retry: false }, Outgoing::sent);
        };
        let any = |p: Progress| pieces.iter().any(|(have, _)| *have == p);
        let again = s.parts.values().filter_map(|p| p.id.clone()).any(|id| self.resending.contains(&(c.info.id.clone(), id)));
        match () {
            _ if again => Sent::Queued,
            _ if any(Progress::Failed) => {
                let held = sending.is_some() || c.live() && !s.failed().is_empty();
                Sent::Failed { retry: held && self.state_of(t) == ConversationState::Joined }
            }
            _ if any(Progress::Sending) => Sent::Queued,
            _ if any(Progress::Sent) => Sent::HandedOff,
            _ => Sent::Delivered,
        }
    }

    /// What the adapter itself has to say in a chat. Ours, so that nobody takes it for a new message.
    fn notice(&self, t: &Talk, key: String, text: &str, timestamp_ms: u64) -> Message {
        let said = chat::Message { from_self: true, progress: Progress::Delivered, timestamp_ms, ..Default::default() };
        Message { body: Body::Notice(text.into()), ..self.message(&t.at.account, key, &said) }
    }

    /// A deleted picture, or a choice of how long messages stay.
    fn other(&self, t: &Talk, o: &Other) -> Message {
        let Some(seconds) = o.chose else {
            let (sender, progress, disappears) = (o.sender.clone(), o.progress, o.disappears);
            let (from_self, timestamp_ms, deleted) = (o.from_self, o.timestamp_ms, true);
            let said = chat::Message { from_self, timestamp_ms, sender, progress, disappears, deleted, ..Default::default() };
            return self.message(&t.at.account, o.key.clone(), &said);
        };
        let who = match &o.sender {
            Some(them) if !o.from_self => self.name(them).unwrap_or_else(|| short(them)),
            _ => "You".into(),
        };
        let mut text = match seconds {
            0 => format!("{who} turned off disappearing messages."),
            _ => format!("{who} set new messages to disappear {} after they're read.", span(seconds)),
        };
        if o.from_self && o.progress == Progress::Failed {
            text += match seconds {
                0 => " The others may not know yet: that couldn't be sent.",
                _ => " The others learn it with your next message: this couldn't be sent.",
            };
        }
        self.notice(t, o.key.clone(), &text, o.timestamp_ms)
    }

    /// The chat as shown: chat_module's history, then what it has not recorded.
    fn timeline(&self, t: &Talk) -> Vec<Row> {
        let account = t.at.account.as_str();
        let now = now_ms();
        let expired_id = |id: &String| {
            let mut all = t.sessions.iter().flat_map(|c| &c.messages);
            all.any(|m| m.message_id.as_ref() == Some(id) && expired(m.disappears, now))
        };
        let going = |key: &str| t.sessions.iter().flat_map(|c| &c.shots).any(|s| s.from_self && s.key == key && s.gone(now));
        let shows = |o: &&Outgoing| o.at == t.at && !o.gone && !o.id.as_ref().is_some_and(expired_id) && !going(&o.key);
        let mine: Vec<&Outgoing> = self.outbox.iter().filter(shows).collect();
        let by_id = mine.iter().filter_map(|o| Some((o.id.as_deref()?, o.key.as_str()))).collect();
        // Sessions can overlap. Each keeps its own order, also when the clock was set back in between.
        let mut said: Vec<(u64, &Session, Said)> = Vec::new();
        for c in &t.sessions {
            said.extend(c.times().filter(|(_, m)| !expired(m.disappears, now)).map(|(at, m)| (at, *c, Said::Text(m))));
            let others = c.others.iter().filter(|(_, o)| !expired(o.disappears, now));
            said.extend(others.map(|(seq, o)| (o.timestamp_ms, *c, Said::Other(*seq, o))));
        }
        said.extend(t.shots().into_iter().map(|(c, s)| (s.timestamp_ms, c, Said::Shot(s))));
        said.sort_by_key(|(at, ..)| *at);
        let written: Vec<&chat::Message> = said.iter().filter_map(|(.., m)| if let Said::Text(m) = m { Some(*m) } else { None }).collect();
        let mut named = keys(&written, &by_id).into_iter();
        let keys: Vec<String> = said
            .iter()
            .map(|(.., m)| match m {
                Said::Text(_) => named.next().unwrap_or_default(),
                Said::Shot(s) => s.key.clone(),
                Said::Other(_, o) => o.key.clone(),
            })
            .collect();
        let known: HashSet<String> = keys.iter().cloned().collect();
        let of_id: HashMap<&str, usize> = said.iter().enumerate().filter_map(|(i, (.., m))| Some((m.id()?.as_str(), i))).collect();
        let lost = Quote { key: None, sender: None, preview: None };
        let quote = |m: &Message| Quote { key: Some(m.key.clone()), sender: Some(m.sender.address.clone()), preview: preview(m) };
        let messages: Vec<Message> = said
            .iter()
            .zip(keys)
            .map(|((_, c, m), key)| match m {
                Said::Text(m) => self.message(account, key, m),
                Said::Shot(s) => self.shown(t, c, s, mine.iter().find(|o| o.key == key).copied()),
                Said::Other(_, o) => self.other(t, o),
            })
            .collect();
        let quotes: Vec<Option<Quote>> = said
            .iter()
            .map(|(.., m)| {
                let answered = of_id.get(m.reply_to()?.as_str());
                Some(answered.map_or_else(|| lost.clone(), |i| quote(&messages[*i])))
            })
            .collect();
        let mut all: Vec<Row> = Vec::with_capacity(said.len());
        let mut begun: HashSet<&str> = t.sessions.first().map(|c| c.info.id.as_str()).into_iter().collect();
        for ((mut message, reply_to), (_, c, m)) in messages.into_iter().zip(quotes).zip(&said) {
            let (read, mark) = match m {
                Said::Text(m) => (m.seq.unsigned_abs() <= self.read(c), Some((texts(&c.info.id), m.seq.unsigned_abs()))),
                Said::Shot(s) => (self.saw(c, s), Some((pictures(&c.info.id), s.seq()))),
                Said::Other(_, o) if o.chose.is_some() => (all.last().is_none_or(|r| r.read), None),
                Said::Other(seq, o) => {
                    let seq = seq.unsigned_abs();
                    (self.saw_typed(c, seq, o.timestamp_ms), Some((pictures(&c.info.id), seq)))
                }
            };
            if begun.insert(&c.info.id) && c.cut_off() {
                let read = all.last().is_some_and(|r| r.read);
                let message = self.notice(t, format!("cut-{}", c.info.id), CUT_OFF, message.timestamp_ms);
                all.push(Row::ours(message, read));
            }
            message.reply_to = reply_to;
            message.reactions = self.reactions(t, &message.key, &m.reactions());
            let failed = match m {
                Said::Text(m) => m.progress == Progress::Failed,
                Said::Other(_, o) => o.chose.is_none() && o.progress == Progress::Failed,
                Said::Shot(_) => false,
            };
            match message.body {
                _ if failed => {
                    let again = m.id().is_some_and(|id| self.resending.contains(&(c.info.id.clone(), id.clone())));
                    let retry = m.id().is_some() && c.live() && self.state_of(t) == ConversationState::Joined;
                    message.sent = Some(if again { Sent::Queued } else { Sent::Failed { retry } });
                }
                Body::Deleted | Body::Notice(_) => {}
                _ if m.id().is_some() && !matches!(message.sent, Some(Sent::Failed { .. })) => {
                    message.can = self.can(t, Some(c));
                    if message.sent != Some(Sent::Queued) {
                        message.can.extend(self.can_revise(t, c, *m));
                    }
                }
                _ => {}
            }
            if let Some(r) = self.revising.iter().rev().find(|r| r.at == t.at && r.key == message.key) {
                (message.sent, message.can) = (Some(Sent::Queued), vec![]);
                match &r.text {
                    Some(text) => (message.body, message.edited) = (Body::text(text), true),
                    None => (message.body, message.reply_to, message.reactions) = (Body::Deleted, None, vec![]),
                }
            }
            all.push(Row { message, read, mark, session: Some(c.info.id.clone()), id: m.id().cloned() });
        }
        if let (None, Some(_), Some(last)) = (t.live(), t.peer(), all.last()) {
            let (at, read) = (last.message.timestamp_ms, last.read);
            // The UI remembers what was read by key, so another time needs another one.
            let key = format!("restarted-{}", last.message.key);
            all.push(Row::ours(self.notice(t, key, RESTARTED, at), read));
        }
        for n in self.told.iter().filter(|n| t.sessions.iter().any(|c| c.info.id == n.session)) {
            let at = all.iter().rposition(|r| r.message.timestamp_ms <= n.timestamp_ms).map_or(0, |i| i + 1);
            let read = at.checked_sub(1).is_none_or(|i| all[i].read);
            let message = self.notice(t, n.key.clone(), &n.text, n.timestamp_ms);
            all.insert(at, Row::ours(message, read));
        }
        // Asking twice with one link is asking once.
        let asks: HashMap<String, &Ask> = match t.group() {
            true => HashMap::new(),
            false => t
                .sessions
                .iter()
                .flat_map(|c| &c.asks)
                .map(|a| (format!("{}{}", asking(&a.code), if a.from_self { "" } else { "-in" }), a))
                .collect(),
        };
        let mut in_order: Vec<(&String, &&Ask)> = asks.iter().collect();
        in_order.sort_by_key(|(_, a)| (a.timestamp_ms, a.seq));
        for (key, a) in in_order {
            let at = all.iter().rposition(|r| r.message.timestamp_ms <= a.timestamp_ms).map_or(0, |i| i + 1);
            let read = at.checked_sub(1).is_none_or(|i| all[i].read);
            all.insert(at, Row::ours(self.notice(t, key.clone(), &self.asked(t, a), a.timestamp_ms), read));
        }
        // Our own, so there is nothing to read in them.
        let read = all.last().is_none_or(|r| r.read);
        for o in mine.iter().filter(|o| !known.contains(&o.key) && !asks.contains_key(&o.key)) {
            if o.ask.is_some() {
                let text = if matches!(o.state, Out::Failed { .. }) { joining::UNSENT } else { joining::ASKED };
                all.push(Row::ours(self.notice(t, o.key.clone(), text, o.queued_ms), read));
                continue;
            }
            let unrecorded = chat::Message { from_self: true, content: o.text.clone(), timestamp_ms: o.queued_ms, ..Default::default() };
            let mut m = self.message(account, o.key.clone(), &unrecorded);
            if let Some((picture, _)) = &o.picture {
                m.body = body(picture);
            }
            m.reply_to = o.reply_to.as_ref().map(|key| {
                let answered = all.iter().find(|r| r.message.key == *key);
                answered.map_or_else(|| lost.clone(), |r| quote(&r.message))
            });
            m.reactions = self.reactions(t, &o.key, &[]);
            m.sent = Some(o.sent());
            if !matches!(o.state, Out::Failed { .. }) {
                m.can = self.can(t, None);
            }
            all.push(Row::ours(m, read));
        }
        all
    }

    /// The session and the id of the message with this key, once chat_module has recorded it.
    fn recorded(&self, at: &At, key: &str) -> Option<(String, String)> {
        let row = self.timeline(&self.talk(at)?).into_iter().find(|r| r.message.key == key)?;
        Some((row.session?, row.id?))
    }

    /// Where a reaction to the message with this key goes.
    fn to_react(&self, at: &At, key: &str, emoji: &str) -> Option<(String, String)> {
        let t = self.talk(at)?;
        match t.shots().into_iter().find(|(_, shot)| shot.key == key) {
            Some((c, shot)) => Some((c.info.id.clone(), shot.to_react(emoji)?.id.clone()?)),
            None => self.recorded(at, key),
        }
    }

    /// The sessions that have this message, and the ids of all of it there, with the one that stands for it first.
    fn to_revise(&self, at: &At, key: &str) -> Vec<(String, Vec<String>)> {
        let Some(t) = self.talk(at) else { return vec![] };
        let shots = t.sessions.iter().flat_map(|c| c.shots.iter().map(move |s| (c, s))).filter(|(_, s)| s.from_self && s.key == key);
        let ids = |s: &Shot| {
            let first = s.first().and_then(|p| p.id.clone());
            let rest = s.parts.values().filter_map(|p| p.id.clone()).filter(|id| Some(id) != first.as_ref());
            first.clone().into_iter().chain(rest).collect::<Vec<_>>()
        };
        let pictures: Vec<_> = shots.map(|(c, s)| (c.info.id.clone(), ids(s))).collect();
        match pictures.is_empty() {
            true => self.recorded(at, key).into_iter().map(|(session, id)| (session, vec![id])).collect(),
            false => pictures,
        }
    }

    /// The session and the ids of what has to go out again, if this message failed and chat_module has all of it.
    fn to_resend(&self, at: &At, key: &str) -> Option<(String, Vec<String>)> {
        let t = self.talk(at)?;
        match t.shots().into_iter().find(|(_, shot)| shot.key == key) {
            Some((c, shot)) => Some((c.info.id.clone(), shot.failed())),
            None => self.recorded(at, key).map(|(session, id)| (session, vec![id])),
        }
    }

    fn unread(&self, t: &Talk) -> u32 {
        let now = now_ms();
        let is_new = |m: &chat::Message| !m.from_self && !m.deleted && !expired(m.disappears, now);
        let new = |c: &&Session| c.messages.iter().filter(|m| is_new(m) && m.seq.unsigned_abs() > self.read(c)).count() as u32;
        let pictures = t.shots().into_iter().filter(|(c, s)| !s.from_self && !self.saw(c, s)).count() as u32;
        t.sessions.iter().map(new).sum::<u32>() + pictures
    }

    fn conversation(&self, t: &Talk) -> Conversation {
        let timeline = self.timeline(t);
        let preview = timeline.iter().rev().find_map(|r| preview(&r.message));
        let (ended, state) = (t.ended(), self.state_of(t));
        let runs = t.group() && state == ConversationState::Joined;
        let admin = runs && t.info().admin;
        // chat_module names whoever started a chat only with their first message, which it can lose.
        let lost = timeline.is_empty() && !t.group() && !ended && t.peer().is_none();
        // Nothing was written yet, but something happened.
        let preview = preview.or_else(|| match &timeline.last()?.message.body {
            Body::Notice(text) => Some(one_line(text)),
            _ => None,
        });
        let preview = preview.or_else(|| lost.then(|| "Somebody started this chat, but nothing arrived yet".into()));
        let newest = timeline.last().map_or(0, |r| r.message.timestamp_ms);
        let mut activity_ms = t.sessions.iter().map(|c| c.info.last_activity_ms.max(c.active_ms)).fold(newest, u64::max);
        if activity_ms == 0 {
            activity_ms = t.live().map_or(0, |c| c.created_ms);
        }
        let unread = self.unread(t);
        // What the other side can do shows once chat_module has listed the chat.
        let times = t.live().filter(|c| c.listed && !c.info.text_only);
        let can_set = state == ConversationState::Joined;
        Conversation {
            id: t.at.chat.clone(),
            name: self.title(t),
            peer: t.peer().cloned(),
            kind: if t.group() { Kind::Group } else { Kind::Direct },
            state,
            security: SECURITY.into(),
            unread,
            mentions: if t.group() { 0 } else { unread },
            unread_threads: 0,
            marked_unread: false,
            activity_ms,
            preview,
            invites: self.invites(t),
            can: if admin { vec![GroupCan::Rename, GroupCan::SetInviters] } else { vec![] },
            inviters: t.info().inviters.filter(|_| t.group()),
            leaving: match self.pending(t).any(|w| *w == What::Leave) {
                _ if ended || !t.group() => Leaving::Forgotten,
                true => Leaving::None,
                false => Leaving::Kept,
            },
            changing: self.pending(t).filter_map(|w| if let What::Change(c) = w { Some(c.clone()) } else { None }).collect(),
            text_only: t.text_only(),
            disappearing: times.map(|c| Disappearing { after_s: c.info.disappear_after_s, can_set }),
        }
    }

    fn rows(&self, account: &str) -> Vec<Conversation> {
        let mut rows: Vec<Conversation> = self.talks().iter().filter(|t| t.at.account == account).map(|t| self.conversation(t)).collect();
        rows.sort_by(|a, b| b.activity_ms.cmp(&a.activity_ms).then_with(|| a.id.cmp(&b.id)));
        rows
    }

    fn accounts(&self) -> Vec<Account> {
        let state = self.connection();
        if self.accounts.is_empty() {
            // Without them, it would look as if they were gone.
            let state = match state {
                AccountState::Offline(why) => AccountState::Attention(why),
                other => other,
            };
            let waiting = |address: &String| Account {
                id: address.clone(),
                address: address.clone(),
                name: self.name(address),
                state: state.clone(),
                new_groups: Invites::None,
                temporary: false,
                sends_images: true,
                max_file: pieces::MAX_FILE as u32,
                run: String::new(),
            };
            return self.kept().iter().map(waiting).collect();
        }
        self.accounts
            .iter()
            .map(|a| Account {
                id: a.address.clone(),
                address: a.address.clone(),
                name: self.name(&a.address),
                state: match &a.error {
                    Some(why) => AccountState::Attention(not_started(why)),
                    None if a.removed => AccountState::Attention(REMOVED_HERE.into()),
                    None => state.clone(),
                },
                new_groups: if a.error.is_none() { Invites::Either } else { Invites::None },
                temporary: a.temporary,
                sends_images: true,
                max_file: pieces::MAX_FILE as u32,
                run: self.run.clone(),
            })
            .collect()
    }

    fn settings(&self) -> Settings {
        let identity = |a: &chat::Account| Identity {
            address: a.address.clone(),
            name: self.name(&a.address),
            primary: a.primary,
            temporary: a.temporary,
            removed: a.removed,
            computers: {
                let all = self.devices.get(&a.address).into_iter().flatten();
                all.map(|d| Computer { id: d.id.clone(), here: d.own }).collect()
            },
            error: a.error.clone(),
        };
        Settings {
            identities: self.accounts.iter().map(identity).collect(),
            known: !self.accounts.is_empty() || !self.kept().is_empty(),
            in_hub: self.hub_read.is_some_and(|at| at.elapsed() < HUB_READS),
            ended: self.talks().iter().filter(|t| t.over()).count() as u32,
            preset: self.saved.preset.clone(),
            presets: PRESETS.map(String::from).to_vec(),
            networks: self.networks(),
            running: self.running(),
            connection: self.connection(),
            hide: self.saved.hide,
            hiding: self.hiding(),
            busy: self.busy > 0,
            error: self.error.clone(),
            backed_up: self.backed_up.clone(),
            key_in: Some(self.delivery.key_in.clone()).filter(|k| self.running() && !k.is_empty()),
        }
    }

    /// Takes changes off the list that show, and those that have had their time, which the group then says.
    fn settle(&mut self, patience: Duration) {
        let mut late = Vec::new();
        for p in std::mem::take(&mut self.changes) {
            let Some(c) = self.sessions.get(&p.session) else { continue };
            // Members that couldn't be read say nothing of who is gone.
            if changes::shows(&p.what, &c.info, &c.members) && (!c.members.is_empty() || p.what == What::Leave) {
                continue;
            }
            if p.asked.elapsed() < patience {
                self.changes.push(p);
            } else {
                late.push(p);
            }
        }
        for p in late {
            let text = changes::failed(&p.what, |address| self.name(address).unwrap_or_else(|| short(address)));
            let key = format!("unchanged-{}", self.number());
            self.tell(p.session, key, text);
        }
    }

    /// Says something in a chat, in place of what was said there under the same key.
    fn tell(&mut self, session: String, key: String, text: String) {
        self.told.retain(|t| (&t.session, &t.key) != (&session, &key));
        self.told.push(Told { session, key, text, timestamp_ms: now_ms() });
    }

    /// Ties messages chat_module has recorded to the ones we asked it to send.
    /// `fresh` says its history was just read: a message we are unsure of that isn't there has not gone.
    fn bind(&mut self, session: &str, fresh: bool) {
        let Some(c) = self.sessions.get(session) else { return };
        for o in self.outbox.iter_mut().filter(|o| fresh && o.picture.is_none() && o.session.as_deref() == Some(session)) {
            if o.id.is_some() && !c.messages.iter().any(|m| m.message_id == o.id) && c.part(o.id.as_deref().unwrap_or_default()).is_none() {
                o.forget();
            }
        }
        let mut taken: HashSet<String> = self.outbox.iter().filter_map(|o| o.id.clone()).collect();
        for o in &mut self.outbox {
            let settled = o.picture.is_some() || o.ask.is_some() || o.id.is_some() || !o.unsure && matches!(o.state, Out::Failed { .. });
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
    fn update<T>(&self, touched: &[&At], change: impl FnOnce(&mut State) -> T) -> T {
        let see = |s: &State| {
            let window = |t: Talk| (s.timeline(&t).into_iter().map(|r| r.message).collect(), members(s, &t));
            let windows: Vec<(Vec<Message>, Vec<Member>)> = touched.iter().map(|at| s.talk(at).map(window).unwrap_or_default()).collect();
            let rows: HashMap<String, Vec<Conversation>> = s.accounts.iter().map(|a| (a.address.clone(), s.rows(&a.address))).collect();
            (s.accounts(), rows, s.settings(), windows)
        };
        let mut s = self.lock();
        let before = see(&s);
        let out = change(&mut s);
        let after = see(&s);
        let former: Vec<Vec<String>> = touched.iter().map(|at| s.former_of(at)).collect();
        drop(s);
        if before.0 != after.0 {
            self.events.accounts_changed();
        }
        for (account, rows) in &after.1 {
            if before.1.get(account) != Some(rows) {
                self.events.conversations_changed(account);
            }
        }
        for ((at, former), (b, a)) in touched.iter().zip(former).zip(before.3.iter().zip(&after.3)) {
            let row = |rows: &HashMap<String, Vec<Conversation>>| rows.get(&at.account)?.iter().find(|c| c.id == at.chat).cloned();
            if b != a || row(&before.1) != row(&after.1) {
                self.events.changed(&at.account, &at.chat);
                former.iter().for_each(|was| self.events.changed(&at.account, was));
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
            Err(_) => {
                return self.update(&[], |s| {
                    s.reachable = false;
                    s.starting &= self.opened.elapsed() < self.waits.answer;
                })
            }
        };
        let stopped = status.delivery_state == "stopped";
        self.update(&[], |s| {
            s.reachable = true;
            s.starting = false;
            s.delivery = status;
            s.offline_since = (s.delivery.delivery_state == "offline").then(|| s.offline_since.unwrap_or_else(Instant::now));
            s.offline_long = s.offline_since.is_some_and(|t| t.elapsed() >= self.waits.offline);
        });
        // A stopped module lists nothing, which says nothing about what there is.
        if stopped {
            return;
        }
        let Ok(accounts) = self.chat.accounts() else { return };
        self.lock().left.clear();
        let Ok(mut list) = self.chat.conversations() else { return };
        if accounts.is_empty() {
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
            let stale = self.lock().sessions.get_mut(&c.id).and_then(|have| have.stale.take());
            let after = {
                let s = self.lock();
                match s.sessions.get(&c.id) {
                    Some(have) if have.seen => {
                        let since = now_ms().saturating_sub(DELIVERY.as_millis() as u64);
                        let sent = |shot: &&Shot| {
                            let again = s.outbox.iter().find(|o| o.key == shot.key).map_or(0, |o| o.queued_ms);
                            shot.from_self && shot.timestamp_ms.max(again) > since
                        };
                        let parts = have.shots.iter().filter(sent).flat_map(|s| &s.parts);
                        let open = parts.filter(|(_, p)| p.progress != Progress::Delivered).map(|(seq, _)| *seq).min().filter(|_| all);
                        let now = now_ms();
                        let due = have.shots.iter().any(|s| s.gone(now)) || have.others.values().any(|o| expired(o.disappears, now));
                        let open = open.into_iter().chain(have.first_timed().filter(|_| due)).min();
                        let changed = open.into_iter().chain(stale).min().map(|first| first - 1);
                        (changed.is_some() || all && !c.history_only || force == Some(c.id.as_str()))
                            .then(|| changed.unwrap_or(have.seq).min(have.seq))
                    }
                    _ => Some(0),
                }
            };
            match after.and_then(|after| Some((after, self.typed(&c.id, after)?))) {
                Some(read) => drop(typed.insert(c.id.clone(), read)),
                None => {
                    if let Some(have) = self.lock().sessions.get_mut(&c.id) {
                        have.stale = have.stale.into_iter().chain(stale).min();
                    }
                }
            }
        }
        let mut rosters = HashMap::new();
        for c in list.iter().filter(|c| c.group && !c.history_only && c.out.is_none()) {
            if let Ok(members) = self.chat.members(&c.id) {
                rosters.insert(c.id.clone(), members);
            }
        }
        let mut devices = HashMap::new();
        for a in accounts.iter().filter(|a| a.error.is_none() && !a.temporary) {
            // What was known stays when it can't be read.
            let known = || self.lock().devices.get(&a.address).cloned().unwrap_or_default();
            devices.insert(a.address.clone(), self.chat.devices(&a.address).unwrap_or_else(|_| known()));
        }
        let mut addresses: HashSet<String> = list.iter().filter_map(|c| c.peer.clone()).collect();
        addresses.extend(rosters.values().flatten().map(|m| m.address.clone()));
        addresses.extend(read.values().flatten().filter_map(|m| m.sender.clone()));
        addresses.extend(typed.values().flat_map(|(_, all)| all).filter_map(|m| m.sender.clone()));
        addresses.extend(accounts.iter().filter(|a| a.name.is_none()).map(|a| a.address.clone()));
        addresses.retain(|a| self.lock().name(a).is_none());
        let names: Vec<(String, String)> =
            addresses.into_iter().filter_map(|a| Some((self.chat.display_name(&a).ok()?, a)).map(|(n, a)| (a, n))).collect();

        // A chat's id changes when chat_module learns who it is with.
        let mut touched: HashSet<At> = self.lock().sessions.values().map(|c| At::of(&c.info)).collect();
        touched.extend(list.iter().map(At::of));
        let touched: Vec<&At> = touched.iter().collect();
        self.update(&touched, |s| {
            s.names.extend(names);
            s.names.extend(accounts.iter().filter_map(|a| Some((a.address.clone(), a.name.clone()?))));
            s.accounts = accounts;
            s.devices = devices;
            list.retain(|c| !s.left.contains(&c.id) && s.accounts.iter().any(|a| a.address == c.account));
            let listed: HashSet<&str> = list.iter().map(|c| c.id.as_str()).collect();
            let ours: HashSet<&str> = s.accounts.iter().map(|a| a.address.as_str()).collect();
            s.sessions.retain(|id, c| ours.contains(c.info.account.as_str()) && (!c.listed || listed.contains(id.as_str())));
            let now = s.stamp();
            let mut save = s.keep_identities();
            for c in &list {
                if s.sessions.get(&c.id).is_some_and(|have| At::of(&have.info) != At::of(c)) {
                    s.former.insert(c.id.clone());
                }
                let have = s.sessions.entry(c.id.clone()).or_insert_with(|| Session { created_ms: now, ..Session::default() });
                have.listed = true;
                have.active_ms = have.active_ms.max(c.last_activity_ms);
                let fresh = read.contains_key(&c.id);
                match read.remove(&c.id) {
                    Some(messages) => {
                        let theirs = |all: &[chat::Message]| all.iter().filter(|m| !m.from_self).map(|m| m.seq).max();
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
                let mut gone = Vec::new();
                if let Some((after, messages)) = typed.remove(&c.id) {
                    if messages.iter().any(|m| !m.from_self && m.seq > have.seq) {
                        have.heard = now;
                    }
                    gone = have.take(after, messages);
                    have.seen = true;
                }
                if let Some(members) = rosters.remove(&c.id) {
                    have.members = members;
                }
                for o in s.outbox.iter_mut().filter(|o| o.session.as_ref() == Some(&c.id) && gone.contains(&o.key)) {
                    o.forget();
                }
                s.bind(&c.id, fresh);
                save |= s.read_by_seq(&c.id);
            }
            let mut outbox = std::mem::take(&mut s.outbox);
            outbox.retain_mut(|o| s.talk(&o.at).map(|t| o.at = t.at).is_some());
            for o in outbox.iter_mut().filter(|o| o.unsure && o.state == Out::Queued) {
                if o.session.as_ref().is_some_and(|id| !s.sessions.contains_key(id)) {
                    // Its history is gone, so nothing can say whether sending it again would repeat it.
                    o.state = Out::Failed { retry: false };
                }
            }
            s.outbox = outbox;
            let mut told = std::mem::take(&mut s.told);
            told.retain(|n| s.sessions.contains_key(&n.session));
            s.told = told;
            s.settle(self.waits.change);
            // Before anybody is added: after a restart, nobody else may be let in.
            if s.note_asks() {
                s.keep_invitations();
                save = true;
            }
            if save {
                self.file.write(&s.saved);
            }
        });
        self.begin();
        self.let_in();
    }

    /// Has the time begin of what the person has read and disappears.
    fn begin(&self) {
        let due: Vec<(String, Vec<String>)> = {
            let s = self.lock();
            s.sessions.values().map(|c| (c.info.id.clone(), s.to_begin(c))).filter(|(_, ids)| !ids.is_empty()).collect()
        };
        for (session, ids) in due {
            if self.chat.mark_read(&session, &ids).is_err() {
                continue;
            }
            let mut s = self.lock();
            for id in ids {
                s.reported(&session, &id);
                s.begun.insert((session.clone(), id));
            }
            if s.reading.insert(session.clone()) {
                let _ = self.jobs.send(Job::Read(session));
            }
        }
    }

    /// Adds those who used our links to the groups that these are to.
    fn let_in(&self) {
        let again = self.waits.let_in;
        let waiting: Vec<(String, String, String, Vec<At>)> = {
            let s = self.lock();
            let open = |(code, i): (&String, &Invitation)| {
                let who = i.used_by.clone().filter(|_| !i.done)?;
                let rested = s.let_in.get(code).is_none_or(|at| at.elapsed() >= again);
                let ready = rested && s.lets_in(&i.group) && s.can_send(&i.account).is_ok();
                ready.then(|| {
                    (code.clone(), i.group.clone(), who.clone(), vec![At::new(&i.account, &with(&who)), At::new(&i.account, &i.group)])
                })
            };
            s.invitations.iter().filter_map(open).collect()
        };
        for (code, group, who, touched) in waiting {
            // Those who are still joining are among the members too.
            let there = self.lock().sessions.get(&group).is_some_and(|c| c.members.iter().any(|m| m.address == who));
            let done = there || self.chat.add_members(&group, std::slice::from_ref(&who)).is_ok();
            self.update(&touched.iter().collect::<Vec<_>>(), |s| {
                s.let_in.insert(code.clone(), Instant::now());
                if let Some(i) = s.invitations.get_mut(&code).filter(|_| done) {
                    i.done = true;
                    self.file.write(s.keep_invitations());
                }
            });
            if done && !there {
                let _ = self.jobs.send(Job::Sync);
            }
        }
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

    fn start(&self) -> std::result::Result<(), String> {
        let (network, hide) = {
            let s = self.lock();
            (s.network(), s.saved.hide)
        };
        let network = network.ok_or("no network was chosen")?;
        self.chat.init(&network, hide).map_err(why)
    }

    /// Deletes a chat with all its sessions. Those that are gone stay gone if one fails.
    fn delete(&self, at: &At) -> chat::Result<()> {
        let _claim = {
            let mut s = self.lock();
            match s.talk(at).filter(|t| t.peer().is_some()).map(|t| t.at) {
                Some(at) if !s.claim(&at) => {
                    return Err(Fail::Refused("A message to them is still being sent. Try again in a minute.".into()));
                }
                at => at.map(|at| Claim { inner: self, at }),
            }
        };
        let ids = || -> Vec<String> {
            let s = self.lock();
            s.talk(at).map(|t| t.sessions.iter().map(|c| c.info.id.clone()).collect()).unwrap_or_default()
        };
        for id in ids() {
            self.chat.delete(&id)?;
            self.update(&[at], |s| {
                let links = s.invitations.len();
                s.invitations.retain(|_, i| i.group != id);
                if s.invitations.len() < links {
                    self.file.write(s.keep_invitations());
                }
                let was = s.talk(at).map(|t| t.at);
                s.sessions.remove(&id);
                s.left.insert(id.clone());
                if was.as_ref().is_some_and(|was| s.talk(was).is_none()) {
                    s.outbox.retain(|o| Some(&o.at) != was.as_ref());
                }
                if s.forget(&id) {
                    self.file.write(&s.saved);
                }
            });
        }
        Ok(())
    }

    /// Starts a session in a chat that is claimed, with the person it is with.
    fn open(&self, at: &At, peer: &str) -> Result<String> {
        self.lock().can_send(&at.account)?;
        let id = self.chat.create_direct(&at.account, peer).map_err(failed)?;
        self.update(&[at], |s| {
            let info = chat::Conversation { id: id.clone(), account: at.account.clone(), peer: Some(peer.into()), ..Default::default() };
            let created_ms = s.stamp();
            let c = s.sessions.entry(id.clone()).or_insert_with(|| Session { info, created_ms, ..Session::default() });
            c.opened = Some(Instant::now());
        });
        Ok(id)
    }

    /// The next message that waits in this chat, and where it goes as things are now.
    /// None too while it has to wait for a claim to end.
    fn next(&self, at: &At) -> Option<(String, Route)> {
        let mut s = self.lock();
        let t = s.talk(at)?;
        let key = s.outbox.iter().find(|o| o.waits() && (o.at == t.at || o.at == *at))?.key.clone();
        let (now, peer, live) = (t.at.clone(), t.peer().cloned(), t.live().map(|c| c.info.id.clone()));
        let own = t.info().id.clone();
        if s.claimed.contains(&now) {
            return None;
        }
        match (live, peer) {
            (None, Some(peer)) => {
                s.claim(&now);
                Some((key, Route::Open(now, peer)))
            }
            (live, _) => Some((key, Route::Into(live.unwrap_or(own)))),
        }
    }

    /// Starts a session for the messages that wait for one in this chat, which is claimed.
    fn open_for_waiting(&self, at: At, peer: &str) {
        let claim = Claim { inner: self, at };
        if self.open(&claim.at, peer).is_err() {
            // Nothing was handed over, so sending them again can't repeat them.
            self.update(&[&claim.at], |s| {
                let waiting = s.outbox.iter_mut().filter(|o| o.waits() && o.at == claim.at);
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

    fn send(self: &Arc<Self>, chat: &At) {
        let (key, session) = match self.next(chat) {
            None => return,
            Some((key, Route::Into(id))) => (key, id),
            Some((_, Route::Open(at, peer))) => {
                // Can take most of a minute, and nothing else should wait for it.
                let inner = self.clone();
                std::thread::spawn(move || inner.open_for_waiting(at, &peer));
                return;
            }
        };
        let opened = self.lock().sessions.get(&session).and_then(|c| c.opened);
        // Here and not in a thread of its own, so that messages keep their order.
        if let Some(opened) = opened {
            std::thread::sleep(self.waits.first_message.saturating_sub(opened.elapsed()));
        }
        // Just started, so nothing is known yet of what the other side can read.
        if !self.lock().sessions.get(&session).is_some_and(|c| c.listed) {
            self.sync(Some(&session), false);
        }
        let Some((at, text, picture, ask, reply_to)) = ({
            let mut s = self.lock();
            s.outbox.iter_mut().find(|o| o.key == key && o.state == Out::Queued).map(|o| {
                o.session = Some(session.clone());
                (o.at.clone(), o.text.clone(), o.picture.clone(), o.ask.clone(), o.reply_to.clone())
            })
        }) else {
            return;
        };
        if let Some((picture, _)) = picture.as_ref().filter(|_| self.lock().sessions.get(&session).is_some_and(|c| c.info.text_only)) {
            return self.update(&[&at], |s| {
                s.outbox.iter_mut().filter(|o| o.key == key).for_each(|o| o.state = Out::Failed { retry: false });
                s.tell(session, format!("unsent-{key}"), format!("A {} wasn't sent: {TEXT_ONLY}.", picture.called()));
            });
        }
        if ask.is_some() && self.lock().sessions.get(&session).is_some_and(|c| c.info.text_only) {
            return self.update(&[&at], |s| {
                s.outbox.iter_mut().filter(|o| o.key == key).for_each(|o| o.state = Out::Failed { retry: false });
            });
        }
        // What it answers has an id by now, unless that one failed.
        let (answers, ready) = {
            let s = self.lock();
            let answers = reply_to.as_ref().and_then(|key| s.recorded(&at, key)).map(|(_, id)| id);
            (answers.clone(), (reply_to.is_none() || answers.is_some()) && s.can_send(&at.account).is_ok())
        };
        if !ready {
            return self.update(&[&at], |s| {
                if let Some(o) = s.outbox.iter_mut().find(|o| o.key == key) {
                    (o.state, o.session) = (Out::Failed { retry: true }, None);
                }
            });
        }
        let result = match (&picture, &ask) {
            (_, Some(code)) => self.chat.send_typed(&session, joining::TYPE, &BASE64_STANDARD.encode(code.payload()), None),
            (None, None) => self.chat.send(&session, &text, answers.as_deref()),
            (Some((picture, cut)), None) => self.send_picture(&at, &session, &key, picture.kind, &cut.pieces, answers.as_deref()),
        };
        let revoked = matches!(result, Err(Fail::Revoked));
        let mut again = false;
        self.update(&[&at], |s| {
            // The person has a newer installation, which another session reaches. One that was just
            // started for this and is refused too would only be followed by the next.
            if let (true, true, Some(c)) =
                (revoked, opened.is_none(), s.sessions.get_mut(&session).filter(|c| c.info.peer.is_some() && !c.info.group))
            {
                c.shut = true;
                again = true;
            }
            let gone = s.talk(&at).is_none_or(|t| t.ended());
            let Some(o) = s.outbox.iter_mut().find(|o| o.key == key) else { return };
            match result {
                Ok(()) => o.state = Out::Handed,
                Err(Fail::Revoked) if again => o.session = None,
                Err(Fail::Refused(_) | Fail::Revoked) => o.state = Out::Failed { retry: !gone },
                // None of its pieces can show twice, and asking twice lets nobody in twice.
                Err(Fail::Unreachable) if picture.is_some() || ask.is_some() => o.state = Out::Failed { retry: !gone },
                // Its history will say.
                Err(Fail::Unreachable) => o.unsure = true,
            }
        });
        self.sync(Some(&session), false);
        if again {
            self.send(&at);
        }
    }

    /// Sends the pieces of a picture that this session doesn't have yet, and those that failed.
    fn send_picture(&self, at: &At, session: &str, key: &str, kind: Sort, pieces: &[Vec<u8>], reply_to: Option<&str>) -> chat::Result<()> {
        let sent: Vec<Option<(Progress, Option<String>)>> = {
            let s = self.lock();
            let shot = s.sessions.get(session).and_then(|c| c.shots.iter().find(|shot| shot.from_self && shot.key == key));
            shot.map(|s| s.progress().into_iter().map(|p| p.map(|(p, part)| (p, part.id.clone()))).collect()).unwrap_or_default()
        };
        for (i, piece) in pieces.iter().enumerate() {
            let before = sent.get(i).cloned().flatten();
            if before.as_ref().is_some_and(|(p, _)| *p != Progress::Failed) {
                continue;
            }
            // Looked at again each time, as switching on hiding stops it at once.
            self.lock().can_send(&at.account).map_err(|e| Fail::Refused(e.message))?;
            if let Some((_, Some(id))) = before {
                match self.chat.resend(session, &id) {
                    Ok(()) => {
                        self.lock().reported(session, &id);
                        continue;
                    }
                    Err(Fail::Unreachable) => return Err(Fail::Unreachable),
                    // Nobody could read it any more. Who has this piece drops the copy.
                    Err(Fail::Refused(_) | Fail::Revoked) => {}
                }
            }
            self.chat.send_typed(session, kind.content_type(), &BASE64_STANDARD.encode(piece), reply_to.filter(|_| i == 0))?;
        }
        Ok(())
    }

    /// Sends what failed once more. chat_module says what came of it, also if there was no answer.
    fn resend(&self, at: &At, session: String, ids: Vec<String>) {
        let what = {
            let s = self.lock();
            let shot = ids.first().and_then(|id| Some(s.sessions.get(&session)?.shot(id)?.1));
            shot.map(|shot| {
                let unknown = if shot.pieces.kind == Sort::Image { "picture" } else { "file" };
                shot.pieces.picture().map_or(unknown, Picture::called)
            })
        };
        let instead = if what.is_some() { INSTEAD_PICTURE } else { INSTEAD };
        let result = ids.iter().try_for_each(|id| {
            // Looked at again, as switching on hiding stops it at once.
            self.lock().can_send(&at.account).map_err(|e| (e.message, ""))?;
            let result = self.chat.resend(&session, id);
            self.lock().reported(&session, id);
            match result {
                Ok(()) | Err(Fail::Unreachable) => Ok(()),
                Err(fail) => Err((why(fail), instead)),
            }
        });
        self.sync(Some(&session), false);
        self.update(&[at], |s| {
            if let (Err((why, instead)), Some(id)) = (result, ids.first()) {
                let what = what.unwrap_or("message");
                let text = format!("A {what} couldn't be sent again: {}.{instead}", why.trim_end_matches('.'));
                s.tell(session.clone(), format!("unsent-{id}"), text);
            }
            for id in ids {
                s.resending.remove(&(session.clone(), id));
            }
        });
    }

    fn react(&self, n: u64) {
        let Some((at, session, id, emoji, on)) = ({
            let s = self.lock();
            s.reacting.iter().find(|r| r.n == n).and_then(|r| {
                let (session, id) = s.to_react(&r.at, &r.key, &r.emoji)?;
                s.can_send(&r.at.account).ok()?;
                Some((r.at.clone(), session, id, r.emoji.clone(), r.on))
            })
        }) else {
            let at = self.lock().reacting.iter().find(|r| r.n == n).map(|r| r.at.clone());
            return self.update(&at.iter().collect::<Vec<_>>(), |s| s.reacting.retain(|r| r.n != n));
        };
        let result = self.chat.react(&session, &id, &emoji, on);
        self.lock().reported(&session, &id);
        self.sync(Some(&session), false);
        self.update(&[&at], |s| {
            if let Err(fail @ (Fail::Refused(_) | Fail::Revoked)) = result {
                let why = why(fail);
                let what = if on { "wasn't sent" } else { "wasn't taken back" };
                s.tell(session, format!("unreacted-{id}"), format!("Your {emoji} {what}: {}.", why.trim_end_matches('.')));
            }
            s.reacting.retain(|r| r.n != n);
        });
    }

    /// Edits or deletes a message for everybody.
    fn revise(&self, n: u64) {
        let found = self.lock().revising.iter().find(|r| r.n == n).map(|r| (r.at.clone(), r.key.clone(), r.text.clone()));
        let Some((at, key, text)) = found else { return };
        let targets = self.lock().to_revise(&at, &key);
        let mut result = Ok(());
        for (session, ids) in &targets {
            result = result.and_then(|()| {
                // Looked at again, as switching on hiding stops it at once.
                self.lock().can_send(&at.account).map_err(|e| Fail::Refused(e.message))?;
                match (&text, ids.first()) {
                    (Some(text), Some(id)) => self.chat.edit(session, id, text),
                    _ => self.chat.delete_messages(session, ids),
                }
            });
            for id in ids {
                self.lock().reported(session, id);
            }
            self.sync(Some(session), false);
        }
        self.update(&[&at], |s| {
            if let (Err(fail), Some((session, _))) = (result, targets.first()) {
                let what = if text.is_some() { "Your edit wasn't sent" } else { "Your message wasn't deleted" };
                s.tell(session.clone(), format!("unrevised-{key}"), format!("{what}: {}.", why(fail).trim_end_matches('.')));
            }
            s.revising.retain(|r| r.n != n);
        });
    }

    /// What is kept here of a removed identity goes with it.
    fn remove_identity(&self, address: &str) -> std::result::Result<(), String> {
        let sessions: Vec<String> = {
            let s = self.lock();
            s.sessions.values().filter(|c| c.info.account == address).map(|c| c.info.id.clone()).collect()
        };
        self.chat.remove_account(address).map_err(why)?;
        let mut s = self.lock();
        s.invitations.retain(|_, i| i.account != address);
        let links = s.saved.invitations.len();
        s.keep_invitations();
        if sessions.iter().filter(|id| s.forget(id)).count() > 0 || s.saved.invitations.len() < links {
            self.file.write(&s.saved);
        }
        Ok(())
    }

    fn run(self: &Arc<Self>, job: Job) {
        match job {
            Job::Sync => self.sync(None, false),
            Job::Read(id) => {
                self.lock().reading.remove(&id);
                self.sync(Some(&id), false);
            }
            Job::Send(at) => self.send(&at),
            Job::Resend(at, session, ids) => self.resend(&at, session, ids),
            Job::React(n) => self.react(n),
            Job::Revise(n) => self.revise(n),
            Job::Start => self.asked(|| self.start()),
            Job::SetName(account, name) => self.asked(|| {
                self.chat.set_display_name(&account, &name).map_err(why)?;
                self.update(&[], |s| {
                    s.accounts.iter_mut().filter(|a| a.address == account).for_each(|a| a.name = Some(name.clone()));
                    s.names.insert(account, name);
                });
                Ok(())
            }),
            Job::NewIdentity(name, temporary) => self.asked(|| self.chat.create_account(&name, temporary).map_err(why)),
            Job::RemoveIdentity(address) => self.asked(|| self.remove_identity(&address)),
            Job::RemoveDevice(account, device) => self.asked(|| self.chat.remove_device(&account, &device).map_err(why)),
            Job::Rejoin(account) => self.asked(|| self.chat.rejoin(&account).map_err(why)),
            Job::SaveBackup(account, path, passphrase) => self.asked(|| {
                self.chat.save_backup(&account, &path, &passphrase).map_err(why)?;
                self.lock().backed_up = Some(path);
                Ok(())
            }),
            Job::RestoreBackup(path, passphrase) => self.asked(|| self.chat.restore_backup(&path, &passphrase).map_err(why)),
            Job::DeleteEnded => self.asked(|| {
                let ended: Vec<At> = {
                    let s = self.lock();
                    s.talks().into_iter().filter(Talk::over).map(|t| t.at).collect()
                };
                ended.iter().try_for_each(|at| self.delete(at)).map_err(why)
            }),
            Job::Named(address, name) => self.update(&[], |s| drop(s.names.insert(address, name))),
        }
    }
}

fn body(picture: &Picture) -> Body {
    let about = &picture.about;
    let (name, caption) = (about.name.clone(), Some(about.caption.clone()).filter(|c| !c.is_empty()));
    if picture.kind == Sort::Image {
        let image = Some(Size { width: about.width.unwrap_or(0), height: about.height.unwrap_or(0) });
        return Body::Media { kind: "image".into(), name, caption, image, file: None };
    }
    let kind = if about.duration_ms.is_some() { "audio" } else { "file" };
    let file = Some(model::File { bytes: picture.bytes() as u32, duration_ms: about.duration_ms });
    Body::Media { kind: kind.into(), name, caption, image: None, file }
}

/// Makes a picture ready to go.
fn picture(image: NewImage, caption: &str) -> Result<(Picture, Cut)> {
    let small = pieces::shrink(image).map_err(not_possible)?;
    let (name, mime, width, height) = (small.name, small.mime, Some(small.width), Some(small.height));
    let about = About { name, mime, width, height, duration_ms: None, caption: caption.into(), id: new_id() };
    cut(Picture { kind: Sort::Image, about, file: small.data })
}

/// Makes a file ready to go.
fn file(file: NewFile, caption: &str) -> Result<(Picture, Cut)> {
    let (name, mime, duration_ms) = (file.name, file.mime, file.duration_ms);
    let about = About { name, mime, width: None, height: None, duration_ms, caption: caption.into(), id: new_id() };
    let picture = Picture { kind: Sort::File, about, file: file.data };
    if picture.bytes() > pieces::MAX_FILE {
        return Err(not_possible(format!("Logos Chat takes files of up to {} KB", pieces::MAX_FILE >> 10)));
    }
    cut(picture)
}

fn new_id() -> String {
    format!("{:x}", SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos()))
}

fn cut(picture: Picture) -> Result<(Picture, Cut)> {
    let cut = pieces::cut(&picture).ok_or_else(|| not_possible(format!("this {} can't be sent in Logos Chat", picture.called())))?;
    Ok((picture, cut))
}

fn members(s: &State, t: &Talk) -> Vec<Member> {
    let me = t.at.account.as_str();
    let member = |address: &str, role| Member { address: address.into(), name: s.name(address), me: address == me, role, can: vec![] };
    let role = |admin| if admin { Role::Admin } else { Role::Member };
    let mut out = vec![member(me, role(t.group() && t.info().admin))];
    let others: Vec<chat::Member> = if !t.group() {
        t.peer().into_iter().map(|p| chat::Member { address: p.clone(), ..Default::default() }).collect()
    } else if let Some(c) = t.live() {
        c.members.clone()
    } else {
        let shown = t.sessions.iter().flat_map(|c| &c.shots).filter_map(|s| s.sender.clone());
        let wrote = t.sessions.iter().flat_map(|c| &c.messages).filter_map(|m| m.sender.clone()).chain(shown);
        wrote.map(|address| chat::Member { address, ..Default::default() }).collect()
    };
    let runs = t.group() && t.info().admin && s.state_of(t) == ConversationState::Joined;
    for m in others {
        if out.iter().any(|o| o.address == m.address) {
            continue;
        }
        let mut shown = member(&m.address, role(m.admin));
        let changes = s.pending(t).any(|w| match w {
            What::Change(Change::SetRole { address, .. } | Change::Remove { address }) => *address == m.address,
            _ => false,
        });
        if m.pending {
            shown.name = Some(format!("{} (joining, takes about two minutes)", shown.name.unwrap_or_else(|| short(&m.address))));
        } else if runs && !changes {
            shown.can = vec![MemberCan::SetRole, MemberCan::Remove];
        }
        out.push(shown);
    }
    out
}

impl Adapter {
    /// `dir` is where the adapter's own state goes. Returns at once; chat_module is read behind.
    pub fn open(dir: &Path, chat: Arc<dyn Chat>, events: Arc<dyn Events>, waits: Waits) -> Adapter {
        let (file, saved) = File::open(dir);
        let started = saved.preset.is_some() || saved.private.is_some();
        let invitations = saved.invitations.clone();
        let (jobs, todo) = channel();
        let inner = Arc::new(Inner {
            chat,
            events,
            file,
            waits,
            opened: Instant::now(),
            state: Mutex::new(State {
                saved,
                readdressed: false,
                run: new_run(),
                accounts: Vec::new(),
                devices: HashMap::new(),
                read: HashMap::new(),
                delivery: chat::Status::default(),
                offline_since: None,
                offline_long: false,
                reachable: true,
                starting: true,
                sessions: HashMap::new(),
                outbox: Vec::new(),
                resending: HashSet::new(),
                reading: HashSet::new(),
                reacting: Vec::new(),
                revising: Vec::new(),
                begun: HashSet::new(),
                changes: Vec::new(),
                told: Vec::new(),
                invitations,
                let_in: HashMap::new(),
                count: 0,
                names: HashMap::new(),
                left: HashSet::new(),
                claimed: HashSet::new(),
                former: HashSet::new(),
                busy: 0,
                error: None,
                backed_up: None,
                hub_read: None,
            }),
            jobs,
        });
        let weak: Weak<Inner> = Arc::downgrade(&inner);
        std::thread::spawn(move || {
            // Start again what was started here before, unless someone else already has.
            let mut start = started;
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
                    if reachable && start && tried.is_none_or(|t| t.elapsed() >= RESTART_AFTER) {
                        tried = Some(Instant::now());
                        if inner.lock().running() {
                            start = false;
                        } else {
                            match inner.start() {
                                Ok(()) => start = false,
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
        match conversation {
            None => self.job(Job::Sync),
            // A picture brings dozens of these at once.
            Some(c) => {
                if self.inner.lock().reading.insert(c.into()) {
                    self.job(Job::Read(c.into()));
                }
            }
        }
    }

    /// chat_module reported something about this message.
    pub fn message_changed(&self, conversation: &str, id: &str) {
        self.inner.lock().reported(conversation, id);
        self.changed(Some(conversation));
    }

    /// Messages of this conversation disappeared.
    pub fn disappeared(&self, conversation: &str) {
        let (at, former) = {
            let mut s = self.inner.lock();
            let Some(c) = s.sessions.get_mut(conversation) else { return self.changed(Some(conversation)) };
            c.stale = c.first_timed().into_iter().chain(c.stale).min();
            let at = At::of(&c.info);
            (at.clone(), s.former_of(&at))
        };
        // Nothing reads differently than a moment ago, as they were hidden when their time came. But who asked before that
        // has them still.
        self.inner.events.conversations_changed(&at.account);
        former.iter().chain([&at.chat]).for_each(|chat| self.inner.events.changed(&at.account, chat));
        self.changed(Some(conversation));
    }

    /// chat_module gave up on a change to a group, or on an invite.
    pub fn change_failed(&self, conversation: &str, change: &str, address: &str, why: &str) {
        let at = self.inner.lock().sessions.get(conversation).map(|c| At::of(&c.info));
        self.inner.update(&at.iter().collect::<Vec<_>>(), |s| {
            s.changes.retain(|p| p.session != conversation || !changes::is(&p.what, change, address));
            let who = s.name(address).unwrap_or_else(|| short(address));
            let key = format!("unchanged-{}", s.number());
            s.tell(conversation.into(), key, changes::given_up(change, &who, why));
        });
        self.changed(Some(conversation));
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
            s.backed_up = None;
        });
        self.job(job);
    }

    /// `preset` names one of Logos' networks. It doesn't matter while a private one is chosen.
    pub fn start(&self, preset: &str) -> Result<()> {
        self.inner.update(&[], |s| {
            if s.elsewhere() || s.readdressed {
                return Err(not_possible(RESTART_FIRST));
            }
            if s.saved.private.is_none() {
                if !PRESETS.contains(&preset) {
                    return Err(Error::new(Code::Invalid, "no such network"));
                }
                s.saved.preset = Some(preset.into());
                self.inner.file.write(&s.saved);
            }
            Ok(())
        })?;
        self.ask(Job::Start);
        Ok(())
    }

    /// What an invitation to a private network says, before anything is done with it.
    pub fn read_invitation(&self, text: &str) -> Result<Preview> {
        self.preview(community::Invitation::read(text)?)
    }

    pub fn open_invitation(&self, path: &str) -> Result<Preview> {
        self.preview(community::Invitation::open(Path::new(path))?)
    }

    fn preview(&self, invitation: community::Invitation) -> Result<Preview> {
        let known = self.inner.lock().joined(&invitation.id).is_some();
        Ok(invitation.preview(known))
    }

    /// Goes to the private network that the invitation is for. Of one that was joined before, it takes the new addresses.
    pub fn join(&self, text: &str) -> Result<()> {
        let invitation = community::Invitation::read(text)?;
        let id = invitation.id.clone();
        self.go(Some(id), |saved| {
            match saved.joined.iter_mut().find(|n| n.id == invitation.id) {
                Some(known) => *known = invitation,
                None => saved.joined.push(invitation),
            };
        })
    }

    /// Goes to a private network that was joined before, or to Logos' own if `id` is empty.
    pub fn use_network(&self, id: &str) -> Result<()> {
        if !id.is_empty() && self.inner.lock().joined(id).is_none() {
            return Err(not_found("network"));
        }
        self.go(Some(id.to_string()).filter(|id| !id.is_empty()), |_| {})
    }

    /// At once if chat_module doesn't run yet, or else with the next start of Basecamp: it has one network at a time, and keeps its
    /// network node for as long as it runs.
    fn go(&self, private: Option<String>, change: impl FnOnce(&mut Saved)) -> Result<()> {
        let start = self.inner.update(&[], |s| {
            if private.is_some() && s.saved.hide {
                return Err(not_possible(NO_MIX));
            }
            let mut saved = s.saved.clone();
            change(&mut saved);
            saved.private = private;
            let running = s.running().then_some(&s.delivery.private_network);
            let of = |saved: &Saved| saved.joined.iter().find(|n| Some(&n.id) == running).cloned();
            let readdressed = s.readdressed || of(&saved) != of(&s.saved);
            if !self.inner.file.write(&saved) {
                return Err(Error::new(Code::Failed, NOT_SAVED));
            }
            (s.saved, s.readdressed) = (saved, readdressed);
            s.error = None;
            Ok(!s.running() && s.network().is_some())
        })?;
        if start {
            self.ask(Job::Start);
        }
        Ok(())
    }

    /// The invitation to the private network that was chosen, to pass on.
    pub fn invitation(&self) -> Result<String> {
        let s = self.inner.lock();
        let chosen = s.saved.private.as_ref().and_then(|id| s.joined(id));
        chosen.map(community::Invitation::text).ok_or_else(|| not_possible("this is Logos' own network, which needs no invitation"))
    }

    pub fn set_name(&self, account: &str, name: &str) -> Result<()> {
        self.runs()?;
        self.inner.lock().account(account)?;
        self.ask(Job::SetName(account.into(), name.trim().into()));
        Ok(())
    }

    fn runs(&self) -> Result<()> {
        if self.inner.lock().running() {
            Ok(())
        } else {
            Err(not_possible("start the account first"))
        }
    }

    /// Makes another identity. A temporary one ends with chat_module.
    pub fn new_identity(&self, name: &str, temporary: bool) -> Result<()> {
        self.runs()?;
        self.ask(Job::NewIdentity(name.trim().into(), temporary));
        Ok(())
    }

    /// Erases an identity from this computer, with its chats.
    pub fn remove_identity(&self, address: &str) -> Result<()> {
        {
            let s = self.inner.lock();
            s.account(address)?;
            if s.identity(address).is_some_and(|a| a.primary) {
                return Err(not_possible("your first identity can't be removed"));
            }
        }
        self.ask(Job::RemoveIdentity(address.into()));
        Ok(())
    }

    /// Takes another computer off an identity.
    pub fn remove_device(&self, account: &str, device: &str) -> Result<()> {
        {
            let s = self.inner.lock();
            s.account(account)?;
            match s.devices.get(account).into_iter().flatten().find(|d| d.id == device) {
                None => return Err(not_found("computer")),
                Some(d) if d.own => return Err(not_possible("this is the computer you are on")),
                Some(_) => {}
            }
        }
        self.ask(Job::RemoveDevice(account.into(), device.into()));
        Ok(())
    }

    /// Has an identity that another computer took this one off run here again.
    pub fn rejoin(&self, account: &str) -> Result<()> {
        if !self.inner.lock().identity(account).ok_or_else(|| not_found("account"))?.removed {
            return Err(not_possible("this computer isn't removed from this identity"));
        }
        self.ask(Job::Rejoin(account.into()));
        Ok(())
    }

    /// Writes an identity and its chats to a new file, encrypted under the passphrase.
    pub fn save_backup(&self, account: &str, path: &str, passphrase: &str) -> Result<()> {
        if self.inner.lock().identity(account).ok_or_else(|| not_found("account"))?.temporary {
            return Err(not_possible("a throwaway identity can't be backed up"));
        }
        self.ask(Job::SaveBackup(account.into(), path.into(), passphrase.into()));
        Ok(())
    }

    /// Runs the identity in a backup on this computer too.
    pub fn restore_backup(&self, path: &str, passphrase: &str) -> Result<()> {
        self.runs()?;
        self.ask(Job::RestoreBackup(path.into(), passphrase.into()));
        Ok(())
    }

    /// Whether to send through the mix network or not at all. The network node takes it when it is made.
    pub fn hide(&self, on: bool) -> Result<()> {
        self.inner.update(&[], |s| {
            if on && s.saved.private.is_some() {
                return Err(not_possible(NO_MIX_HERE));
            }
            let was = std::mem::replace(&mut s.saved.hide, on);
            if self.inner.file.write(&s.saved) {
                return Ok(());
            }
            // It would be off again after a restart, and nobody would know.
            s.saved.hide = was;
            Err(Error::new(Code::Failed, NOT_SAVED))
        })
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
            icon: include_str!("icon.b64").into(),
            // As `joining::link` writes it.
            group_address: Some("/".into()),
        })
    }

    fn accounts(&self) -> Result<Vec<Account>> {
        Ok(self.inner.lock().accounts())
    }

    fn conversations(&self, account: &str) -> Result<Vec<Conversation>> {
        let s = self.inner.lock();
        s.account(account)?;
        Ok(s.rows(account))
    }

    /// Logos Chat has none.
    fn spaces(&self, account: &str) -> Result<Vec<Space>> {
        self.inner.lock().account(account)?;
        Ok(vec![])
    }

    fn threads(&self, account: &str, conversation: &str) -> Result<Vec<Message>> {
        self.inner.lock().conv(account, conversation).map(|_| vec![])
    }

    fn members(&self, account: &str, conversation: &str) -> Result<Vec<Member>> {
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
        if let Some((picture, _)) = s.outbox.iter().find(|o| o.at == t.at && o.key == key).and_then(|o| o.picture.as_ref()) {
            return Ok(picture.file.clone());
        }
        match t.shots().into_iter().find(|(_, shot)| shot.key == key) {
            Some((_, shot)) => shot.pieces.picture().map(|p| p.file.clone()).ok_or_else(|| not_possible("this hasn't arrived whole")),
            None if s.timeline(&t).iter().any(|r| r.message.key == key) => Err(not_possible("this message has no file")),
            None => Err(not_found("message")),
        }
    }

    fn act(&self, account: &str, conversation: &str, action: Action) -> Result<Option<String>> {
        let (at, found, state, again, can_send, text_only) = {
            let s = self.inner.lock();
            action.meant_for(&s.run)?;
            let t = s.conv(account, conversation)?;
            let key = match &action {
                Action::Send { reply_to, .. } | Action::SendFile { reply_to, .. } => reply_to.as_ref(),
                Action::Retry { key } | Action::Edit { key, .. } | Action::Delete { key } => Some(key),
                Action::React { key, .. } | Action::MarkRead { key } | Action::Thread { key } => Some(key),
                Action::MarkUnread { .. } => None,
            };
            let found =
                key.map(|k| s.timeline(&t).into_iter().map(|r| r.message).find(|m| m.key == *k).ok_or_else(|| not_found("message")));
            let again = match &action {
                Action::Send { request, .. } | Action::SendFile { request, .. } => {
                    s.outbox.iter().find(|o| o.at == t.at && o.request == *request).map(|o| o.key.clone())
                }
                _ => None,
            };
            (t.at.clone(), found.transpose(), s.state_of(&t), again, s.can_send(account), t.text_only())
        };
        if again.is_some() {
            return Ok(again);
        }
        let found = found?;
        let offers = |can: Can| found.as_ref().is_some_and(|m| m.can.contains(&can));
        let writable = || match &state {
            ConversationState::ReadOnly(why) | ConversationState::Ended(why) => Err(not_possible(why.clone())),
            _ => can_send.clone(),
        };
        match action {
            Action::MarkRead { key } => {
                self.inner.update(&[&at], |s| {
                    let Some(t) = s.talk(&at) else { return };
                    let rows = s.timeline(&t);
                    let Some(n) = rows.iter().position(|r| r.message.key == key) else { return };
                    // Each session up to its last message above this one. Times can't be compared across
                    // sessions: the clock may have been set back in between.
                    let mut to: HashMap<String, u64> = HashMap::new();
                    for (session, at) in rows.into_iter().take(n + 1).filter_map(|r| r.mark.filter(|_| !r.read)) {
                        let last = to.entry(session).or_default();
                        *last = at.max(*last);
                    }
                    if s.note_read(&at.account, to) {
                        self.inner.file.write(&s.saved);
                    }
                });
                let begins = {
                    let s = self.inner.lock();
                    s.talk(&at).is_some_and(|t| t.sessions.iter().any(|c| !s.to_begin(c).is_empty()))
                };
                if begins {
                    self.job(Job::Sync);
                }
                Ok(None)
            }
            Action::Send { ref text, ref reply_to, ref request, .. } | Action::SendFile { ref text, ref reply_to, ref request, .. } => {
                writable()?;
                if reply_to.is_some() && !offers(Can::Reply) {
                    return Err(not_possible("that message can't be answered"));
                }
                let (text, reply_to, request) = (text.clone(), reply_to.clone(), request.clone());
                let picture = match action {
                    Action::Send { image: None, .. } if text.is_empty() => return Err(Error::new(Code::Invalid, "nothing to send")),
                    Action::Send { image: Some(_), .. } | Action::SendFile { .. } if text_only => return Err(not_possible(TEXT_ONLY)),
                    Action::Send { image: Some(i), .. } => Some(picture(i, &text)?),
                    Action::SendFile { file: f, .. } => Some(file(f, &text)?),
                    _ => None,
                };
                let (key, new) = self.inner.update(&[&at], |s| {
                    // Looked at again under the same lock as the push, so one request is one message.
                    if let Some(o) = s.outbox.iter().find(|o| o.at == at && o.request == request) {
                        return (o.key.clone(), false);
                    }
                    let queued_ms = now_ms();
                    let key = match &picture {
                        Some((_, cut)) => format!("i-{}", cut.name),
                        None => format!("s-{queued_ms}-{}", s.number()),
                    };
                    s.outbox.push(Outgoing {
                        key: key.clone(),
                        at: at.clone(),
                        text,
                        picture,
                        ask: None,
                        reply_to,
                        request,
                        queued_ms,
                        state: Out::Queued,
                        session: None,
                        unsure: false,
                        id: None,
                        gone: false,
                    });
                    (key, true)
                });
                if new {
                    self.job(Job::Send(at));
                }
                Ok(Some(key))
            }
            Action::Retry { key } => {
                if !found.is_some_and(|m| m.sent == Some(Sent::Failed { retry: true })) {
                    return Err(not_possible("that message did not fail"));
                }
                writable()?;
                // Under one lock with the change, so that pressing twice sends once.
                let job = self.inner.update(&[&at], |s| {
                    let mut rows = s.timeline(&s.talk(&at)?).into_iter();
                    rows.find(|r| r.message.key == key && r.message.sent == Some(Sent::Failed { retry: true }))?;
                    // A picture that is still held goes again in full, without the pieces that are there.
                    let held = s.outbox.iter().any(|o| o.at == at && o.key == key && o.picture.is_some());
                    if let Some((session, ids)) = s.to_resend(&at, &key).filter(|_| !held) {
                        s.resending.extend(ids.iter().map(|id| (session.clone(), id.clone())));
                        return Some(Job::Resend(at.clone(), session, ids));
                    }
                    let o = s.outbox.iter_mut().find(|o| o.at == at && o.key == key)?;
                    o.state = Out::Queued;
                    (o.session, o.unsure) = (None, false);
                    o.queued_ms = now_ms();
                    Some(Job::Send(at.clone()))
                });
                self.job(job.ok_or_else(|| not_possible("that message did not fail"))?);
                Ok(None)
            }
            Action::React { key, emoji, on } => {
                if !offers(Can::React) {
                    return Err(not_possible("nobody can react to that message"));
                }
                writable()?;
                let n = self.inner.update(&[&at], |s| {
                    let n = s.number();
                    s.reacting.push(Reacting { n, at: at.clone(), key, emoji, on });
                    n
                });
                self.job(Job::React(n));
                Ok(None)
            }
            Action::Edit { .. } | Action::Delete { .. } => {
                let (key, text, can) = match action {
                    Action::Edit { key, text } => (key, Some(text), Can::Edit),
                    Action::Delete { key } => (key, None, Can::Delete),
                    _ => return Ok(None),
                };
                if !offers(can) {
                    return Err(not_possible("that message can't be changed"));
                }
                if text.as_ref().is_some_and(String::is_empty) {
                    return Err(Error::new(Code::Invalid, "nothing to send"));
                }
                writable()?;
                let n = self.inner.update(&[&at], |s| {
                    let n = s.number();
                    s.revising.push(Revising { n, at: at.clone(), key, text });
                    n
                });
                self.job(Job::Revise(n));
                Ok(None)
            }
            Action::MarkUnread { .. } | Action::Thread { .. } => Err(not_possible("Logos Chat has no such thing")),
        }
    }

    fn open_chat(&self, account: &str, typed: &str) -> Result<String> {
        self.inner.lock().account(account)?;
        if let Some((inviter, code)) = joining::read(typed) {
            return self.ask_to_join(account, inviter, code);
        }
        let peer = address(typed)?;
        if peer == account {
            return Err(Error::new(Code::Invalid, "that is your own address"));
        }
        let at = At::new(account, &with(&peer));
        let claim = {
            let mut s = self.inner.lock();
            if s.talk(&at).is_some() {
                return Ok(at.chat);
            }
            if !s.claim(&at) {
                return Err(not_possible("This chat is already being started. Try again in a minute."));
            }
            Claim { inner: &self.inner, at }
        };
        self.inner.open(&claim.at, &peer)?;
        self.job(Job::Sync);
        Ok(claim.at.chat.clone())
    }

    fn create_group(&self, account: &str, name: &str) -> Result<String> {
        self.inner.lock().account(account)?;
        let name = name.trim();
        if name.is_empty() {
            return Err(Error::new(Code::Invalid, "a group needs a name"));
        }
        self.inner.lock().can_send(account)?;
        let id = self.inner.chat.create_group(account, name).map_err(failed)?;
        self.inner.update(&[&At::new(account, &id)], |s| {
            let (id, account, name) = (id.clone(), account.into(), Some(name.into()));
            let info = chat::Conversation { id: id.clone(), account, name, group: true, admin: true, ..Default::default() };
            let created_ms = s.stamp();
            s.sessions.entry(id).or_insert_with(|| Session { info, created_ms, ..Session::default() });
        });
        self.job(Job::Sync);
        Ok(id)
    }

    fn invite(&self, account: &str, conversation: &str, addresses: &[String]) -> Result<()> {
        let missing = {
            let s = self.inner.lock();
            let t = s.conv(account, conversation)?;
            if !s.invites(&t).by_address() {
                return Err(not_possible("you can't invite anybody to this chat"));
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
            s.can_send(account)?;
            missing
        };
        if !missing.is_empty() {
            self.inner.chat.add_members(conversation, &missing).map_err(failed)?;
            self.job(Job::Sync);
        }
        Ok(())
    }

    fn invite_link(&self, account: &str, conversation: &str) -> Result<InviteLink> {
        let code = joining::Code::new().map_err(|e| Error::new(Code::Failed, format!("no link could be made: {e}")))?;
        let mut s = self.inner.lock();
        let t = s.conv(account, conversation)?;
        if !s.invites(&t).by_link() {
            return Err(not_possible("you can't invite anybody to this chat"));
        }
        let group = t.info().id.clone();
        let made = Invitation { account: account.into(), group, made_ms: now_ms(), used_by: None, done: false };
        s.invitations.insert(code.name(), made);
        if !self.inner.file.write(s.keep_invitations()) {
            s.invitations.remove(&code.name());
            return Err(Error::new(Code::Failed, "the link can't be saved on this computer, so it wouldn't work later"));
        }
        Ok(InviteLink { link: joining::link(account, &code), note: joining::NOTE.into() })
    }

    fn accept_invite(&self, account: &str, conversation: &str) -> Result<()> {
        self.inner.lock().conv(account, conversation)?;
        Err(not_possible("Logos Chat has no invites to accept: chats are joined by themselves"))
    }

    fn leave(&self, account: &str, conversation: &str) -> Result<()> {
        let at = At::new(account, conversation);
        {
            let s = self.inner.lock();
            let t = s.conv(account, conversation)?;
            if s.pending(&t).any(|w| *w == What::Leave) {
                return Err(not_possible("you're already leaving this group"));
            }
            if t.group() && !t.ended() {
                s.can_send(account)?;
                drop(s);
                self.inner.chat.leave(conversation).map_err(failed)?;
                self.wait_for(&at, What::Leave);
                return Ok(());
            }
        }
        self.inner.delete(&at).map_err(failed)
    }

    fn manage(&self, account: &str, conversation: &str, change: Change) -> Result<()> {
        if let Change::SetDisappearing { after_s } = change {
            let session = {
                let s = self.inner.lock();
                let t = s.conv(account, conversation)?;
                let now = s.conversation(&t).disappearing.filter(|d| d.can_set);
                let now = now.ok_or_else(|| not_possible("messages can't be made to disappear in this chat"))?;
                if now.after_s == after_s {
                    return Ok(());
                }
                s.can_send(account)?;
                t.live().map(|c| c.info.id.clone()).unwrap_or_default()
            };
            self.inner.chat.manage(&session, &change).map_err(failed)?;
            self.changed(Some(&session));
            return Ok(());
        }
        let change = match change {
            Change::Rename { name } => Change::Rename { name: name.trim().into() },
            other => other,
        };
        let what = What::Change(change.clone());
        {
            let s = self.inner.lock();
            let t = s.conv(account, conversation)?;
            let asked = s.pending(&t).any(|w| *w == what);
            let offers = |can| s.conversation(&t).can.contains(&can);
            let offered = match &change {
                Change::Rename { .. } => offers(GroupCan::Rename),
                Change::SetInviters { .. } => offers(GroupCan::SetInviters),
                Change::SetRole { address, .. } | Change::Remove { address } => {
                    let all = members(&s, &t);
                    let can = if matches!(change, Change::Remove { .. }) { MemberCan::Remove } else { MemberCan::SetRole };
                    all.into_iter().find(|m| m.address == *address).ok_or_else(|| not_found("member"))?.can.contains(&can)
                }
                Change::SetDisappearing { .. } => false,
            };
            if asked {
                return Ok(());
            }
            if !offered {
                return Err(not_possible("you can't change that in this group"));
            }
            if change == (Change::Rename { name: String::new() }) {
                return Err(Error::new(Code::Invalid, "a group needs a name"));
            }
            s.can_send(account)?;
            if changes::shows(&what, t.info(), &t.sessions[0].members) {
                return Ok(());
            }
        }
        self.inner.chat.manage(conversation, &change).map_err(failed)?;
        self.wait_for(&At::new(account, conversation), what);
        Ok(())
    }
}

impl Adapter {
    /// Sends whoever made a link its code, for their app to let us into the group. Answers the chat with them.
    fn ask_to_join(&self, account: &str, inviter: &str, code: joining::Code) -> Result<String> {
        if address(inviter)? == account {
            return Err(Error::new(Code::Invalid, "that is your own link, for others to join with"));
        }
        self.inner.lock().can_send(account)?;
        let chat = self.open_chat(account, inviter)?;
        let at = At::new(account, &chat);
        self.inner.update(&[&at], |s| {
            let key = asking(&code.name());
            s.outbox.retain(|o| o.key != key);
            s.outbox.push(Outgoing {
                key,
                at: at.clone(),
                text: String::new(),
                picture: None,
                ask: Some(code),
                reply_to: None,
                request: String::new(),
                queued_ms: now_ms(),
                state: Out::Queued,
                session: None,
                unsure: false,
                id: None,
                gone: false,
            });
        });
        self.job(Job::Send(at));
        Ok(chat)
    }

    /// Follows a change to a group until it shows.
    fn wait_for(&self, at: &At, what: What) {
        self.inner.update(&[at], |s| {
            s.changes.push(Pending { session: at.chat.clone(), what, asked: Instant::now() });
        });
        self.changed(Some(&at.chat));
    }
}
