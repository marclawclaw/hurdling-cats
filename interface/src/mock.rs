//! An in-memory `Provider` with a few seeded conversations, and controls that make it misbehave.
//!
//! One account, `ACCOUNT`. The conversations are `direct` (every `Sent`), `group` (more history
//! than one window, every `Body`, and we run it), `invite`, `archive` (read-only, older history gone), `ended`,
//! `street` (invites with links, and somebody else runs it), and in the space `club` the channels `general` (a thread, a mention), `kittens`
//! and `lobby` (not joined).

use crate::contract::*;
use crate::{Body, Can, File, Message, Older, Quote, Reaction, Sender, Sent, Size, Thread, Window};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const ACCOUNT: &str = "main";
const MAX_FILE: u32 = 40 << 10;

/// A cat's head, as a PNG in base64.
const CAT: &str = "iVBORw0KGgoAAAANSUhEUgAAADAAAAAgCAIAAADbtmxLAAAAnElEQVR42u3YMQqAMAwF0ByngyfS83hLj+Hk5FDooFDSn3xNIZBN8/soklLl3L\
    dQJQnyA5WywMvoe0WfWAvT6HvnBLVEwDTaOyHokThkAnoFSGy5lqf+IEuBIJKmbxL483TcFdMcYpvkMw1xDv0Meodex1qrs3DnnQRRQbEGI8lE\
    OVwTlINx8rMs4mlvNHFvriSKw1Xa0ZE/G9R1A+LXKqnwaWYkAAAAAElFTkSuQmCC";

/// What tells one mock from another.
#[derive(Clone, Debug)]
pub struct Config {
    pub protocol: String,
    /// Our own address.
    pub address: String,
    pub settings_app: String,
    /// Whether the protocol has `MarkUnread`.
    pub marks_unread: bool,
    /// How people are invited to its groups, `street` excepted.
    pub invites: Invites,
    pub address_is_key: bool,
    /// `Info::icon`.
    pub icon: String,
    /// Whether the account is one to be thrown away.
    pub temporary: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            protocol: "Mock".into(),
            address: "@me:mock".into(),
            settings_app: "hurdling_cats_mock_ui".into(),
            marks_unread: true,
            invites: Invites::Addresses,
            address_is_key: true,
            icon: include_str!("mock-icon.b64").into(),
            temporary: false,
        }
    }
}

/// The contract's events.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    AccountsChanged,
    ConversationsChanged { account: String },
    Changed { account: String, conversation: String },
}

type Listener = Arc<dyn Fn(&Event) + Send + Sync>;

pub struct Mock {
    state: Mutex<State>,
    listener: Mutex<Option<Listener>>,
}

struct State {
    config: Config,
    run: String,
    conversations: Vec<Conv>,
    /// (conversation, request) to the key that `Send` answered.
    requests: HashMap<(String, String), String>,
    next_key: u64,
    clock_ms: u64,
    fail_next: Option<bool>,
    delay: Duration,
    reorder: usize,
    held: Vec<(String, Row)>,
}

struct Conv {
    id: String,
    name: String,
    kind: Kind,
    state: ConversationState,
    security: &'static str,
    created_ms: u64,
    /// Everyone but us, as (address, name).
    others: Vec<(String, Option<String>)>,
    /// Our own role, and who else is an admin.
    role: Role,
    admins: Vec<String>,
    inviters: Inviters,
    after_s: u32,
    rows: Vec<Row>,
    unread: u32,
    mentions: u32,
    marked_unread: bool,
    pruned: bool,
    invites_by_link: bool,
    /// The conversation and message a thread hangs from.
    parent: Option<(String, String)>,
}

#[derive(Clone)]
struct Row {
    key: String,
    /// `None` is us, so that reconfiguring the address applies to old messages too.
    from: Option<(String, Option<String>)>,
    timestamp_ms: u64,
    body: Body,
    reply_to: Option<String>,
    edited: bool,
    reactions: Vec<Reaction>,
    sent: Option<Sent>,
    /// The file of its picture, in base64. `None` is `CAT`.
    image: Option<String>,
}

impl Default for Mock {
    fn default() -> Self {
        Mock::new(Config::default())
    }
}

impl Mock {
    pub fn new(config: Config) -> Self {
        Mock { state: Mutex::new(seed(config)), listener: Mutex::new(None) }
    }

    /// Calls `listener` for every event, on the thread that caused it.
    pub fn on_event(&self, listener: impl Fn(&Event) + Send + Sync + 'static) {
        *self.listener.lock().unwrap() = Some(Arc::new(listener));
    }

    pub fn configure(&self, config: Config) {
        self.state().config = config;
        self.emit(&[Event::AccountsChanged]);
    }

    /// A message from someone else arrives. Answers its key, even while `reorder` holds it back.
    pub fn receive(&self, account: &str, conversation: &str, from: &str, text: &str) -> Result<String> {
        if from.is_empty() {
            return Err(Error::new(Code::Invalid, "a message needs a sender"));
        }
        let mut s = self.state();
        if s.conv(account, conversation)?.state != ConversationState::Joined {
            return Err(Error::new(Code::NotPossible, "not a joined conversation"));
        }
        let row = s.row(Some((from.into(), None)), Body::text(text));
        let key = row.key.clone();
        s.held.push((conversation.into(), row));
        let events = if s.held.len() >= s.reorder { s.deliver() } else { Vec::new() };
        drop(s);
        self.emit(&events);
        Ok(key)
    }

    /// Holds received messages back until there are `count`, then delivers them newest first.
    /// Below 2 turns that off and delivers what was held.
    pub fn reorder(&self, count: usize) {
        let mut s = self.state();
        s.reorder = count;
        let events = if s.held.len() >= count || count < 2 { s.deliver() } else { Vec::new() };
        drop(s);
        self.emit(&events);
    }

    /// Somebody puts us out of a group.
    pub fn expel(&self, account: &str, conversation: &str) -> Result<()> {
        let mut s = self.state();
        let at = s.index(account, conversation)?;
        let c = &s.conversations[at];
        if c.kind != Kind::Group || c.state != ConversationState::Joined {
            return Err(not_possible());
        }
        let by = c.others.first().cloned();
        s.end(at, by, "removed you", "You were removed from this group.");
        let events = s.changed(conversation);
        drop(s);
        self.emit(&events);
        Ok(())
    }

    /// The next `Send` or `Retry` leaves its message `Failed { retry }`.
    pub fn fail_next_send(&self, retry: bool) {
        self.state().fail_next = Some(retry);
    }

    /// Every `Provider` call from now on waits this long before answering.
    pub fn delay(&self, delay: Duration) {
        self.state().delay = delay;
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    fn answer(&self) -> MutexGuard<'_, State> {
        let delay = self.state().delay;
        std::thread::sleep(delay);
        self.state()
    }

    fn emit(&self, events: &[Event]) {
        let listener = self.listener.lock().unwrap().clone();
        if let Some(listener) = listener {
            events.iter().for_each(|e| listener(e));
        }
    }
}

fn list_changed() -> Event {
    Event::ConversationsChanged { account: ACCOUNT.into() }
}

fn not_found(what: &str) -> Error {
    Error::new(Code::NotFound, format!("no such {what}"))
}

fn not_possible() -> Error {
    Error::new(Code::NotPossible, "not possible here")
}

/// Whether this is `@name`.
fn is_person(address: &str) -> bool {
    address.starts_with('@') && address.len() > 1 && !address.contains(char::is_whitespace)
}

fn account_known(account: &str) -> Result<()> {
    if account == ACCOUNT { Ok(()) } else { Err(not_found("account")) }
}

impl State {
    fn index(&self, account: &str, conversation: &str) -> Result<usize> {
        account_known(account)?;
        self.conversations.iter().position(|c| c.id == conversation).ok_or_else(|| not_found("conversation"))
    }

    fn changed(&self, conversation: &str) -> Vec<Event> {
        let parent = self.conversations.iter().find(|c| c.id == conversation).and_then(|c| c.parent.as_ref());
        let ids = [Some(conversation), parent.map(|(c, _)| c.as_str())];
        let changed = ids.into_iter().flatten().map(|c| Event::Changed { account: ACCOUNT.into(), conversation: c.into() });
        changed.chain([list_changed()]).collect()
    }

    fn threads<'a>(&'a self, conversation: &'a str) -> impl Iterator<Item = (&'a str, &'a Conv)> {
        self.conversations
            .iter()
            .filter_map(move |t| t.parent.as_ref().filter(|(c, _)| c == conversation).map(|(_, key)| (key.as_str(), t)))
    }

    fn conv(&self, account: &str, conversation: &str) -> Result<&Conv> {
        Ok(&self.conversations[self.index(account, conversation)?])
    }

    fn row(&mut self, from: Option<(String, Option<String>)>, body: Body) -> Row {
        let now = now_ms();
        self.clock_ms = now.max(self.clock_ms + 1);
        self.next_key += 1;
        Row {
            key: format!("m{}", self.next_key),
            sent: from.is_none().then_some(Sent::Accepted),
            from,
            timestamp_ms: self.clock_ms,
            body,
            reply_to: None,
            edited: false,
            reactions: Vec::new(),
            image: None,
        }
    }

    /// Puts the held messages on their timelines, last received first.
    fn deliver(&mut self) -> Vec<Event> {
        let mut events = Vec::new();
        while let Some((id, row)) = self.held.pop() {
            let Some(c) = self.conversations.iter_mut().find(|c| c.id == id) else { continue };
            if let Some((address, name)) = &row.from
                && !c.others.iter().any(|(a, _)| a == address)
            {
                c.others.push((address.clone(), name.clone()));
            }
            let at = c.rows.partition_point(|r| r.timestamp_ms <= row.timestamp_ms);
            c.rows.insert(at, row);
            c.unread += 1;
            c.mentions += u32::from(c.kind == Kind::Direct);
            events.extend(self.changed(&id));
        }
        events
    }

    fn sender(&self, from: &Option<(String, Option<String>)>) -> Sender {
        match from {
            Some((address, name)) => Sender { address: address.clone(), name: name.clone(), me: false },
            None => Sender { address: self.config.address.clone(), name: Some("Me".into()), me: true },
        }
    }

    fn message(&self, c: &Conv, r: &Row) -> Message {
        let reply_to = r.reply_to.as_ref().map(|key| {
            let target = c.rows.iter().find(|t| &t.key == key);
            Quote {
                key: target.map(|t| t.key.clone()),
                sender: target.map(|t| self.sender(&t.from).address),
                preview: target.map(|t| preview(&t.body)),
            }
        });
        Message {
            key: r.key.clone(),
            sender: self.sender(&r.from),
            timestamp_ms: r.timestamp_ms,
            body: r.body.clone(),
            reply_to,
            edited: r.edited,
            reactions: r.reactions.clone(),
            sent: r.sent.clone(),
            thread: self.threads(&c.id).find(|(key, t)| *key == r.key && !t.rows.is_empty()).map(|(_, t)| Thread {
                conversation: t.id.clone(),
                count: t.rows.len() as u32,
                unread: t.unread,
                activity_ms: t.rows.last().map_or(0, |r| r.timestamp_ms),
            }),
            can: can(c, r),
            disappears: None,
        }
    }

    fn invites(&self, c: &Conv) -> Invites {
        let may = c.role == Role::Admin || c.inviters == Inviters::Everyone;
        if !c.in_group() || !may {
            Invites::None
        } else if c.invites_by_link {
            Invites::Link
        } else {
            self.config.invites
        }
    }

    /// Something that somebody did shows among the messages.
    fn notice(&mut self, at: usize, by: Option<(String, Option<String>)>, did: &str) {
        let who = by.as_ref().map_or("You", |(address, name)| name.as_deref().unwrap_or(address));
        let row = self.row(by.clone(), Body::Notice(format!("{who} {did}")));
        self.conversations[at].rows.push(row);
    }

    /// It stays to be read, and so do its threads.
    fn end(&mut self, at: usize, by: Option<(String, Option<String>)>, did: &str, why: &str) {
        self.notice(at, by, did);
        let id = self.conversations[at].id.clone();
        for c in self.conversations.iter_mut().filter(|c| c.id == id || c.parent.as_ref().is_some_and(|(p, _)| *p == id)) {
            c.state = ConversationState::Ended(why.into());
            self.held.retain(|(held, _)| *held != c.id);
        }
    }

    fn manage(&mut self, at: usize, change: Change) -> Result<()> {
        if let Change::SetDisappearing { after_s } = change {
            let c = &mut self.conversations[at];
            if c.state != ConversationState::Joined {
                return Err(not_possible());
            }
            if std::mem::replace(&mut c.after_s, after_s) != after_s {
                let did = if after_s == 0 { "turned off disappearing messages" } else { "made new messages disappear" };
                self.notice(at, None, did);
            }
            return Ok(());
        }
        let c = &self.conversations[at];
        if !c.ours() {
            return Err(not_possible());
        }
        if let Change::SetRole { address, .. } | Change::Remove { address } = &change {
            if *address == self.config.address {
                return Err(not_possible());
            }
            if !c.others.iter().any(|(a, _)| a == address) {
                return Err(not_found("member"));
            }
        }
        let called = |address: &str| {
            let name = c.others.iter().find(|(a, _)| a == address).and_then(|(_, name)| name.clone());
            name.unwrap_or_else(|| address.to_owned())
        };
        let (did, new) = match &change {
            Change::Rename { name } if name.trim().is_empty() => return Err(Error::new(Code::Invalid, "a group needs a name")),
            Change::Rename { name } => (format!("renamed this group to {}", name.trim()), c.name != name.trim()),
            Change::SetInviters { who: Inviters::Everyone } => ("let everyone invite people".into(), c.inviters != Inviters::Everyone),
            Change::SetInviters { who: Inviters::Admins } => ("let only admins invite people".into(), c.inviters != Inviters::Admins),
            Change::SetRole { address, role } => {
                let did = if *role == Role::Admin { "made {} an admin" } else { "took the admin role from {}" };
                (did.replace("{}", &called(address)), c.role_of(address) != *role)
            }
            Change::Remove { address } => (format!("removed {}", called(address)), true),
            Change::SetDisappearing { .. } => return Err(not_possible()),
        };
        let c = &mut self.conversations[at];
        match change {
            Change::Rename { name } => c.name = name.trim().into(),
            Change::SetInviters { who } => c.inviters = who,
            Change::SetRole { address, role } => {
                c.admins.retain(|a| *a != address);
                if role == Role::Admin {
                    c.admins.push(address);
                }
            }
            Change::Remove { address } => {
                c.admins.retain(|a| *a != address);
                c.others.retain(|(a, _)| *a != address);
            }
            Change::SetDisappearing { .. } => {}
        }
        if new {
            self.notice(at, None, &did);
        }
        Ok(())
    }

    /// Where a new send ends up, using up `fail_next`.
    fn outcome(&mut self) -> Sent {
        match self.fail_next.take() {
            Some(retry) => Sent::Failed { retry },
            None => Sent::Accepted,
        }
    }

    fn act(&mut self, account: &str, conversation: &str, action: Action) -> Result<(Option<String>, bool)> {
        action.meant_for(&self.run)?;
        let at = self.index(account, conversation)?;
        if let Action::Send { request, .. } | Action::SendFile { request, .. } = &action
            && let Some(key) = self.requests.get(&(conversation.into(), request.clone()))
        {
            return Ok((Some(key.clone()), false));
        }
        let joined = self.conversations[at].state == ConversationState::Joined;
        // The row a key names, if it allows `what`.
        let find = |c: &Conv, key: &str, what: Option<Can>| -> Result<usize> {
            let i = c.rows.iter().position(|r| r.key == key).ok_or_else(|| not_found("message"))?;
            match what {
                Some(what) if !can(c, &c.rows[i]).contains(&what) => Err(not_possible()),
                _ => Ok(i),
            }
        };
        let c = &self.conversations[at];
        match action {
            Action::Send { ref text, ref reply_to, ref request, .. } | Action::SendFile { ref text, ref reply_to, ref request, .. } => {
                if !joined {
                    return Err(not_possible());
                }
                if let Some(key) = reply_to {
                    find(c, key, Some(Can::Reply))?;
                }
                let (reply_to, request, caption) = (reply_to.clone(), request.clone(), Some(text.clone()).filter(|t| !t.is_empty()));
                let (body, data) = match action {
                    Action::Send { image: Some(i), .. } => {
                        let image = Some(Size { width: i.width, height: i.height });
                        (Body::Media { kind: "image".into(), name: i.name, caption, image, file: None }, Some(i.data))
                    }
                    Action::SendFile { file: f, .. } => {
                        // What base64 makes of it.
                        let bytes = (f.data.len() / 4 * 3 - f.data.matches('=').count()) as u32;
                        if bytes > MAX_FILE {
                            return Err(not_possible());
                        }
                        let kind = if f.duration_ms.is_some() { "audio" } else { "file" };
                        let file = Some(File { bytes, duration_ms: f.duration_ms });
                        (Body::Media { kind: kind.into(), name: f.name, caption, image: None, file }, Some(f.data))
                    }
                    _ => (Body::text(caption.unwrap_or_default()), None),
                };
                let mut row = self.row(None, body);
                row.image = data;
                row.reply_to = reply_to;
                row.sent = Some(self.outcome());
                let key = row.key.clone();
                self.conversations[at].rows.push(row);
                self.requests.insert((conversation.into(), request), key.clone());
                return Ok((Some(key), true));
            }
            Action::Retry { key } => {
                let i = find(c, &key, None)?;
                if !joined || c.rows[i].sent != Some(Sent::Failed { retry: true }) {
                    return Err(not_possible());
                }
                let sent = self.outcome();
                self.conversations[at].rows[i].sent = Some(sent);
            }
            Action::Edit { key, text } => {
                let i = find(c, &key, Some(Can::Edit))?;
                let row = &mut self.conversations[at].rows[i];
                row.body = Body::text(text);
                row.edited = true;
            }
            Action::Delete { key } => {
                let i = find(c, &key, Some(Can::Delete))?;
                let row = &mut self.conversations[at].rows[i];
                row.body = Body::Deleted;
                row.edited = false;
                row.reactions.clear();
            }
            Action::React { key, emoji, on } => {
                let i = find(c, &key, Some(Can::React))?;
                react(&mut self.conversations[at].rows[i].reactions, emoji, on);
            }
            Action::MarkRead { key } => {
                let i = find(c, &key, None)?;
                let unread = c.rows[i + 1..].iter().filter(|r| r.from.is_some()).count() as u32;
                let c = &mut self.conversations[at];
                c.unread = c.unread.min(unread);
                c.mentions = c.mentions.min(unread);
                c.marked_unread = false;
            }
            Action::MarkUnread { .. } if !self.config.marks_unread => return Err(not_possible()),
            Action::MarkUnread { on } => self.conversations[at].marked_unread = on,
            Action::Thread { key } => {
                find(c, &key, Some(Can::Thread))?;
                let (parent, name, others) = (c.id.clone(), c.name.clone(), c.others.clone());
                let id = format!("{parent}/{key}");
                if !self.conversations.iter().any(|c| c.id == id) {
                    let mut thread = conv(&id, &name, c.kind, ConversationState::Joined, others);
                    thread.parent = Some((parent, key));
                    self.conversations.push(thread);
                }
                return Ok((Some(id), false));
            }
        }
        Ok((None, true))
    }
}

impl Conv {
    /// A group that we are in, and not a thread of one.
    fn in_group(&self) -> bool {
        self.kind == Kind::Group && self.state == ConversationState::Joined && self.parent.is_none()
    }

    /// One that we run.
    fn ours(&self) -> bool {
        self.in_group() && self.role == Role::Admin
    }

    fn role_of(&self, address: &str) -> Role {
        if self.admins.iter().any(|a| a == address) { Role::Admin } else { Role::Member }
    }
}

fn can(c: &Conv, r: &Row) -> Vec<Can> {
    if c.state != ConversationState::Joined || matches!(r.body, Body::Deleted | Body::Notice(_)) {
        return Vec::new();
    }
    if matches!(r.sent, Some(Sent::Queued | Sent::Failed { .. })) {
        return vec![Can::Delete];
    }
    let mut can = vec![Can::Reply, Can::React];
    if r.from.is_none() {
        can.push(Can::Delete);
        if matches!(r.body, Body::Text { .. }) {
            can.push(Can::Edit);
        }
    }
    if c.parent.is_none() {
        can.push(Can::Thread);
    }
    can
}

fn react(reactions: &mut Vec<Reaction>, emoji: String, on: bool) {
    let i = reactions.iter().position(|r| r.emoji == emoji).unwrap_or_else(|| {
        reactions.push(Reaction { emoji, count: 0, mine: false });
        reactions.len() - 1
    });
    let r = &mut reactions[i];
    if r.mine != on {
        r.mine = on;
        r.count = if on { r.count + 1 } else { r.count.saturating_sub(1) };
    }
    if r.count == 0 {
        reactions.remove(i);
    }
}

fn preview(body: &Body) -> String {
    let text = match body {
        Body::Text { plain, .. } => plain,
        Body::Media { name, .. } => name,
        Body::Notice(text) | Body::Unsupported(text) => text,
        Body::Deleted => "Deleted message",
        Body::Locked => "Encrypted message",
    };
    text.lines().next().unwrap_or_default().chars().take(80).collect()
}

impl Provider for Mock {
    fn info(&self) -> Result<Info> {
        let s = self.answer();
        Ok(Info {
            contract: VERSION.into(),
            protocol: s.config.protocol.clone(),
            settings_app: s.config.settings_app.clone(),
            address_hint: "@name or #room".into(),
            // They are made up, like its chats. It plays a protocol where they are keys, so that verifying can be tried.
            address_is_key: s.config.address_is_key,
            icon: s.config.icon.clone(),
            group_address: Some("^#".into()),
        })
    }

    fn accounts(&self) -> Result<Vec<Account>> {
        let s = self.answer();
        Ok(vec![Account {
            id: ACCOUNT.into(),
            address: s.config.address.clone(),
            name: Some("Me".into()),
            state: AccountState::Online,
            new_groups: s.config.invites,
            temporary: s.config.temporary,
            sends_images: true,
            max_file: MAX_FILE,
            run: s.run.clone(),
        }])
    }

    fn conversations(&self, account: &str) -> Result<Vec<Conversation>> {
        let s = self.answer();
        account_known(account)?;
        Ok(s.conversations
            .iter()
            .filter(|c| c.parent.is_none())
            .map(|c| Conversation {
                id: c.id.clone(),
                name: c.name.clone(),
                kind: c.kind,
                peer: c.others.first().filter(|_| c.kind == Kind::Direct).map(|(address, _)| address.clone()),
                state: c.state.clone(),
                security: c.security.into(),
                unread: c.unread,
                mentions: c.mentions + s.threads(&c.id).map(|(_, t)| t.mentions).sum::<u32>(),
                unread_threads: s.threads(&c.id).filter(|(_, t)| t.unread > 0).count() as u32,
                marked_unread: c.marked_unread,
                activity_ms: c.rows.last().map_or(c.created_ms, |r| r.timestamp_ms),
                preview: c.rows.last().map(|r| preview(&r.body)),
                invites: s.invites(c),
                can: if c.ours() { vec![GroupCan::Rename, GroupCan::SetInviters] } else { Vec::new() },
                inviters: (c.kind == Kind::Group).then_some(c.inviters),
                leaving: if c.kind == Kind::Group { Leaving::Kept } else { Leaving::Gone },
                changing: Vec::new(),
                text_only: false,
                disappearing: (c.state == ConversationState::Joined).then_some(Disappearing { after_s: c.after_s, can_set: true }),
            })
            .collect())
    }

    fn spaces(&self, account: &str) -> Result<Vec<Space>> {
        let s = self.answer();
        account_known(account)?;
        let section = |name: Option<&str>, ids: &[&str]| Section {
            name: name.map(Into::into),
            conversations: s.conversations.iter().filter(|c| ids.contains(&c.id.as_str())).map(|c| c.id.clone()).collect(),
        };
        let sections = vec![section(None, &["general"]), section(Some("Projects"), &["kittens", "lobby"])];
        Ok(vec![Space { id: "club".into(), name: format!("{} cat club", s.config.protocol), sections }])
    }

    fn threads(&self, account: &str, conversation: &str) -> Result<Vec<Message>> {
        let s = self.answer();
        let c = s.conv(account, conversation)?;
        let mut all: Vec<Message> = c.rows.iter().map(|r| s.message(c, r)).filter(|m| m.thread.is_some()).collect();
        all.sort_by_key(|m| std::cmp::Reverse(m.thread.as_ref().map(|t| t.activity_ms)));
        all.truncate(MAX_THREADS);
        Ok(all)
    }

    fn members(&self, account: &str, conversation: &str) -> Result<Vec<Member>> {
        let s = self.answer();
        let c = s.conv(account, conversation)?;
        let out = match c.state {
            ConversationState::Invited | ConversationState::Joinable => true,
            ConversationState::Ended(_) => c.kind == Kind::Group,
            _ => false,
        };
        let me = (!out).then(|| Member { role: c.role, ..s.sender(&None).into() });
        let other = |o: &(String, Option<String>)| Member {
            role: c.role_of(&o.0),
            can: if c.ours() { vec![MemberCan::SetRole, MemberCan::Remove] } else { Vec::new() },
            ..s.sender(&Some(o.clone())).into()
        };
        Ok(me.into_iter().chain(c.others.iter().map(other)).collect())
    }

    fn window(&self, account: &str, conversation: &str, before: Option<&str>, limit: u32) -> Result<Window> {
        let s = self.answer();
        let c = s.conv(account, conversation)?;
        let end = match before {
            Some(key) => c.rows.iter().position(|r| r.key == key).ok_or_else(|| not_found("message"))?,
            None => c.rows.len(),
        };
        let start = end.saturating_sub(limit.min(MAX_WINDOW) as usize);
        let older = match (start, c.pruned) {
            (0, false) => Older::Start,
            (0, true) => Older::Gone,
            _ => Older::More,
        };
        // Read up to where only the unread ones from others come after.
        let read = c.rows.iter().enumerate().rev().filter(|(_, r)| r.from.is_some()).nth(c.unread as usize);
        let read = if c.unread == 0 { c.rows.last() } else { read.map(|(_, r)| r) };
        let shown = &c.rows[start..end];
        let read_to = read.filter(|read| shown.iter().any(|r| r.key == read.key)).map(|r| r.key.clone());
        Ok(Window { messages: shown.iter().map(|r| s.message(c, r)).collect(), older, read_to })
    }

    fn image(&self, account: &str, conversation: &str, key: &str) -> Result<String> {
        let s = self.answer();
        let row = s.conv(account, conversation)?.rows.iter().find(|r| r.key == key).ok_or_else(|| not_found("message"))?;
        match row.body {
            Body::Media { image: Some(_), .. } | Body::Media { file: Some(_), .. } => Ok(row.image.clone().unwrap_or_else(|| CAT.into())),
            _ => Err(not_possible()),
        }
    }

    fn act(&self, account: &str, conversation: &str, action: Action) -> Result<Option<String>> {
        let mut s = self.answer();
        let (key, news) = s.act(account, conversation, action)?;
        let events = if news { s.changed(conversation) } else { Vec::new() };
        drop(s);
        self.emit(&events);
        Ok(key)
    }

    fn open_chat(&self, account: &str, address: &str) -> Result<String> {
        let mut s = self.answer();
        account_known(account)?;
        let direct = is_person(address);
        if !direct && (!address.starts_with('#') || address.len() < 2 || address.contains(char::is_whitespace)) {
            return Err(Error::new(Code::Invalid, "an address is @name or #room"));
        }
        let found = s.conversations.iter().find(|c| {
            if direct {
                c.kind == Kind::Direct && c.state == ConversationState::Joined && c.others.iter().any(|(a, _)| a == address)
            } else {
                c.name == address
            }
        });
        if let Some(c) = found {
            return Ok(c.id.clone());
        }
        let id = address.to_owned();
        let others = if direct { vec![(address.to_owned(), None)] } else { Vec::new() };
        s.conversations.push(conv(
            &id,
            if direct { "" } else { address },
            if direct { Kind::Direct } else { Kind::Channel },
            ConversationState::Joined,
            others,
        ));
        drop(s);
        self.emit(&[list_changed()]);
        Ok(id)
    }

    fn create_group(&self, account: &str, name: &str) -> Result<String> {
        let mut s = self.answer();
        account_known(account)?;
        let name = name.trim();
        if name.is_empty() {
            return Err(Error::new(Code::Invalid, "a group needs a name"));
        }
        s.next_key += 1;
        let id = format!("group{}", s.next_key);
        s.conversations.push(Conv { role: Role::Admin, ..conv(&id, name, Kind::Group, ConversationState::Joined, Vec::new()) });
        drop(s);
        self.emit(&[list_changed()]);
        Ok(id)
    }

    /// They join at once.
    fn invite(&self, account: &str, conversation: &str, addresses: &[String]) -> Result<()> {
        let mut s = self.answer();
        let at = s.index(account, conversation)?;
        if !s.invites(&s.conversations[at]).by_address() {
            return Err(not_possible());
        }
        if let Some(bad) = addresses.iter().find(|a| !is_person(a) || **a == s.config.address) {
            return Err(Error::new(Code::Invalid, format!("{bad} can't be invited: an address is @name, and not your own")));
        }
        let others = &mut s.conversations[at].others;
        for address in addresses {
            if !others.iter().any(|(a, _)| a == address) {
                others.push((address.clone(), None));
            }
        }
        let events = s.changed(conversation);
        drop(s);
        self.emit(&events);
        Ok(())
    }

    /// As long as River's can be.
    fn invite_link(&self, account: &str, conversation: &str) -> Result<InviteLink> {
        let mut s = self.answer();
        let at = s.index(account, conversation)?;
        if !s.invites(&s.conversations[at]).by_link() {
            return Err(not_possible());
        }
        s.next_key += 1;
        let link = format!("https://mock.invalid/#invitation={}{}", s.next_key, "KittensNap9".repeat(42));
        Ok(InviteLink { link, note: "It lets one person in, whoever that is.".into() })
    }

    fn accept_invite(&self, account: &str, conversation: &str) -> Result<()> {
        let mut s = self.answer();
        let at = s.index(account, conversation)?;
        if !matches!(s.conversations[at].state, ConversationState::Invited | ConversationState::Joinable) {
            return Err(not_possible());
        }
        s.conversations[at].state = ConversationState::Joined;
        let events = s.changed(conversation);
        drop(s);
        self.emit(&events);
        Ok(())
    }

    fn leave(&self, account: &str, conversation: &str) -> Result<()> {
        let mut s = self.answer();
        let at = s.index(account, conversation)?;
        let c = &s.conversations[at];
        let events = if c.kind == Kind::Group && matches!(c.state, ConversationState::Joined | ConversationState::ReadOnly(_)) {
            s.end(at, None, "left", "You left this group.");
            s.changed(conversation)
        } else {
            s.conversations.remove(at);
            s.conversations.retain(|c| c.parent.as_ref().is_none_or(|(p, _)| p != conversation));
            vec![list_changed()]
        };
        drop(s);
        self.emit(&events);
        Ok(())
    }

    fn manage(&self, account: &str, conversation: &str, change: Change) -> Result<()> {
        let mut s = self.answer();
        let at = s.index(account, conversation)?;
        s.manage(at, change)?;
        let events = s.changed(conversation);
        drop(s);
        self.emit(&events);
        Ok(())
    }
}

fn conv(id: &str, name: &str, kind: Kind, state: ConversationState, others: Vec<(String, Option<String>)>) -> Conv {
    Conv {
        id: id.into(),
        name: name.into(),
        kind,
        state,
        security: "Not encrypted (mock)",
        created_ms: now_ms(),
        others,
        role: Role::Member,
        admins: Vec::new(),
        inviters: Inviters::Everyone,
        after_s: 0,
        rows: Vec::new(),
        unread: 0,
        mentions: 0,
        marked_unread: false,
        pruned: false,
        invites_by_link: false,
        parent: None,
    }
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

fn seed(config: Config) -> State {
    let mut s = State {
        config,
        run: new_run(),
        conversations: Vec::new(),
        requests: HashMap::new(),
        next_key: 0,
        clock_ms: 0,
        fail_next: None,
        delay: Duration::ZERO,
        reorder: 0,
        held: Vec::new(),
    };
    let person = |name: &str| (format!("@{}:mock", name.to_lowercase()), Some(name.to_owned()));
    let (alice, bob) = (person("Alice"), person("Bob"));
    // Seeds are a minute apart from a fixed time, so two runs show the same history.
    let mut time = 1_790_000_000_000;
    let mut row = |s: &mut State, from: Option<&(String, Option<String>)>, body: Body| {
        let mut r = s.row(from.cloned(), body);
        time += 60_000;
        r.timestamp_ms = time;
        r
    };

    let mut direct = conv("direct", "Alice", Kind::Direct, ConversationState::Joined, vec![alice.clone()]);
    let mut hello = row(&mut s, Some(&alice), Body::text("Hello"));
    hello.reactions.push(Reaction { emoji: "👋".into(), count: 1, mine: false });
    let hello_key = hello.key.clone();
    direct.rows.push(hello);
    for (sent, text) in [
        (Sent::Delivered, "Hi Alice"),
        (Sent::Accepted, "Lunch?"),
        (Sent::HandedOff, "Around noon"),
        (Sent::Failed { retry: false }, "Too long to send"),
        (Sent::Failed { retry: true }, "Did not go out"),
        (Sent::Queued, "Still waiting"),
    ] {
        let mut r = row(&mut s, None, Body::text(text));
        r.sent = Some(sent);
        if text == "Hi Alice" {
            r.reply_to = Some(hello_key.clone());
            r.edited = true;
        }
        direct.rows.push(r);
    }
    direct.unread = 1;
    direct.mentions = 1;

    let mut group = conv("group", "Cat herders", Kind::Group, ConversationState::Joined, vec![alice.clone(), bob.clone()]);
    group.role = Role::Admin;
    for n in 1..=450 {
        let from = [Some(&alice), Some(&bob), None][n % 3];
        group.rows.push(row(&mut s, from, Body::text(format!("Message {n}"))));
    }
    for body in [
        Body::Notice("Bob joined".into()),
        Body::Text { plain: "bold".into(), html: Some("<b>bold</b>".into()) },
        Body::Media {
            kind: "image".into(),
            name: "cat.png".into(),
            caption: None,
            image: Some(Size { width: 48, height: 32 }),
            file: None,
        },
        Body::Deleted,
        Body::Locked,
        Body::Unsupported("a poll".into()),
    ] {
        group.rows.push(row(&mut s, Some(&bob), body));
    }

    let mut invite = conv("invite", "Book club", Kind::Group, ConversationState::Invited, vec![bob.clone()]);
    invite.admins.push(bob.0.clone());

    let why = ConversationState::ReadOnly("this room was closed".into());
    let mut archive = conv("archive", "Old room", Kind::Group, why, vec![alice.clone()]);
    archive.pruned = true;
    archive.rows.push(row(&mut s, Some(&alice), Body::text("We are moving")));
    archive.rows.push(row(&mut s, None, Body::text("See you there")));

    let gone = ConversationState::Ended("Mock was restarted, which ends its chats.".into());
    let mut ended = conv("ended", "Alice", Kind::Direct, gone, vec![alice.clone()]);
    ended.rows.push(row(&mut s, Some(&alice), Body::text("Talk tomorrow")));

    let both = vec![alice.clone(), bob.clone()];
    let mut general = conv("general", "general", Kind::Channel, ConversationState::Joined, both.clone());
    let root = row(&mut s, Some(&alice), Body::text("Who feeds the cats this week?"));
    let mut feeding = conv(&format!("general/{}", root.key), "general", Kind::Channel, ConversationState::Joined, both);
    feeding.parent = Some(("general".into(), root.key.clone()));
    general.rows.push(root);
    general.rows.push(row(&mut s, Some(&bob), Body::text("The new scratching post is here")));
    general.unread = 1;
    feeding.rows.push(row(&mut s, None, Body::text("I can do Monday")));
    feeding.rows.push(row(&mut s, Some(&bob), Body::text("@Me and Tuesday?")));
    (feeding.unread, feeding.mentions) = (1, 1);
    let mut kittens = conv("kittens", "kittens", Kind::Channel, ConversationState::Joined, vec![bob.clone()]);
    kittens.rows.push(row(&mut s, Some(&bob), Body::text("Six weeks old today")));
    let lobby = conv("lobby", "lobby", Kind::Channel, ConversationState::Joinable, Vec::new());

    let mut street = conv("street", "Street party", Kind::Group, ConversationState::Joined, vec![bob.clone()]);
    street.rows.push(row(&mut s, Some(&bob), Body::text("Who else is coming?")));
    street.invites_by_link = true;
    street.admins.push(bob.0.clone());

    s.conversations = vec![direct, group, invite, archive, ended, general, feeding, kittens, lobby, street];
    s
}
