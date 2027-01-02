//! A linked account. The provider's calls answer from `Chats` and `People`; `run` keeps them up to date and has
//! sent what they queued. It stays on the thread presage's futures need.

use crate::{
    Events,
    chats::{Chats, Job, Row, now_ms},
    history::{Archive, Broken, History},
    interface::{contract::*, *},
    network::{Line, Offer, Trouble},
    secrets::Key,
    translate::{self, Event, Name, Part, Picture, Quoted, chat_id},
};
use base64::{Engine as _, prelude::BASE64_STANDARD as BASE64};
use futures_util::StreamExt as _;
use presage::{
    libsignal_service::{
        content::ContentBody,
        groups_v2::Role,
        prelude::{Content, ProfileKey, Uuid},
        protocol::{Aci, ServiceId},
    },
    model::{contacts::Contact, messages::Received},
    proto::{AttachmentPointer, GroupContextV2, sync_message},
    store::{ContentsStore as _, StateStore as _, Thread},
};
use presage_store_sqlite::SqliteStore;
use std::{
    cell::Cell,
    collections::{HashMap, HashSet},
    future::pending,
    sync::{Arc, Mutex, mpsc as blocking},
    time::Duration,
};
use tokio::{
    sync::{Notify, mpsc},
    task::yield_now,
    time::{sleep, timeout},
};

/// How long sending may take, and how much longer for each member of a group, as each is sent their own.
const SEND: Duration = Duration::from_secs(90);
const SEND_EACH: Duration = Duration::from_secs(5);
/// How many bytes of a file go through a slow line in a second.
const SLOW: u64 = 16 << 10;
/// How often the phone is asked for its contacts until it answers. It may be off.
const ASK: Duration = Duration::from_secs(300);
const RETRY: Duration = Duration::from_secs(5);
const MAX_RETRY: Duration = Duration::from_secs(300);
/// People are read again only so often while messages pour in.
const SETTLE: Duration = Duration::from_secs(2);
/// How many parts of the phone's archive are read at once. Calls wait that long, as does what arrives.
const PARTS: u64 = 500;
/// Of how many messages the phone is told at once that they were read.
const READ: usize = 500;
const WAITING: &str = "Waiting for your phone to say whether messages here disappear. Open Signal on it.";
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

pub type Fetched = std::result::Result<(), Trouble>;

pub struct Session {
    pub me: Me,
    chats: Chats,
    events: Arc<dyn Events>,
    link: Mutex<Link>,
    people: Mutex<People>,
    read_receipts: Mutex<bool>,
    /// For as long as `requests` is remembered.
    run: String,
    /// The message each `Send` request made. Held while sending, so a repeated request waits for the first.
    requests: Mutex<HashMap<(String, String), String>>,
    /// Who waits for a picture that is being downloaded, by its row.
    fetching: Mutex<HashMap<i64, Vec<blocking::Sender<Fetched>>>>,
    queued: Notify,
    expiring: Notify,
    /// Contact lists the phone sent, and whether each has them all. Fetched one after the other.
    lists: Mutex<Vec<(AttachmentPointer, bool)>>,
    listed: Notify,
    /// What was said of messages while the phone's archive is awaited, which may hold them. `None` otherwise.
    held: Mutex<Option<Vec<Content>>>,
}

/// What presage's store knows of others, by service id and by conversation id.
#[derive(Default)]
struct People {
    persons: HashMap<String, Person>,
    groups: HashMap<String, Group>,
    /// Groups that only the phone's archive had.
    left: HashSet<String>,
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
        number.len() >= 2
            && number.bytes().all(|b| b.is_ascii_digit())
            && !name.is_empty()
            && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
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
        let me =
            Me { id: ServiceId::from(account.service_ids.aci()).service_id_string(), phone, device: account.device_name().map(Into::into) };
        let awaited = chats.expected().map_err(|e| e.message)?.is_some();
        let s = Arc::new(Self {
            me,
            chats,
            events,
            link: Mutex::new(Link::Connecting),
            people: Mutex::default(),
            read_receipts: Mutex::new(false),
            run: new_run(),
            requests: Mutex::default(),
            fetching: Mutex::default(),
            queued: Notify::new(),
            expiring: Notify::new(),
            lists: Mutex::default(),
            listed: Notify::new(),
            held: Mutex::new(awaited.then(Vec::new)),
        });
        s.read_people(store).await;
        s.take_leftovers(store).await;
        // Not before, or a message whose time ran out meanwhile would come back from presage's store as a new one.
        s.chats.expire().map_err(|e| e.message)?;
        Ok(s)
    }

    // The provider's calls.

    pub fn link(&self) -> Link {
        self.link.lock().unwrap().clone()
    }

    pub fn read_receipts(&self) -> bool {
        *self.read_receipts.lock().unwrap()
    }

    /// Whether chats with one person can't be written to yet, as their timers are not known.
    pub fn waiting(&self) -> bool {
        !self.chats.all_timers_told().unwrap_or(false)
    }

    /// What became of the chats from before linking.
    pub fn history(&self) -> Option<History> {
        self.chats.history().ok()
    }

    pub fn account(&self) -> Account {
        let state = match self.link() {
            Link::Connecting => AccountState::Connecting,
            Link::Online => AccountState::Online,
            Link::Offline => AccountState::Offline("Signal can't be reached.".into()),
            Link::Unlinked => AccountState::Attention(UNLINKED.into()),
            Link::Outdated => AccountState::Attention("Signal no longer accepts this version. Update the Signal adapter.".into()),
        };
        Account {
            id: self.me.id.clone(),
            address: self.me.phone.clone(),
            name: self.people.lock().unwrap().name(&self.me.id),
            state,
            new_groups: Invites::None,
            temporary: false,
            sends_images: true,
            max_file: 0,
            run: self.run.clone(),
        }
    }

    pub fn conversations(&self) -> Result<Vec<Conversation>> {
        let shown = self.chats.shown()?;
        let people = self.people.lock().unwrap();
        // Groups we are in are there without a message; those we left only while something is kept of them.
        let quiet = people.groups.iter().filter(|(id, g)| !g.left && !shown.iter().any(|(c, _)| c == *id)).map(|(id, _)| id.clone());
        shown
            .iter()
            .map(|(id, _)| id.clone())
            .chain(quiet)
            .map(|id| {
                let newest = self.chats.rows(&id, None, 1)?.pop();
                let counts = self.chats.summary(&id)?;
                let group = id.starts_with("group-");
                Ok(Conversation {
                    name: if group {
                        people.groups.get(&id).map(|g| g.title.clone()).or_else(|| people.name(&id)).unwrap_or_default()
                    } else if id == self.me.id {
                        "Note to Self".into()
                    } else {
                        people.name(&id).unwrap_or_default()
                    },
                    kind: if group { Kind::Group } else { Kind::Direct },
                    peer: (!group).then(|| people.address(&self.me, &id)),
                    state: self.state_in(&people, &id)?,
                    security: "End-to-end encrypted".into(),
                    unread: counts.unread,
                    mentions: if group { counts.mentions } else { counts.unread },
                    unread_threads: 0,
                    // Not counted, as the person is told of what is counted, and their phone told them of these.
                    marked_unread: counts.unread_there,
                    activity_ms: newest.as_ref().map_or(0, |r| r.at),
                    preview: newest.map(|r| translate::preview(&r.body)),
                    invites: Invites::None,
                    can: vec![],
                    inviters: None,
                    leaving: Leaving::None,
                    changing: vec![],
                    text_only: false,
                    disappearing: None,
                    id,
                })
            })
            .collect()
    }

    pub fn members(&self, chat: &str) -> Result<Vec<Member>> {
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
        Ok(ids.iter().map(|id| people.sender(&self.me, id).into()).collect())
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
        let quoted = rows
            .iter()
            .map(|r| match &r.quote {
                Some(q) => self.chats.row(chat, &q.name, 0),
                None => Ok(None),
            })
            .collect::<Result<Vec<_>>>()?;
        let people = self.people.lock().unwrap();
        let messages = rows.into_iter().zip(quoted).map(|(row, held)| self.message(&people, row, held, writable)).collect();
        // A phone may send no history, or not all there ever was.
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
            disappears: None,
            reply_to: row.quote.map(|q| Quote {
                sender: people.name(&q.name.author).or_else(|| Some(people.address(&self.me, &q.name.author))),
                preview: held.as_ref().map(|r| translate::preview(&r.body)).or(q.text),
                key: held.map(|r| key(&r.name, 0)),
            }),
            edited: row.revisions > 0,
            body: row.body,
            reactions,
            sent: row.sent,
            thread: None,
        }
    }

    /// The row of a message with a picture, and its file if that is here.
    pub fn picture(&self, chat: &str, key: &str) -> Result<(i64, Option<Vec<u8>>)> {
        self.state(chat)?;
        let row = self.row(chat, key)?;
        if !matches!(row.body, Body::Media { image: Some(_), .. }) {
            return Err(impossible("This message has no picture that can be shown here."));
        }
        let picture = self.chats.picture(row.id)?.ok_or_else(|| not_found("no such message"))?;
        Ok((row.id, picture.file))
    }

    pub fn act(&self, chat: &str, action: Action) -> Result<Option<String>> {
        action.meant_for(&self.run)?;
        let state = self.state(chat)?;
        let allowed = |key: &str, wanted: Can| {
            let row = self.row(chat, key)?;
            if self.writable(&state).is_ok() && can(&row).contains(&wanted) {
                Ok(row)
            } else {
                Err(impossible("This can't be done to that message."))
            }
        };
        let not_empty = |text: &str| if text.trim().is_empty() { Err(invalid("The message is empty.")) } else { Ok(()) };
        match action {
            Action::SendFile { .. } => return Err(impossible("Files can't be sent here yet.")),
            Action::Send { text, reply_to, request, image, .. } => {
                let picture = image.map(picture).transpose()?;
                let parts = if picture.is_some() && text.trim().is_empty() {
                    vec![]
                } else {
                    not_empty(&text)?;
                    vec![Body::text(text).into()]
                };
                let mut requests = self.requests.lock().unwrap();
                let at = (chat.to_owned(), request);
                if let Some(key) = requests.get(&at) {
                    return Ok(Some(key.clone()));
                }
                self.writable(&state)?;
                let quote = reply_to
                    .map(|key| allowed(&key, Can::Reply))
                    .transpose()?
                    .map(|r| Quoted { text: Some(translate::preview(&r.body)), name: r.name });
                self.chats.show(chat, self.people.lock().unwrap().groups.get(chat).map(|g| g.key))?;
                let ts = self.chats.say(chat, &self.me.id, parts.into_iter().chain(picture).collect(), quote)?;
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
                self.chats.sent(chat, &self.me.id, row.name.ts, &Sent::Queued)?;
                self.post(chat, &Job::Message { ts: row.name.ts })?;
            }
            Action::Edit { key, text } => {
                let row = allowed(&key, Can::Edit)?;
                not_empty(&text)?;
                let Body::Text { plain: was, .. } = row.body else { return Err(impossible("Only text can be edited.")) };
                // An edit replaces all of the message.
                if self.chats.lacks_files(chat, &row.name)? {
                    return Err(impossible("This message has a file that isn't here and would be lost. Edit it on your phone."));
                }
                let revision = now_ms().max(row.latest + 1);
                self.chats.set_body(chat, &row.name, &Body::text(text))?;
                self.chats.add_revision(chat, &row.name, revision)?;
                self.post(chat, &Job::Edit { ts: row.name.ts, revision, was })?;
            }
            Action::Delete { key } => {
                let row = allowed(&key, Can::Delete)?;
                if let Some(Sent::Failed { retry }) = row.sent {
                    self.chats.remove(chat, &row.name)?;
                    // Some may have got it all the same.
                    if retry {
                        self.post(chat, &Job::Delete { ts: row.name.ts, was: row.body })?;
                    }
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
                for messages in messages.chunks(READ) {
                    self.post(chat, &Job::Read { messages: messages.to_vec() })?;
                }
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
            return people.persons.iter().find(|(_, p)| p.phone.as_deref() == Some(&*number)).map(|(id, _)| Some(id.clone())).ok_or_else(
                || not_found("None of your Signal contacts has this number. Write to them from your phone first, or use their username."),
            );
        }
        if is_username(address) {
            return Ok(None);
        }
        // Not by name: presage doesn't tell those saved on the phone from those that strangers gave themselves.
        Err(invalid("That isn't a phone number with its country code, or a username such as name.01."))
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
            self.state_in(&people, chat)
        } else {
            Err(not_found("no such conversation"))
        }
    }

    fn state_in(&self, people: &People, chat: &str) -> Result<ConversationState> {
        let state = people.state(chat);
        if state != ConversationState::Joined {
            return Ok(state);
        }
        // Without the timer, what we send would stay with others for ever.
        Ok(if !chat.starts_with("group-") {
            if self.chats.timer(chat)?.is_some() { state } else { ConversationState::ReadOnly(WAITING.into()) }
        } else if people.groups.contains_key(chat) {
            state
        } else {
            ConversationState::ReadOnly("Signal hasn't told about this group yet.".into())
        })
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
        tokio::join!(
            self.receive(&line, &store, &stale),
            self.send(&line, &store),
            self.expire(),
            self.keep_people(&line, &store, &stale),
            self.keep_timers(&line),
            self.take_history(&line, &store, &stale)
        );
    }

    async fn receive(&self, line: &impl Line, store: &SqliteStore, stale: &Notify) {
        let mut wait = RETRY;
        loop {
            match line.receive().await {
                Ok(mut arriving) => {
                    let (tx, mut rx) = mpsc::unbounded_channel();
                    // presage also uploads keys in this stream, with its store locked, and only while it is polled.
                    // So it always is: what we do with a message needs the store too.
                    let listen = async move {
                        while let Some(received) = arriving.next().await {
                            let _ = tx.send(received);
                        }
                    };
                    let handle = async {
                        while let Some(received) = rx.recv().await {
                            match received {
                                // Only now may we send: before, keys of others may still be under way.
                                Received::QueueEmpty => {
                                    wait = RETRY;
                                    self.set_link(Link::Online);
                                    stale.notify_one();
                                    self.listed.notify_one();
                                }
                                Received::Content(content) => {
                                    if self.take(&content, store, stale).await
                                        && let Ok(thread) = Thread::try_from(&*content)
                                    {
                                        clear(store, &thread, sent_at(&content)).await;
                                    }
                                }
                                Received::DecryptionError(from) => self.undecryptable(from),
                            }
                        }
                    };
                    tokio::join!(listen, handle);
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

    /// Copies a message from presage's store to ours, where edits and deletions reach it and it can disappear.
    /// Answers whether that worked, and the caller may clear presage's.
    async fn take(&self, content: &Content, store: &SqliteStore, stale: &Notify) -> bool {
        let sender = content.metadata.sender.service_id_string();
        let mut outsider = false;
        if let Ok(Thread::Group(key)) = &Thread::try_from(content) {
            let id = chat_id(&Thread::Group(*key));
            let known = |s: &Self| s.people.lock().unwrap().groups.get(&id).map(|g| g.members.contains(&sender));
            if known(self) != Some(true) {
                self.read_people(store).await;
            }
            // They left since, or we don't know yet that they joined. Or they left before: whoever was in a group still has its key.
            outsider = known(self) == Some(false) && sender != self.me.id;
            let _ = self.chats.show(&id, Some(*key));
        }
        if let Some(timer) = translate::timer(content, &self.me.id)
            && self.chats.learn_timers(&[timer], false).is_err()
        {
            return false;
        }
        if sender == self.me.id
            && let ContentBody::SynchronizeMessage(s) = &content.body
            && let Some(sync_message::Content::Contacts(c)) = &s.content
            && let Some(list) = &c.blob
        {
            self.lists.lock().unwrap().push((list.clone(), c.complete.unwrap_or(false)));
            self.listed.notify_one();
        }
        let mut events = translate::arrived(content, &self.me.id, &|id| self.people.lock().unwrap().name(id));
        for (_, event) in &mut events {
            if let Event::Message(new) = event
                && outsider
                && new.news
            {
                let who = "The next message is from someone who isn't in this group, as far as is known here.";
                new.parts.insert(0, Body::Notice(who.into()).into());
            }
        }
        let mut chats: Vec<String> = Vec::new();
        let mut again = false;
        for (chat, event) in &events {
            if *event == Event::People {
                stale.notify_one();
            }
            if !matches!(event, Event::Message(_) | Event::People) && self.held.lock().unwrap().is_some() {
                again = true;
                // The whole chat goes once it is there.
                if matches!(event, Event::ForgetChat { .. }) {
                    continue;
                }
            }
            let admin = matches!(event, Event::AdminDelete { by, .. }
                if self.people.lock().unwrap().groups.get(chat).is_some_and(|g| g.admins.contains(by)));
            match self.chats.take(chat, &self.me.id, event, admin) {
                Ok(changed) => chats.extend(changed),
                // It stays in presage's store, and is tried again at the next start.
                Err(_) => return false,
            }
        }
        if self.people.lock().unwrap().name(&sender).is_none()
            || matches!(content.body, ContentBody::DataMessage(ref m) if m.group_v2.as_ref().is_some_and(|g| g.group_change.is_some()))
        {
            stale.notify_one();
        }
        if !chats.is_empty() {
            self.expiring.notify_one();
        }
        for chat in chats {
            self.changed(&chat);
        }
        if again && let Some(held) = &mut *self.held.lock().unwrap() {
            held.push(content.clone());
        }
        !again
    }

    /// Waits for the chats that the phone sends after linking, and reads them. Messages come and go meanwhile.
    async fn take_history(&self, line: &impl Line, store: &SqliteStore, stale: &Notify) {
        let Ok(Some((key, until))) = self.chats.expected() else { return };
        let mut wait = RETRY;
        let end = loop {
            match line.history().await {
                Ok(Offer::Here(archive)) => break self.import(&archive, key).await.map_or_else(History::Missing, |()| History::Here),
                Ok(Offer::None(why)) => break History::Missing(why),
                Err(Trouble::TooLarge) => break History::Missing("They are too large to be read here.".into()),
                _ if now_ms() >= until => break History::Missing("They didn't arrive in time.".into()),
                Ok(Offer::Later) => wait = RETRY,
                Err(_) => {
                    sleep(wait).await;
                    wait = (wait * 2).min(MAX_RETRY);
                }
            }
        };
        let held = self.held.lock().unwrap().take();
        for content in held.unwrap_or_default() {
            if self.take(&content, store, stale).await
                && let Ok(thread) = Thread::try_from(&content)
            {
                clear(store, &thread, sent_at(&content)).await;
            }
        }
        while self.chats.end_history(&end).is_err() {
            sleep(RETRY).await;
        }
        self.read_people(store).await;
        self.expiring.notify_one();
        self.chats.shown().unwrap_or_default().iter().for_each(|(chat, _)| self.changed(chat));
    }

    async fn import(&self, archive: &[u8], key: Key) -> std::result::Result<(), String> {
        let broken = |_: Broken| "What your phone sent can't be read.".to_owned();
        let mut archive = Archive::open(archive, key, &self.me.id).await.map_err(broken)?;
        let (mut first, mut next) = (0, 0);
        loop {
            let mut past = Vec::new();
            while next - first < PARTS
                && let Some(frame) = archive.next().await.map_err(broken)?
            {
                next += 1;
                past.extend(archive.read(frame, now_ms()));
            }
            if next == first {
                return Ok(());
            }
            self.chats.import(&self.me.id, first, next, &past).map_err(|e| e.message)?;
            first = next;
            yield_now().await;
        }
    }

    /// Messages that had reached presage's store and not ours when the adapter stopped.
    async fn take_leftovers(&self, store: &SqliteStore) {
        let mut threads: Vec<Thread> = Vec::new();
        {
            let people = self.people.lock().unwrap();
            threads.extend(people.groups.values().map(|g| Thread::Group(g.key)));
            threads.extend(
                people
                    .persons
                    .keys()
                    .chain([&self.me.id])
                    .filter_map(|id| ServiceId::parse_from_service_id_string(id))
                    .map(Thread::Contact),
            );
        }
        let stale = Notify::new();
        for thread in threads {
            let Ok(left) = store.messages(&thread, ..).await else { continue };
            let mut taken = Vec::new();
            for content in left.rev().flatten() {
                if self.take(&content, store, &stale).await {
                    taken.push(sent_at(&content));
                }
            }
            for ts in taken {
                clear(store, &thread, ts).await;
            }
        }
    }

    /// presage says only who it was: not in which chat, nor whether it was their message or ours.
    fn undecryptable(&self, from: ServiceId) {
        let from = from.service_id_string();
        let new = translate::New {
            name: Name { author: from.clone(), ts: now_ms() },
            parts: vec![
                Body::Notice("A message between you couldn't be decrypted. It may have been in a group. Ask for it again.".into()).into(),
            ],
            quote: None,
            mentions_me: false,
            expire: None,
            expire_from: None,
            news: true,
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
            let to = self.thread(&chat);
            let ts = match job {
                Job::Message { ts } => ts,
                Job::Edit { revision, .. } => revision,
                _ => now_ms(),
            };
            let done = match &to {
                Some(to) => timeout(self.patience(&chat, &job), self.carry_out(line, store, to, &chat, &job, ts))
                    .await
                    .unwrap_or_else(|_| Err(Trouble::Other("Signal didn't answer.".into()))),
                None => Err(Trouble::NoSuchPerson),
            };
            if let Err(trouble) = &done {
                self.note(trouble);
                let _ = self.undo(&chat, &job, trouble);
            }
            if let (Job::Delete { ts, .. }, Ok(())) = (&job, &done) {
                let _ = self.chats.take_back(&chat, &self.own(*ts));
            }
            if self.chats.done(id).is_err() {
                // Sent, but not struck off: the same timestamp makes a second one harmless.
                sleep(RETRY).await;
            }
            if let Some(to) = &to {
                clear(store, to, ts).await;
            }
            self.changed(&chat);
        }
    }

    fn own(&self, ts: u64) -> Name {
        Name { author: self.me.id.clone(), ts }
    }

    fn patience(&self, chat: &str, job: &Job) -> Duration {
        let bytes = if let Job::Message { ts } = job { self.chats.weight(chat, &self.own(*ts)).unwrap_or(0) } else { 0 };
        patience(self.people.lock().unwrap().groups.get(chat).map_or(1, |g| g.members.len()), bytes)
    }

    /// Downloads a picture and keeps it. Whoever asks while that is under way waits for the same download.
    pub async fn fetch(&self, line: &impl Line, row: i64, answer: blocking::Sender<Fetched>) {
        {
            let mut fetching = self.fetching.lock().unwrap();
            let waiting = fetching.entry(row).or_default();
            waiting.push(answer);
            if waiting.len() > 1 {
                return;
            }
        }
        let fetched = self.download(line, row).await;
        for answer in self.fetching.lock().unwrap().remove(&row).unwrap_or_default() {
            let _ = answer.send(fetched.clone());
        }
    }

    async fn download(&self, line: &impl Line, row: i64) -> Fetched {
        let held = |e: Error| Trouble::Other(e.message);
        let Some(Picture { pointer, file: None }) = self.chats.picture(row).map_err(held)? else { return Ok(()) };
        let file = timeout(patience(1, pointer.size().into()), line.fetch(&pointer))
            .await
            .unwrap_or_else(|_| Err(Trouble::Other("the picture took too long to load.".into())))?;
        if file.len() > MAX_IMAGE {
            return Err(Trouble::TooLarge);
        }
        self.chats.keep_file(row, &file).map_err(held)
    }

    /// The text and the quote of a message that is to be sent. `None` if it was deleted while it waited.
    fn unsent(&self, chat: &str, ts: u64) -> Result<Option<(Option<String>, Option<Quoted>)>> {
        let Some(row) = self.chats.row(chat, &self.own(ts), 0)? else { return Ok(None) };
        Ok(match row.body {
            Body::Text { plain, .. } => Some((Some(plain), row.quote)),
            Body::Media { .. } => Some((None, row.quote)),
            _ => None,
        })
    }

    /// presage adds the timer from its own store, where linking leaves it out and a message can fail to change it.
    async fn set_timer(&self, store: &SqliteStore, chat: &str, to: &Thread) -> std::result::Result<(), Trouble> {
        let Thread::Contact(person) = to else { return Ok(()) };
        let trouble = |why: String| Trouble::Other(why);
        let (seconds, version) = self.chats.timer(chat).map_err(|e| trouble(e.message))?.ok_or_else(|| trouble(WAITING.into()))?;
        let known = store.contact_by_id(person).await.map_err(|e| trouble(e.to_string()))?;
        if known.as_ref().is_some_and(|c| (c.expire_timer, c.expire_timer_version) == (seconds, version)) {
            return Ok(());
        }
        let contact = known.unwrap_or_else(|| Contact {
            uuid: person.raw_uuid(),
            phone_number: None,
            name: String::new(),
            verified: Default::default(),
            profile_key: vec![],
            expire_timer: 0,
            expire_timer_version: 1,
            inbox_position: 0,
            avatar: None,
        });
        let contact = Contact { expire_timer: seconds, expire_timer_version: version, ..contact };
        store.clone().save_contact(&contact).await.map_err(|e| trouble(e.to_string()))
    }

    fn thread(&self, chat: &str) -> Option<Thread> {
        if !chat.starts_with("group-") {
            return ServiceId::parse_from_service_id_string(chat).map(Thread::Contact);
        }
        let known = self.people.lock().unwrap().groups.get(chat).map(|g| g.key);
        known.or_else(|| self.chats.shown().ok()?.into_iter().find(|(id, _)| id == chat)?.1).map(Thread::Group)
    }

    async fn carry_out(
        &self,
        line: &impl Line,
        store: &SqliteStore,
        to: &Thread,
        chat: &str,
        job: &Job,
        at: u64,
    ) -> std::result::Result<(), Trouble> {
        let own = |ts: u64| self.own(ts);
        let held = |e: Error| Trouble::Other(e.message);
        if !matches!(job, Job::Read { .. }) {
            self.set_timer(store, chat, to).await?;
        }
        match job {
            Job::Message { ts } => {
                if self.unsent(chat, *ts).map_err(held)?.is_none() {
                    return Ok(());
                }
                let mut files = Vec::new();
                for (row, picture) in self.chats.pictures(chat, &own(*ts)).map_err(held)? {
                    let pointer = line.upload(&picture.pointer, picture.file.unwrap_or_default()).await?;
                    self.chats.keep_pointer(row, &pointer).map_err(held)?;
                    files.push(pointer);
                }
                // Read again, as uploading takes a while.
                let Some((text, quote)) = self.unsent(chat, *ts).map_err(held)? else { return Ok(()) };
                let timer = store.expire_timer(to).await.ok().flatten().map(|t| t.0).filter(|&t| t > 0);
                self.chats.stays(chat, &self.me.id, *ts, timer).map_err(held)?;
                line.send(to, translate::message(text, files, quote.as_ref(), *ts).into(), *ts).await?;
                self.chats.sent(chat, &self.me.id, *ts, &Sent::Accepted).map_err(held)?;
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
                let files = self.chats.pictures(chat, &own(*ts)).map_err(held)?.into_iter().map(|(_, p)| p.pointer).collect();
                line.send(to, translate::edit(target, plain, files, *revision, timer, group).into(), *revision).await?;
            }
            Job::Delete { ts, .. } => line.send(to, translate::delete(*ts).into(), at).await?,
            Job::React { target, emoji, remove, .. } => {
                line.send(to, translate::reaction(target, emoji.clone(), *remove).into(), at).await?
            }
            Job::Read { messages } => {
                let me = ServiceId::parse_from_service_id_string(&self.me.id).ok_or(Trouble::NoSuchPerson)?;
                line.send(&Thread::Contact(me), translate::read_elsewhere(messages).into(), at).await?;
                // A stranger learns that we read them only once we have answered.
                let open = self.people.lock().unwrap().state(chat) == ConversationState::Joined;
                if open && self.read_receipts() && (matches!(to, Thread::Group(_)) || self.chats.wrote_in(chat).map_err(held)?) {
                    let mut by_author: HashMap<&str, Vec<u64>> = HashMap::new();
                    messages.iter().for_each(|m| by_author.entry(&m.author).or_default().push(m.ts));
                    for (author, stamps) in by_author {
                        if let Some(author) = ServiceId::parse_from_service_id_string(author) {
                            line.send(&Thread::Contact(author), translate::read_receipt(stamps).into(), at).await?;
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// Shows what didn't happen. For anything but a message, the contract has no way to: it goes back to what it was.
    fn undo(&self, chat: &str, job: &Job, trouble: &Trouble) -> Result<()> {
        let own = |ts: u64| self.own(ts);
        // In a group one member is enough to fail, and the others have it. These two mean that nobody does.
        if chat.starts_with("group-") && !matches!(trouble, Trouble::Unlinked | Trouble::Outdated) {
            let what = match job {
                Job::Edit { .. } => "edit",
                Job::Delete { ts, .. } => {
                    self.chats.take_back(chat, &own(*ts))?;
                    "deletion"
                }
                Job::React { .. } => "reaction",
                Job::Message { .. } | Job::Read { .. } => "",
            };
            if !what.is_empty() {
                let new = translate::New {
                    name: own(now_ms()),
                    parts: vec![Body::Notice(format!("Your last {what} may not have reached everyone here, or anyone.")).into()],
                    quote: None,
                    mentions_me: false,
                    expire: None,
                    expire_from: None,
                    news: false,
                };
                return self.chats.take(chat, &self.me.id, &Event::Message(new.into()), false).map(drop);
            }
        }
        match job {
            Job::Message { ts } => self.chats.sent(chat, &self.me.id, *ts, &Sent::Failed { retry: *trouble != Trouble::NoSuchPerson }),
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

    /// Learns the timers of chats with one person from the phone's list of contacts: linking doesn't bring them.
    async fn keep_timers(&self, line: &impl Line) {
        loop {
            let lists = std::mem::take(&mut *self.lists.lock().unwrap());
            let none = lists.is_empty();
            for (list, all) in lists {
                if let Ok(timers) = line.timers(&list).await
                    && self.chats.learn_timers(&timers, all).is_ok()
                {
                    self.events.conversations_changed(&self.me.id);
                    self.events.settings_changed();
                    self.chats.shown().unwrap_or_default().iter().for_each(|(chat, _)| self.changed(chat));
                }
            }
            if none
                && self.waiting()
                && self.link() == Link::Online
                && let Some(me) = ServiceId::parse_from_service_id_string(&self.me.id)
            {
                let _ = line.send(&Thread::Contact(me), translate::ask_for_contacts().into(), now_ms()).await;
            }
            tokio::select! {
                () = self.listed.notified() => {}
                () = sleep(ASK) => {}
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
                    let _ =
                        self.chats.keep_name(&ServiceId::from(Aci::from(person)).service_id_string(), name.as_deref().unwrap_or_default());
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
        let left = self.chats.left_groups().unwrap_or_default().into_iter().collect();
        let mut people = People { left, ..Default::default() };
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
            people.groups.insert(
                id.clone(),
                Group {
                    key,
                    title: g.title,
                    admins: g.members.iter().filter(|m| m.role == Role::Administrator).map(|m| name(m.aci)).collect(),
                    left: !invited && !members.contains(&self.me.id) || store.is_group_left(key).await.unwrap_or(false),
                    invited,
                    members,
                    blocked: blocked.contains(&id),
                },
            );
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

fn patience(members: usize, bytes: u64) -> Duration {
    SEND + SEND_EACH * members as u32 + Duration::from_secs(bytes / SLOW)
}

fn picture(image: NewImage) -> Result<Part> {
    let file = BASE64.decode(&image.data).unwrap_or_default();
    if file.is_empty() || !image.mime.starts_with("image/") {
        return Err(invalid("That isn't a picture."));
    }
    if file.len() > MAX_IMAGE {
        return Err(invalid("The picture is too large."));
    }
    Ok(translate::picture(image, file))
}

/// Removes presage's copy of what was sent at `ts`. Never the whole chat: another may be there that ours doesn't have yet.
async fn clear(store: &SqliteStore, thread: &Thread, ts: u64) {
    let _ = store.clone().delete_message(thread, ts).await;
}

fn sent_at(content: &Content) -> u64 {
    content.metadata.client_timestamp.timestamp_millis().max(0) as u64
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
            None if self.left.contains(chat) => ConversationState::Ended("You are no longer in this group.".into()),
            None if self.persons.get(chat).is_some_and(|p| p.blocked) => ConversationState::ReadOnly("You blocked this person.".into()),
            _ => ConversationState::Joined,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_big_group_and_a_big_picture_get_more_time() {
        assert!(patience(1, 0) < Duration::from_secs(120));
        assert!(patience(1000, 0) > Duration::from_secs(3600));
        assert!(patience(1, MAX_IMAGE as u64) > Duration::from_secs(600));
    }
}
