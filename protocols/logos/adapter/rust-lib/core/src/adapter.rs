use crate::chat::{self, Chat, Fail};
use crate::saved::{now_ms, File, Saved};
use hurdling_cats_interface::contract::*;
use hurdling_cats_interface::{Body, Message, Older, Sender, Sent, Window};
use serde::Serialize;
use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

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
const SECURITY: &str = "End-to-end encrypted";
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
    /// Whether chat_module has been started, by us or by the stock Chat app.
    pub running: bool,
    pub connection: AccountState,
    pub busy: bool,
    /// Why the last thing asked for did not work.
    pub error: Option<String>,
}

#[derive(Clone, Default)]
struct Conv {
    info: chat::Conversation,
    messages: Vec<chat::Message>,
    members: Vec<chat::Member>,
    /// chat_module has listed it. Until then, its absence from the list means nothing.
    listed: bool,
    loaded: bool,
    created_ms: u64,
    /// When we started this chat with somebody.
    opened: Option<Instant>,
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
    request: String,
    queued_ms: u64,
    state: Out,
    /// chat_module has been asked to send it.
    asked: bool,
    /// It didn't answer, so the message may or may not have gone.
    unsure: bool,
    /// chat_module's id for it, once found in its history.
    id: Option<String>,
}

struct State {
    saved: Saved,
    address: Option<String>,
    delivery: chat::Status,
    offline_since: Option<Instant>,
    /// Offline for longer than it takes to find others.
    offline_long: bool,
    reachable: bool,
    convs: HashMap<String, Conv>,
    /// Left since chat_module was last asked for its list, which may still have them.
    left: HashSet<String>,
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
    /// Held while a direct chat is looked for and made, so two askers get one.
    opening: Mutex<()>,
}

pub struct Adapter {
    inner: Arc<Inner>,
    jobs: std::sync::mpsc::Sender<Job>,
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

/// A key per message, in `messages`' order. chat_module gives received messages no id, so sender,
/// time and text name them, and a count tells apart two that agree on all three.
fn keys(messages: &[chat::Message], outbox: &HashMap<&str, &str>) -> Vec<String> {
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

    fn conv(&self, account: &str, id: &str) -> Result<&Conv> {
        self.account(account)?;
        self.convs.get(id).ok_or_else(|| not_found("conversation"))
    }

    fn name(&self, address: &str) -> Option<String> {
        self.names.get(address).filter(|n| !n.is_empty()).cloned()
    }

    fn sender(&self, address: &str) -> Sender {
        let me = self.address.as_deref() == Some(address);
        Sender { address: address.into(), name: self.name(address), me }
    }

    fn title(&self, c: &chat::Conversation) -> String {
        if let Some(n) = c.nickname.clone().filter(|n| !n.is_empty()) {
            return n;
        }
        match (&c.peer, c.group) {
            (_, true) => c.name.clone(),
            (Some(peer), _) => self.name(peer),
            (None, _) => None,
        }
        .unwrap_or_default()
    }

    fn state_of(&self, c: &chat::Conversation) -> ConversationState {
        if c.history_only {
            let next = if c.group { "Ask a member to invite you again." } else { "To go on, start a new chat." };
            ConversationState::Ended(format!("Logos Chat restarted, which ends its chats. {next}"))
        } else {
            ConversationState::Joined
        }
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

    /// The conversation as shown: chat_module's history, then what it has not recorded.
    fn timeline(&self, c: &Conv) -> Vec<Message> {
        let mine: Vec<&Outgoing> = self.outbox.iter().filter(|o| o.conversation == c.info.id).collect();
        let by_id = mine.iter().filter_map(|o| Some((o.id.as_deref()?, o.key.as_str()))).collect();
        let mut all: Vec<Message> = keys(&c.messages, &by_id).into_iter().zip(&c.messages).map(|(k, m)| self.message(k, m)).collect();
        let known: HashSet<String> = all.iter().map(|m| m.key.clone()).collect();
        for o in mine.iter().filter(|o| !known.contains(&o.key)) {
            let unrecorded = chat::Message { from_self: true, content: o.text.clone(), timestamp_ms: o.queued_ms, ..Default::default() };
            let mut m = self.message(o.key.clone(), &unrecorded);
            m.sent = Some(match o.state {
                Out::Queued => Sent::Queued,
                Out::Handed => Sent::HandedOff,
                Out::Failed { retry } => Sent::Failed { retry },
            });
            all.push(m);
        }
        all
    }

    fn unread(&self, c: &Conv) -> u32 {
        let read = self.saved.read.get(&c.info.id).copied().unwrap_or(self.saved.since);
        c.messages.iter().filter(|m| !m.from_self && m.timestamp_ms > read).count() as u32
    }

    fn conversation(&self, c: &Conv) -> Conversation {
        let timeline = self.timeline(c);
        let preview = timeline.last().and_then(|m| match &m.body {
            Body::Text { plain, .. } => Some(plain.lines().next().unwrap_or_default().chars().take(160).collect()),
            _ => None,
        });
        // chat_module names whoever started a chat only with their first message, which it can lose.
        let lost = timeline.is_empty() && !c.info.group && !c.info.history_only && c.info.peer.is_none();
        let preview = preview.or_else(|| lost.then(|| "Somebody started this chat, but nothing arrived yet".into()));
        let newest = timeline.last().map_or(0, |m| m.timestamp_ms);
        let mut activity_ms = newest.max(c.info.last_activity_ms);
        if activity_ms == 0 && !c.info.history_only {
            activity_ms = c.created_ms;
        }
        Conversation {
            id: c.info.id.clone(),
            name: self.title(&c.info),
            peer: c.info.peer.clone().filter(|_| !c.info.group),
            kind: if c.info.group { Kind::Group } else { Kind::Direct },
            state: self.state_of(&c.info),
            security: SECURITY.into(),
            unread: self.unread(c),
            mentions: if c.info.group { 0 } else { self.unread(c) },
            unread_threads: 0,
            marked_unread: false,
            activity_ms,
            preview,
            invites: if c.info.group && !c.info.history_only { Invites::Addresses } else { Invites::None },
        }
    }

    fn rows(&self) -> Vec<Conversation> {
        let mut rows: Vec<Conversation> = self.convs.values().map(|c| self.conversation(c)).collect();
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
            })
            .collect()
    }

    fn settings(&self) -> Settings {
        Settings {
            address: self.address.clone(),
            name: self.address.as_deref().and_then(|a| self.name(a)),
            in_hub: self.hub_read.is_some_and(|at| at.elapsed() < HUB_READS),
            ended: self.convs.values().filter(|c| c.info.history_only).count() as u32,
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
    fn bind(&mut self, conversation: &str, fresh: bool) {
        let Some(c) = self.convs.get(conversation) else { return };
        let mut taken: HashSet<String> = self.outbox.iter().filter_map(|o| o.id.clone()).collect();
        for o in &mut self.outbox {
            if o.conversation != conversation || o.id.is_some() || !o.asked || !o.unsure && matches!(o.state, Out::Failed { .. }) {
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
            let windows: Vec<(Vec<Message>, Vec<Sender>)> =
                touched.iter().map(|id| s.convs.get(*id).map(|c| (s.timeline(c), members(s, c))).unwrap_or_default()).collect();
            (s.accounts(), s.rows(), s.settings(), windows)
        };
        let mut s = self.lock();
        let before = see(&s);
        let out = change(&mut s);
        let after = see(&s);
        let account = s.address.clone().unwrap_or_default();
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
            }
        }
        if before.2 != after.2 {
            self.events.settings_changed();
        }
        out
    }

    /// Reads chat_module. `force` names a conversation to read whatever its counts say.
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
                    all || force == Some(c.id.as_str())
                        || s.convs.get(&c.id).is_none_or(|have| {
                            !have.loaded
                                || (have.info.message_count, have.info.last_activity_ms, have.info.history_only)
                                    != (c.message_count, c.last_activity_ms, c.history_only)
                        })
                })
                .cloned()
                .collect()
        };
        let mut read = HashMap::new();
        for c in stale {
            if let Ok(messages) = self.chat.messages(&c.id) {
                read.insert(c.id, messages);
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
        addresses.insert(address.clone());
        addresses.retain(|a| self.lock().name(a).is_none());
        let names: Vec<(String, String)> =
            addresses.into_iter().filter_map(|a| Some((self.chat.display_name(&a).ok()?, a)).map(|(n, a)| (a, n))).collect();

        let mut touched: HashSet<String> = read.keys().chain(rosters.keys()).cloned().collect();
        touched.extend(list.iter().map(|c| c.id.clone()));
        let touched: Vec<&str> = touched.iter().map(String::as_str).collect();
        self.update(&touched, |s| {
            s.address = Some(address);
            s.names.extend(names);
            list.retain(|c| !s.left.contains(&c.id));
            let listed: HashSet<&str> = list.iter().map(|c| c.id.as_str()).collect();
            s.convs.retain(|id, c| !c.listed || listed.contains(id.as_str()));
            s.outbox.retain(|o| s.convs.contains_key(&o.conversation));
            let now = now_ms();
            for c in &list {
                let have = s.convs.entry(c.id.clone()).or_insert_with(|| Conv { created_ms: now, ..Conv::default() });
                have.listed = true;
                // Counts are kept only with the messages they belong to, so a failed read is tried again.
                let fresh = read.contains_key(&c.id);
                match read.remove(&c.id) {
                    Some(messages) => {
                        have.messages = messages;
                        have.info = c.clone();
                        have.loaded = true;
                    }
                    None => {
                        let (n, at) = (have.info.message_count, have.info.last_activity_ms);
                        have.info = c.clone();
                        (have.info.message_count, have.info.last_activity_ms) = (n, at);
                    }
                }
                if let Some(members) = rosters.remove(&c.id) {
                    have.members = members;
                }
                s.bind(&c.id, fresh);
            }
        });
    }

    fn start(&self, preset: &str) -> std::result::Result<(), String> {
        self.chat.init(preset).map_err(why)
    }

    fn delete(&self, conversation: &str) -> chat::Result<()> {
        self.chat.delete(conversation)?;
        self.update(&[conversation], |s| {
            s.convs.remove(conversation);
            s.left.insert(conversation.into());
            s.outbox.retain(|o| o.conversation != conversation);
            if s.saved.read.remove(conversation).is_some() {
                self.file.write(&s.saved);
            }
        });
        Ok(())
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

    fn send(&self, key: &str) {
        let opened = {
            let s = self.lock();
            s.outbox.iter().find(|o| o.key == key).and_then(|o| s.convs.get(&o.conversation)?.opened)
        };
        // Here and not in a thread of its own, so that messages keep their order.
        if let Some(opened) = opened {
            std::thread::sleep(self.waits.first_message.saturating_sub(opened.elapsed()));
        }
        let Some((conversation, text)) = ({
            let mut s = self.lock();
            s.outbox.iter_mut().find(|o| o.key == key && o.state == Out::Queued).map(|o| {
                o.asked = true;
                (o.conversation.clone(), o.text.clone())
            })
        }) else {
            return;
        };
        let result = self.chat.send(&conversation, &text);
        self.update(&[&conversation], |s| {
            let gone = s.convs.get(&conversation).is_none_or(|c| c.info.history_only);
            let Some(o) = s.outbox.iter_mut().find(|o| o.key == key) else { return };
            match result {
                Ok(()) => o.state = Out::Handed,
                Err(Fail::Refused(_)) => o.state = Out::Failed { retry: !gone },
                // Its history will say.
                Err(Fail::Unreachable) => o.unsure = true,
            }
        });
        self.sync(Some(&conversation), false);
    }

    fn run(&self, job: Job) {
        match job {
            Job::Sync => self.sync(None, false),
            Job::Read(id) => self.sync(Some(&id), false),
            Job::Send(key) => self.send(&key),
            Job::Start(preset) => self.asked(|| self.start(&preset)),
            Job::SetName(name) => self.asked(|| {
                self.chat.set_display_name(&name).map_err(why)?;
                self.update(&[], |s| s.address.clone().map(|me| s.names.insert(me, name)));
                Ok(())
            }),
            Job::DeleteEnded => self.asked(|| {
                let ended: Vec<String> = {
                    let s = self.lock();
                    s.convs.values().filter(|c| c.info.history_only).map(|c| c.info.id.clone()).collect()
                };
                ended.iter().try_for_each(|id| self.delete(id)).map_err(why)
            }),
            Job::Named(address, name) => self.update(&[], |s| drop(s.names.insert(address, name))),
        }
    }
}

fn members(s: &State, c: &Conv) -> Vec<Sender> {
    let me = s.address.clone().unwrap_or_default();
    let mut out = vec![s.sender(&me)];
    let others: Vec<(String, bool)> = if !c.info.group {
        c.info.peer.iter().map(|p| (p.clone(), false)).collect()
    } else if c.info.history_only {
        c.messages.iter().filter_map(|m| Some((m.sender.clone()?, false))).collect()
    } else {
        c.members.iter().map(|m| (m.address.clone(), m.pending)).collect()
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
        let inner = Arc::new(Inner {
            chat,
            events,
            file,
            waits,
            state: Mutex::new(State {
                saved,
                address: None,
                delivery: chat::Status::default(),
                offline_since: None,
                offline_long: false,
                reachable: true,
                convs: HashMap::new(),
                outbox: Vec::new(),
                names: HashMap::new(),
                left: HashSet::new(),
                busy: 0,
                error: None,
                hub_read: None,
            }),
            opening: Mutex::new(()),
        });
        let (jobs, todo) = channel();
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
        Adapter { inner, jobs }
    }

    fn job(&self, job: Job) {
        let _ = self.jobs.send(job);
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
        Ok(members(&s, s.conv(account, conversation)?))
    }

    fn window(&self, account: &str, conversation: &str, before: Option<&str>, limit: u32) -> Result<Window> {
        let s = self.inner.lock();
        let c = s.conv(account, conversation)?;
        let mut all = s.timeline(c);
        let gone = c.info.message_count > c.messages.len() as u64;
        if let Some(before) = before {
            let at = all.iter().position(|m| m.key == before).ok_or_else(|| not_found("message"))?;
            all.truncate(at);
        }
        let from = all.len().saturating_sub(limit.min(MAX_WINDOW) as usize);
        let older = match () {
            _ if from > 0 => Older::More,
            _ if gone => Older::Gone,
            _ => Older::Start,
        };
        let messages = all.split_off(from);
        let read = s.saved.read.get(conversation).copied().unwrap_or(s.saved.since);
        let read_to = messages.iter().rev().find(|m| m.timestamp_ms <= read).map(|m| m.key.clone());
        Ok(Window { messages, older, read_to })
    }

    fn act(&self, account: &str, conversation: &str, action: Action) -> Result<Option<String>> {
        let (found, state, again, can_send) = {
            let s = self.inner.lock();
            let c = s.conv(account, conversation)?;
            let key = match &action {
                Action::Send { reply_to, .. } => reply_to.as_ref(),
                Action::Retry { key } | Action::Edit { key, .. } | Action::Delete { key } => Some(key),
                Action::React { key, .. } | Action::MarkRead { key } | Action::Thread { key } => Some(key),
                Action::MarkUnread { .. } => None,
            };
            let found = key.map(|k| s.timeline(c).into_iter().find(|m| m.key == *k).ok_or_else(|| not_found("message")));
            let again = match &action {
                Action::Send { request, .. } => {
                    s.outbox.iter().find(|o| o.conversation == conversation && o.request == *request).map(|o| o.key.clone())
                }
                _ => None,
            };
            (found.transpose(), s.state_of(&c.info), again, s.can_send())
        };
        if again.is_some() {
            return Ok(again);
        }
        let found = found?;
        let writable = || match &state {
            ConversationState::ReadOnly(why) | ConversationState::Ended(why) => Err(not_possible(why.clone())),
            _ => can_send.clone(),
        };
        match action {
            Action::MarkRead { .. } => {
                let at = found.map_or(0, |m| m.timestamp_ms);
                self.inner.update(&[conversation], |s| {
                    let since = s.saved.since;
                    if at > s.saved.read.get(conversation).copied().unwrap_or(since) {
                        s.saved.read.insert(conversation.into(), at);
                        self.inner.file.write(&s.saved);
                    }
                });
                Ok(None)
            }
            Action::Send { text, reply_to, request } => {
                writable()?;
                if reply_to.is_some() {
                    return Err(not_possible("Logos Chat has no replies"));
                }
                if text.is_empty() {
                    return Err(Error::new(Code::Invalid, "nothing to send"));
                }
                let (key, new) = self.inner.update(&[conversation], |s| {
                    // Looked at again under the same lock as the push, so one request is one message.
                    if let Some(o) = s.outbox.iter().find(|o| o.conversation == conversation && o.request == request) {
                        return (o.key.clone(), false);
                    }
                    let queued_ms = now_ms();
                    let key = format!("s-{queued_ms}-{}", s.outbox.len());
                    s.outbox.push(Outgoing {
                        key: key.clone(),
                        conversation: conversation.into(),
                        text,
                        request,
                        queued_ms,
                        state: Out::Queued,
                        asked: false,
                        unsure: false,
                        id: None,
                    });
                    (key, true)
                });
                if new {
                    self.job(Job::Send(key.clone()));
                }
                Ok(Some(key))
            }
            Action::Retry { key } => {
                writable()?;
                let queued = self.inner.update(&[conversation], |s| {
                    let o = s.outbox.iter_mut().find(|o| o.key == key && o.state == Out::Failed { retry: true });
                    o.map(|o| {
                        o.state = Out::Queued;
                        (o.asked, o.unsure) = (false, false);
                        o.queued_ms = now_ms();
                    })
                });
                queued.ok_or_else(|| not_possible("that message did not fail"))?;
                self.job(Job::Send(key));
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
        let _one = self.inner.opening.lock().unwrap_or_else(|e| e.into_inner());
        {
            let s = self.inner.lock();
            let open = s.convs.values().filter(|c| !c.info.group && !c.info.history_only);
            // The newest: an older one may lead to an installation of theirs that is gone.
            let newest = open.filter(|c| c.info.peer.as_deref() == Some(&peer)).max_by_key(|c| (c.created_ms, c.info.last_activity_ms));
            if let Some(c) = newest {
                return Ok(c.info.id.clone());
            }
            s.can_send()?;
        }
        let id = self.inner.chat.create_direct(&peer).map_err(failed)?;
        self.inner.update(&[&id], |s| {
            let info = chat::Conversation { id: id.clone(), peer: Some(peer), ..Default::default() };
            let c = s.convs.entry(id.clone()).or_insert_with(|| Conv { info, created_ms: now_ms(), ..Conv::default() });
            c.opened = Some(Instant::now());
        });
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
            s.convs.entry(id.clone()).or_insert_with(|| Conv { info, created_ms: now_ms(), ..Conv::default() });
        });
        self.job(Job::Sync);
        Ok(id)
    }

    fn invite(&self, account: &str, conversation: &str, addresses: &[String]) -> Result<()> {
        let missing = {
            let s = self.inner.lock();
            let c = s.conv(account, conversation)?;
            if s.conversation(c).invites != Invites::Addresses {
                return Err(not_possible("nobody can be invited to this chat"));
            }
            let mut missing = Vec::new();
            for typed in addresses {
                let peer = address(typed).map_err(|e| Error::new(e.code, format!("{typed} can't be invited: {e}")))?;
                if peer == account {
                    return Err(Error::new(Code::Invalid, format!("{typed} can't be invited: that is your own address")));
                }
                // Those who are still joining are among the members too.
                if !c.members.iter().any(|m| m.address == peer) {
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
