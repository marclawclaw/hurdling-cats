//! The adapter: the contract's calls, and the settings app's.
//!
//! One thread keeps the connection to the node and what we remember of it. On disk there is only a note that the node has
//! an identity, so that it runs from the start and messages can arrive.

use crate::{
    Events,
    chats::{Chat, can, preview},
    interface::{contract::*, *},
    node::{self, Connection, ConnectionState, Found, Me, Network},
    servers::{self, RunBy, Server},
    wire::{Client, Failure, Kind as As, News},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        mpsc::{Receiver, RecvTimeoutError},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub use crate::node::Discovery;

pub const ACCOUNT: &str = "ratspeak";
pub const SETTINGS_APP: &str = "hurdling_cats_ratspeak_ui";
/// The longest name that Ratspeak announces, in bytes.
const LONGEST_NAME: usize = 128;
/// The hub reads the list of a connected adapter at least twice in this time.
const HUB_READS: Duration = Duration::from_secs(75);
/// Before connecting again, and between looks at an identity that is being made.
const SOON: Duration = Duration::from_secs(1);
/// The node says when something changes, so this is only for what it might forget to say.
const CALM: Duration = Duration::from_secs(60);
/// The node doesn't say when a server was found.
const FINDS: Duration = Duration::from_secs(15);
const LOOKS_FOR_NETWORK: Duration = Duration::from_millis(700);
const NAMELESS: &str = "Choose your name in Ratspeak Settings.";
const NO_CONNECTION: &str = "Nobody can be reached yet. Connect to a server in Ratspeak Settings.";
const CONNECTED_ALREADY: &str = "You have this connection already.";

/// The node that comes with Hurdling Cats, as the module that runs it describes it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnNode {
    /// "stopped", "starting", "running" or "stopping".
    pub state: String,
    /// Where its socket is while it runs.
    pub socket: Option<PathBuf>,
    /// Why it last ended by itself.
    pub problem: Option<String>,
}

/// Everything the settings app shows.
#[derive(Debug, Serialize)]
pub struct Settings {
    pub state: AccountState,
    /// Whether there is an identity and its node answers. Only then can the connections be changed.
    pub open: bool,
    pub name: String,
    pub address: String,
    pub connections: Vec<Connection>,
    /// Whether others are looked for in the local network.
    pub local: bool,
    /// The public servers that there is no connection to yet.
    pub servers: Vec<&'static Server>,
    pub discovery: Discovery,
    pub found: Vec<Found>,
    /// Whether Hurdling Cats shows the chats.
    pub in_hub: bool,
}

pub struct Adapter {
    inner: Arc<Inner>,
    keeper: Option<JoinHandle<()>>,
}

struct Inner {
    /// Its being there says that the node has an identity.
    note: PathBuf,
    events: Arc<dyn Events>,
    world: Mutex<World>,
    run: String,
    /// The node's place changed, or we close.
    wake: Condvar,
    /// Held from asking the node to taking its answer in, so that an old answer never replaces a newer one.
    reading: Mutex<()>,
    /// Held while the node is given the name, so that no two make an address.
    naming: Mutex<()>,
}

#[derive(Default)]
struct World {
    closing: bool,
    own: OwnNode,
    link: Link,
    /// A name the person chose, until the node has it.
    wanted: Option<String>,
    /// The node took the first name and makes the address.
    making: bool,
    /// Known, together with the chats, also while the node is away.
    me: Option<Me>,
    network: Network,
    chats: BTreeMap<String, Chat>,
    hub_read: Option<Instant>,
}

#[derive(Default)]
enum Link {
    #[default]
    Away,
    /// The node has no identity yet.
    Nameless(Arc<Client>),
    Ready(Arc<Client>),
}

/// What to read from the node again.
#[derive(Default)]
struct Stale {
    everything: bool,
    list: bool,
    network: bool,
    chats: HashSet<String>,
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

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// The id under which the node keeps a message that we send. The same request always gives the same one, also after a
/// restart, and the node sends nothing for an id that it has.
fn letter_id(chat: &str, request: &str) -> String {
    let hash = Sha256::digest(format!("{chat}\n{request}"));
    let hex: String = hash[..16].iter().map(|b| format!("{b:02x}")).collect();
    format!("out_{hex}")
}

/// The host and port of a server.
fn parse_server(typed: &str) -> std::result::Result<(String, u16), String> {
    let wrong = || "Give a server as host:port, such as mesh.example.org:4242.".to_owned();
    let (host, port) = typed.trim().rsplit_once(':').ok_or_else(wrong)?;
    let bare = host.strip_prefix('[').and_then(|h| h.strip_suffix(']'));
    let host = bare.unwrap_or(host);
    let fine = match bare {
        Some(ip) => ip.parse::<std::net::Ipv6Addr>().is_ok(),
        None => !host.is_empty() && host.chars().all(|c| c.is_ascii_alphanumeric() || "-._".contains(c)),
    };
    match port.parse() {
        Ok(port) if fine && port != 0 => Ok((host.to_ascii_lowercase(), port)),
        _ => Err(wrong()),
    }
}

impl Adapter {
    /// Answers at once. `dir` is where the note goes.
    pub fn open(dir: &Path, events: Arc<dyn Events>) -> Self {
        let inner = Arc::new(Inner {
            note: dir.join("has-identity"),
            events,
            world: Mutex::default(),
            run: new_run(),
            wake: Condvar::new(),
            reading: Mutex::default(),
            naming: Mutex::default(),
        });
        let keeper = thread::spawn({
            let inner = inner.clone();
            move || inner.keep()
        });
        Self { inner, keeper: Some(keeper) }
    }

    // For whoever runs the node.

    /// Whether the node should run: from when the person chose a name, and always after that, or nothing could arrive.
    pub fn needs_own_node(&self) -> bool {
        let world = self.inner.world();
        world.wanted.is_some() || world.making || self.inner.note.exists()
    }

    /// What there is to know of the node now.
    pub fn own_node(&self, now: OwnNode) {
        self.inner.update(|world| world.own = now);
        self.inner.wake.notify_all();
    }

    /// The hub read our chats, so it is connected.
    pub fn hub_reads(&self) {
        self.inner.world().hub_read = Some(Instant::now());
    }

    // The settings app's calls.

    pub fn settings(&self) -> Settings {
        let world = self.inner.world();
        let me = world.me.clone();
        Settings {
            state: self.inner.state(&world),
            open: matches!(world.link, Link::Ready(_)),
            name: world.wanted.clone().or(me.as_ref().map(|m| m.name.clone())).unwrap_or_default(),
            address: me.map(|m| m.address).unwrap_or_default(),
            connections: world.network.connections.clone(),
            local: world.network.local,
            servers: servers::ALL.iter().filter(|s| !world.network.has(s)).collect(),
            discovery: world.network.discovery,
            found: world.network.found.clone(),
            in_hub: world.hub_read.is_some_and(|at| at.elapsed() < HUB_READS),
        }
    }

    /// The name others see. The first one makes an address too.
    pub fn set_name(&self, name: &str) -> Result<()> {
        let name = name.trim();
        if name.chars().count() < 2 || name.len() > LONGEST_NAME {
            return Err(invalid(format!("Choose a name of 2 to {LONGEST_NAME} letters.")));
        }
        self.inner.update(|world| world.wanted = Some(name.into()));
        self.inner.give_name()
    }

    /// Connects to a server, and stays connected to it from then on.
    pub fn add_connection(&self, server: &str) -> Result<()> {
        let (host, port) = parse_server(server).map_err(invalid)?;
        if let Some(public) = servers::at(&host, port) {
            return self.join_server(public.id, false);
        }
        // The node takes no brackets in names.
        let name = if host.contains(':') { format!("{host} {port}") } else { format!("{host}:{port}") };
        if self.inner.world().network.connections.iter().any(|c| c.name == name) {
            return Err(invalid(CONNECTED_ALREADY));
        }
        self.inner.change_network(|node| node::add_connection(node, &name, &host, port))
    }

    /// Connects to one of `servers::ALL`. `accept_limits` says that the person has seen its limits, if it has any.
    pub fn join_server(&self, id: &str, accept_limits: bool) -> Result<()> {
        let server = servers::ALL.iter().find(|s| s.id == id).ok_or_else(|| not_found("server"))?;
        if self.inner.world().network.has(server) {
            return Err(invalid(CONNECTED_ALREADY));
        }
        // The node would replace it. Whoever announces a server can give it any name.
        if self.inner.world().network.connections.iter().any(|c| c.name == server.name) {
            return Err(invalid(format!("You have another connection called {}. Remove it first.", server.name)));
        }
        if !server.limits.is_empty() && !accept_limits {
            return Err(invalid(format!("{} has limits that you should know first. Choose it in the list of servers.", server.name)));
        }
        self.inner.change_network(|node| match server.runs_it {
            RunBy::Ratspeak => node::join_ratspeaks(node, id, accept_limits),
            RunBy::Community => node::add_connection(node, server.name, server.host, server.port),
        })
    }

    /// Whether to look for servers that others announce, and to connect to some.
    pub fn discover(&self, how: Discovery) -> Result<()> {
        self.inner.change_network(|node| node::discover(node, how))
    }

    /// Connects to a server that was found, and stays connected to it from then on.
    pub fn join_found(&self, id: &str) -> Result<()> {
        self.inner.change_network(|node| node::join_found(node, id))
    }

    pub fn remove_connection(&self, name: &str) -> Result<()> {
        self.inner.change_network(|node| node::remove_connection(node, name))
    }

    /// Whether to look for others in the local network.
    pub fn use_local_network(&self, on: bool) -> Result<()> {
        let node = self.inner.node()?;
        if self.inner.world().network.local == on {
            return Ok(());
        }
        node::use_local_network(&node, on)?;
        if on {
            // The node answers first and looks for a network then. It takes the setting back if it finds none.
            thread::sleep(LOOKS_FOR_NETWORK);
        }
        self.inner.read_network(&node)?;
        match self.inner.world().network.local == on {
            true => Ok(()),
            false => Err(Error::new(Code::Failed, "This computer has no network that others can be looked for in.")),
        }
    }
}

impl Drop for Adapter {
    fn drop(&mut self) {
        {
            let mut world = self.inner.world();
            world.closing = true;
            if let Link::Nameless(node) | Link::Ready(node) = &world.link {
                node.close();
            }
            self.inner.wake.notify_all();
        }
        if let Some(keeper) = self.keeper.take() {
            let _ = keeper.join();
        }
    }
}

impl Inner {
    /// Never held while the node is asked.
    fn world(&self) -> MutexGuard<'_, World> {
        self.world.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Changes what we know, and says so if that shows.
    fn update<T>(&self, change: impl FnOnce(&mut World) -> T) -> T {
        let shown = |w: &World| (self.state(w), w.me.clone(), w.wanted.clone(), w.network.clone(), matches!(w.link, Link::Ready(_)));
        let mut world = self.world();
        let before = shown(&world);
        let result = change(&mut world);
        let changed = shown(&world) != before;
        drop(world);
        if changed {
            self.events.accounts_changed();
            self.events.settings_changed();
        }
        result
    }

    fn node(&self) -> Result<Arc<Client>> {
        match &self.world().link {
            Link::Ready(node) => Ok(node.clone()),
            Link::Nameless(_) => Err(impossible(NAMELESS)),
            Link::Away => Err(Error::new(Code::Unavailable, "The Ratspeak node isn't running yet.")),
        }
    }

    fn state(&self, world: &World) -> AccountState {
        match &world.link {
            Link::Away => match &world.own.problem {
                Some(why) => AccountState::Offline(format!("The Ratspeak node doesn't run. {why}")),
                None if world.wanted.is_none() && !world.making && !self.note.exists() => AccountState::Attention(NAMELESS.into()),
                None => AccountState::Connecting,
            },
            Link::Nameless(_) if world.wanted.is_some() || world.making => AccountState::Connecting,
            Link::Nameless(_) => AccountState::Attention(NAMELESS.into()),
            Link::Ready(_) => {
                let Network { connected, connections, local, .. } = &world.network;
                match connections.as_slice() {
                    _ if *connected => AccountState::Online,
                    [] if *local => AccountState::Offline("There is no local network, and no other connection.".into()),
                    [] => AccountState::Attention(NO_CONNECTION.into()),
                    all if all.iter().any(|c| c.state != ConnectionState::Failing) => AccountState::Connecting,
                    [one] => AccountState::Offline(format!("{} can't be reached.", one.name)),
                    _ => AccountState::Offline("None of the servers can be reached.".into()),
                }
            }
        }
    }

    // The thread that keeps the connection.

    fn keep(&self) {
        loop {
            let socket = {
                let mut world = self.world();
                loop {
                    if world.closing {
                        return;
                    }
                    match &world.own.socket {
                        Some(socket) => break socket.clone(),
                        None => world = self.wake.wait(world).unwrap_or_else(PoisonError::into_inner),
                    }
                }
            };
            if let Ok((node, news)) = Client::connect(&socket, As::Messenger) {
                let node = Arc::new(node);
                self.follow(&node, &news);
                self.update(|world| world.link = Link::Away);
            }
            let world = self.world();
            if !world.closing {
                drop(self.wake.wait_timeout(world, SOON));
            }
        }
    }

    /// Until the connection ends, or the node makes no sense.
    fn follow(&self, node: &Arc<Client>, news: &Receiver<News>) {
        // Before the first reading, so that nothing is missed between the two.
        if node.subscribe().is_err() || self.enter(node).is_err() {
            return;
        }
        let mut looked = Instant::now();
        loop {
            let (nameless, look) = {
                let world = self.world();
                if world.closing {
                    return;
                }
                let look = if world.network.discovery == Discovery::Off { CALM } else { FINDS };
                (!matches!(world.link, Link::Ready(_)), look)
            };
            let mut stale = Stale::default();
            match news.recv_timeout(if nameless { SOON } else { look.saturating_sub(looked.elapsed()) }) {
                Ok(first) => {
                    let mut next = Some(first);
                    while let Some(one) = next {
                        if !self.note_news(one, &mut stale) {
                            return;
                        }
                        next = news.try_recv().ok();
                    }
                }
                Err(RecvTimeoutError::Timeout) => {
                    looked = Instant::now();
                    (stale.everything, stale.list, stale.network) = (nameless, true, true);
                }
                Err(RecvTimeoutError::Disconnected) => return,
            }
            // A reading that failed is made up for by the next one, and the last word on a broken connection is `Gone`.
            if stale.everything || nameless {
                let _ = self.enter(node);
                continue;
            }
            if stale.network && self.read_network(node).is_err() {
                eprintln!("hurdling_cats_ratspeak: the node doesn't say how its network is");
            }
            if stale.list && self.read_list(node, false).is_err() {
                eprintln!("hurdling_cats_ratspeak: the node doesn't list its chats");
            }
            for chat in stale.chats {
                let _ = self.read_chat(node, &chat);
            }
        }
    }

    /// Whether the connection goes on.
    fn note_news(&self, news: News, stale: &mut Stale) -> bool {
        let (name, payload) = match news {
            News::Gone => return false,
            News::Resync => {
                stale.everything = true;
                return true;
            }
            News::Event { name, payload } => (name, payload),
        };
        match name.as_str() {
            "network_status" => stale.network = true,
            "conversations_update" | "contacts_update" | "conversation_deleted" => stale.list = true,
            "lxmf_message" => stale.chats.extend(payload["source"].as_str().map(Into::into)),
            "lxmf_step" | "reaction_update" => {
                let id = payload["msg_id"].as_str().or(payload["message_id"].as_str()).unwrap_or_default();
                stale.chats.extend(self.world().chats.iter().find(|(_, c)| c.has(id)).map(|(address, _)| address.clone()));
            }
            _ => {}
        }
        true
    }

    /// Finds out who we are, and reads everything.
    fn enter(&self, node: &Arc<Client>) -> Result<()> {
        let me = node::identity(node)?;
        let named = me.is_some();
        self.update(|world| {
            let address = |me: &Option<Me>| me.as_ref().map(|m| m.address.clone());
            if address(&world.me) != address(&me) {
                world.chats.clear();
            }
            world.making &= !named;
            world.me = me;
            if !named {
                world.link = Link::Nameless(node.clone());
            }
        });
        if named {
            // Without the note the node would stay off after a restart, and nothing could arrive.
            fs::write(&self.note, "").map_err(|e| Error::new(Code::Failed, format!("{}: {e}", self.note.display())))?;
            self.read_network(node)?;
            self.read_list(node, true)?;
            self.update(|world| world.link = Link::Ready(node.clone()));
            self.events.conversations_changed(ACCOUNT);
        }
        self.give_name()
    }

    /// Gives the node the name that the person chose, if there is one and it can be given now.
    fn give_name(&self) -> Result<()> {
        let _naming = self.naming.lock().unwrap_or_else(PoisonError::into_inner);
        let (node, first, name) = {
            let world = self.world();
            match (&world.link, &world.wanted) {
                (Link::Nameless(node), Some(name)) => (node.clone(), true, name.clone()),
                (Link::Ready(node), Some(name)) => (node.clone(), false, name.clone()),
                _ => return Ok(()),
            }
        };
        let given = if first { node::create_identity(&node, &name) } else { node::rename(&node, &name) };
        self.update(|world| {
            // Not if they chose another meanwhile. No answer is no reason to forget it.
            if world.wanted.as_ref() == Some(&name) && !matches!(&given, Err(e) if e.code == Code::Unavailable) {
                world.wanted = None;
            }
            if given.is_ok() {
                match &mut world.me {
                    Some(me) => me.name = name,
                    None => world.making = true,
                }
            }
        });
        given
    }

    /// Asks what the messenger may not. A connection of its own, and only for this.
    fn as_network_app<T>(&self, asks: impl FnOnce(&Client) -> Result<T>) -> Result<T> {
        let socket = self.world().own.socket.clone().ok_or_else(|| node::error(Failure::Lost))?;
        let (node, _) = Client::connect(&socket, As::NetworkApp).map_err(node::error)?;
        asks(&node)
    }

    fn change_network(&self, change: impl FnOnce(&Client) -> Result<()>) -> Result<()> {
        let ready = self.node()?;
        self.as_network_app(change)?;
        self.read_network(&ready)
    }

    fn read_network(&self, node: &Client) -> Result<()> {
        let _reading = self.reading.lock().unwrap_or_else(PoisonError::into_inner);
        let mut now = node::network(node)?;
        if now.discovery != Discovery::Off {
            // The rest counts without it, and the chats above all.
            now.found = self.as_network_app(node::found).unwrap_or_else(|_| {
                eprintln!("hurdling_cats_ratspeak: the node doesn't list the servers it found");
                self.world().network.found.clone()
            });
        }
        self.update(|world| world.network = now);
        Ok(())
    }

    /// Reads who there are chats with, and the messages of those that have news, or of all.
    fn read_list(&self, node: &Client, all: bool) -> Result<()> {
        let _reading = self.reading.lock().unwrap_or_else(PoisonError::into_inner);
        let (rows, contacts) = (node::rows(node)?, node::contacts(node)?);
        let mut addresses: HashSet<&str> = HashSet::new();
        let mut wanted: HashSet<&str> = HashSet::new();
        {
            let world = self.world();
            for row in &rows {
                addresses.insert(&row.hash);
                let known = world.chats.get(&row.hash).is_some_and(|c| c.loaded() && c.has(&row.last_msg_id));
                if all || !known {
                    wanted.insert(&row.hash);
                }
            }
        }
        let mut read = vec![];
        for address in wanted {
            read.push((address, node::letters(node, address)?));
        }
        let (mut changed, mut list_changed) = (vec![], false);
        {
            let mut world = self.world();
            for contact in &contacts {
                addresses.insert(&contact.hash);
            }
            let before = world.chats.len();
            world.chats.retain(|address, _| addresses.contains(address.as_str()));
            list_changed |= world.chats.len() != before;
            for address in &addresses {
                let chat = world.chats.entry((*address).into()).or_insert_with(|| {
                    list_changed = true;
                    Chat::default()
                });
                let contact = contacts.iter().find(|c| c.hash == **address);
                let said = rows.iter().filter(|r| r.hash == **address).find_map(|r| r.display_name.clone());
                let name = node::chosen(contact.and_then(|c| c.display_name.clone()).filter(|n| !n.is_empty()).or(said), address);
                // Somebody who falls silent keeps the name we know.
                if name.is_some() && chat.name != name {
                    chat.name = name;
                    changed.push((*address).to_owned());
                }
                chat.since_ms = contact.and_then(|c| c.first_seen).map_or(chat.since_ms, node::millis);
            }
            for address in contacts.iter().map(|c| &c.hash).filter(|a| !rows.iter().any(|r| r.hash == **a)) {
                // Deleted in another app on the node, while the person is still a contact.
                if let Some(chat) = world.chats.get_mut(address)
                    && chat.loaded()
                    && chat.take(vec![])
                {
                    changed.push(address.clone());
                }
            }
            for (address, letters) in read {
                if let Some(chat) = world.chats.get_mut(address)
                    && chat.take(letters)
                {
                    changed.push(address.into());
                }
            }
        }
        if list_changed {
            self.events.conversations_changed(ACCOUNT);
        }
        changed.sort();
        changed.dedup();
        changed.iter().for_each(|chat| self.events.changed(ACCOUNT, chat));
        Ok(())
    }

    fn read_chat(&self, node: &Client, address: &str) -> Result<()> {
        let loaded = self.world().chats.get(address).is_some_and(Chat::loaded);
        if loaded { self.read_letters(node, address).map(drop) } else { self.read_list(node, false) }
    }

    /// Reads a chat, and answers in which threads the node thinks that something is unread.
    fn read_letters(&self, node: &Client, address: &str) -> Result<HashSet<String>> {
        let (threads, changed) = {
            let _reading = self.reading.lock().unwrap_or_else(PoisonError::into_inner);
            let letters = node::letters(node, address)?;
            let threads = letters.iter().filter(|l| l.new).map(|l| l.thread.clone()).collect();
            (threads, self.world().chats.get_mut(address).is_some_and(|chat| chat.take(letters)))
        };
        if changed {
            self.events.changed(ACCOUNT, address);
        }
        Ok(threads)
    }

    /// Has the next window show what we just did. It is done even if this fails, so that is no reason to say it isn't.
    fn show(&self, node: &Client, address: &str) {
        let _ = self.read_chat(node, address);
    }

    /// The person has read it all. The node is told only if nothing came that we don't know of.
    fn tell_read(&self, address: &str) {
        let told = || -> Result<()> {
            let node = self.node()?;
            let threads = self.read_letters(&node, address)?;
            if self.world().chats.get(address).is_some_and(|c| c.unread() == 0) {
                threads.iter().try_for_each(|thread| node::mark_read(&node, address, thread))?;
            }
            Ok(())
        };
        // Otherwise it counts too many after a restart, which is the better mistake.
        let _ = told();
    }
}

impl Adapter {
    fn known(&self, account: &str) -> Result<MutexGuard<'_, World>> {
        if account == ACCOUNT { Ok(self.inner.world()) } else { Err(not_found("account")) }
    }

    fn with_chat<T>(&self, account: &str, address: &str, f: impl FnOnce(&mut Chat, &Sender) -> T) -> Result<T> {
        let mut world = self.known(account)?;
        let me = world.me.clone();
        let me = Sender {
            address: me.as_ref().map(|m| m.address.clone()).unwrap_or_default(),
            name: me.map(|m| m.name).filter(|n| !n.is_empty()),
            me: true,
        };
        Ok(f(world.chats.get_mut(address).ok_or_else(|| not_found("conversation"))?, &me))
    }
}

impl Provider for Adapter {
    fn info(&self) -> Result<Info> {
        Ok(Info {
            contract: VERSION.into(),
            protocol: "Ratspeak".into(),
            settings_app: SETTINGS_APP.into(),
            address_hint: "a Ratspeak or LXMF address, 32 characters".into(),
            // A hash of the public key.
            address_is_key: true,
            icon: include_str!("icon.b64").into(),
            group_address: None,
        })
    }

    fn accounts(&self) -> Result<Vec<Account>> {
        let world = self.inner.world();
        Ok(vec![Account {
            id: ACCOUNT.into(),
            address: world.me.as_ref().map(|m| m.address.clone()).unwrap_or_default(),
            name: world.me.as_ref().map(|m| m.name.clone()).filter(|n| !n.is_empty()),
            state: self.inner.state(&world),
            new_groups: Invites::None,
            temporary: false,
            sends_images: false,
            max_file: 0,
            run: self.inner.run.clone(),
        }])
    }

    fn conversations(&self, account: &str) -> Result<Vec<Conversation>> {
        let now = now_ms();
        Ok(self.known(account)?.chats.iter().map(|(address, chat)| chat.conversation(address, now)).collect())
    }

    /// Ratspeak has none.
    fn spaces(&self, account: &str) -> Result<Vec<Space>> {
        self.known(account).map(|_| vec![])
    }

    fn threads(&self, account: &str, conversation: &str) -> Result<Vec<Message>> {
        self.with_chat(account, conversation, |_, _| vec![])
    }

    fn members(&self, account: &str, conversation: &str) -> Result<Vec<Member>> {
        self.with_chat(account, conversation, |chat, me| vec![me.clone().into(), chat.them(conversation).into()])
    }

    fn window(&self, account: &str, conversation: &str, before: Option<&str>, limit: u32) -> Result<Window> {
        self.with_chat(account, conversation, |chat, me| chat.window(conversation, me, before, limit))?.ok_or_else(|| not_found("message"))
    }

    fn act(&self, account: &str, conversation: &str, action: Action) -> Result<Option<String>> {
        action.meant_for(&self.inner.run)?;
        let find =
            |key: &str| self.with_chat(account, conversation, |chat, _| chat.find(key).cloned())?.ok_or_else(|| not_found("message"));
        // Also when there is no message to look for.
        self.with_chat(account, conversation, |_, _| ())?;
        let offered = |key: &str, wanted: Can| match find(key)? {
            letter if can(&letter).contains(&wanted) => Ok(letter),
            _ => Err(impossible("This can't be done to that message.")),
        };
        match action {
            Action::SendFile { .. } => Err(impossible("Files can't be sent here yet.")),
            Action::Send { image: Some(_), .. } => Err(impossible("Pictures can't be sent here yet.")),
            Action::Send { text, reply_to, request, image: None, .. } => {
                if text.trim().is_empty() {
                    return Err(invalid("There is nothing to send."));
                }
                let to = reply_to.map(|key| offered(&key, Can::Reply)).transpose()?;
                let quote = to.as_ref().map(|l| (l, preview(&l.body).unwrap_or_default().chars().take(100).collect()));
                let (node, id) = (self.inner.node()?, letter_id(conversation, &request));
                node::send(&node, conversation, &text, &id, quote)?;
                self.inner.show(&node, conversation);
                Ok(Some(id))
            }
            Action::Retry { key } => {
                let letter = find(&key)?;
                if letter.sent != Some(Sent::Failed { retry: true }) {
                    return Err(impossible("That message did not fail."));
                }
                let node = self.inner.node()?;
                node::retry(&node, &letter.id)?;
                self.inner.show(&node, conversation);
                Ok(None)
            }
            Action::React { key, emoji, on } => {
                let letter = offered(&key, Can::React)?;
                let node = self.inner.node()?;
                node::react(&node, conversation, &letter.id, &emoji, on)?;
                self.inner.show(&node, conversation);
                Ok(None)
            }
            Action::MarkRead { key } => {
                let (changed, left) = self
                    .with_chat(account, conversation, |chat, _| chat.read_up_to(&key).map(|changed| (changed, chat.unread())))?
                    .ok_or_else(|| not_found("message"))?;
                if changed {
                    self.inner.events.changed(ACCOUNT, conversation);
                    if left == 0 {
                        self.inner.tell_read(conversation);
                    }
                }
                Ok(None)
            }
            Action::Edit { key, .. } | Action::Delete { key } | Action::Thread { key } => {
                find(&key)?;
                Err(impossible("Ratspeak has no such thing."))
            }
            Action::MarkUnread { .. } => Err(impossible("Ratspeak has no such thing.")),
        }
    }

    fn open_chat(&self, account: &str, address: &str) -> Result<String> {
        let me = self.known(account)?.me.clone();
        let node = self.inner.node()?;
        let address = node::resolve(&node, address.trim())?;
        if me.is_some_and(|m| m.address == address) {
            return Err(invalid("This is your own address."));
        }
        if !self.inner.world().chats.contains_key(&address) {
            node::add_contact(&node, &address)?;
            self.inner.read_list(&node, false)?;
        }
        Ok(address)
    }

    fn create_group(&self, account: &str, _: &str) -> Result<String> {
        drop(self.known(account)?);
        Err(impossible("Ratspeak has no private groups."))
    }

    fn invite(&self, account: &str, conversation: &str, _: &[String]) -> Result<()> {
        self.with_chat(account, conversation, |_, _| ())?;
        Err(impossible("A chat in Ratspeak is between two people."))
    }

    fn invite_link(&self, account: &str, conversation: &str) -> Result<InviteLink> {
        self.with_chat(account, conversation, |_, _| ())?;
        Err(impossible("A chat in Ratspeak is between two people."))
    }

    fn accept_invite(&self, account: &str, conversation: &str) -> Result<()> {
        self.with_chat(account, conversation, |_, _| ())?;
        Err(impossible("You are in this chat already."))
    }

    /// Deletes the chat here. The other person isn't told, and it comes back when they write again.
    fn leave(&self, account: &str, conversation: &str) -> Result<()> {
        self.with_chat(account, conversation, |_, _| ())?;
        let node = self.inner.node()?;
        node::forget(&node, conversation)?;
        self.inner.read_list(&node, false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn servers_as_people_type_them() {
        assert_eq!(parse_server(" Mesh.Example.org:4242 "), Ok(("mesh.example.org".into(), 4242)));
        assert_eq!(parse_server("[::1]:7711"), Ok(("::1".into(), 7711)));
        for wrong in ["", "mesh.example.org", "mesh.example.org:0", ":4242", "::1:4242", "tcp://host:1", "a b:1", "host:70000", "[host]:1"]
        {
            assert!(parse_server(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn one_request_is_one_letter() {
        let id = letter_id("aa", "r1");
        assert_eq!((id.as_str(), id.len(), &id[..4]), (letter_id("aa", "r1").as_str(), 36, "out_"));
        assert!(id != letter_id("ab", "r1") && id != letter_id("aa", "r2"));
    }
}
