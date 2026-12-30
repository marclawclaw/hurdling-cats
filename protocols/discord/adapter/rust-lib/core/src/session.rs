//! One signed-in account: the gateway that says what happens, and the calls that fetch and send.

use crate::Events;
use crate::api::{Api, Fail, span};
use crate::saved::{self, Known, Saved};
use crate::translate::first_line;
use crate::wire::{Channel, Emoji, Guild, Id, Member, Message, ReadState, Relationship, Role, User};
use crate::world::{self, Change, Fetch, Job, Order, PAGE, World};
use futures_util::StreamExt as _;
use hurdling_cats_interface::Window;
use hurdling_cats_interface::contract::{AccountState, Action, Code, Error, Result};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::{
    runtime::Handle,
    sync::{Semaphore, mpsc},
    task::JoinHandle,
    time::sleep,
};
use twilight_gateway::{ConfigBuilder, Intents, Shard, ShardId, ShardState, queue::InMemoryQueue};

pub(crate) const BAD_TOKEN: &str = "Discord no longer accepts this token. Enter a new one.";
const NO_INTENT: &str = "Turn on \"Message Content Intent\" for the bot in Discord's developer portal, then try again.";
pub(crate) const UNREACHABLE: &str = "Discord can't be reached. Trying again.";
/// Fetches at the same time.
const FETCHES: usize = 4;
/// A wait worth telling the person about.
const LONG: Duration = Duration::from_secs(3);
/// A gateway session that lasts this long ended for no fault of ours.
pub(crate) const STEADY: Duration = Duration::from_secs(600);

/// How long to wait before the next gateway session, after some in a row that didn't last. Discord allows one in
/// five seconds and 1000 a day, and resets the token of a bot that starts more.
fn pause(short: u32) -> Duration {
    Duration::from_secs(5 << short.min(7))
}

pub struct Session {
    pub api: Arc<Api>,
    world: Mutex<World>,
    events: Arc<dyn Events>,
    account: String,
    file: Mutex<PathBuf>,
    gate: Semaphore,
    /// `None` once stopped, which ends the task that carries them out.
    orders: Mutex<Option<mpsc::UnboundedSender<Order>>>,
    /// Conversations that a task is sending the messages of.
    sending: Mutex<HashSet<Id>>,
    rt: Handle,
    gateway: Mutex<Option<JoinHandle<()>>>,
    limited: Arc<Mutex<Option<Instant>>>,
    /// What a person's gateway connection is asked to say, and the servers it was asked to tell all of.
    asks: Mutex<Option<mpsc::UnboundedSender<Id>>>,
    watched: Mutex<HashSet<Id>>,
    /// Up to where channels were read, still to be told Discord. `None` while nobody is telling.
    acks: Mutex<Option<HashMap<Id, Id>>>,
    stopped: AtomicBool,
}

/// The gateway's TLS takes the process's provider, and there must be one.
///
/// rustls deprecates `ring` for lacking post-quantum keys; the other choice is a large C build.
#[allow(deprecated)]
pub fn tls() {
    let _ = rustls::crypto::ring::default_provider().install_default();
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Deserialize)]
struct Gateway {
    url: String,
    #[serde(default)]
    session_start_limit: Option<Starts>,
}

#[derive(Deserialize)]
struct Starts {
    remaining: u32,
    total: u32,
    reset_after: u64,
    max_concurrency: u16,
}

impl Session {
    pub fn start(base: &str, token: &str, known: &Known, state: PathBuf, events: Arc<dyn Events>, rt: &Handle) -> Arc<Session> {
        tls();
        let saved = saved::read(&state).unwrap_or(Saved { since: saved::now_ms(), ..Saved::default() });
        let limited = Arc::new(Mutex::new(None));
        let (orders, todo) = mpsc::unbounded_channel();
        let api = {
            let (limited, events, rt) = (limited.clone(), events.clone(), rt.clone());
            Api::new(base, token, known.person, move |wait| {
                if wait < LONG {
                    return;
                }
                *lock(&limited) = Some(Instant::now() + wait);
                events.settings_changed();
                let events = events.clone();
                rt.spawn(async move {
                    sleep(wait).await;
                    events.settings_changed();
                });
            })
        };
        let session = Arc::new(Session {
            api,
            world: Mutex::new(World::new(known.user.clone(), saved, known.person)),
            events,
            account: known.user.id.to_string(),
            file: Mutex::new(state),
            gate: Semaphore::new(FETCHES),
            orders: Mutex::new(Some(orders)),
            sending: Mutex::default(),
            rt: rt.clone(),
            gateway: Mutex::new(None),
            limited,
            asks: Mutex::default(),
            watched: Mutex::default(),
            acks: Mutex::default(),
            stopped: AtomicBool::new(false),
        });
        session.save();
        rt.spawn(session.clone().carry_out(todo));
        session.connect();
        session
    }

    pub fn world<T>(&self, f: impl FnOnce(&World) -> T) -> T {
        f(&lock(&self.world))
    }

    /// Changes the world and raises the events for it.
    fn change<T>(&self, f: impl FnOnce(&mut World) -> T) -> T {
        let (out, changes) = {
            let mut w = lock(&self.world);
            let out = f(&mut w);
            (out, std::mem::take(&mut w.changes))
        };
        if self.stopped.load(Ordering::Relaxed) {
            return out;
        }
        for change in changes {
            match change {
                Change::Accounts => {
                    self.events.accounts_changed();
                    self.events.settings_changed();
                }
                Change::Saved => self.save(),
                Change::List => self.events.conversations_changed(&self.account),
                Change::Conversation(id) => self.events.changed(&self.account, &id.to_string()),
            }
        }
        out
    }

    fn save(&self) {
        let file = lock(&self.file);
        let saved = lock(&self.world).saved.clone();
        if !self.stopped.load(Ordering::Relaxed)
            && let Err(e) = saved::write(&file, &saved)
        {
            eprintln!("hurdling_cats_discord: cannot save state: {e}");
        }
    }

    /// Ends it. Nothing is written or told afterwards.
    pub fn stop(&self) {
        self.stopped.store(true, Ordering::Relaxed);
        self.api.end(true);
        lock(&self.orders).take();
        if let Some(task) = lock(&self.gateway).take() {
            task.abort();
        }
        // Waits for a save that is under way.
        drop(lock(&self.file));
    }

    pub fn limited(&self) -> Option<String> {
        lock(&self.limited).and_then(|t| t.checked_duration_since(Instant::now())).map(span)
    }

    pub(crate) fn set_state(&self, state: AccountState) {
        self.change(|w| w.set_state(state));
    }

    // --- the gateway ---

    /// Connects, in place of an earlier connection.
    pub fn connect(self: &Arc<Self>) {
        self.api.end(false);
        let task = self.rt.spawn(self.clone().stay_connected());
        if let Some(old) = lock(&self.gateway).replace(task) {
            old.abort();
        }
    }

    async fn stay_connected(self: Arc<Self>) {
        self.set_state(AccountState::Connecting);
        let mut failures = 0;
        let mut short = 0;
        let person = self.api.person;
        loop {
            let gateway: Gateway = match self.api.get(if person { "/gateway" } else { "/gateway/bot" }).await {
                Ok(g) => g,
                Err(Fail::Token) => return self.set_state(AccountState::Attention(BAD_TOKEN.into())),
                Err(_) => {
                    self.set_state(AccountState::Offline(UNREACHABLE.into()));
                    failures += 1;
                    sleep(Duration::from_secs(1 << failures.min(6))).await;
                    continue;
                }
            };
            failures = 0;
            let began = Instant::now();
            let ended = match gateway.session_start_limit {
                None if person => self.listen_as_person(gateway.url).await,
                None => {
                    self.set_state(AccountState::Offline(UNREACHABLE.into()));
                    None
                }
                Some(starts) => match self.listen_as_bot(gateway.url, starts).await {
                    Ok(ended) => ended,
                    Err(wait) => {
                        sleep(wait).await;
                        continue;
                    }
                },
            };
            if let Some(why) = ended {
                return self.set_state(AccountState::Attention(why));
            }
            short = if began.elapsed() < STEADY { short } else { 0 };
            let wait = pause(short);
            short += 1;
            self.set_state(match short {
                1 => AccountState::Connecting,
                _ => AccountState::Offline(format!("Discord keeps ending the connection. Trying again in {}.", span(wait))),
            });
            sleep(wait).await;
        }
    }

    /// Follows a bot's gateway session until it is over. Answers why if there can be no other, or as an error how
    /// long to wait before the first.
    async fn listen_as_bot(self: &Arc<Self>, url: String, starts: Starts) -> std::result::Result<Option<String>, Duration> {
        let reset = Duration::from_millis(starts.reset_after);
        if starts.remaining == 0 {
            // Discord resets the token of a bot that goes on regardless.
            self.set_state(AccountState::Offline(format!(
                "This bot has connected too often today. Discord lets it again in {}.",
                span(reset)
            )));
            return Err(reset + Duration::from_secs(1));
        }
        let queue = InMemoryQueue::new(starts.max_concurrency.max(1), starts.remaining, reset, starts.total.max(starts.remaining));
        let intents = Intents::GUILDS
            | Intents::GUILD_MESSAGES
            | Intents::GUILD_MESSAGE_REACTIONS
            | Intents::DIRECT_MESSAGES
            | Intents::DIRECT_MESSAGE_REACTIONS
            | Intents::MESSAGE_CONTENT;
        let token = self.api.token().to_owned();
        let config = ConfigBuilder::new(token, intents).proxy_url(url).queue(queue).build();
        Ok(self.listen(Shard::with_config(ShardId::ONE, config)).await)
    }

    /// From now on, what is asked of a person's gateway connection goes here. A new one knows of nothing asked before.
    pub(crate) fn asks_go_to(&self, asks: mpsc::UnboundedSender<Id>) {
        *lock(&self.asks) = Some(asks);
        lock(&self.watched).clear();
    }

    /// The person looks at something in this server.
    fn watch(&self, guild: Id) {
        if self.api.person
            && let Some(asks) = lock(&self.asks).as_ref()
            && lock(&self.watched).insert(guild)
        {
            let _ = asks.send(guild);
        }
    }

    pub(crate) fn watched(&self) -> Vec<Id> {
        lock(&self.watched).iter().copied().collect()
    }

    /// Tells Discord up to where a person read a channel: one call at a time, and only the last for each channel.
    fn ack(self: &Arc<Self>, channel: Id, message: Id) {
        let mut acks = lock(&self.acks);
        if let Some(waiting) = acks.as_mut() {
            waiting.insert(channel, message);
            return;
        }
        *acks = Some(HashMap::from([(channel, message)]));
        let session = self.clone();
        self.rt.spawn(async move {
            loop {
                let (channel, message) = {
                    let mut acks = lock(&session.acks);
                    let next = acks.as_ref().and_then(|a| a.iter().next()).map(|(c, m)| (*c, *m));
                    let Some(next) = next.filter(|_| !session.stopped.load(Ordering::Relaxed)) else {
                        *acks = None;
                        return;
                    };
                    acks.as_mut().map(|a| a.remove(&next.0));
                    next
                };
                let path = format!("/channels/{channel}/messages/{message}/ack");
                // If it fails, only the person's other apps don't know.
                let _ = session.api.send("POST", &path, Some(json!({ "token": null }))).await;
            }
        });
    }

    /// Follows a gateway session, which resumes by itself, until it is over. Answers why if there can be no other.
    async fn listen(self: &Arc<Self>, mut shard: Shard) -> Option<String> {
        let mut closed = None;
        let (mut since, mut cuts) = (Instant::now(), 0);
        while let Some(told) = shard.next().await {
            match told {
                Ok(twilight_gateway::Message::Text(json)) => self.told(&json),
                Ok(twilight_gateway::Message::Close(frame)) => {
                    closed = frame.map(|f| f.code);
                    if shard.state() != ShardState::FatallyClosed {
                        self.set_state(AccountState::Connecting);
                        // The library would try to resume these for ever.
                        if matches!(closed, Some(4003 | 4007 | 4009)) || shard.session().is_none() {
                            return None;
                        }
                        cuts = if since.elapsed() < Duration::from_secs(60) { cuts + 1 } else { 0 };
                        if cuts > 0 {
                            sleep(Duration::from_secs(1 << (cuts - 1).min(6))).await;
                        }
                        since = Instant::now();
                    }
                }
                // The errors quote what was received, so they aren't printed.
                Err(_) if matches!(shard.state(), ShardState::Disconnected { .. }) => {
                    self.set_state(AccountState::Offline(UNREACHABLE.into()));
                }
                Err(_) => eprintln!("hurdling_cats_discord: an unreadable gateway event"),
            }
            // Discord ended the session. Going on would start another without a look at how many are left.
            if shard.session().is_none() && matches!(shard.state(), ShardState::Disconnected { reconnect_attempts: 0 }) {
                return None;
            }
        }
        Some(match closed {
            Some(4004) => BAD_TOKEN.into(),
            Some(4013 | 4014) => NO_INTENT.into(),
            code => format!("Discord ended the connection (code {}).", code.unwrap_or_default()),
        })
    }

    fn told(self: &Arc<Self>, json: &str) {
        #[derive(Deserialize)]
        struct Dispatch {
            #[serde(default)]
            t: Option<String>,
            #[serde(default)]
            d: Value,
        }
        let Ok(Dispatch { t: Some(name), d }) = serde_json::from_str(json) else { return };
        self.told_of(&name, d);
    }

    pub(crate) fn told_of(self: &Arc<Self>, name: &str, d: Value) {
        if self.event(name, d).is_err() {
            eprintln!("hurdling_cats_discord: an unreadable {name} event");
        }
    }

    fn event(self: &Arc<Self>, name: &str, d: Value) -> serde_json::Result<()> {
        let id = |name: &str| d[name].as_str().and_then(Id::parse).unwrap_or_default();
        let (channel, message, guild) = (id("channel_id"), id("message_id"), id("guild_id"));
        match name {
            "READY" if self.api.person => self.ready(d)?,
            "MESSAGE_ACK" => {
                let mentions = d["mention_count"].as_u64().map(|n| n.min(u32::MAX.into()) as u32);
                self.change(|w| w.read_elsewhere(channel, message, mentions, d["manual"] == true));
            }
            "CHANNEL_UNREAD_UPDATE" => {
                #[derive(Deserialize)]
                struct New {
                    id: Id,
                    last_message_id: Option<Id>,
                }
                let all: Vec<New> = serde_json::from_value(d["channel_unread_updates"].clone())?;
                self.change(|w| {
                    all.into_iter().filter_map(|n| Some((n.id, n.last_message_id?))).for_each(|(id, last)| w.something_new(id, last))
                });
            }
            "RELATIONSHIP_ADD" | "RELATIONSHIP_UPDATE" => {
                let r: Relationship = serde_json::from_value(d)?;
                self.change(|w| w.relationship(r));
            }
            "RELATIONSHIP_REMOVE" => self.change(|w| w.no_friend(id("id"))),
            "READY" => {
                let me: User = serde_json::from_value(d["user"].clone())?;
                let guilds: Vec<Id> = d["guilds"].as_array().into_iter().flatten().filter_map(|g| Id::parse(g["id"].as_str()?)).collect();
                self.change(|w| {
                    w.new_session(&guilds);
                    w.set_me(me);
                    w.set_state(AccountState::Online);
                });
                self.rt.spawn(self.clone().find_dms());
            }
            "RESUMED" => self.set_state(AccountState::Online),
            "GUILD_CREATE" if d["unavailable"] != true => {
                let g: Guild = serde_json::from_value(whole(d))?;
                self.find_myself(&g);
                let id = g.id;
                self.change(|w| w.guild(g));
                self.catch_up(Some(id));
                self.await_timeout(id);
            }
            "GUILD_UPDATE" => {
                let g = serde_json::from_value(whole(d))?;
                self.change(|w| w.guild_changed(g));
            }
            "GUILD_DELETE" => self.change(|w| w.guild_gone(id("id"), d["unavailable"] == true)),
            "GUILD_ROLE_CREATE" | "GUILD_ROLE_UPDATE" => {
                let role: Role = serde_json::from_value(d["role"].clone())?;
                self.change(|w| w.role(guild, role.id, Some(role)));
            }
            "GUILD_ROLE_DELETE" => self.change(|w| w.role(guild, id("role_id"), None)),
            "GUILD_MEMBER_UPDATE" => {
                let member: Member = serde_json::from_value(d)?;
                self.change(|w| w.member(guild, member));
                self.await_timeout(guild);
            }
            "CHANNEL_CREATE" | "CHANNEL_UPDATE" | "THREAD_CREATE" | "THREAD_UPDATE" => {
                let c = serde_json::from_value(d)?;
                self.change(|w| w.channel(c));
            }
            "CHANNEL_DELETE" | "THREAD_DELETE" => self.change(|w| w.channel_gone(id("id"))),
            "THREAD_LIST_SYNC" => {
                let threads: Vec<Channel> = serde_json::from_value(d["threads"].clone())?;
                self.change(|w| threads.into_iter().for_each(|t| w.channel(Channel { guild_id: Some(guild), ..t })));
            }
            "MESSAGE_CREATE" => {
                let m = serde_json::from_value(d)?;
                self.change(|w| w.message(m));
            }
            // Also comes without most of the message, when only a link's preview was added.
            "MESSAGE_UPDATE" if d["author"].is_object() => {
                let m = serde_json::from_value(d)?;
                self.change(|w| w.edited(m));
            }
            "MESSAGE_DELETE" => self.change(|w| w.deleted(channel, id("id"))),
            "MESSAGE_DELETE_BULK" => {
                let ids: Vec<Id> = serde_json::from_value(d["ids"].clone())?;
                self.change(|w| ids.into_iter().for_each(|id| w.deleted(channel, id)));
            }
            "MESSAGE_REACTION_ADD" | "MESSAGE_REACTION_REMOVE" => {
                let emoji: Emoji = serde_json::from_value(d["emoji"].clone())?;
                self.change(|w| w.told_reaction(channel, message, id("user_id"), emoji, name.ends_with("ADD")));
            }
            "MESSAGE_REACTION_REMOVE_EMOJI" => {
                let emoji: Emoji = serde_json::from_value(d["emoji"].clone())?;
                self.change(|w| w.reacted(channel, message, None, Some(emoji), false));
            }
            "MESSAGE_REACTION_REMOVE_ALL" => self.change(|w| w.reacted(channel, message, None, None, false)),
            _ => {}
        }
        Ok(())
    }

    /// A person's account is told at once of all it is in, and of what it has read.
    fn ready(self: &Arc<Self>, mut d: Value) -> serde_json::Result<()> {
        let me: User = serde_json::from_value(take(&mut d, "user"))?;
        let list = |v: Value| match v {
            Value::Array(all) => all,
            // With some versions, one level down.
            mut v => serde_json::from_value(take(&mut v, "entries")).unwrap_or_default(),
        };
        let guilds = list(take(&mut d, "guilds"));
        let ids: Vec<Id> = guilds.iter().filter_map(|g| Id::parse(g["id"].as_str()?)).collect();
        // One that is odd doesn't hide the others.
        fn each<T: serde::de::DeserializeOwned>(all: Vec<Value>) -> Vec<T> {
            let count = all.len();
            let read: Vec<T> = all.into_iter().filter_map(|v| serde_json::from_value(v).ok()).collect();
            if read.len() < count {
                eprintln!("hurdling_cats_discord: {} unreadable parts of READY", count - read.len());
            }
            read
        }
        let there = guilds.into_iter().filter(|g| g["unavailable"] != true).map(whole).collect();
        let guilds: Vec<Guild> = each(there);
        let chats: Vec<Channel> = each(list(take(&mut d, "private_channels")));
        let read: Vec<ReadState> = each(list(take(&mut d, "read_state")));
        let people: Vec<Relationship> = each(list(take(&mut d, "relationships")));
        for g in &guilds {
            self.find_myself(g);
        }
        let mine: Vec<Id> = guilds.iter().map(|g| g.id).collect();
        self.change(|w| {
            w.new_session(&ids);
            w.set_me(me);
            w.relationships(people);
            w.has_read(read);
            w.chats(chats);
            guilds.into_iter().for_each(|g| w.guild(g));
            w.set_state(AccountState::Online);
        });
        mine.into_iter().for_each(|g| self.await_timeout(g));
        Ok(())
    }

    /// Asks which roles the account has in a server, if Discord left that out. What it may do depends on them.
    fn find_myself(self: &Arc<Self>, g: &Guild) {
        if !self.api.person || self.world(|w| w.is_in(g)) {
            return;
        }
        let (session, guild) = (self.clone(), g.id);
        self.rt.spawn(async move {
            let Ok(_turn) = session.gate.acquire().await else { return };
            if let Ok(member) = session.api.get::<Member>(&format!("/users/@me/guilds/{guild}/member")).await {
                session.change(|w| w.member(guild, member));
            }
        });
    }

    /// Tells when the account may write again in a server that timed it out. Discord doesn't.
    fn await_timeout(self: &Arc<Self>, guild: Id) {
        let Some(wait) = self.world(|w| w.timeout(guild)) else { return };
        let session = Arc::downgrade(self);
        self.rt.spawn(async move {
            sleep(wait).await;
            if let Some(s) = session.upgrade() {
                s.change(|w| w.changes.insert(Change::List));
            }
        });
    }

    // --- fetching ---

    /// Discord doesn't list a bot's direct chats, so the known ones are asked for one by one.
    async fn find_dms(self: Arc<Self>) {
        for id in self.world(|w| w.saved.dms.clone()) {
            match self.api.get::<Channel>(&format!("/channels/{id}")).await {
                Ok(c) => self.change(|w| w.channel(c)),
                // Only if it is this chat that is refused: once forgotten, there is no finding it again.
                Err(Fail::Refused(404, _) | Fail::Refused(_, 50001)) => self.change(|w| w.dm_gone(id)),
                Err(_) => {}
            }
        }
        self.catch_up(None);
    }

    /// Fetches what is new in a server, or in the direct chats, so that it can be counted.
    fn catch_up(self: &Arc<Self>, of: Option<Id>) {
        for id in self.world(|w| w.behind(of)) {
            self.fetch(id, true);
        }
    }

    /// Fetches the newest page of a conversation, or the next older one. With `count`, goes on until all that is
    /// unread is there to be counted.
    fn fetch(self: &Arc<Self>, id: Id, count: bool) {
        let first = {
            let mut w = lock(&self.world);
            w.begin(id, count).map(|f| (f, w.era))
        };
        let Some(first) = first else { return };
        let session = self.clone();
        self.rt.spawn(async move {
            let mut next = Some(first);
            while let Some((fetch, era)) = next.take() {
                let Ok(_turn) = session.gate.acquire().await else { return };
                if session.stopped.load(Ordering::Relaxed) {
                    return;
                }
                let again = session.fetched(id, fetch, era).await;
                if again || count {
                    let mut w = lock(&session.world);
                    next = w.begin(id, count && !again).map(|f| (f, w.era));
                }
            }
        });
    }

    /// Answers whether what came is out of date already.
    async fn fetched(self: &Arc<Self>, id: Id, fetch: Fetch, era: u64) -> bool {
        let failed = match fetch {
            Fetch::Messages { before } => {
                let from = before.map(|b| format!("&before={b}")).unwrap_or_default();
                match self.api.get::<Vec<Value>>(&format!("/channels/{id}/messages?limit={PAGE}{from}")).await {
                    Ok(page) => {
                        let page: Vec<Message> = page.into_iter().map(readable).collect();
                        for thread in self.change(|w| w.unknown_threads(&page)) {
                            if let Ok(c) = self.api.get::<Channel>(&format!("/channels/{thread}")).await {
                                self.change(|w| w.channel(c));
                            }
                        }
                        return self.change(|w| w.page(id, before, era, page));
                    }
                    Err(e) => e,
                }
            }
            Fetch::Posts { before } => {
                #[derive(Deserialize)]
                struct Listing {
                    threads: Vec<Channel>,
                    #[serde(default)]
                    has_more: bool,
                }
                let from = before.map(|b| format!("&before={}", b.replace('+', "%2B"))).unwrap_or_default();
                match self.api.get::<Listing>(&format!("/channels/{id}/threads/archived/public?limit={PAGE}{from}")).await {
                    Ok(l) => {
                        self.change(|w| w.posts(id, era, l.threads, l.has_more));
                        return false;
                    }
                    Err(e) => e,
                }
            }
        };
        if failed == Fail::Unreachable {
            sleep(Duration::from_secs(1)).await;
        }
        let refused = matches!(failed, Fail::Refused(..) | Fail::Token | Fail::Captcha).then(|| failed.text());
        if refused.is_some() {
            eprintln!("hurdling_cats_discord: messages refused: {failed:?}");
        }
        self.change(|w| w.no_page(id, refused));
        false
    }

    async fn first_messages(self: Arc<Self>, forum: Id, posts: Vec<Id>) {
        let mut found = Vec::new();
        for post in posts {
            let Ok(_turn) = self.gate.acquire().await else { return };
            match self.api.message(post, post).await {
                Ok(m) => found.push(m),
                Err(Fail::Refused(..) | Fail::Captcha) => {}
                Err(_) => self.change(|w| w.unask(forum, post)),
            }
            // So that a long list fills in as it comes.
            if found.len() == 10 {
                let some = std::mem::take(&mut found);
                self.change(|w| some.into_iter().for_each(|m| w.first_message(forum, m)));
            }
        }
        self.change(|w| found.into_iter().for_each(|m| w.first_message(forum, m)));
    }

    // --- the contract's calls that do something ---

    pub fn window(self: &Arc<Self>, conversation: &str, before: Option<&str>, limit: u32) -> Result<Window> {
        let (window, fetch, posts) = lock(&self.world).window(conversation, before, limit);
        if let Some(guild) = self.world(|w| w.guild_of(conversation)) {
            self.watch(guild);
        }
        if let Some(id) = Id::parse(conversation) {
            if fetch {
                self.fetch(id, false);
            }
            if !posts.is_empty() {
                self.rt.spawn(self.clone().first_messages(id, posts));
            }
        }
        window
    }

    pub fn act(self: &Arc<Self>, conversation: &str, action: Action) -> Result<Option<String>> {
        let (answer, job) = self.change(|w| w.act(conversation, action))?;
        match job {
            Some(Job::Send(id)) => self.send_all(id),
            Some(Job::Read(channel, message)) => {
                self.ack(channel, message);
            }
            Some(Job::Order(order)) => drop(lock(&self.orders).as_ref().map(|o| o.send(order))),
            None => {}
        }
        Ok(answer)
    }

    /// Edits, deletions and reactions, one after the other so that the last one asked for wins.
    async fn carry_out(self: Arc<Self>, mut todo: mpsc::UnboundedReceiver<Order>) {
        while let Some(o) = todo.recv().await {
            if self.stopped.load(Ordering::Relaxed) {
                return;
            }
            if self.api.send(o.method, &o.path, o.body).await.is_ok() {
                continue;
            }
            // It was shown as done already.
            let channel = o.path.split('/').nth(2).and_then(Id::parse).unwrap_or_default();
            match self.api.message(channel, o.message).await {
                Ok(m) => self.change(|w| w.reread(o.place, o.message, Some(m))),
                Err(Fail::Refused(404, _)) => self.change(|w| w.reread(o.place, o.message, None)),
                Err(_) => self.change(|w| w.stale(o.place)),
            }
        }
    }

    /// Sends what waits in a conversation, in order.
    fn send_all(self: &Arc<Self>, conversation: Id) {
        if !lock(&self.sending).insert(conversation) {
            return;
        }
        let session = self.clone();
        self.rt.spawn(async move {
            loop {
                let next = {
                    // Together, so that a message queued now is seen here or starts another task.
                    let mut sending = lock(&session.sending);
                    let next = lock(&session.world).next_out(conversation).filter(|_| !session.stopped.load(Ordering::Relaxed));
                    if next.is_none() {
                        sending.remove(&conversation);
                    }
                    next
                };
                let Some((out, place, forum)) = next else { return };
                match session.send(&out, place, forum).await {
                    Ok(m) => session.change(|w| w.sent(&out, m)),
                    // Discord won't take this text, however often it is sent.
                    Err(e) => session.change(|w| w.not_sent(&out, !matches!(e, Fail::Refused(400, _)))),
                }
            }
        });
    }

    async fn send(self: &Arc<Self>, out: &world::Outgoing, place: world::Place, forum: bool) -> std::result::Result<Message, Fail> {
        let to = place.id;
        if forum {
            let body =
                json!({ "name": first_line(&out.text, 100), "message": { "content": out.text, "allowed_mentions": world::mentions() } });
            let mut post: Channel = read(self.api.send("POST", &format!("/channels/{to}/threads"), Some(body)).await?)?;
            let first = post.message.take().map(|m| *m);
            let id = post.id;
            self.change(|w| w.channel(post));
            return match first {
                Some(m) => Ok(m),
                None => self.api.message(id, id).await,
            };
        }
        if let Some(parent) = place.parent.filter(|_| !place.exists) {
            let name = self.world(|w| w.thread_name(place));
            match self.api.send("POST", &format!("/channels/{parent}/messages/{to}/threads"), Some(json!({ "name": name }))).await {
                Ok(c) => {
                    let c: Channel = read(c)?;
                    self.change(|w| w.channel(c));
                }
                // Someone was faster.
                Err(Fail::Refused(_, 160_004)) => {
                    let c: Channel = self.api.get(&format!("/channels/{to}")).await?;
                    self.change(|w| w.channel(c));
                }
                Err(e) => return Err(e),
            }
        }
        let mut body = json!({ "content": out.text, "nonce": out.nonce, "enforce_nonce": true, "allowed_mentions": world::mentions() });
        if let Some(id) = out.reply_to {
            body["message_reference"] = json!({ "message_id": id, "fail_if_not_exists": false });
        }
        let sent = self.api.send("POST", &format!("/channels/{to}/messages"), Some(body)).await?;
        read(sent)
    }

    pub async fn open_chat(self: &Arc<Self>, address: &str) -> Result<String> {
        let (person, chat) = self.world(|w| w.find_person(address))?;
        if let Some(id) = chat {
            return Ok(id.to_string());
        }
        let chat: Channel = self
            .api
            .ask(
                "POST",
                "/users/@me/channels",
                Some(if self.api.person { json!({ "recipients": [person] }) } else { json!({ "recipient_id": person }) }),
            )
            .await
            .map_err(failed)?;
        let id = chat.id;
        self.change(|w| {
            w.add_dm(id);
            w.channel(chat);
        });
        Ok(id.to_string())
    }

    pub async fn leave(self: &Arc<Self>, conversation: &str) -> Result<()> {
        let place = self.world(|w| w.place(conversation))?;
        if !self.world(|w| w.is_chat(place.id)) {
            return Err(world::not_possible(if self.api.person {
                "Discord only lets you leave a whole server. Do that in its own app."
            } else {
                "A bot can only leave a whole server. Someone who manages the server can remove it."
            }));
        }
        self.api.ask::<Value>("DELETE", &format!("/channels/{}", place.id), None).await.map_err(failed)?;
        self.change(|w| w.dm_gone(place.id));
        Ok(())
    }
}

fn take(from: &mut Value, name: &str) -> Value {
    from.get_mut(name).map(Value::take).unwrap_or_default()
}

/// A server with its name and such where bots get them. A person's account may be told them one level down.
fn whole(mut guild: Value) -> Value {
    if let Value::Object(inner) = take(&mut guild, "properties")
        && let Some(outer) = guild.as_object_mut()
    {
        inner.into_iter().filter(|(_, v)| !v.is_null()).for_each(|(k, v)| drop(outer.insert(k, v)));
    }
    guild
}

/// A message, or what can be said of one that doesn't look like any known.
fn readable(value: Value) -> Message {
    let id = |name: &str| value[name].as_str().and_then(Id::parse).unwrap_or_default();
    let (id, channel_id) = (id("id"), id("channel_id"));
    serde_json::from_value(value).unwrap_or_else(|_| {
        let author = User { username: "unknown".into(), ..User::default() };
        Message { id, channel_id, author, kind: u8::MAX, ..Message::default() }
    })
}

fn read<T: serde::de::DeserializeOwned>(value: Value) -> std::result::Result<T, Fail> {
    serde_json::from_value(value).map_err(|_| Fail::Unreachable)
}

fn failed(e: Fail) -> Error {
    let code = if e == Fail::Unreachable { Code::Unavailable } else { Code::Failed };
    Error::new(code, e.text())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_day_of_short_sessions_stays_far_below_discords_limit() {
        let day = Duration::from_secs(24 * 3600);
        let (mut at, mut sessions) = (Duration::ZERO, 0);
        while at < day {
            at += pause(sessions);
            sessions += 1;
        }
        assert!(sessions < 200, "{sessions}");
        assert!(day.as_secs() / (STEADY + pause(0)).as_secs() < 200);
    }
}
