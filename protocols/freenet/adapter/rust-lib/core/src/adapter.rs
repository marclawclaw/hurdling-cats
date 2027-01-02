//! The adapter: the contract's calls, and the settings app's.
//!
//! On disk, `key.json` says where the key is that `rooms.db` is encrypted with: in the keyring, or in `key` beside it.

use crate::{
    Events,
    interface::{contract::*, *},
    node::{Node, check_address},
    room::{Act, Arrived, Reply as Answer, Room, Standing},
    secrets::{self, Key, KeyIn},
    session::{OUTDATED, Open, Session},
    store::{Row, Store},
};
use river_core::room_state::{member::MemberId, message::MessageId};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

/// River knows no accounts: a person has a key in every room, and nothing joins them. So all rooms are in one here.
pub const ACCOUNT: &str = "river";
pub const SETTINGS_APP: &str = "hurdling_cats_freenet_ui";
/// What River calls people who chose no name.
const DEFAULT_NICK: &str = "Member";
/// The longest name that River's own rooms allow, in bytes.
const LONGEST_NICK: usize = 50;
/// The hub reads the list of a connected adapter at least twice in this time.
const HUB_READS: Duration = Duration::from_secs(75);
const NOTE: &str = "It lets one person in, whoever uses it first. Send it privately. Whoever has it can read the room's \
messages, even without joining. It works for as long as you are in the room, and can't be taken back.";

pub struct Adapter<N: Node> {
    inner: Arc<Inner<N>>,
    runtime: Option<tokio::runtime::Runtime>,
}

struct Inner<N> {
    dir: PathBuf,
    events: Arc<dyn Events>,
    node: Arc<N>,
    phase: Mutex<Phase<N>>,
    run: String,
    hub_read: Mutex<Option<Instant>>,
    own: Mutex<Option<OwnNode>>,
}

/// The node that comes with Hurdling Cats, as the module that runs it describes it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnNode {
    /// "stopped", "starting", "running" or "stopping".
    pub state: String,
    pub address: Option<String>,
    /// How many other nodes it is connected to. With 0 it reaches nobody.
    pub peers: Option<u32>,
    /// Why it last ended by itself, until it has found others.
    pub problem: Option<String>,
}

enum Phase<N> {
    Opening,
    /// The files can't be opened, and why.
    Shut(String),
    In(Arc<Session<N>>, KeyIn),
}

#[derive(Serialize, Deserialize)]
struct Known {
    /// Names the key in the keyring.
    id: String,
    key_in: KeyIn,
}

/// Everything the settings app shows.
#[derive(Debug, Serialize)]
pub struct Settings {
    pub state: AccountState,
    /// Whether the files could be opened. The fields below are only known then.
    pub open: bool,
    /// The person's own choice of a node, or empty for the one that comes with Hurdling Cats.
    pub node: String,
    /// That one, unless the person chose another.
    pub own_node: Option<OwnNode>,
    pub nickname: String,
    /// Where the key is.
    pub key_in: Option<KeyIn>,
    /// River has moved to a room contract that this version doesn't know.
    pub outdated: bool,
    pub rooms: usize,
    /// Whether Hurdling Cats shows the rooms.
    pub in_hub: bool,
}

fn not_found(what: &str) -> Error {
    Error::new(Code::NotFound, format!("no such {what}"))
}

fn impossible(why: impl Into<String>) -> Error {
    Error::new(Code::NotPossible, why)
}

fn invalid(why: impl Into<String>) -> Error {
    Error::new(Code::Invalid, why)
}

impl<N: Node> Adapter<N> {
    /// Answers at once. The rooms open in the background, as the keyring may ask for a password first.
    pub fn open(dir: &Path, events: Arc<dyn Events>, node: N) -> std::result::Result<Self, String> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("freenet")
            // Post-quantum keys take much of it.
            .thread_stack_size(8 * 1024 * 1024)
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        let inner = Arc::new(Inner {
            dir: dir.into(),
            events,
            node: Arc::new(node),
            phase: Mutex::new(Phase::Opening),
            run: new_run(),
            hub_read: Mutex::new(None),
            own: Mutex::new(None),
        });
        runtime.spawn(inner.clone().start());
        Ok(Self { inner, runtime: Some(runtime) })
    }

    fn session(&self, account: &str) -> Result<Arc<Session<N>>> {
        if account != ACCOUNT {
            return Err(not_found("account"));
        }
        match &*self.inner.phase.lock().unwrap() {
            Phase::Opening => Err(Error::new(Code::Unavailable, "The rooms are still being opened.")),
            Phase::Shut(why) => Err(Error::new(Code::Unavailable, why)),
            Phase::In(session, _) => Ok(session.clone()),
        }
    }

    fn room(&self, account: &str, id: &str) -> Result<(Arc<Session<N>>, Arc<Open>)> {
        let session = self.session(account)?;
        let open = session.find(id).ok_or_else(|| not_found("conversation"))?;
        Ok((session, open))
    }

    fn wait<T>(&self, work: impl Future<Output = T>) -> T {
        self.runtime.as_ref().expect("taken only when dropped").block_on(work)
    }

    // The settings app's calls.

    pub fn settings(&self) -> Settings {
        let in_hub = self.inner.hub_read.lock().unwrap().is_some_and(|at| at.elapsed() < HUB_READS);
        let shut = |state| Settings {
            state,
            open: false,
            node: String::new(),
            own_node: None,
            nickname: String::new(),
            key_in: None,
            outdated: false,
            rooms: 0,
            in_hub,
        };
        match &*self.inner.phase.lock().unwrap() {
            Phase::Opening => shut(AccountState::Connecting),
            Phase::Shut(why) => shut(AccountState::Attention(why.clone())),
            Phase::In(s, key_in) => Settings {
                state: self.inner.state(s),
                open: true,
                node: s.chosen().unwrap_or_default(),
                own_node: if s.chosen().is_none() { self.inner.own.lock().unwrap().clone() } else { None },
                nickname: s.nick(),
                key_in: Some(*key_in),
                outdated: s.outdated(),
                rooms: s.list().len(),
                in_hub,
            },
        }
    }

    /// Uses the node at this address, or with an empty one that of Hurdling Cats.
    pub fn set_node(&self, typed: &str) -> Result<()> {
        let session = self.session(ACCOUNT)?;
        let chosen = if typed.trim().is_empty() { None } else { Some(check_address(typed).map_err(invalid)?) };
        session.store.set_fact("node", chosen.as_deref().unwrap_or_default())?;
        session.choose(chosen);
        self.inner.use_own(&session);
        self.inner.events.settings_changed();
        self.inner.events.accounts_changed();
        Ok(())
    }

    /// Whether the node of Hurdling Cats should run: not before the person uses Freenet, as others see this computer then.
    pub fn needs_own_node(&self) -> bool {
        match &*self.inner.phase.lock().unwrap() {
            Phase::In(s, _) => s.chosen().is_none() && (!s.list().is_empty() || self.inner.hub_read.lock().unwrap().is_some()),
            _ => false,
        }
    }

    /// What there is to know of that node now.
    pub fn own_node(&self, now: OwnNode) {
        {
            let mut own = self.inner.own.lock().unwrap();
            if own.as_ref() == Some(&now) {
                return;
            }
            *own = Some(now);
        }
        if let Ok(session) = self.session(ACCOUNT) {
            self.inner.use_own(&session);
        }
        self.inner.events.settings_changed();
        self.inner.events.accounts_changed();
    }

    /// The name others see, in every room from now on.
    pub fn set_nickname(&self, name: &str) -> Result<()> {
        let session = self.session(ACCOUNT)?;
        let name = name.trim();
        if name.is_empty() || name.len() > LONGEST_NICK {
            return Err(invalid(format!("Choose a name of up to {LONGEST_NICK} letters.")));
        }
        session.store.set_fact("nickname", name)?;
        session.set_nick(name);
        self.inner.events.settings_changed();
        self.inner.events.accounts_changed();
        Ok(())
    }

    /// Tries again to open the files.
    pub fn retry(&self) -> Result<()> {
        {
            let mut phase = self.inner.phase.lock().unwrap();
            if !matches!(*phase, Phase::Shut(_)) {
                return Err(impossible("There is nothing to try again."));
            }
            *phase = Phase::Opening;
        }
        self.inner.events.settings_changed();
        self.runtime.as_ref().expect("taken only when dropped").spawn(self.inner.clone().start());
        Ok(())
    }

    /// The hub read our chats, so it is connected.
    pub fn hub_reads(&self) {
        *self.inner.hub_read.lock().unwrap() = Some(Instant::now());
    }
}

impl<N: Node> Drop for Adapter<N> {
    fn drop(&mut self) {
        if let Phase::In(session, _) = &*self.inner.phase.lock().unwrap() {
            session.close();
        }
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_timeout(Duration::from_secs(5));
        }
    }
}

impl<N: Node> Inner<N> {
    /// Connects to the node of Hurdling Cats where it is now, unless the person chose another. Not before it has found
    /// others: it answers earlier, but what is written then would count as sent and be nowhere.
    fn use_own(&self, session: &Session<N>) {
        if session.chosen().is_none() {
            let own = self.own.lock().unwrap().clone().filter(|o| o.peers > Some(0));
            session.set_address(&own.and_then(|o| o.address).unwrap_or_default());
        }
    }

    fn state(&self, session: &Session<N>) -> AccountState {
        if session.chosen().is_some() {
            return session.state();
        }
        match &*self.own.lock().unwrap() {
            Some(OwnNode { peers: Some(1..), .. }) => session.state(),
            Some(OwnNode { problem: Some(why), .. }) => AccountState::Offline(format!("The Freenet node can't connect. {why}")),
            _ => AccountState::Connecting,
        }
    }

    async fn start(self: Arc<Self>) {
        let phase = match self.unlock().await {
            Ok((store, key_in)) => self.begin(store).map(|s| Phase::In(s, key_in)).unwrap_or_else(|e| Phase::Shut(e.message)),
            Err(why) => Phase::Shut(why),
        };
        *self.phase.lock().unwrap() = phase;
        self.events.accounts_changed();
        self.events.conversations_changed(ACCOUNT);
        self.events.settings_changed();
    }

    async fn unlock(&self) -> std::result::Result<(Store, KeyIn), String> {
        let (note, db) = (self.dir.join("key.json"), self.dir.join("rooms.db"));
        let (key, key_in): (Key, KeyIn) = match fs::read(&note) {
            Ok(json) => {
                let known: Known = serde_json::from_slice(&json).map_err(|e| format!("key.json is damaged: {e}"))?;
                let moved = serde_json::to_vec(&Known { id: known.id.clone(), key_in: KeyIn::Keyring }).map_err(|e| e.to_string())?;
                secrets::load(&self.dir, &known.id, known.key_in, (note.clone(), moved)).await?
            }
            // A new key would never open what is there.
            Err(e) if e.kind() != std::io::ErrorKind::NotFound || db.exists() => return Err(format!("key.json can't be read: {e}")),
            Err(_) => {
                let id = hex::encode(rand::random::<[u8; 8]>());
                let (key, key_in) = secrets::create(&self.dir, &id).await?;
                let known = serde_json::to_vec(&Known { id, key_in }).map_err(|e| e.to_string())?;
                secrets::write_private(&note, &known).map_err(|e| e.to_string())?;
                (key, key_in)
            }
        };
        Ok((Store::open(&db, &key).map_err(|e| e.message)?, key_in))
    }

    fn begin(&self, store: Store) -> Result<Arc<Session<N>>> {
        let chosen = store.fact("node")?.filter(|n| !n.is_empty());
        let nick = store.fact("nickname")?.unwrap_or_else(|| DEFAULT_NICK.into());
        let session = Session::open(store, self.events.clone(), self.node.clone(), chosen, &nick)?;
        self.use_own(&session);
        Ok(session)
    }
}

fn state_of<N: Node>(session: &Session<N>, room: &Room) -> ConversationState {
    match room.standing() {
        Standing::Removed => ConversationState::ReadOnly("You were removed from this room.".into()),
        _ if session.outdated() => ConversationState::ReadOnly(OUTDATED.into()),
        Standing::Full => ConversationState::ReadOnly("You dropped out of this room, and it is full.".into()),
        Standing::Locked => {
            ConversationState::ReadOnly("The room's key was changed. You get the new one when its owner's River app is next online.".into())
        }
        Standing::Writes => ConversationState::Joined,
    }
}

fn preview(body: &Body) -> Option<String> {
    let text = match body {
        Body::Text { plain, .. } => plain,
        Body::Notice(what) | Body::Unsupported(what) => what,
        _ => return None,
    };
    Some(text.lines().next().unwrap_or_default().chars().take(160).collect())
}

fn sender(room: &Room, member: MemberId, me: bool) -> Sender {
    Sender { address: member.to_string(), name: room.name_of(member).filter(|n| *n != member.to_string()), me }
}

/// Something to do, and the message of ours that it takes the place of.
type Doing = (Act, Option<MessageId>);

/// What can be done to a message in a room that can be written in.
fn can(row: &Row, room: &Room, held: &HashSet<MessageId>) -> Vec<Can> {
    if !matches!(row.body, Body::Text { .. }) || matches!(row.sent, Some(Sent::Failed { .. } | Sent::HandedOff)) {
        return vec![];
    }
    match (held.contains(&row.river), row.author == room.me()) {
        // River has dropped it, so there is nothing left to change.
        (false, _) => vec![Can::Reply],
        (true, false) => vec![Can::Reply, Can::React],
        (true, true) => vec![Can::Reply, Can::Edit, Can::Delete, Can::React],
    }
}

impl<N: Node> Provider for Adapter<N> {
    fn info(&self) -> Result<Info> {
        Ok(Info {
            contract: VERSION.into(),
            protocol: "Freenet".into(),
            settings_app: SETTINGS_APP.into(),
            address_hint: "an invitation to a River room".into(),
            // Nobody has an address here.
            address_is_key: false,
            icon: include_str!("icon.b64").into(),
            group_address: Some(String::new()),
        })
    }

    fn accounts(&self) -> Result<Vec<Account>> {
        let account = |name, state| Account {
            id: ACCOUNT.into(),
            address: String::new(),
            name,
            state,
            new_groups: Invites::Link,
            temporary: false,
            sends_images: false,
            max_file: 0,
            run: self.inner.run.clone(),
        };
        Ok(vec![match &*self.inner.phase.lock().unwrap() {
            Phase::Opening => account(None, AccountState::Connecting),
            Phase::Shut(why) => account(None, AccountState::Attention(why.clone())),
            Phase::In(s, _) => account(Some(s.nick()), self.inner.state(s)),
        }])
    }

    fn conversations(&self, account: &str) -> Result<Vec<Conversation>> {
        // The hub shows why an account isn't open only if its lists can be read.
        let session = match self.session(account) {
            Err(e) if e.code == Code::Unavailable => return Ok(vec![]),
            session => session?,
        };
        let conversation = |open: Arc<Open>| {
            let summary = session.store.summary(&open.id)?;
            let newest = session.store.rows(&open.id, None, 1)?.pop();
            let room = open.room();
            let state = state_of(&session, &room);
            Ok(Conversation {
                id: open.id.clone(),
                name: room.name().unwrap_or_default(),
                kind: Kind::Group,
                peer: None,
                invites: if state == ConversationState::Joined { Invites::Link } else { Invites::None },
                can: vec![],
                inviters: None,
                leaving: Leaving::Forgotten,
                changing: vec![],
                text_only: false,
                disappearing: None,
                state,
                security: if room.private() { "Private room, end-to-end encrypted" } else { "Public room, anyone can read it" }.into(),
                unread: summary.unread,
                mentions: summary.mentions,
                unread_threads: 0,
                marked_unread: false,
                // A clock that runs ahead must not keep a room on top.
                activity_ms: newest.as_ref().map_or(summary.since, |m| millis(m).min(crate::store::now_ms())),
                preview: newest.and_then(|m| preview(&m.body)),
            })
        };
        session.list().into_iter().map(conversation).collect()
    }

    /// River has none.
    fn spaces(&self, account: &str) -> Result<Vec<Space>> {
        if account == ACCOUNT { Ok(vec![]) } else { Err(not_found("account")) }
    }

    fn threads(&self, account: &str, conversation: &str) -> Result<Vec<Message>> {
        self.room(account, conversation).map(|_| vec![])
    }

    fn members(&self, account: &str, conversation: &str) -> Result<Vec<Member>> {
        let (_, open) = self.room(account, conversation)?;
        let room = open.room();
        Ok(room.members().into_iter().map(|m| sender(&room, m, m == room.me()).into()).collect())
    }

    fn window(&self, account: &str, conversation: &str, before: Option<&str>, limit: u32) -> Result<Window> {
        let (session, open) = self.room(account, conversation)?;
        let store = &session.store;
        let before = before.map(|key| self.row(&session, conversation, key)).transpose()?;
        let limit = limit.min(MAX_WINDOW);
        let mut rows = store.rows(conversation, before.as_ref(), limit + 1)?;
        let more = rows.len() > limit as usize;
        if more {
            rows.remove(0);
        }
        let older = match more {
            true => Older::More,
            false if store.summary(conversation)?.cut => Older::Gone,
            false => Older::Start,
        };
        let quotes =
            rows.iter().map(|r| r.reply.as_ref().map(|to| store.find(conversation, to)).transpose()).collect::<Result<Vec<_>>>()?;
        let read_to = store.read_to(conversation)?.filter(|id| rows.iter().any(|r| r.id == *id)).map(|id| id.to_string());
        let room = open.room();
        let (held, joined) = (room.held(), state_of(&session, &room) == ConversationState::Joined);
        let message = |(r, quote): (Row, Option<Option<Row>>)| Message {
            key: r.id.to_string(),
            sender: sender(&room, r.author, r.mine),
            timestamp_ms: millis(&r),
            can: if joined { can(&r, &room, &held) } else { vec![] },
            disappears: None,
            // What a reply says of the message it answers is unproven, so it is not shown for one we never had.
            reply_to: quote.map(|to| Quote {
                key: to.as_ref().map(|t| t.id.to_string()),
                sender: to.as_ref().and_then(|t| sender(&room, t.author, t.mine).name),
                preview: to.as_ref().and_then(|t| preview(&t.body)),
            }),
            edited: r.edited,
            reactions: (r.reactions.iter())
                .map(|(emoji, who)| Reaction { emoji: emoji.clone(), count: who.len() as u32, mine: who.contains(&room.me()) })
                .collect(),
            sent: r.sent,
            thread: None,
            body: r.body,
        };
        Ok(Window { messages: rows.into_iter().zip(quotes).map(message).collect(), older, read_to })
    }

    fn act(&self, account: &str, conversation: &str, action: Action) -> Result<Option<String>> {
        action.meant_for(&self.inner.run)?;
        let (session, open) = self.room(account, conversation)?;
        let key = match &action {
            Action::Send { reply_to, .. } | Action::SendFile { reply_to, .. } => reply_to.as_ref(),
            Action::Retry { key } | Action::Edit { key, .. } | Action::Delete { key } => Some(key),
            Action::React { key, .. } | Action::MarkRead { key } | Action::Thread { key } => Some(key),
            Action::MarkUnread { .. } => None,
        };
        let row = key.map(|key| self.row(&session, conversation, key)).transpose()?;
        // Under the room's lock, so that one request is one message, and nothing changes between looking and doing.
        let act = |wanted: Option<Can>, request: Option<&str>, make: &dyn Fn(&Room, Option<Row>) -> Result<Doing>| {
            session.change(&open, |room, nick| {
                if request.map(|r| session.store.answered(conversation, r)).transpose()?.flatten().is_some() {
                    return Ok(((), Arrived::default()));
                }
                if let ConversationState::ReadOnly(why) = state_of(&session, room) {
                    return Err(impossible(why));
                }
                // Read again: it may have been signed anew meanwhile.
                let row = row.as_ref().map(|r| session.store.row(conversation, r.id)).transpose()?.flatten();
                if let (Some(row), Some(wanted)) = (&row, wanted)
                    && !can(row, room, &room.held()).contains(&wanted)
                {
                    return Err(impossible("This can't be done to that message any more."));
                }
                let (act, instead_of) = make(room, row)?;
                let id = room.act(act, nick).map_err(invalid)?;
                let renamed = instead_of.map(|old| (old, id.clone())).into_iter().collect();
                Ok(((), Arrived { asked: request.map(|r| (id, r.into())), renamed, ..Default::default() }))
            })
        };
        let target = |row: Option<Row>| row.map(|r| r.river).ok_or_else(|| not_found("message"));
        let some_text = |text: &str| if text.trim().is_empty() { Err(invalid("There is nothing to send.")) } else { Ok(()) };
        match action {
            Action::SendFile { .. } => Err(impossible("River has no files.")),
            Action::Send { image: Some(_), .. } => Err(impossible("River has no pictures.")),
            Action::Send { text, reply_to, request, image: None, .. } => {
                some_text(&text)?;
                let make =
                    |room: &Room, row: Option<Row>| Ok((Act::Say { text: text.clone(), reply: row.map(|r| answer(room, &r)) }, None));
                act(reply_to.map(|_| Can::Reply), Some(&request), &make)?;
                Ok(session.store.answered(conversation, &request)?.map(|id| id.to_string()))
            }
            Action::Retry { .. } => act(None, None, &|room, row| {
                let row = row.filter(|r| r.sent == Some(Sent::Failed { retry: true }) && r.author == room.me());
                let Some((row, text)) = row.and_then(|r| match r.body.clone() {
                    Body::Text { plain, .. } => Some((r, plain)),
                    _ => None,
                }) else {
                    return Err(impossible("That message did not fail."));
                };
                let to = row.reply.as_ref().map(|to| session.store.find(conversation, to)).transpose()?.flatten();
                Ok((Act::Say { text, reply: to.map(|to| answer(room, &to)) }, Some(row.river)))
            })
            .map(|_| None),
            Action::Edit { text, .. } => {
                some_text(&text)?;
                act(Some(Can::Edit), None, &|_, row| Ok((Act::Edit { target: target(row)?, text: text.clone() }, None))).map(|_| None)
            }
            Action::Delete { .. } => act(Some(Can::Delete), None, &|_, row| Ok((Act::Delete { target: target(row)? }, None))).map(|_| None),
            Action::React { emoji, on, .. } => {
                act(Some(Can::React), None, &|_, row| Ok((Act::React { target: target(row)?, emoji: emoji.clone(), on }, None)))
                    .map(|_| None)
            }
            Action::MarkRead { .. } => {
                if let Some(row) = &row
                    && session.store.read_up_to(conversation, row)?
                {
                    self.inner.events.changed(ACCOUNT, conversation);
                }
                Ok(None)
            }
            Action::MarkUnread { .. } | Action::Thread { .. } => Err(impossible("River has no such thing.")),
        }
    }

    fn open_chat(&self, account: &str, address: &str) -> Result<String> {
        let session = self.session(account)?;
        self.wait(session.join(address))
    }

    fn create_group(&self, account: &str, name: &str) -> Result<String> {
        let session = self.session(account)?;
        let name = name.trim();
        if name.is_empty() {
            return Err(invalid("A room needs a name."));
        }
        if session.outdated() {
            return Err(impossible(OUTDATED));
        }
        self.wait(session.create(name))
    }

    fn invite(&self, account: &str, conversation: &str, _: &[String]) -> Result<()> {
        self.room(account, conversation)?;
        Err(impossible("River rooms are joined with an invitation: make one, and send it."))
    }

    fn invite_link(&self, account: &str, conversation: &str) -> Result<InviteLink> {
        let (session, open) = self.room(account, conversation)?;
        if let ConversationState::ReadOnly(why) = state_of(&session, &open.room()) {
            return Err(impossible(why));
        }
        Ok(InviteLink { link: self.wait(session.invite(&open))?, note: NOTE.into() })
    }

    fn accept_invite(&self, account: &str, conversation: &str) -> Result<()> {
        self.room(account, conversation)?;
        Err(impossible("You are in this room already."))
    }

    /// Only forgets the room. River drops members by itself once nothing they wrote is left there.
    fn leave(&self, account: &str, conversation: &str) -> Result<()> {
        let (session, _) = self.room(account, conversation)?;
        session.leave(conversation)
    }
}

impl<N: Node> Adapter<N> {
    fn row(&self, session: &Session<N>, room: &str, key: &str) -> Result<Row> {
        let row = key.parse().ok().map(|id| session.store.row(room, id)).transpose()?.flatten();
        row.ok_or_else(|| not_found("message"))
    }
}

fn answer(room: &Room, to: &Row) -> Answer {
    let preview = preview(&to.body).unwrap_or_default().chars().take(100).collect();
    Answer { to: to.river.clone(), name: room.name_of(to.author).unwrap_or_default(), preview }
}

fn millis(row: &Row) -> u64 {
    (row.at / 1_000_000).max(0) as u64
}
