//! A linked account. The provider's calls answer from `Chats` and `People`; `run` keeps them up to date and has
//! sent what they queued. It stays on the thread presage's futures need.

use crate::{
    Events,
    chats::{Chats, Job, Row, now_ms},
    interface::{contract::*, *},
    network::{Line, Trouble},
    translate::{self, Event, Name, Quoted, chat_id},
};
use futures_util::StreamExt as _;
use presage::{
    libsignal_service::{content::ContentBody, prelude::{ProfileKey, Uuid}, protocol::{Aci, ServiceId}, groups_v2::Role},
    model::messages::Received,
    proto::GroupContextV2,
    store::{ContentsStore as _, StateStore as _, Thread},
};
use presage_store_sqlite::SqliteStore;
use std::{
    cell::Cell, collections::{HashMap, HashSet}, future::pending, sync::{Arc, Mutex}, time::Duration,
};
use tokio::{sync::Notify, time::{sleep, timeout}};

const SEND: Duration = Duration::from_secs(90);
const RETRY: Duration = Duration::from_secs(5);
const MAX_RETRY: Duration = Duration::from_secs(300);
/// People are read again only so often while messages pour in.
const SETTLE: Duration = Duration::from_secs(2);
const UNLINKED: &str = "Signal no longer knows this device. Unlink it in Signal Settings, then link it again.";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Link {
    Connecting,
    Online,
    Offline,
    Unlinked,
    Outdated,
}

#[derive(Clone, Debug)]
pub struct Me {
    pub id: String,
    pub phone: String,
    pub device: Option<String>,
}

pub struct Session {
    pub me: Me,
    chats: Chats,
    events: Arc<dyn Events>,
    link: Mutex<Link>,
    people: Mutex<People>,
    read_receipts: Mutex<bool>,
    /// The message each `Send` request made. Held while sending, so a repeated request waits for the first.
    requests: Mutex<HashMap<(String, String), String>>,
    queued: Notify,
    expiring: Notify,
}

/// What presage's store knows of others, by service id and by conversation id.
#[derive(Default)]
struct People {
    persons: HashMap<String, Person>,
    groups: HashMap<String, Group>,
}

#[derive(Clone, Default)]
struct Person {
    name: Option<String>,
    phone: Option<String>,
    blocked: bool,
}

struct Group {
    key: [u8; 32],
    title: String,
    members: Vec<String>,
    admins: HashSet<String>,
    invited: bool,
    left: bool,
    blocked: bool,
}

fn impossible(what: &str) -> Error {
    Error::new(Code::NotPossible, what)
}

fn not_found(what: &str) -> Error {
    Error::new(Code::NotFound, what)
}

fn invalid(what: &str) -> Error {
    Error::new(Code::Invalid, what)
}

fn key(name: &Name, part: u32) -> String {
    if part == 0 { format!("{}.{}", name.author, name.ts) } else { format!("{}.{}.{part}", name.author, name.ts) }
}

fn is_phone(text: &str) -> bool {
    text.strip_prefix('+').is_some_and(|d| d.len() > 4 && d.bytes().all(|b| b.is_ascii_digit()))
}

/// `name.01`: an address, though presage gives it in a name's place.
fn is_username(text: &str) -> bool {
    text.rsplit_once('.').is_some_and(|(name, number)| {
        number.len() >= 2 && number.bytes().all(|b| b.is_ascii_digit())
            && !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    })
}

fn real_name(name: &str) -> Option<String> {
    let name = name.trim();
    (!name.is_empty() && !is_phone(name) && !is_username(name)).then(|| name.to_owned())
}

impl Session {
    pub async fn new(store: &SqliteStore, chats: Chats, events: Arc<dyn Events>) -> std::result::Result<Arc<Self>, String> {
        let account = store.load_registration_data().await.map_err(|e| e.to_string())?.ok_or("Signal's store has no account.")?;
        let phone: String = account.phone_number.to_string().chars().filter(|c| c.is_ascii_digit() || *c == '+').collect();
        let me = Me { id: ServiceId::from(account.service_ids.aci()).service_id_string(), phone, device: account.device_name().map(Into::into) };
        chats.expire().map_err(|e| e.message)?;
        let s = Arc::new(Self {
            me, chats, events, link: Mutex::new(Link::Connecting), people: Mutex::default(), read_receipts: Mutex::new(false),
            requests: Mutex::default(), queued: Notify::new(), expiring: Notify::new(),
        });
        s.read_people(store).await;
        s.take_leftovers(store).await;
        Ok(s)
    }

    // The provider's calls.

    pub fn link(&self) -> Link {
        self.link.lock().unwrap().clone()
    }

    pub fn read_receipts(&self) -> bool {
        *self.read_receipts.lock().unwrap()
    }

    pub fn account(&self) -> Account {
        let state = match self.link() {
            Link::Connecting => AccountState::Connecting,
            Link::Online => AccountState::Online,
            Link::Offline => AccountState::Offline("Signal can't be reached.".into()),
            Link::Unlinked => AccountState::Attention(UNLINKED.into()),
            Link::Outdated => AccountState::Attention("Signal no longer accepts this version. Update the Signal adapter.".into()),
        };
        Account { id: self.me.id.clone(), address: self.me.phone.clone(), name: self.people.lock().unwrap().name(&self.me.id), state }
    }

    pub fn conversations(&self) -> Result<Vec<Conversation>> {
        let shown = self.chats.shown()?;
        let people = self.people.lock().unwrap();
        // Groups we are in are there without a message; those we left only while something is kept of them.
        let quiet = people.groups.iter().filter(|(id, g)| !g.left && !shown.iter().any(|(c, _)| c == *id)).map(|(id, _)| id.clone());
        shown.iter().map(|(id, _)| id.clone()).chain(quiet).map(|id| {
            let newest = self.chats.rows(&id, None, 1)?.pop();
            let counts = self.chats.summary(&id)?;
            let group = id.starts_with("group-");
            Ok(Conversation {
                name: if group { people.groups.get(&id).map(|g| g.title.clone()).unwrap_or_default() }
                      else if id == self.me.id { "Note to Self".into() }
                      else { people.name(&id).unwrap_or_default() },
                kind: if group { Kind::Group } else { Kind::Direct },
                peer: (!group).then(|| people.address(&self.me, &id)),
                state: people.state(&id),
                security: "End-to-end encrypted".into(),
                unread: counts.unread,
                mentions: if group { counts.mentions } else { counts.unread },
                unread_threads: 0,
                marked_unread: false,
                activity_ms: newest.as_ref().map_or(0, |r| r.at),
                preview: newest.map(|r| translate::preview(&r.body)),
                id,
            })
        }).collect()
    }

    pub fn members(&self, chat: &str) -> Result<Vec<Sender>> {
        self.state(chat)?;
        let people = self.people.lock().unwrap();
        let mut ids = match people.groups.get(chat) {
            Some(g) => g.members.clone(),
            None if chat.starts_with("group-") => vec![],
            None => vec![chat.to_owned()],
        };
        if !chat.starts_with("group-") && chat != self.me.id {
            ids.push(self.me.id.clone());
        }
        Ok(ids.iter().map(|id| people.sender(&self.me, id)).collect())
    }

    pub fn window(&self, chat: &str, before: Option<&str>, limit: u32) -> Result<Window> {
        let writable = self.writable(&self.state(chat)?).is_ok();
        let before = before.map(|key| self.row(chat, key)).transpose()?;
        let limit = limit.clamp(1, MAX_WINDOW);
        let mut rows = self.chats.rows(chat, before.as_ref(), limit + 1)?;
        let more = rows.len() > limit as usize;
        if more {
            rows.remove(0);
        }
        let read_to = match self.chats.first_unread(chat)? {
            Some(first) => self.chats.rows(chat, Some(&first), 1)?.pop(),
            None => self.chats.rows(chat, None, 1)?.pop(),
        };
        let read_to = read_to.filter(|r| rows.iter().any(|w| w.id == r.id)).map(|r| key(&r.name, r.part));
        let quoted = rows.iter().map(|r| match &r.quote {
            Some(q) => self.chats.row(chat, &q.name, 0),
            None => Ok(None),
        }).collect::<Result<Vec<_>>>()?;
        let people = self.people.lock().unwrap();
        let messages = rows.into_iter().zip(quoted).map(|(row, held)| self.message(&people, row, held, writable)).collect();
        // Signal gives a new device no history, and doesn't say whether there was any.
        Ok(Window { messages, older: if more { Older::More } else { Older::Gone }, read_to })
    }

    fn message(&self, people: &People, row: Row, held: Option<Row>, writable: bool) -> Message {
        let mut reactions: Vec<Reaction> = Vec::new();
        for (who, emoji) in &row.reactions {
            let mine = *who == self.me.id;
            match reactions.iter_mut().find(|r| r.emoji == *emoji) {
                Some(r) => (r.count, r.mine) = (r.count + 1, r.mine || mine),
                None => reactions.push(Reaction { emoji: emoji.clone(), count: 1, mine }),
            }
        }
        Message {
            key: key(&row.name, row.part),
            sender: people.sender(&self.me, &row.name.author),
            timestamp_ms: row.at,
            can: if writable { can(&row) } else { vec![] },
            reply_to: row.quote.map(|q| Quote {
                sender: people.name(&q.name.author).or_else(|| Some(people.address(&self.me, &q.name.author))),
                preview: held.as_ref().map(|r| translate::preview(&r.body)).or(q.text),
                key: held.map(|r| key(&r.name, 0)),
            }),
            edited: row.revisions > 0,
            body: row.body, reactions, sent: row.sent, thread: None,
        }
    }

    pub fn act(&self, chat: &str, action: Action) -> Result<Option<String>> {
        let state = self.state(chat)?;
        let allowed = |key: &str, wanted: Can| {
            let row = self.row(chat, key)?;
            if self.writable(&state).is_ok() && can(&row).contains(&wanted) { Ok(row) } else { Err(impossible("This can't be done to that message.")) }
        };
        let not_empty = |text: &str| if text.trim().is_empty() { Err(invalid("The message is empty.")) } else { Ok(()) };
        match action {
            Action::Send { text, reply_to, request } => {
                not_empty(&text)?;
                let mut requests = self.requests.lock().unwrap();
                let at = (chat.to_owned(), request);
                if let Some(key) = requests.get(&at) {
                    return Ok(Some(key.clone()));
                }
                self.writable(&state)?;
                let quote = reply_to.map(|key| allowed(&key, Can::Reply)).transpose()?
                    .map(|r| Quoted { text: Some(translate::preview(&r.body)), name: r.name });
                self.chats.show(chat, self.people.lock().unwrap().groups.get(chat).map(|g| g.key))?;
                let ts = self.chats.say(chat, &self.me.id, text, quote)?;
                let key = key(&Name { author: self.me.id.clone(), ts }, 0);
                requests.insert(at, key.clone());
                drop(requests);
                self.queued.notify_one();
                self.changed(chat);
                return Ok(Some(key));
            }
            Action::Retry { key } => {
                let row = self.row(chat, &key)?;
                if row.sent != Some(Sent::Failed { retry: true }) {
                    return Err(impossible("This message didn't fail."));
                }
                self.writable(&state)?;
                self.chats.sent(chat, &self.me.id, row.name.ts, &Sent::Queued, None)?;
                self.post(chat, &Job::Message { ts: row.name.ts })?;
            }
            Action::Edit { key, text } => {
                let row = allowed(&key, Can::Edit)?;
                not_empty(&text)?;
                let Body::Text { plain: was, .. } = row.body else { return Err(impossible("Only text can be edited.")) };
                let revision = now_ms().max(row.latest + 1);
                self.chats.set_body(chat, &row.name, &Body::text(text))?;
                self.chats.add_revision(chat, &row.name, revision)?;
                self.post(chat, &Job::Edit { ts: row.name.ts, revision, was })?;
            }
            Action::Delete { key } => {
                let row = allowed(&key, Can::Delete)?;
                // One that was never sent has nobody to be told.
                if matches!(row.sent, Some(Sent::Failed { .. })) {
                    self.chats.remove(chat, &row.name)?;
                } else {
                    self.chats.set_body(chat, &row.name, &Body::Deleted)?;
                    self.post(chat, &Job::Delete { ts: row.name.ts, was: row.body })?;
                }
            }
            Action::React { key, emoji, on } => {
                let row = allowed(&key, Can::React)?;
                if emoji.is_empty() {
                    return Err(invalid("No emoji was given."));
                }
                let now = row.reactions.iter().find(|(who, _)| *who == self.me.id).map(|(_, e)| e.clone());
                if (now.as_ref() == Some(&emoji)) != on {
                    // Signal keeps one reaction a person: another emoji replaces it.
                    let was = self.chats.react(chat, &row.name, &self.me.id, on.then_some(emoji.as_str()))?;
                    self.post(chat, &Job::React { target: row.name, emoji, remove: !on, was })?;
                }
            }
            Action::MarkRead { key } => {
                let row = self.row(chat, &key)?;
                let messages = self.chats.read_up_to(chat, &row, now_ms())?;
                self.expiring.notify_one();
                if messages.is_empty() {
                    return Ok(None);
                }
                self.post(chat, &Job::Read { messages })?;
            }
            Action::MarkUnread { .. } => return Err(impossible("Signal's phone app doesn't tell linked devices about this.")),
            Action::Thread { .. } => {
                return Err(impossible("Signal has no threads."));
            }
        }
        self.changed(chat);
        Ok(None)
    }

    pub fn show(&self, person: &str) -> Result<String> {
        self.chats.show(person, None)?;
        self.events.conversations_changed(&self.me.id);
        Ok(person.into())
    }

    /// Whom an address means, if that can be known without asking Signal. `None` for a username, which can't.
    pub fn person(&self, address: &str) -> Result<Option<String>> {
        let address = address.trim();
        let people = self.people.lock().unwrap();
        if let Some(person) = ServiceId::parse_from_service_id_string(address) {
            return Ok(Some(person.service_id_string()));
        }
        let number: String = address.chars().filter(|c| !matches!(c, ' ' | '-' | '(' | ')' | '.' | '/')).collect();
        if is_phone(&number) {
            if number == self.me.phone {
                return Ok(Some(self.me.id.clone()));
            }
            return people.persons.iter().find(|(_, p)| p.phone.as_deref() == Some(&*number)).map(|(id, _)| Some(id.clone()))
                .ok_or_else(|| not_found("None of your Signal contacts has this number. Write to them from your phone first, or use their username."));
        }
        if is_username(address) {
            return Ok(None);
        }
        let mut named = people.persons.iter().filter(|(_, p)| p.name.as_ref().is_some_and(|n| n.to_lowercase() == address.to_lowercase()));
        match (named.next(), named.next()) {
            (Some((id, _)), None) => Ok(Some(id.clone())),
            (Some(_), Some(_)) => Err(invalid("Several contacts have this name. Use a phone number or username.")),
            _ => Err(invalid("That isn't a phone number with its country code, a username such as name.01, or the name of a contact.")),
        }
    }

    pub fn leave(&self, chat: &str) -> Result<()> {
        match self.state(chat)? {
            ConversationState::Ended(_) => {
                self.chats.forget(chat)?;
                self.events.conversations_changed(&self.me.id);
                Ok(())
            }
            _ if chat.starts_with("group-") => Err(impossible("Leave this group in Signal on your phone.")),
            _ => Err(impossible("A chat with one person can't be left. Block them in Signal on your phone instead.")),
        }
    }

    pub fn state(&self, chat: &str) -> Result<ConversationState> {
        let people = self.people.lock().unwrap();
        if people.groups.contains_key(chat) || self.chats.shown()?.iter().any(|(id, _)| id == chat) {
            Ok(people.state(chat))
        } else {
            Err(not_found("no such conversation"))
        }
    }

    fn writable(&self, state: &ConversationState) -> Result<()> {
        match state {
            ConversationState::ReadOnly(why) | ConversationState::Ended(why) => Err(impossible(why)),
            _ if self.link() == Link::Unlinked => Err(impossible(UNLINKED)),
            _ => Ok(()),
        }
    }

    fn row(&self, chat: &str, key: &str) -> Result<Row> {
        let missing = || not_found("no such message");
        let mut parts = key.split('.');
        let (author, ts) = (parts.next().ok_or_else(missing)?, parts.next().and_then(|t| t.parse().ok()).ok_or_else(missing)?);
        let part = parts.next().map_or(Ok(0), str::parse).map_err(|_| missing())?;
        self.chats.row(chat, &Name { author: author.into(), ts }, part)?.ok_or_else(missing)
    }

    fn post(&self, chat: &str, job: &Job) -> Result<()> {
        self.chats.post(chat, job)?;
        self.queued.notify_one();
        Ok(())
    }

    fn changed(&self, chat: &str) {
        self.events.changed(&self.me.id, chat);
    }

    fn set_link(&self, link: Link) {
        let was = std::mem::replace(&mut *self.link.lock().unwrap(), link.clone());
        if was != link {
            self.events.accounts_changed();
            self.events.settings_changed();
            self.queued.notify_one();
        }
    }

    // What runs beside the calls.

    /// Until it is dropped. Closing the store is the caller's.
    pub async fn run(&self, line: impl Line, store: SqliteStore) {
        let stale = Notify::new();
        // The first look for names waits for the first connection.
        tokio::join!(self.receive(&line, &store, &stale), self.send(&line, &store), self.expire(), self.keep_people(&line, &store, &stale));
    }

    async fn receive(&self, line: &impl Line, store: &SqliteStore, stale: &Notify) {
        let mut wait = RETRY;
        loop {
            match line.receive().await {
                Ok(mut arriving) => {
                    while let Some(received) = arriving.next().await {
                        match received {
                            // Only now may we send: before, keys of others may still be under way.
                            Received::QueueEmpty => {
                                wait = RETRY;
                                self.set_link(Link::Online);
                                stale.notify_one();
                            }
                            Received::Content(content) => self.take(&content, store, stale).await,
                            Received::DecryptionError(from) => self.undecryptable(from),
                        }
                    }
                    self.set_link(Link::Connecting);
                }
                Err(trouble) => {
                    self.note(&trouble);
                    if matches!(trouble, Trouble::Unlinked | Trouble::Outdated) {
                        return;
                    }
                    self.set_link(Link::Offline);
                }
            }
            sleep(wait).await;
            wait = (wait * 2).min(MAX_RETRY);
        }
    }

    fn note(&self, trouble: &Trouble) {
        match trouble {
            Trouble::Unlinked => self.set_link(Link::Unlinked),
            Trouble::Outdated => self.set_link(Link::Outdated),
            _ => {}
        }
    }

    /// Moves a message from presage's store to ours, where edits and deletions reach it and it can disappear.
    async fn take(&self, content: &presage::libsignal_service::prelude::Content, store: &SqliteStore, stale: &Notify) {
        let sender = content.metadata.sender.service_id_string();
        let thread = Thread::try_from(content).ok();
        if let Some(Thread::Group(key)) = &thread {
            let id = chat_id(&Thread::Group(*key));
            let known = |s: &Self| s.people.lock().unwrap().groups.get(&id).map(|g| g.members.contains(&sender));
            if known(self) != Some(true) {
                self.read_people(store).await;
            }
            // Whoever was in a group still has its key.
            if known(self) == Some(false) && sender != self.me.id {
                self.clear(store, thread.as_ref()).await;
                return;
            }
            let _ = self.chats.show(&id, Some(*key));
        }
        let events = translate::arrived(content, &self.me.id, &|id| self.people.lock().unwrap().name(id));
        let mut chats: Vec<String> = Vec::new();
        for (chat, event) in &events {
            if *event == Event::People {
                stale.notify_one();
            }
            let admin = matches!(event, Event::AdminDelete { by, .. }
                if self.people.lock().unwrap().groups.get(chat).is_some_and(|g| g.admins.contains(by)));
            match self.chats.take(chat, &self.me.id, event, admin) {
                Ok(changed) => chats.extend(changed),
                // It stays in presage's store, and is tried again at the next start.
                Err(_) => return,
            }
        }
        self.clear(store, thread.as_ref()).await;
        if self.people.lock().unwrap().name(&sender).is_none() || matches!(content.body, ContentBody::DataMessage(ref m) if m.group_v2.as_ref().is_some_and(|g| g.group_change.is_some())) {
            stale.notify_one();
        }
        if !chats.is_empty() {
            self.expiring.notify_one();
        }
        for chat in chats {
            self.changed(&chat);
        }
    }

    async fn clear(&self, store: &SqliteStore, thread: Option<&Thread>) {
        if let Some(thread) = thread {
            let _ = store.clone().clear_thread(thread).await;
        }
    }

    /// Messages that had reached presage's store and not ours when the adapter stopped.
    async fn take_leftovers(&self, store: &SqliteStore) {
        let mut threads: Vec<Thread> = Vec::new();
        {
            let people = self.people.lock().unwrap();
            threads.extend(people.groups.values().map(|g| Thread::Group(g.key)));
            threads.extend(people.persons.keys().chain([&self.me.id]).filter_map(|id| ServiceId::parse_from_service_id_string(id)).map(Thread::Contact));
        }
        let stale = Notify::new();
        for thread in threads {
            let Ok(left) = store.messages(&thread, ..).await else { continue };
            for content in left.rev().flatten() {
                self.take(&content, store, &stale).await;
            }
        }
    }

    /// presage says only who it was: not in which chat, nor whether it was their message or ours.
    fn undecryptable(&self, from: ServiceId) {
        let from = from.service_id_string();
        let new = translate::New {
            name: Name { author: from.clone(), ts: now_ms() },
            bodies: vec![Body::Notice("A message between you couldn't be decrypted. It may have been in a group. Ask for it again.".into())],
            quote: None, mentions_me: false, expire: None, expire_from: None, news: true,
        };
        if self.chats.take(&from, &self.me.id, &Event::Message(new.into()), false).is_ok() {
            self.changed(&from);
        }
    }

    async fn send(&self, line: &impl Line, store: &SqliteStore) {
        loop {
            let job = if self.link() == Link::Online { self.chats.next_job().ok().flatten() } else { None };
            let Some((id, chat, job)) = job else {
                self.queued.notified().await;
                continue;
            };
            let done = match self.thread(&chat) {
                Some(to) => timeout(SEND, self.carry_out(line, store, &to, &chat, &job)).await
                    .unwrap_or_else(|_| Err(Trouble::Other("Signal didn't answer.".into()))),
                None => Err(Trouble::NoSuchPerson),
            };
            if let Err(trouble) = &done {
                self.note(trouble);
                let _ = self.undo(&chat, &job, trouble);
            }
            if self.chats.done(id).is_err() {
                // Sent, but not struck off: the same timestamp makes a second one harmless.
                sleep(RETRY).await;
            }
            self.clear(store, self.thread(&chat).as_ref()).await;
            self.changed(&chat);
        }
    }

    fn thread(&self, chat: &str) -> Option<Thread> {
        if !chat.starts_with("group-") {
            return ServiceId::parse_from_service_id_string(chat).map(Thread::Contact);
        }
        let known = self.people.lock().unwrap().groups.get(chat).map(|g| g.key);
        known.or_else(|| self.chats.shown().ok()?.into_iter().find(|(id, _)| id == chat)?.1).map(Thread::Group)
    }

    async fn carry_out(&self, line: &impl Line, store: &SqliteStore, to: &Thread, chat: &str, job: &Job) -> std::result::Result<(), Trouble> {
        let own = |ts: u64| Name { author: self.me.id.clone(), ts };
        let held = |e: Error| Trouble::Other(e.message);
        match job {
            Job::Message { ts } => {
                let Some(row) = self.chats.row(chat, &own(*ts), 0).map_err(held)? else { return Ok(()) };
                // Deleted while it waited.
                let Body::Text { plain, .. } = row.body else { return Ok(()) };
                let timer = store.expire_timer(to).await.ok().flatten().map(|t| t.0).filter(|&t| t > 0);
                line.send(to, translate::message(plain, row.quote.as_ref(), *ts).into(), *ts).await?;
                self.chats.sent(chat, &self.me.id, *ts, &Sent::Accepted, timer).map_err(held)?;
                self.expiring.notify_one();
            }
            Job::Edit { ts, revision, .. } => {
                let Some(row) = self.chats.row(chat, &own(*ts), 0).map_err(held)? else { return Ok(()) };
                let Body::Text { plain, .. } = row.body else { return Ok(()) };
                if matches!(row.sent, Some(Sent::Failed { .. })) {
                    return Ok(());
                }
                let timer = store.expire_timer(to).await.ok().flatten();
                let group = match to {
                    Thread::Group(key) => Some(GroupContextV2 {
                        master_key: Some(key.to_vec()),
                        revision: store.group(*key).await.ok().flatten().map(|g| g.revision),
                        group_change: None,
                    }),
                    Thread::Contact(_) => None,
                };
                let target = self.chats.revision_before(chat, &own(*ts), *revision).map_err(held)?;
                line.send(to, translate::edit(target, plain, *revision, timer, group).into(), *revision).await?;
            }
            Job::Delete { ts, .. } => line.send(to, translate::delete(*ts).into(), now_ms()).await?,
            Job::React { target, emoji, remove, .. } => line.send(to, translate::reaction(target, emoji.clone(), *remove).into(), now_ms()).await?,
            Job::Read { messages } => {
                let me = ServiceId::parse_from_service_id_string(&self.me.id).ok_or(Trouble::NoSuchPerson)?;
                line.send(&Thread::Contact(me), translate::read_elsewhere(messages).into(), now_ms()).await?;
                // A stranger learns that we read them only once we have answered.
                let open = self.state(chat).is_ok_and(|s| s == ConversationState::Joined);
                if open && self.read_receipts() && (matches!(to, Thread::Group(_)) || self.chats.wrote_in(chat).map_err(held)?) {
                    let mut by_author: HashMap<&str, Vec<u64>> = HashMap::new();
                    messages.iter().for_each(|m| by_author.entry(&m.author).or_default().push(m.ts));
                    for (author, stamps) in by_author {
                        if let Some(author) = ServiceId::parse_from_service_id_string(author) {
                            line.send(&Thread::Contact(author), translate::read_receipt(stamps).into(), now_ms()).await?;
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// Shows what didn't happen. For anything but a message, the contract has no way to: it goes back to what it was.
    fn undo(&self, chat: &str, job: &Job, trouble: &Trouble) -> Result<()> {
        let own = |ts: u64| Name { author: self.me.id.clone(), ts };
        match job {
            Job::Message { ts } => self.chats.sent(chat, &self.me.id, *ts, &Sent::Failed { retry: *trouble != Trouble::NoSuchPerson }, None),
            Job::Edit { ts, revision, was } => {
                self.chats.set_body(chat, &own(*ts), &Body::text(was))?;
                self.chats.drop_revision(chat, &self.me.id, *revision)
            }
            Job::Delete { ts, was } => self.chats.set_body(chat, &own(*ts), was),
            Job::React { target, was, .. } => self.chats.react(chat, target, &self.me.id, was.as_deref()).map(drop),
            Job::Read { .. } => Ok(()),
        }
    }

    async fn expire(&self) {
        loop {
            let wait = match self.chats.next_expiry() {
                // Not longer than an hour, as the clock may stand still while the computer sleeps.
                Ok(Some(at)) => Some(Duration::from_millis(at.saturating_sub(now_ms())).min(Duration::from_secs(3600))),
                Ok(None) => None,
                Err(_) => Some(RETRY),
            };
            tokio::select! {
                () = self.expiring.notified() => {}
                () = async { match wait { Some(wait) => sleep(wait).await, None => pending().await } } => {}
            }
            for chat in self.chats.expire().unwrap_or_default() {
                self.changed(&chat);
            }
        }
    }

    async fn keep_people(&self, line: &impl Line, store: &SqliteStore, stale: &Notify) {
        let asked = Cell::new(false);
        let mut unnamed: HashSet<Uuid> = HashSet::new();
        loop {
            stale.notified().await;
            sleep(SETTLE).await;
            self.read_people(store).await;
            for (person, key) in self.nameless(store, !asked.replace(true)).await {
                // Once for each start: some have no name, and some keys no longer fit.
                if self.link() != Link::Online || !unnamed.insert(person) {
                    continue;
                }
                if let Ok(name) = line.name(person, key).await {
                    let _ = self.chats.keep_name(&ServiceId::from(Aci::from(person)).service_id_string(), name.as_deref().unwrap_or_default());
                    stale.notify_one();
                }
            }
        }
    }

    /// Ourselves, whose name may have changed since the last start, and the members of groups who are no contacts.
    async fn nameless(&self, store: &SqliteStore, me_too: bool) -> Vec<(Uuid, ProfileKey)> {
        let mut found = Vec::new();
        if me_too && let Ok(Some(account)) = store.load_registration_data().await {
            found.push((account.service_ids.aci, account.profile_key()));
        }
        let Ok(groups) = store.groups().await else { return found };
        let people = self.people.lock().unwrap();
        for member in groups.flatten().flat_map(|(_, g)| g.members) {
            if people.name(&ServiceId::from(member.aci).service_id_string()).is_none() {
                found.push((member.aci.into(), member.profile_key));
            }
        }
        found
    }

    async fn read_people(&self, store: &SqliteStore) {
        if let Ok(Some(settings)) = store.load_settings().await {
            *self.read_receipts.lock().unwrap() = settings.read_receipts;
        }
        let (Ok(contacts), Ok(groups)) = (store.contacts().await, store.groups().await) else { return };
        let blocked: HashSet<String> = store.blocked().await.unwrap_or_default().iter().map(chat_id).collect();
        let mut people = People::default();
        for (id, name) in self.chats.names().unwrap_or_default() {
            people.persons.entry(id).or_default().name = real_name(&name);
        }
        for c in contacts.flatten() {
            let id = ServiceId::from(Aci::from(c.uuid)).service_id_string();
            let person = people.persons.entry(id).or_default();
            person.name = real_name(&c.name).or(person.name.take());
            person.phone = c.phone_number.map(|p| p.to_string().chars().filter(|c| c.is_ascii_digit() || *c == '+').collect());
        }
        for (key, g) in groups.flatten() {
            let id = chat_id(&Thread::Group(key));
            let name = |aci: Aci| ServiceId::from(aci).service_id_string();
            let members: Vec<String> = g.members.iter().map(|m| name(m.aci)).collect();
            let invited = g.pending_members.iter().any(|m| self.me.id == name(m.uuid.into()));
            people.groups.insert(id.clone(), Group {
                key,
                title: g.title,
                admins: g.members.iter().filter(|m| m.role == Role::Administrator).map(|m| name(m.aci)).collect(),
                left: !invited && !members.contains(&self.me.id) || store.is_group_left(key).await.unwrap_or(false),
                invited, members,
                blocked: blocked.contains(&id),
            });
        }
        for id in blocked {
            people.persons.entry(id).or_default().blocked = true;
        }
        *self.people.lock().unwrap() = people;
        self.events.conversations_changed(&self.me.id);
        self.events.accounts_changed();
        self.events.settings_changed();
    }
}

fn can(row: &Row) -> Vec<Can> {
    translate::can(&row.body, row.mine, row.part == 0, matches!(row.sent, Some(Sent::Failed { .. })), row.revisions, row.name.ts, now_ms())
}

impl People {
    fn name(&self, id: &str) -> Option<String> {
        self.persons.get(id)?.name.clone()
    }

    fn address(&self, me: &Me, id: &str) -> String {
        if id == me.id {
            return me.phone.clone();
        }
        self.persons.get(id).and_then(|p| p.phone.clone()).unwrap_or_else(|| id.to_owned())
    }

    fn sender(&self, me: &Me, id: &str) -> Sender {
        Sender { address: self.address(me, id), name: self.name(id), me: id == me.id }
    }

    fn state(&self, chat: &str) -> ConversationState {
        match self.groups.get(chat) {
            Some(g) if g.left => ConversationState::Ended("You are no longer in this group.".into()),
            Some(g) if g.invited => ConversationState::ReadOnly("You were invited. Accept it in Signal on your phone.".into()),
            Some(g) if g.blocked => ConversationState::ReadOnly("You blocked this group.".into()),
            None if self.persons.get(chat).is_some_and(|p| p.blocked) => ConversationState::ReadOnly("You blocked this person.".into()),
            _ => ConversationState::Joined,
        }
    }
}
