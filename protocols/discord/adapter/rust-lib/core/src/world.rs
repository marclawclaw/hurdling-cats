//! What the adapter holds of Discord, all in memory, and the contract's answers from it.
//!
//! A thread's id is that of the message it was started from, or for a forum post, of its first message. So a
//! thread that doesn't exist yet can already be named, and a conversation's id is always a Discord id.

use crate::saved::{Saved, now_ms};
use crate::translate::{self, Names, first_line, preview};
use crate::wire::{Channel, Emoji, Guild, Id, Member, Message, Reaction, ReadState, Relationship, User};
use hurdling_cats_interface::contract::*;
use hurdling_cats_interface::{self as model, Body, Can, Older, Quote, Sender, Sent, Window};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use twilight_model::{channel::ChannelType, guild::Permissions, id::Id as TwilightId};
use twilight_util::permission_calculator::PermissionCalculator;

/// For how many posts of a forum a person's account fetches the first message, and how many unknown threads of a
/// page it asks about. Every one is a request.
const FIRST_MESSAGES: usize = 30;
const LOOKED_UP: usize = 5;

/// What one page of history holds.
pub const PAGE: usize = 100;
/// Unread messages are fetched to be counted, up to about this many.
const COUNTED: usize = 300;
/// A conversation that grows past the first is cut to the second; the rest can be fetched again.
const HELD: (usize, usize) = (3000, 1000);
pub const MAX_TEXT: usize = 2000;
const SECURITY: &str = "Not end-to-end encrypted: Discord can read it";
const NO_WRITING: &str = "This account isn't allowed to write here. Someone who manages the server can change that.";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Change {
    Accounts,
    /// What is kept on disk.
    Saved,
    List,
    Conversation(Id),
}

pub struct World {
    pub me: User,
    pub state: AccountState,
    pub saved: Saved,
    /// The account is a person's. Discord keeps what they have read, and this fetches only what they look at.
    pub person: bool,
    /// What a person has read, by channel or thread: the last message, and how many since were for them.
    cloud: HashMap<Id, (Id, u32)>,
    friends: HashSet<Id>,
    /// Threads that a person's account has asked about.
    looked_up: HashSet<Id>,
    guilds: BTreeMap<Id, Server>,
    /// Every channel, category, thread and direct chat known.
    channels: HashMap<Id, Channel>,
    /// The threads among them, by the channel they are in.
    threads: HashMap<Id, BTreeSet<Id>>,
    timelines: HashMap<Id, Timeline>,
    people: HashMap<Id, User>,
    nicks: HashMap<(Id, Id), String>,
    /// Ours that Discord hasn't confirmed.
    outbox: Vec<Outgoing>,
    /// The key each message sent from here has had since before it had an id.
    keys: HashMap<Id, String>,
    /// By conversation and request, the key that `Send` answered.
    requests: HashMap<(Id, String), String>,
    sends: u64,
    /// Our reactions, already shown, that Discord has yet to tell of: the message, the emoji, and whether it is added.
    echoes: Vec<(Id, Emoji, bool)>,
    /// Counts new gateway sessions. What was fetched in an older one may have missed something.
    pub era: u64,
    pub changes: BTreeSet<Change>,
}

struct Server {
    name: String,
    owner: Id,
    roles: HashMap<Id, (String, Permissions)>,
    my_roles: Vec<Id>,
    joined: Id,
    /// When the account's timeout here ends.
    timeout_ms: u64,
    available: bool,
}

/// The newest messages of a conversation, without gaps. A forum's are the first messages of its posts.
#[derive(Default)]
struct Timeline {
    held: BTreeMap<Id, Message>,
    /// The era in which the newest page was fetched.
    fetched: Option<u64>,
    /// Nothing older is left to fetch.
    complete: bool,
    /// Discord won't show the account what is older.
    hidden: bool,
    /// Why Discord refused what was last asked for. What is older may exist all the same.
    refused: Option<String>,
    loading: bool,
    /// What is held turned out to be old during a fetch, so that its answer may be too.
    outdated: bool,
    /// Messages that something happened to during a fetch, whose answer may be from before it.
    touched: HashSet<Id>,
    /// Messages that arrived during a fetch.
    arrived: HashSet<Id>,
    /// Where a forum's list of archived posts goes on.
    archive: Option<String>,
    /// Posts whose first message has been asked for.
    asked: HashSet<Id>,
}

impl Timeline {
    /// Has it fetched again when it is next looked at.
    fn expire(&mut self) {
        self.fetched = None;
        self.outdated = true;
    }
}

#[derive(Clone)]
pub struct Outgoing {
    pub key: String,
    pub conversation: Id,
    pub text: String,
    pub reply_to: Option<Id>,
    pub nonce: String,
    queued_ms: u64,
    state: Sent,
}

/// A conversation, or a thread that could be started.
#[derive(Clone, Copy)]
pub struct Place {
    pub id: Id,
    /// The channel a thread is in.
    pub parent: Option<Id>,
    pub exists: bool,
}

#[derive(Clone, Copy, Default)]
struct Rights {
    view: bool,
    write: bool,
    start_threads: bool,
    react: bool,
    history: bool,
    delete: bool,
}

/// Something to tell Discord. If it fails, `message` is read again to show what is true.
pub struct Order {
    pub method: &'static str,
    pub path: String,
    pub body: Option<Value>,
    pub place: Id,
    pub message: Id,
}

pub enum Job {
    Send(Id),
    Order(Order),
    /// A person read a channel up to this message.
    Read(Id, Id),
}

/// What the next fetch for a conversation should ask for.
pub enum Fetch {
    Messages { before: Option<Id> },
    Posts { before: Option<String> },
}

enum Row<'a> {
    Held(&'a Message),
    /// A thread whose first message isn't held, or which has none.
    Thread(&'a Channel),
    Out(&'a Outgoing),
}

fn ms(time: Option<&str>) -> Option<u64> {
    twilight_model::util::Timestamp::parse(time?).ok().map(|t| t.as_micros() as u64 / 1000)
}

fn not_found(what: &str) -> Error {
    Error::new(Code::NotFound, format!("no such {what}"))
}

pub fn not_possible(why: impl Into<String>) -> Error {
    Error::new(Code::NotPossible, why)
}

struct In<'a>(&'a World, Option<Id>);

impl Names for In<'_> {
    fn user(&self, id: Id) -> Option<String> {
        let nick = self.1.and_then(|g| self.0.nicks.get(&(g, id)));
        nick.cloned().or_else(|| self.0.people.get(&id).map(|u| u.global_name.clone().unwrap_or_else(|| u.handle())))
    }

    fn channel(&self, id: Id) -> Option<String> {
        self.0.channels.get(&id).filter(|c| !c.is_obscured()).map(|c| c.name.clone())
    }

    fn role(&self, id: Id) -> Option<String> {
        Some(self.0.guilds.get(&self.1?)?.roles.get(&id)?.0.clone())
    }
}

impl World {
    pub fn new(me: User, saved: Saved, person: bool) -> World {
        let people = HashMap::from([(me.id, me.clone())]);
        World {
            me,
            state: AccountState::Connecting,
            saved,
            person,
            cloud: HashMap::new(),
            friends: HashSet::new(),
            looked_up: HashSet::new(),
            guilds: BTreeMap::new(),
            channels: HashMap::new(),
            threads: HashMap::new(),
            timelines: HashMap::new(),
            people,
            nicks: HashMap::new(),
            outbox: Vec::new(),
            keys: HashMap::new(),
            requests: HashMap::new(),
            sends: 0,
            echoes: Vec::new(),
            era: 0,
            changes: BTreeSet::new(),
        }
    }

    // --- what happened ---

    pub fn set_state(&mut self, state: AccountState) {
        if self.state != state {
            self.state = state;
            self.changes.insert(Change::Accounts);
        }
    }

    pub fn set_me(&mut self, me: User) {
        self.people.insert(me.id, me.clone());
        if self.me != me {
            self.me = me;
            self.changes.insert(Change::Accounts);
        }
    }

    /// A new gateway session: whatever happened since the last one was missed.
    pub fn new_session(&mut self, guilds: &[Id]) {
        self.era += 1;
        self.echoes.clear();
        if self.person {
            // What is on show is fetched again when it is next asked for, which this brings about.
            self.changes.extend(self.timelines.keys().map(|id| Change::Conversation(*id)));
        }
        let gone: Vec<Id> = self.guilds.keys().filter(|g| !guilds.contains(g)).copied().collect();
        gone.into_iter().for_each(|g| self.guild_gone(g, false));
    }

    /// All of a person's direct chats and groups.
    pub fn chats(&mut self, all: Vec<Channel>) {
        let gone: Vec<Id> = self.channels.values().filter(|c| c.is_dm() && !all.iter().any(|a| a.id == c.id)).map(|c| c.id).collect();
        gone.into_iter().for_each(|c| self.forget(c));
        all.into_iter().for_each(|c| self.put(c));
        self.changes.insert(Change::List);
    }

    pub fn has_read(&mut self, all: Vec<ReadState>) {
        let channels = all.into_iter().filter(|r| r.read_state_type == 0);
        self.cloud = channels.map(|r| (r.id, (r.last_message_id, r.mention_count))).collect();
        self.changes.insert(Change::List);
    }

    /// A person read a channel, or marked it unread, in another of their apps. Also comes for what is read here.
    /// What was read here may be told late, when more has been read since. Only by hand does it go back.
    pub fn read_elsewhere(&mut self, channel: Id, message: Id, mentions: Option<u32>, by_hand: bool) {
        if self.person && (by_hand || message > self.read_to(channel)) {
            let mentions = mentions.unwrap_or_else(|| self.for_me_since(channel, message));
            self.cloud.insert(channel, (message, mentions));
            self.news(channel);
        }
    }

    /// How many of the messages held after this one are for the account.
    fn for_me_since(&self, channel: Id, read: Id) -> u32 {
        let (Some(c), Some(t)) = (self.channels.get(&channel), self.timelines.get(&channel)) else { return 0 };
        let later = t.held.range(Id(read.0.saturating_add(1))..);
        later.filter(|(_, m)| m.author.id != self.me.id && !m.deleted && self.is_for_me(c, m)).count() as u32
    }

    /// Keeps count for a person of a message that was just told. `new` if it wasn't held yet.
    fn counted(&mut self, m: &Message, new: bool) {
        let read = self.read_to(m.channel_id);
        if !self.person || m.id <= read {
            return;
        }
        let mentions = self.cloud.get(&m.channel_id).map_or(0, |r| r.1);
        let for_me = self.channels.get(&m.channel_id).is_some_and(|c| self.is_for_me(c, m));
        let now = if m.author.id == self.me.id {
            // Who writes has read what is above.
            (m.id, 0)
        } else if new {
            (read, mentions + u32::from(for_me))
        } else {
            // It came with a page before it was told, and may have been counted since.
            (read, mentions.max(self.for_me_since(m.channel_id, read)))
        };
        self.cloud.insert(m.channel_id, now);
    }

    /// There is something new in a channel whose messages don't come by themselves.
    pub fn something_new(&mut self, id: Id, last: Id) {
        let Some(c) = self.channels.get_mut(&id).filter(|c| c.last_message_id < Some(last)) else { return };
        c.last_message_id = Some(last);
        if let Some(t) = self.timelines.get_mut(&id) {
            t.expire();
        }
        self.news(id);
    }

    /// All the people a person has to do with.
    pub fn relationships(&mut self, all: Vec<Relationship>) {
        self.friends.clear();
        all.into_iter().for_each(|r| self.relationship(r));
    }

    pub fn relationship(&mut self, r: Relationship) {
        if let Some(u) = r.user {
            self.people.insert(u.id, u);
        }
        if r.kind == 1 {
            self.friends.insert(r.id);
        } else {
            self.no_friend(r.id);
        }
    }

    pub fn no_friend(&mut self, id: Id) {
        self.friends.remove(&id);
    }

    /// Whether what is told of a server says which roles the account has there.
    pub fn is_in(&self, g: &Guild) -> bool {
        g.members.iter().any(|m| m.user.as_ref().is_some_and(|u| u.id == self.me.id))
    }

    /// A direct chat or group, which can be left.
    pub fn is_chat(&self, id: Id) -> bool {
        self.saved.dms.contains(&id) || self.person && self.channels.get(&id).is_some_and(Channel::is_dm)
    }

    pub fn guild_of(&self, conversation: &str) -> Option<Id> {
        self.channels.get(&Id::parse(conversation)?)?.guild_id
    }

    pub fn guild(&mut self, g: Guild) {
        let me = self.me.id;
        let member = g.members.iter().find(|m| m.user.as_ref().is_some_and(|u| u.id == me));
        let server = Server {
            name: g.name,
            owner: g.owner_id,
            roles: g.roles.into_iter().map(|r| (r.id, (r.name, r.permissions))).collect(),
            my_roles: member.map(|m| m.roles.clone()).unwrap_or_default(),
            joined: ms(g.joined_at.as_deref()).map_or(Id(0), Id::at),
            timeout_ms: member.and_then(|m| ms(m.communication_disabled_until.as_deref())).unwrap_or_default(),
            available: true,
        };
        if let Some(m) = member.cloned() {
            self.met(Some(g.id), &self.me.clone(), Some(&m));
        }
        self.guilds.insert(g.id, server);
        // Archived threads found earlier aren't in this list, and stay.
        self.channels.retain(|_, c| c.guild_id != Some(g.id) || c.is_thread());
        for c in g.channels.into_iter().chain(g.threads) {
            self.put(Channel { guild_id: Some(g.id), ..c });
        }
        self.changes.insert(Change::List);
    }

    pub fn guild_changed(&mut self, g: Guild) {
        if let Some(s) = self.guilds.get_mut(&g.id) {
            (s.name, s.owner) = (g.name, g.owner_id);
            s.roles = g.roles.into_iter().map(|r| (r.id, (r.name, r.permissions))).collect();
            self.changes.insert(Change::List);
        }
    }

    pub fn guild_gone(&mut self, id: Id, outage: bool) {
        if let Some(s) = self.guilds.get_mut(&id).filter(|_| outage) {
            s.available = false;
        } else {
            self.guilds.remove(&id);
            let gone: Vec<Id> = self.channels.values().filter(|c| c.guild_id == Some(id)).map(|c| c.id).collect();
            gone.into_iter().for_each(|c| self.forget(c));
        }
        self.changes.insert(Change::List);
    }

    pub fn role(&mut self, guild: Id, id: Id, role: Option<crate::wire::Role>) {
        if let Some(s) = self.guilds.get_mut(&guild) {
            match role {
                Some(r) => drop(s.roles.insert(id, (r.name, r.permissions))),
                None => drop(s.roles.remove(&id)),
            }
            self.changes.insert(Change::List);
        }
    }

    pub fn member(&mut self, guild: Id, m: Member) {
        let Some(user) = m.user.clone() else { return };
        if let Some(s) = self.guilds.get_mut(&guild).filter(|_| user.id == self.me.id) {
            s.my_roles = m.roles.clone();
            s.timeout_ms = ms(m.communication_disabled_until.as_deref()).unwrap_or_default();
            self.changes.insert(Change::List);
        }
        self.met(Some(guild), &user, Some(&m));
    }

    /// How long the account may still not write in a server.
    pub fn timeout(&self, guild: Id) -> Option<std::time::Duration> {
        let left = self.guilds.get(&guild)?.timeout_ms.checked_sub(now_ms())?;
        Some(std::time::Duration::from_millis(left + 1))
    }

    pub fn channel(&mut self, c: Channel) {
        let (id, parent) = (c.id, c.parent_id.filter(|_| c.is_thread()));
        self.put(c);
        self.changes.insert(Change::List);
        self.changes.extend([Some(id), parent].into_iter().flatten().map(Change::Conversation));
    }

    fn put(&mut self, mut c: Channel) {
        if let Some(old) = self.channels.get(&c.id) {
            c.last_message_id = c.last_message_id.max(old.last_message_id);
            c.guild_id = c.guild_id.or(old.guild_id);
        }
        for u in &c.recipients {
            self.people.insert(u.id, u.clone());
        }
        if let Some(parent) = c.parent_id.filter(|_| c.is_thread()) {
            self.threads.entry(parent).or_default().insert(c.id);
        }
        self.channels.insert(c.id, c);
    }

    pub fn channel_gone(&mut self, id: Id) {
        let threads: Vec<Id> = self.threads_in(id).map(|t| t.id).collect();
        if let Some(parent) = self.channels.get(&id).and_then(|c| c.parent_id) {
            self.changes.insert(Change::Conversation(parent));
        }
        threads.into_iter().chain([id]).for_each(|c| self.forget(c));
        self.changes.insert(Change::List);
    }

    fn forget(&mut self, id: Id) {
        if let Some(parent) = self.channels.remove(&id).and_then(|c| c.parent_id)
            && let Some(threads) = self.threads.get_mut(&parent)
        {
            threads.remove(&id);
        }
        self.timelines.remove(&id);
        self.outbox.retain(|o| o.conversation != id);
    }

    fn met(&mut self, guild: Option<Id>, user: &User, member: Option<&Member>) {
        self.people.insert(user.id, User { member: None, ..user.clone() });
        if let (Some(guild), Some(member)) = (guild, member) {
            match &member.nick {
                Some(nick) => drop(self.nicks.insert((guild, user.id), nick.clone())),
                None => drop(self.nicks.remove(&(guild, user.id))),
            }
        }
    }

    /// Notes the people and threads a message names. Webhooks take any name they like, so they are nobody.
    fn learn(&mut self, m: &Message) {
        let guild = m.guild_id.or_else(|| self.channels.get(&m.channel_id)?.guild_id);
        if m.webhook_id.is_none() {
            self.met(guild, &m.author, m.member.as_ref());
        }
        for u in &m.mentions {
            self.met(guild, u, u.member.as_ref());
        }
        if let Some(r) = &m.referenced_message {
            self.learn(r);
        }
        if let Some(t) = m.thread.as_deref().filter(|t| !self.channels.contains_key(&t.id)) {
            self.channel(Channel { guild_id: guild, ..t.clone() });
        }
    }

    /// Where a message is shown: a forum post's first message is the post, in the forum.
    fn home(&self, channel: Id, message: Id) -> Id {
        let forum = self.channels.get(&channel).filter(|_| channel == message).and_then(|t| t.parent_id);
        forum.filter(|p| self.channels.get(p).is_some_and(Channel::is_forum)).unwrap_or(channel)
    }

    /// The channel a message of `place` is in, as Discord sees it.
    fn channel_of(&self, place: Id, message: Id) -> Id {
        if self.channels.get(&place).is_some_and(Channel::is_forum) { message } else { place }
    }

    fn news(&mut self, place: Id) {
        self.changes.insert(Change::List);
        self.changes.insert(Change::Conversation(place));
        if let Some(parent) = self.channels.get(&place).filter(|c| c.is_thread()).and_then(|c| c.parent_id) {
            self.changes.insert(Change::Conversation(parent));
        }
    }

    pub fn message(&mut self, m: Message) {
        // Says only that the thread hangs from a message elsewhere.
        if m.kind == 21 {
            return;
        }
        if m.guild_id.is_none() && !self.channels.contains_key(&m.channel_id) && m.author.id != self.me.id {
            // How a bot learns that someone started a direct chat.
            if !self.person {
                self.add_dm(m.channel_id);
            }
            self.channel(Channel { id: m.channel_id, kind: 1, recipients: vec![m.author.clone()], ..Channel::default() });
        }
        let home = self.home(m.channel_id, m.id);
        let Some(c) = self.channels.get_mut(&m.channel_id) else { return };
        if !(c.is_dm() || c.is_text() || c.is_thread()) {
            return;
        }
        self.learn(&m);
        self.bind(&m);
        let t = self.timelines.entry(home).or_default();
        // Ours come twice, and something may have been done to them in between.
        if t.held.contains_key(&m.id) {
            let c = self.channels.get_mut(&m.channel_id).expect("found above");
            c.last_message_id = c.last_message_id.max(Some(m.id));
            self.counted(&m, false);
            return self.news(home);
        }
        if t.held.len() >= HELD.0 && !t.loading {
            let cut = *t.held.keys().nth(HELD.0 - HELD.1).expect("there are that many");
            t.held = t.held.split_off(&cut);
            t.complete = false;
        }
        let c = self.channels.get_mut(&m.channel_id).expect("found above");
        c.last_message_id = c.last_message_id.max(Some(m.id));
        if c.id != m.id {
            c.message_count += 1;
        }
        if t.loading {
            t.arrived.insert(m.id);
        }
        self.counted(&m, true);
        self.timelines.entry(home).or_default().held.insert(m.id, m);
        self.news(home);
    }

    /// Ties a message to the row it had while it was being sent.
    fn bind(&mut self, m: &Message) {
        let nonce = m.nonce.as_str().filter(|_| m.author.id == self.me.id);
        let Some(i) = self.outbox.iter().position(|o| Some(o.nonce.as_str()) == nonce) else { return };
        self.keys.insert(m.id, self.outbox.remove(i).key);
    }

    pub fn edited(&mut self, mut m: Message) {
        self.learn(&m);
        let home = self.home(m.channel_id, m.id);
        let Some(t) = self.timelines.get_mut(&home) else { return };
        if t.loading {
            t.touched.insert(m.id);
        }
        if let Some(old) = t.held.get_mut(&m.id).filter(|old| !old.deleted) {
            m.reactions = m.reactions.or(old.reactions.take());
            m.member = m.member.or(old.member.take());
            *old = m;
            self.news(home);
        }
    }

    pub fn deleted(&mut self, channel: Id, message: Id) {
        let home = self.home(channel, message);
        let Some(t) = self.timelines.get_mut(&home) else { return };
        if t.loading {
            t.touched.insert(message);
        }
        if let Some(old) = t.held.get_mut(&message).filter(|old| !old.deleted) {
            *old = Message {
                id: old.id,
                channel_id: old.channel_id,
                author: old.author.clone(),
                deleted: true,
                webhook_id: old.webhook_id,
                ..Message::default()
            };
            if let Some(c) = self.channels.get_mut(&channel).filter(|_| channel != message) {
                c.message_count = c.message_count.saturating_sub(1);
            }
            self.news(home);
        }
    }

    /// Someone's reaction, as the gateway tells it. Ours was shown when it was asked for, and may have been
    /// taken back since.
    pub fn told_reaction(&mut self, channel: Id, message: Id, user: Id, emoji: Emoji, on: bool) {
        let echo = self.echoes.iter().position(|(m, e, o)| (*m, *o) == (message, on) && e.is(&emoji)).filter(|_| user == self.me.id);
        match echo {
            Some(i) => drop(self.echoes.remove(i)),
            None => self.reacted(channel, message, Some(user), Some(emoji), on),
        }
    }

    /// `user` is `None` when all of the emoji, or without one all reactions, were taken away.
    pub fn reacted(&mut self, channel: Id, message: Id, user: Option<Id>, emoji: Option<Emoji>, on: bool) {
        let home = self.home(channel, message);
        let mine = user == Some(self.me.id);
        let Some(t) = self.timelines.get_mut(&home) else { return };
        if t.loading {
            t.touched.insert(message);
        }
        let Some(m) = t.held.get_mut(&message).filter(|m| !m.deleted) else { return };
        let all = m.reactions.get_or_insert_default();
        match emoji {
            None => all.clear(),
            Some(e) if user.is_none() => all.retain(|r| !r.emoji.is(&e)),
            Some(e) => {
                let i = all.iter().position(|r| r.emoji.is(&e)).unwrap_or_else(|| {
                    all.push(Reaction { emoji: e, count: 0, me: false });
                    all.len() - 1
                });
                let r = &mut all[i];
                // Ours were shown when they were asked for.
                if !mine || r.me != on {
                    r.count = if on { r.count + 1 } else { r.count.saturating_sub(1) };
                }
                r.me = if mine { on } else { r.me };
                all.retain(|r| r.count > 0);
            }
        }
        self.news(home);
    }

    /// The truth about one message, after something we asked for failed. `None` if it is gone.
    pub fn reread(&mut self, place: Id, id: Id, m: Option<Message>) {
        self.echoes.retain(|(e, ..)| *e != id);
        match m {
            Some(m) => {
                if let Some(t) = self.timelines.get_mut(&place) {
                    t.held.insert(id, m);
                }
                self.news(place);
            }
            None => self.deleted(self.channel_of(place, id), id),
        }
    }

    /// What was shown may not be so, and can't be asked for now: it is fetched when next looked at.
    pub fn stale(&mut self, place: Id) {
        if let Some(t) = self.timelines.get_mut(&place) {
            t.expire();
        }
        self.news(place);
    }

    // --- history ---

    /// Conversations with something new in them that has yet to be fetched, or that were fetched before the
    /// connection was lost. `of` names a server, or the direct chats.
    pub fn behind(&self, of: Option<Id>) -> Vec<Id> {
        // Someone may be in hundreds of channels, and Discord tells what is unread.
        if self.person {
            return vec![];
        }
        let all = self.channels.values().filter(|c| c.guild_id == of && (c.is_dm() || c.is_text() || c.is_thread()));
        all.filter(|c| self.place(&c.id.to_string()).is_ok() && self.uncounted(c.id)).map(|c| c.id).collect()
    }

    fn uncounted(&self, id: Id) -> bool {
        let read = self.read_to(id);
        let Some(t) = self.timelines.get(&id) else { return self.channels.get(&id).is_some_and(|c| c.last_message_id > Some(read)) };
        if t.fetched != Some(self.era) {
            return !t.held.is_empty() || self.channels.get(&id).is_some_and(|c| c.last_message_id > Some(read));
        }
        !t.complete && t.held.len() < COUNTED && t.held.keys().next().is_none_or(|first| *first > read)
    }

    /// What to fetch now for a conversation. `None` if a fetch is under way or there is nothing to get.
    pub fn begin(&mut self, id: Id, only_uncounted: bool) -> Option<Fetch> {
        let place = self.place(&id.to_string()).ok().filter(|p| p.exists)?;
        if only_uncounted && !self.uncounted(id) {
            return None;
        }
        let forum = self.channels.get(&id).is_some_and(Channel::is_forum);
        if self.hide(place) {
            return None;
        }
        let era = self.era;
        let t = self.timelines.entry(id).or_default();
        if t.loading || t.complete && t.fetched == Some(era) {
            return None;
        }
        t.loading = true;
        t.refused = None;
        t.outdated = false;
        t.touched.clear();
        t.arrived.clear();
        let older = t.fetched == Some(era);
        Some(match forum {
            true => Fetch::Posts { before: t.archive.clone().filter(|_| older) },
            false => Fetch::Messages { before: t.held.keys().next().copied().filter(|_| older) },
        })
    }

    /// Notes where the account may not read history. Answers whether that is so.
    fn hide(&mut self, place: Place) -> bool {
        let hidden = place.exists && !self.rights(place).history;
        let t = self.timelines.entry(place.id).or_default();
        if hidden {
            (t.fetched, t.complete, t.hidden) = (Some(self.era), true, true);
        } else if std::mem::take(&mut t.hidden) {
            (t.fetched, t.complete) = (None, false);
        }
        hidden
    }

    /// Takes in a page of messages. Answers whether it was out of date and has to be fetched again.
    pub fn page(&mut self, id: Id, before: Option<Id>, era: u64, page: Vec<Message>) -> bool {
        page.iter().for_each(|m| self.learn(m));
        let now = self.era;
        let Some(t) = self.timelines.get_mut(&id) else { return false };
        t.loading = false;
        if era != now || t.outdated || page.iter().any(|m| t.touched.contains(&m.id)) {
            return true;
        }
        let end = page.len() < PAGE;
        if let Some(c) = self.channels.get_mut(&id).filter(|c| !c.is_forum()) {
            c.last_message_id = c.last_message_id.max(page.iter().map(|m| m.id).max());
        }
        if before.is_none() {
            // In place of all that was held, except what may be newer than the page.
            t.held.retain(|id, _| t.arrived.contains(id));
        }
        t.held.extend(page.into_iter().filter(|m| m.kind != 21 && m.id != id).map(|m| (m.id, m)));
        (t.fetched, t.complete) = (Some(era), end);
        self.news(id);
        false
    }

    /// Takes in a page of a forum's archived posts.
    pub fn posts(&mut self, id: Id, era: u64, posts: Vec<Channel>, more: bool) {
        let guild = self.channels.get(&id).and_then(|c| c.guild_id);
        let last = posts.last().and_then(|p| p.thread_metadata.archive_timestamp.clone());
        posts.into_iter().for_each(|p| self.channel(Channel { guild_id: guild, ..p }));
        if let Some(t) = self.timelines.get_mut(&id) {
            t.loading = false;
            t.complete = !more || last.is_none();
            t.archive = last;
            t.fetched = Some(era);
        }
        self.news(id);
    }

    /// Discord refused, and why, or couldn't be reached. After a refusal it isn't asked again in this session.
    pub fn no_page(&mut self, id: Id, refused: Option<String>) {
        let era = self.era;
        if let Some(t) = self.timelines.get_mut(&id) {
            t.loading = false;
            if refused.is_some() {
                (t.fetched, t.complete, t.refused) = (Some(era), true, refused);
                self.news(id);
            }
        }
    }

    /// Posts on show whose first message has to be fetched.
    fn unasked(&mut self, id: Id, before: Option<&str>, limit: usize) -> Vec<Id> {
        if !self.channels.get(&id).is_some_and(Channel::is_forum) {
            return vec![];
        }
        let rows = self.rows(id);
        let end = before.and_then(|k| rows.iter().position(|(_, r)| self.key(r) == k)).unwrap_or(rows.len());
        let shown = rows[end.saturating_sub(limit)..end].iter();
        let missing: Vec<Id> = shown.filter(|(_, r)| matches!(r, Row::Thread(_))).map(|(id, _)| *id).collect();
        let t = self.timelines.entry(id).or_default();
        // Each is a request of its own. A person's own app doesn't make hundreds; the others show their titles.
        let most = if self.person { FIRST_MESSAGES.saturating_sub(t.asked.len()) } else { usize::MAX };
        missing
            .into_iter()
            .rev()
            .filter(|p| !t.asked.contains(p))
            .take(most)
            .collect::<Vec<_>>()
            .into_iter()
            .filter(|p| t.asked.insert(*p))
            .collect()
    }

    /// A post's first message couldn't be fetched, and may be asked for again.
    pub fn unask(&mut self, forum: Id, post: Id) {
        if let Some(t) = self.timelines.get_mut(&forum) {
            t.asked.remove(&post);
        }
    }

    pub fn first_message(&mut self, forum: Id, m: Message) {
        self.learn(&m);
        self.timelines.entry(forum).or_default().held.entry(m.id).or_insert(m);
        self.news(forum);
    }

    /// Threads that a page says were started, about which nothing is known yet.
    /// For a person only a few, the newest, and each once. Most come with the message that they hang from.
    pub fn unknown_threads(&mut self, page: &[Message]) -> Vec<Id> {
        let started = page.iter().filter(|m| m.kind == 18).filter_map(|m| m.message_reference.as_ref()?.channel_id);
        let mut all: Vec<Id> = started.filter(|t| !self.channels.contains_key(t) && !self.looked_up.contains(t)).collect();
        if self.person {
            all.sort_unstable_by(|a, b| b.cmp(a));
            all.truncate(LOOKED_UP);
            self.looked_up.extend(&all);
        }
        all
    }

    // --- places ---

    pub fn place(&self, text: &str) -> Result<Place> {
        let id = Id::parse(text).ok_or_else(|| not_found("conversation"))?;
        let place = match self.channels.get(&id) {
            Some(c) if c.is_thread() => Place { id, parent: c.parent_id, exists: true },
            Some(_) => Place { id, parent: None, exists: true },
            None => {
                let holds = |c: &&Channel| c.is_text() && self.timelines.get(&c.id).is_some_and(|t| t.held.contains_key(&id));
                let parent = self.channels.values().find(holds).ok_or_else(|| not_found("conversation"))?;
                Place { id, parent: Some(parent.id), exists: false }
            }
        };
        let c = self.channels.get(&place.parent.unwrap_or(id)).ok_or_else(|| not_found("conversation"))?;
        if (c.is_dm() || c.is_text() || c.is_forum()) && self.rights(place).view { Ok(place) } else { Err(not_found("conversation")) }
    }

    fn rights(&self, place: Place) -> Rights {
        let Some(c) = self.channels.get(&place.parent.unwrap_or(place.id)) else { return Rights::default() };
        if c.is_dm() {
            return Rights { view: true, write: true, react: true, history: true, ..Rights::default() };
        }
        let Some((guild, s)) = c.guild_id.and_then(|g| Some((g, self.guilds.get(&g)?))) else { return Rights::default() };
        let roles: Vec<_> = s.my_roles.iter().filter_map(|r| Some((TwilightId::new_checked(r.0)?, s.roles.get(r)?.1))).collect();
        let everyone = s.roles.get(&guild).map_or(Permissions::empty(), |r| r.1);
        let (Some(guild), Some(me), Some(owner)) =
            (TwilightId::new_checked(guild.0), TwilightId::new_checked(self.me.id.0), TwilightId::new_checked(s.owner.0))
        else {
            return Rights::default();
        };
        let p = PermissionCalculator::new(guild, me, everyone, &roles)
            .owner_id(owner)
            .in_channel(ChannelType::from(c.kind), &c.permission_overwrites);
        // A timeout takes all but reading, except from who has every permission.
        let timed_out = s.timeout_ms > now_ms() && !p.contains(Permissions::ADMINISTRATOR);
        let p = if timed_out { p & (Permissions::VIEW_CHANNEL | Permissions::READ_MESSAGE_HISTORY) } else { p };
        let view = p.contains(Permissions::VIEW_CHANNEL);
        let open = s.available;
        let thread = self.channels.get(&place.id).filter(|c| c.is_thread());
        // Writing in an archived thread opens it again, unless it is locked. Nothing else can be done in it.
        let locked = thread.is_some_and(|t| t.thread_metadata.locked) && !p.contains(Permissions::MANAGE_THREADS);
        let archived = thread.is_some_and(|t| t.thread_metadata.archived);
        let in_threads = p.contains(Permissions::SEND_MESSAGES_IN_THREADS);
        Rights {
            view,
            write: open
                && !locked
                && p.contains(if place.parent.is_some() { Permissions::SEND_MESSAGES_IN_THREADS } else { Permissions::SEND_MESSAGES }),
            start_threads: open && place.parent.is_none() && in_threads && (c.is_forum() || p.contains(Permissions::CREATE_PUBLIC_THREADS)),
            react: open && !archived && p.contains(Permissions::ADD_REACTIONS | Permissions::READ_MESSAGE_HISTORY),
            history: p.contains(Permissions::READ_MESSAGE_HISTORY),
            delete: open && !archived && p.contains(Permissions::MANAGE_MESSAGES),
        }
    }

    fn state_of(&self, c: &Channel) -> ConversationState {
        if c.guild_id.and_then(|g| self.guilds.get(&g)).is_some_and(|s| !s.available) {
            return ConversationState::ReadOnly("Discord has trouble with this server. It comes back by itself.".into());
        }
        match self.rights(Place { id: c.id, parent: None, exists: true }).write {
            true => ConversationState::Joined,
            false => ConversationState::ReadOnly(NO_WRITING.into()),
        }
    }

    fn threads_in(&self, parent: Id) -> impl Iterator<Item = &Channel> {
        self.threads.get(&parent).into_iter().flatten().filter_map(|t| self.channels.get(t))
    }

    // --- rows ---

    /// A conversation as shown, oldest first.
    fn rows(&self, id: Id) -> Vec<(Id, Row<'_>)> {
        let none = Timeline::default();
        let t = self.timelines.get(&id).unwrap_or(&none);
        let forum = self.channels.get(&id).is_some_and(Channel::is_forum);
        let mut rows: Vec<(Id, Row)> = Vec::new();
        if !forum {
            rows.extend(self.timelines.get(&id).into_iter().flat_map(|t| &t.held).map(|(id, m)| (*id, Row::Held(m))));
        }
        let told: HashSet<Id> = rows.iter().filter_map(|(_, r)| started(r)).collect();
        let first = t.held.keys().next().copied();
        for c in self.threads_in(id) {
            // Shown by itself where no message shows it: private threads, and ones whose message was deleted.
            let shown = t.held.contains_key(&c.id) || told.contains(&c.id);
            match self.timelines.get(&id).and_then(|t| t.held.get(&c.id)).filter(|_| forum) {
                Some(m) => rows.push((c.id, Row::Held(m))),
                None if forum || !shown && (t.complete || first.is_some_and(|f| f < c.id)) => rows.push((c.id, Row::Thread(c))),
                None => {}
            }
        }
        rows.sort_by_key(|(id, _)| *id);
        rows.extend(self.outbox.iter().filter(|o| o.conversation == id).map(|o| (Id(u64::MAX), Row::Out(o))));
        rows
    }

    fn key(&self, row: &Row) -> String {
        match row {
            Row::Held(m) => self.keys.get(&m.id).cloned().unwrap_or_else(|| m.id.to_string()),
            Row::Thread(c) => c.id.to_string(),
            Row::Out(o) => o.key.clone(),
        }
    }

    fn count(&self, thread: &Channel) -> u32 {
        let Some(t) = self.timelines.get(&thread.id) else { return thread.message_count };
        let held = t.held.values().filter(|m| !m.deleted).count() as u32;
        if t.complete && !t.hidden && t.fetched == Some(self.era) { held } else { held.max(thread.message_count) }
    }

    /// The thread that hangs from a row.
    fn thread_of<'a>(&'a self, place: Id, row: &Row<'a>) -> Option<&'a Channel> {
        let here = |id: Id| self.channels.get(&id).filter(|t| t.is_thread() && t.parent_id == Some(place));
        match row {
            Row::Thread(c) => Some(c),
            Row::Held(m) => here(m.id).or_else(|| {
                let id = started(row)?;
                here(id).filter(|_| !self.timelines.get(&place).is_some_and(|t| t.held.contains_key(&id)))
            }),
            Row::Out(_) => None,
        }
    }

    fn summary(&self, c: &Channel) -> Option<model::Thread> {
        let count = self.count(c);
        (count > 0).then(|| model::Thread {
            conversation: c.id.to_string(),
            count,
            unread: self.unread(c.id).0,
            activity_ms: c.last_message_id.unwrap_or(c.id).max(c.id).ms(),
        })
    }

    fn sender(&self, m: &Message, guild: Option<Id>) -> Sender {
        if let Some(hook) = m.webhook_id {
            return Sender {
                address: format!("webhook:{hook}"),
                name: Some(m.author.username.clone()).filter(|n| !n.is_empty()),
                me: false,
            };
        }
        self.person(self.people.get(&m.author.id).unwrap_or(&m.author), guild)
    }

    fn person(&self, u: &User, guild: Option<Id>) -> Sender {
        let nick = guild.and_then(|g| self.nicks.get(&(g, u.id)));
        let address = u.handle();
        let name = nick.or(u.global_name.as_ref()).filter(|n| !n.is_empty() && **n != address).cloned();
        Sender { address, name, me: u.id == self.me.id }
    }

    fn shown(&self, place: Place, row: &Row) -> model::Message {
        let c = self.channels.get(&place.parent.unwrap_or(place.id));
        let guild = c.and_then(|c| c.guild_id);
        let names = In(self, guild);
        let forum = place.parent.is_none() && c.is_some_and(Channel::is_forum);
        let title = |id: Id| self.channels.get(&id).map(|t| t.name.clone()).unwrap_or_default();
        let mut out = model::Message {
            key: self.key(row),
            sender: self.person(&self.me, guild),
            timestamp_ms: 0,
            body: Body::Deleted,
            reply_to: None,
            edited: false,
            reactions: vec![],
            sent: None,
            thread: self.thread_of(place.id, row).and_then(|t| self.summary(t)),
            can: self.can(place, row),
        };
        match row {
            Row::Held(m) => {
                out.sender = self.sender(m, guild);
                out.timestamp_ms = m.id.ms();
                out.body = translate::body(m, &names);
                if forum {
                    // Posts made here have their first line as title.
                    out.body = match out.body {
                        Body::Text { plain, .. } if plain.starts_with(&title(m.id)) => Body::text(plain),
                        Body::Text { plain, .. } => Body::text(format!("{}\n{plain}", title(m.id))),
                        other => Body::text(format!("{}\n[{}]", title(m.id), preview(&other))),
                    };
                }
                out.reply_to = self.quote(place.id, m, &names);
                out.edited = m.edited_timestamp.is_some();
                let reactions = m.reactions.iter().flatten();
                out.reactions = reactions.map(|r| model::Reaction { emoji: r.emoji.shown(), count: r.count, mine: r.me }).collect();
                out.sent = out.sender.me.then_some(Sent::Accepted);
            }
            Row::Thread(t) => {
                // Discord doesn't say here who started it.
                out.sender = Sender { address: "discord".into(), name: Some("Discord".into()), me: false };
                out.timestamp_ms = t.id.ms();
                out.body = if forum { Body::text(t.name.clone()) } else { Body::Notice(format!("Thread: {}", t.name)) };
            }
            Row::Out(o) => {
                out.timestamp_ms = o.queued_ms;
                out.body = Body::text(o.text.clone());
                out.reply_to = o.reply_to.map(|id| self.quoted(place.id, id, None, &names));
                out.sent = Some(o.state.clone());
            }
        }
        out
    }

    fn quote(&self, place: Id, m: &Message, names: &In) -> Option<Quote> {
        let id = m.message_reference.as_ref().filter(|_| m.kind == 19)?.message_id?;
        Some(self.quoted(place, id, m.referenced_message.as_deref(), names))
    }

    fn quoted(&self, place: Id, id: Id, copy: Option<&Message>, names: &In) -> Quote {
        let held = self.timelines.get(&place).and_then(|t| t.held.get(&id));
        let from = held.or(copy);
        Quote {
            key: held.map(|m| self.key(&Row::Held(m))),
            sender: from.map(|m| self.sender(m, names.1)).map(|s| s.name.unwrap_or(s.address)),
            preview: Some(from.map_or("Deleted message".into(), |m| preview(&translate::body(m, names)))),
        }
    }

    fn can(&self, place: Place, row: &Row) -> Vec<Can> {
        let rights = self.rights(place);
        if !rights.write {
            return vec![];
        }
        let forum = self.channels.get(&place.id).is_some_and(Channel::is_forum);
        let has_thread = self.thread_of(place.id, row).is_some();
        let mut can = vec![];
        match row {
            Row::Out(o) if o.state != Sent::Queued => return vec![Can::Delete],
            Row::Out(_) => return vec![],
            Row::Held(m) if !m.deleted && matches!(m.kind, 0 | 19 | 20 | 23) => {
                let mine = m.author.id == self.me.id && m.webhook_id.is_none();
                let archived = self.channels.get(&self.channel_of(place.id, m.id)).is_some_and(|c| c.thread_metadata.archived);
                if !forum && rights.history {
                    can.push(Can::Reply);
                }
                if rights.react && !archived {
                    can.push(Can::React);
                }
                // The text of a post is shown under its title, and would be edited with it.
                if !forum && mine && !archived && matches!(m.kind, 0 | 19) && !m.content.is_empty() {
                    can.push(Can::Edit);
                }
                // Without its first message a post would stay, so those aren't deleted here.
                if !forum && !archived && (mine || rights.delete) {
                    can.push(Can::Delete);
                }
                if rights.start_threads && self.channels.get(&place.id).is_some_and(Channel::is_text) && !has_thread {
                    can.push(Can::Thread);
                }
            }
            _ => {}
        }
        if has_thread && place.parent.is_none() {
            can.push(Can::Thread);
        }
        can
    }

    // --- reading ---

    /// The newest message read. What came before the account was here counts as read.
    fn read_to(&self, id: Id) -> Id {
        if let Some((read, _)) = self.cloud.get(&id) {
            return *read;
        }
        let joined = self.channels.get(&id).and_then(|c| self.guilds.get(&c.guild_id?)).map_or(Id(0), |s| s.joined);
        let floor = Id::at(self.saved.since).max(joined);
        self.saved.read.get(&id).copied().unwrap_or_default().max(floor)
    }

    /// How many messages are new, and how many of them are for us.
    fn unread(&self, id: Id) -> (u32, u32) {
        let read = self.read_to(id);
        let Some(c) = self.channels.get(&id) else { return (0, 0) };
        if c.is_forum() {
            let first = |t: &Channel| self.timelines.get(&id).and_then(|f| f.held.get(&t.id));
            let new = self.threads_in(id).filter(|t| t.id > read && !first(t).is_some_and(|m| m.author.id == self.me.id || m.deleted));
            return new.fold((0, 0), |(n, mentions), t| (n + 1, mentions + u32::from(first(t).is_some_and(|m| self.is_for_me(c, m)))));
        }
        if self.person {
            return self.unread_of_person(c, read);
        }
        let Some(t) = self.timelines.get(&id) else { return (0, 0) };
        let new = t.held.range(Id(read.0.saturating_add(1))..).map(|(_, m)| m).filter(|m| m.author.id != self.me.id && !m.deleted);
        new.fold((0, 0), |(n, mentions), m| (n + 1, mentions + u32::from(self.is_for_me(c, m))))
    }

    /// Counts what is held if that is all there is, and else goes by what Discord says.
    fn unread_of_person(&self, c: &Channel, read: Id) -> (u32, u32) {
        if c.last_message_id.is_none_or(|last| last <= read) {
            return (0, 0);
        }
        let mentions = self.cloud.get(&c.id).map_or(0, |r| r.1);
        let t = self.timelines.get(&c.id);
        let new = |m: &&Message| m.author.id != self.me.id && !m.deleted;
        let held = t.map_or(0, |t| t.held.range(Id(read.0.saturating_add(1))..).map(|(_, m)| m).filter(new).count() as u32);
        let all =
            t.is_some_and(|t| t.fetched == Some(self.era) && (t.complete || t.held.keys().next().is_some_and(|first| *first <= read)));
        if all { (held, mentions.min(held)) } else { (held.max(mentions).max(1), mentions) }
    }

    fn is_for_me(&self, c: &Channel, m: &Message) -> bool {
        let my_roles = c.guild_id.and_then(|g| self.guilds.get(&g)).map(|s| &s.my_roles[..]).unwrap_or_default();
        c.is_dm()
            || m.mention_everyone
            || m.mentions.iter().any(|u| u.id == self.me.id)
            || m.mention_roles.iter().any(|r| my_roles.contains(r))
    }

    pub fn accounts(&self) -> Vec<Account> {
        vec![Account {
            id: self.me.id.to_string(),
            address: self.me.handle(),
            name: self.me.global_name.clone().filter(|n| *n != self.me.handle()),
            state: self.state.clone(),
            new_groups: Invites::None,
        }]
    }

    pub fn servers(&self) -> Vec<String> {
        self.guilds.values().map(|s| s.name.clone()).collect()
    }

    pub fn conversations(&self) -> Vec<Conversation> {
        let listed = self.channels.values().filter(|c| !c.is_thread() && self.place(&c.id.to_string()).is_ok());
        let mut all: Vec<Conversation> = listed.map(|c| self.conversation(c)).collect();
        all.sort_by(|a, b| b.activity_ms.cmp(&a.activity_ms).then_with(|| a.id.cmp(&b.id)));
        all
    }

    fn conversation(&self, c: &Channel) -> Conversation {
        let place = Place { id: c.id, parent: None, exists: true };
        let peer =
            c.recipients.first().filter(|_| c.is_dm() && !c.is_group()).map(|u| self.person(self.people.get(&u.id).unwrap_or(u), None));
        let (unread, mentions) = self.unread(c.id);
        let threads: Vec<(u32, u32)> = self.threads_in(c.id).map(|t| self.unread(t.id)).collect();
        let newest = self.rows(c.id).last().map(|(_, r)| self.shown(place, r));
        let posts = self.threads_in(c.id).filter(|_| c.is_forum()).map(|t| t.last_message_id.unwrap_or(t.id)).max();
        let activity = c.last_message_id.max(posts).unwrap_or(c.id).max(c.id).ms();
        Conversation {
            id: c.id.to_string(),
            name: if c.is_group() {
                let person = |u: &User| self.person(self.people.get(&u.id).unwrap_or(u), None);
                let names = || c.recipients.iter().map(person).map(|p| p.name.unwrap_or(p.address)).collect::<Vec<_>>().join(", ");
                Some(c.name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(names)
            } else if c.is_dm() {
                peer.as_ref().and_then(|p| p.name.clone()).unwrap_or_default()
            } else {
                c.name.clone()
            },
            kind: match c.kind {
                3 => Kind::Group,
                1 => Kind::Direct,
                _ => Kind::Channel,
            },
            peer: peer.map(|p| p.address),
            state: self.state_of(c),
            security: SECURITY.into(),
            unread,
            mentions: mentions + threads.iter().map(|t| t.1).sum::<u32>(),
            unread_threads: threads.iter().filter(|t| t.0 > 0).count() as u32,
            marked_unread: false,
            activity_ms: newest.as_ref().map_or(0, |m| m.timestamp_ms).max(activity),
            preview: newest.map(|m| preview(&m.body)),
            invites: Invites::None,
        }
    }

    /// Servers by name, since Discord tells a bot no order. Channels are in the server's own.
    pub fn spaces(&self) -> Vec<Space> {
        let mut guilds: Vec<(&Id, &Server)> = self.guilds.iter().collect();
        guilds.sort_by_key(|(id, s)| (s.name.to_lowercase(), **id));
        guilds
            .into_iter()
            .map(|(id, s)| {
                let here: Vec<&Channel> = self.channels.values().filter(|c| c.guild_id == Some(*id) && !c.is_thread()).collect();
                let ordered = |mut all: Vec<&Channel>| {
                    all.sort_by_key(|c| (c.position, c.id));
                    all.into_iter().map(|c| c.id.to_string()).collect::<Vec<String>>()
                };
                let shown: Vec<&Channel> = here.iter().copied().filter(|c| self.place(&c.id.to_string()).is_ok()).collect();
                let mut categories: Vec<&Channel> = here.iter().copied().filter(|c| c.is_category()).collect();
                categories.sort_by_key(|c| (c.position, c.id));
                let known = |id: Option<Id>| id.is_some_and(|id| categories.iter().any(|c| c.id == id));
                let mut sections =
                    vec![Section { name: None, conversations: ordered(shown.iter().copied().filter(|c| !known(c.parent_id)).collect()) }];
                sections.extend(categories.iter().map(|category| Section {
                    name: Some(category.name.clone()),
                    conversations: ordered(shown.iter().copied().filter(|c| c.parent_id == Some(category.id)).collect()),
                }));
                sections.retain(|s| !s.conversations.is_empty());
                Space { id: id.to_string(), name: s.name.clone(), sections }
            })
            .collect()
    }

    pub fn threads(&self, conversation: &str) -> Result<Vec<model::Message>> {
        let place = self.place(conversation)?;
        let told: HashMap<Id, Id> = self.rows(place.id).iter().filter_map(|(at, r)| Some((self.thread_of(place.id, r)?.id, *at))).collect();
        let mut all: Vec<&Channel> = self.threads_in(place.id).filter(|t| self.count(t) > 0).collect();
        all.sort_by_key(|t| std::cmp::Reverse(t.last_message_id.unwrap_or(t.id).max(t.id)));
        let held = self.timelines.get(&place.id);
        let row = |t: &&'_ Channel| held.and_then(|h| h.held.get(told.get(&t.id).unwrap_or(&t.id)));
        Ok(all.iter().take(MAX_THREADS).map(|t| self.shown(place, &row(t).map_or(Row::Thread(t), Row::Held))).collect())
    }

    /// The account itself, and who has been seen writing: the whole list takes a permission it doesn't ask for.
    pub fn members(&self, conversation: &str) -> Result<Vec<Sender>> {
        let place = self.place(conversation)?;
        let c = self.channels.get(&place.parent.unwrap_or(place.id)).ok_or_else(|| not_found("conversation"))?;
        let mut all = vec![self.person(&self.me, c.guild_id)];
        let writers =
            self.timelines.get(&place.id).into_iter().flat_map(|t| t.held.values()).filter(|m| m.webhook_id.is_none()).map(|m| &m.author);
        let mut seen = HashSet::from([self.me.id]);
        for u in c.recipients.iter().chain(writers) {
            if seen.insert(u.id) {
                all.push(self.person(self.people.get(&u.id).unwrap_or(u), c.guild_id));
            }
        }
        Ok(all)
    }

    /// Also answers whether older messages should be fetched, and the posts whose first message should.
    pub fn window(&mut self, conversation: &str, before: Option<&str>, limit: u32) -> (Result<Window>, bool, Vec<Id>) {
        let place = match self.place(conversation) {
            Ok(place) => place,
            Err(e) => return (Err(e), false, vec![]),
        };
        let limit = limit.clamp(1, MAX_WINDOW) as usize;
        self.hide(place);
        let posts = self.unasked(place.id, before, limit);
        let (window, fetch) = self.slice(place, before, limit);
        (window, fetch, posts)
    }

    fn slice(&self, place: Place, before: Option<&str>, limit: usize) -> (Result<Window>, bool) {
        let rows = self.rows(place.id);
        let end = match before {
            Some(key) => match rows.iter().position(|(_, r)| self.key(r) == key) {
                Some(i) => i,
                None => return (Err(not_found("message")), false),
            },
            None => rows.len(),
        };
        let t = self.timelines.get(&place.id);
        let fresh = !place.exists || t.is_some_and(|t| t.fetched == Some(self.era));
        let complete = !place.exists || fresh && t.is_some_and(|t| t.complete);
        if let Some(why) = t.filter(|t| t.held.is_empty()).and_then(|t| t.refused.as_ref())
            && !self.channels.get(&place.id).is_some_and(Channel::is_forum)
        {
            return (Err(Error::new(Code::Failed, format!("Discord didn't give the messages. {why}"))), !fresh);
        }
        let hidden = t.is_some_and(|t| t.hidden || t.refused.is_some());
        let start = end.saturating_sub(limit);
        let fetch = !fresh || start == 0 && !complete;
        if end == 0 && !complete {
            return (Err(Error::new(Code::Unavailable, "Messages are still loading.")), fetch);
        }
        let older = match (start, complete, hidden) {
            (0, true, true) => Older::Gone,
            (0, true, false) => Older::Start,
            _ => Older::More,
        };
        let read = self.read_to(place.id);
        let unread = |(id, r): &(Id, Row)| *id > read && matches!(r, Row::Held(m) if m.author.id != self.me.id && !m.deleted);
        let read_to = rows.iter().position(unread).unwrap_or(rows.len()).checked_sub(1).filter(|i| (start..end).contains(i));
        let messages = rows[start..end].iter().map(|(_, r)| self.shown(place, r)).collect();
        (Ok(Window { messages, older, read_to: read_to.map(|i| self.key(&rows[i].1)) }), fetch)
    }

    // --- writing ---

    pub fn act(&mut self, conversation: &str, action: Action) -> Result<(Option<String>, Option<Job>)> {
        let place = self.place(conversation)?;
        let key = match &action {
            Action::Send { reply_to, .. } => reply_to.as_deref(),
            Action::Retry { key }
            | Action::Edit { key, .. }
            | Action::Delete { key }
            | Action::React { key, .. }
            | Action::MarkRead { key }
            | Action::Thread { key } => Some(key.as_str()),
            Action::MarkUnread { .. } => None,
        };
        if let Action::Send { request, .. } = &action
            && let Some(key) = self.requests.get(&(place.id, request.clone()))
        {
            return Ok((Some(key.clone()), None));
        }
        let rows = self.rows(place.id);
        let found = key.map(|key| rows.iter().find(|(_, r)| self.key(r) == key).ok_or_else(|| not_found("message"))).transpose()?;
        let offers = |can: Can| match found {
            Some((id, r)) if self.can(place, r).contains(&can) => Ok(*id),
            _ => Err(not_possible("This can't be done to that message.")),
        };
        let out = found.and_then(|(_, r)| if let Row::Out(o) = r { Some((o.key.clone(), o.state.clone())) } else { None });
        let me = self.me.id;
        let order = |method, id: Id, tail: String, body| {
            let path = format!("/channels/{}/messages/{id}{tail}", self.channel_of(place.id, id));
            Job::Order(Order { method, path, body, place: place.id, message: id })
        };
        match action {
            Action::Send { text, request, .. } => {
                let reply_to = found.map(|_| offers(Can::Reply)).transpose()?;
                if !self.rights(place).write {
                    return Err(not_possible(NO_WRITING));
                }
                if self.channels.get(&place.id).is_some_and(|c| c.is_forum() && c.needs_tag()) {
                    return Err(not_possible("New posts here need a tag, which only Discord's own app can set."));
                }
                check_text(&text)?;
                self.sends += 1;
                let queued_ms = now_ms();
                let nonce = format!("{queued_ms:x}-{:x}", self.sends);
                let key = format!("new-{nonce}");
                self.outbox.push(Outgoing {
                    key: key.clone(),
                    conversation: place.id,
                    text,
                    reply_to,
                    nonce,
                    queued_ms,
                    state: Sent::Queued,
                });
                self.requests.insert((place.id, request), key.clone());
                self.news(place.id);
                Ok((Some(key), Some(Job::Send(place.id))))
            }
            Action::Retry { .. } => match out {
                Some((key, Sent::Failed { retry: true })) if self.rights(place).write => {
                    self.outgoing(&key, |o| o.state = Sent::Queued);
                    Ok((None, Some(Job::Send(place.id))))
                }
                _ => Err(not_possible("This message didn't fail, or can't be sent again.")),
            },
            Action::Edit { text, .. } => {
                let id = offers(Can::Edit)?;
                check_text(&text)?;
                let job = order("PATCH", id, String::new(), Some(json!({ "content": text, "allowed_mentions": mentions() })));
                self.change(place.id, id, |m| {
                    m.content = text;
                    m.edited_timestamp = Some(String::new());
                });
                Ok((None, Some(job)))
            }
            Action::Delete { .. } => {
                let id = offers(Can::Delete)?;
                if let Some((key, _)) = out {
                    self.outbox.retain(|o| o.key != key);
                    self.news(place.id);
                    return Ok((None, None));
                }
                let job = order("DELETE", id, String::new(), None);
                self.deleted(self.channel_of(place.id, id), id);
                Ok((None, Some(job)))
            }
            Action::React { emoji, on, .. } => {
                let id = offers(Can::React)?;
                let there = self
                    .timelines
                    .get(&place.id)
                    .and_then(|t| t.held.get(&id)?.reactions.as_ref()?.iter().find(|r| r.emoji.shown() == emoji));
                let emoji = match there {
                    Some(r) => r.emoji.clone(),
                    None if emoji.is_empty() || emoji.is_ascii() => {
                        return Err(Error::new(Code::Invalid, "That isn't an emoji Discord knows."));
                    }
                    None => Emoji { id: None, name: Some(emoji) },
                };
                let name = emoji.name.clone().unwrap_or_default();
                let named = emoji.id.map_or(name.clone(), |id| format!("{name}:{id}"));
                let job = order(if on { "PUT" } else { "DELETE" }, id, format!("/reactions/{}/@me", escaped(&named)), None);
                self.echoes.push((id, emoji.clone(), on));
                self.reacted(self.channel_of(place.id, id), id, Some(me), Some(emoji), on);
                Ok((None, Some(job)))
            }
            Action::MarkRead { .. } => {
                // One that is still being sent comes after everything there is.
                let id = match found {
                    Some((id, Row::Held(_) | Row::Thread(_))) => Some(*id),
                    _ => rows.iter().rev().find(|(_, r)| !matches!(r, Row::Out(_))).map(|(id, _)| *id),
                };
                if let Some(id) = id.filter(|id| *id > self.read_to(place.id)) {
                    if self.person {
                        let mentions = self.for_me_since(place.id, id);
                        self.cloud.insert(place.id, (id, mentions));
                        self.news(place.id);
                        return Ok((None, Some(Job::Read(place.id, id))));
                    }
                    self.saved.read.insert(place.id, id);
                    self.changes.insert(Change::Saved);
                    self.news(place.id);
                }
                Ok((None, None))
            }
            Action::MarkUnread { .. } => Err(not_possible("Discord has no such mark here.")),
            Action::Thread { .. } => {
                let id = offers(Can::Thread)?;
                let thread = found.and_then(|(_, r)| self.thread_of(place.id, r)).map_or(id, |t| t.id);
                Ok((Some(thread.to_string()), None))
            }
        }
    }

    fn change(&mut self, place: Id, id: Id, change: impl FnOnce(&mut Message)) {
        if let Some(t) = self.timelines.get_mut(&place) {
            if t.loading {
                t.touched.insert(id);
            }
            t.held.get_mut(&id).map(change);
        }
        self.news(place);
    }

    fn outgoing(&mut self, key: &str, change: impl FnOnce(&mut Outgoing)) {
        if let Some(o) = self.outbox.iter_mut().find(|o| o.key == key) {
            change(o);
            let place = o.conversation;
            self.news(place);
        }
    }

    /// The next message to send in a conversation, and where it goes.
    pub fn next_out(&self, conversation: Id) -> Option<(Outgoing, Place, bool)> {
        let o = self.outbox.iter().find(|o| o.conversation == conversation && o.state == Sent::Queued)?;
        let place = self.place(&conversation.to_string()).ok()?;
        Some((o.clone(), place, self.channels.get(&conversation).is_some_and(Channel::is_forum)))
    }

    /// A name for the thread that the first reply to a message starts.
    pub fn thread_name(&self, place: Place) -> String {
        let root = place.parent.and_then(|p| self.timelines.get(&p)?.held.get(&place.id));
        let guild = place.parent.and_then(|p| self.channels.get(&p)?.guild_id);
        let said = root.map(|m| preview(&translate::body(m, &In(self, guild)))).unwrap_or_default();
        Some(first_line(&said, 100)).filter(|n| !n.is_empty()).unwrap_or("Thread".into())
    }

    /// Discord took the message. The gateway may have told us first.
    pub fn sent(&mut self, o: &Outgoing, m: Message) {
        self.outbox.retain(|x| x.key != o.key);
        self.keys.insert(m.id, o.key.clone());
        self.message(m);
        self.news(o.conversation);
    }

    pub fn not_sent(&mut self, o: &Outgoing, retry: bool) {
        self.outgoing(&o.key, |o| o.state = Sent::Failed { retry });
    }

    /// The direct chat with someone, or the id to start one with.
    pub fn find_person(&self, address: &str) -> Result<(Id, Option<Id>)> {
        let typed = address.trim().trim_start_matches('@');
        let known = || self.people.values().find(|u| u.handle().eq_ignore_ascii_case(typed)).map(|u| u.id);
        let id = Id::parse(typed).filter(|_| typed.len() >= 17).or_else(known).ok_or_else(|| {
            Error::new(
                Code::Invalid,
                if self.person {
                    "Only your friends on Discord can be found here, by username."
                } else {
                    "The bot knows only people it has seen writing. For others, enter the number Discord gives for \"Copy User ID\"."
                },
            )
        })?;
        if id == self.me.id {
            return Err(Error::new(Code::Invalid, "That is this account itself."));
        }
        let chat = self.channels.values().find(|c| c.kind == 1 && c.recipients.iter().any(|u| u.id == id));
        // Discord takes new chats with strangers for spam, and locks accounts for it.
        if self.person && chat.is_none() && !self.friends.contains(&id) {
            return Err(not_possible("New chats start here only with your friends on Discord. For others, use Discord's own app."));
        }
        Ok((id, chat.map(|c| c.id)))
    }

    pub fn dm_gone(&mut self, id: Id) {
        self.saved.dms.remove(&id);
        self.saved.read.remove(&id);
        self.changes.insert(Change::Saved);
        self.channel_gone(id);
    }

    pub fn add_dm(&mut self, id: Id) {
        self.saved.dms.insert(id);
        self.changes.insert(Change::Saved);
    }
}

/// The thread that a system message says was started.
fn started(row: &Row) -> Option<Id> {
    match row {
        Row::Held(m) if m.kind == 18 && !m.deleted => m.message_reference.as_ref()?.channel_id,
        _ => None,
    }
}

fn check_text(text: &str) -> Result<()> {
    match text.chars().count() {
        _ if text.trim().is_empty() => Err(Error::new(Code::Invalid, "The message is empty.")),
        n if n > MAX_TEXT => Err(Error::new(Code::Invalid, format!("Discord takes at most {MAX_TEXT} characters, and this has {n}."))),
        _ => Ok(()),
    }
}

/// Whom a message may notify: people it names, but never everyone at once.
pub fn mentions() -> Value {
    json!({ "parse": ["users"], "replied_user": true })
}

fn escaped(text: &str) -> String {
    text.bytes().map(|b| if b.is_ascii_alphanumeric() || b == b'_' { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}
