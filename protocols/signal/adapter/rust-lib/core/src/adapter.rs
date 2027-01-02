//! The adapter: the contract's calls, and the settings app's.
//!
//! On disk, `account.json` names the account and the directory that holds everything else of it: `signal.db`
//! (presage's: keys, contacts, groups) and `chats.db`, both encrypted, and `key` when there is no keyring.
//!
//! presage's futures can't change threads, so all of them live on one of their own. Calls reach it by `Order`s.

use crate::{
    Events,
    chats::{Chats, now_ms},
    history::History,
    interface::{contract::*, *},
    network::{Line, Network, Trouble},
    secrets::{self, Key, KeyIn},
    session::{Fetched, Link, Session},
};
use base64::{Engine as _, prelude::BASE64_STANDARD as BASE64};
use presage::{libsignal_service::protocol::ServiceId, store::Store as _};
use presage_store_sqlite::{OnNewIdentity, SqliteConnectOptions, SqliteStore};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc as blocking},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::{
    sync::{mpsc, oneshot, watch},
    task::{LocalSet, spawn_local},
    time::timeout,
};

pub const SETTINGS_APP: &str = "hurdling_cats_signal_ui";
const SERVER: Duration = Duration::from_secs(50);
/// A code is good for about a minute, so new ones are fetched for as long as this.
const LINKING: Duration = Duration::from_secs(10 * 60);
/// Signal Desktop waits as long for the phone to send its chats.
const HISTORY: Duration = Duration::from_secs(60 * 60);
/// The hub reads the list of a connected adapter at least twice in this time.
const HUB_READS: Duration = Duration::from_secs(75);
/// libsignal's post-quantum keys need much of it.
const STACK: usize = 16 * 1024 * 1024;

pub struct Adapter {
    shared: Arc<Shared>,
    orders: mpsc::UnboundedSender<Order>,
    stopped: Mutex<blocking::Receiver<()>>,
}

enum Order {
    Link(String),
    Unlink {
        force: bool,
    },
    Reopen,
    Find {
        username: String,
        answer: blocking::Sender<std::result::Result<Option<ServiceId>, Trouble>>,
    },
    /// Downloads a picture into the chats, under its row.
    Fetch {
        session: Arc<Session>,
        row: i64,
        answer: blocking::Sender<Fetched>,
    },
    Stop,
}

struct Shared {
    dir: PathBuf,
    events: Arc<dyn Events>,
    state: Mutex<State>,
    /// Bumped to stop the linking that is under way.
    cancel: watch::Sender<()>,
}

struct State {
    phase: Phase,
    link: Option<String>,
    busy: Option<Busy>,
    error: Option<String>,
    keyring: Option<bool>,
    /// When the hub last read the chats.
    hub_read: Option<Instant>,
}

enum Phase {
    /// Reading the account's files.
    Opening(Known),
    Empty,
    /// The account is there but can't be opened, and why.
    Shut(Known, String),
    In(Known, Arc<Session>),
}

/// `account.json`: what can be known without the key.
#[derive(Clone, Serialize, Deserialize)]
struct Known {
    user: String,
    phone: String,
    /// Names the account's directory, and its key in the keyring.
    id: String,
    key_in: KeyIn,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Busy {
    Linking,
    Unlinking,
}

/// Everything the settings app shows.
#[derive(Debug, Serialize)]
pub struct Settings {
    pub account: Option<Linked>,
    /// What the phone has to scan, as a QR code. Good for about a minute; then another takes its place.
    pub link: Option<String>,
    pub busy: Option<Busy>,
    pub error: Option<String>,
    /// Where the account's key is, or would be. `None` until known.
    pub key_in: Option<KeyIn>,
    /// Whether Hurdling Cats shows this account.
    pub in_hub: bool,
}

#[derive(Debug, Serialize)]
pub struct Linked {
    pub phone: String,
    pub name: Option<String>,
    pub state: AccountState,
    /// Whether the account's files could be opened. The fields below are only known then.
    pub open: bool,
    pub device: Option<String>,
    /// As set on the phone.
    pub read_receipts: Option<bool>,
    /// Whether the phone has still to tell which messages disappear. Until then people can't be written to.
    pub waiting: bool,
    /// What became of the chats from before linking.
    pub history: Option<History>,
}

type Told<T> = std::result::Result<T, String>;

fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn unavailable(why: impl Into<String>) -> Error {
    Error::new(Code::Unavailable, why)
}

fn impossible(why: &str) -> Error {
    Error::new(Code::NotPossible, why)
}

impl Adapter {
    /// Answers at once; an account linked earlier opens in the background.
    pub fn open(dir: &Path, events: Arc<dyn Events>, network: impl Network) -> Told<Self> {
        let known: Option<Known> = match fs::read(dir.join("account.json")) {
            Ok(json) => Some(serde_json::from_slice(&json).map_err(|e| format!("account.json is damaged: {e}"))?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            // Not the same as none: what belongs to it would be removed as a leftover.
            Err(e) => return Err(format!("account.json can't be read: {e}")),
        };
        let shared = Arc::new(Shared {
            dir: dir.to_owned(),
            events,
            state: Mutex::new(State {
                phase: known.clone().map_or(Phase::Empty, Phase::Opening),
                link: None,
                busy: None,
                error: None,
                keyring: None,
                hub_read: None,
            }),
            cancel: watch::Sender::new(()),
        });
        shared.remove_leftovers(known.as_ref());
        let (orders, given) = mpsc::unbounded_channel();
        let (stopping, stopped) = blocking::channel();
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(text)?;
        let work = shared.clone();
        std::thread::Builder::new()
            .name("signal".into())
            .stack_size(STACK)
            .spawn(move || {
                LocalSet::new().block_on(&rt, work.work(network, known, given));
                rt.shutdown_timeout(Duration::from_secs(1));
                let _ = stopping.send(());
            })
            .map_err(text)?;
        Ok(Self { shared, orders, stopped: Mutex::new(stopped) })
    }

    fn start(&self, busy: Busy, order: Order) -> Result<()> {
        {
            let mut state = self.shared.state.lock().unwrap();
            if state.busy.is_some() {
                return Err(impossible("Something else is still being done."));
            }
            state.busy = Some(busy);
            state.error = None;
        }
        self.order(order)?;
        self.shared.events.settings_changed();
        Ok(())
    }

    fn order(&self, order: Order) -> Result<()> {
        self.orders.send(order).map_err(|_| unavailable("The adapter has stopped."))
    }

    fn session(&self, account: &str) -> Result<Arc<Session>> {
        match &self.shared.state.lock().unwrap().phase {
            Phase::In(a, s) if a.user == account => Ok(s.clone()),
            Phase::Opening(a) if a.user == account => Err(unavailable("The account is still being opened.")),
            Phase::Shut(a, why) if a.user == account => Err(unavailable(why)),
            _ => Err(Error::new(Code::NotFound, "no such account")),
        }
    }

    /// `None` for an account that isn't open. Its state says why, which the hub shows only if its lists can be read.
    fn present(&self, account: &str) -> Result<Option<Arc<Session>>> {
        match self.session(account) {
            Ok(session) => Ok(Some(session)),
            Err(e) if e.code == Code::Unavailable => Ok(None),
            Err(e) => Err(e),
        }
    }

    // The settings app's calls. They answer at once; `settings` shows how far the work is.

    pub fn settings(&self) -> Settings {
        let state = self.shared.state.lock().unwrap();
        let shut = |a: &Known, account_state| Linked {
            phone: a.phone.clone(),
            name: None,
            state: account_state,
            open: false,
            device: None,
            read_receipts: None,
            waiting: false,
            history: None,
        };
        let (account, key_in) = match &state.phase {
            Phase::Empty => (None, state.keyring.map(|k| if k { KeyIn::Keyring } else { KeyIn::File })),
            Phase::Opening(a) => (Some(shut(a, AccountState::Connecting)), Some(a.key_in)),
            Phase::Shut(a, why) => (Some(shut(a, AccountState::Attention(why.clone()))), Some(a.key_in)),
            Phase::In(a, s) => {
                let account = s.account();
                (
                    Some(Linked {
                        phone: account.address,
                        name: account.name,
                        state: account.state,
                        open: true,
                        device: s.me.device.clone(),
                        read_receipts: Some(s.read_receipts()),
                        waiting: s.waiting(),
                        history: s.history(),
                    }),
                    Some(a.key_in),
                )
            }
        };
        let in_hub = state.hub_read.is_some_and(|at| at.elapsed() < HUB_READS);
        Settings { account, link: state.link.clone(), busy: state.busy, error: state.error.clone(), key_in, in_hub }
    }

    /// Fetches a code for the phone to scan, and waits until it has.
    pub fn link_device(&self, name: &str) -> Result<()> {
        if !matches!(self.shared.state.lock().unwrap().phase, Phase::Empty) {
            return Err(impossible("Unlink the present account first."));
        }
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 50 {
            return Err(Error::new(Code::Invalid, "Give this device a name of up to 50 letters."));
        }
        self.start(Busy::Linking, Order::Link(name.into()))
    }

    pub fn cancel_link(&self) {
        self.shared.cancel.send_replace(());
    }

    /// Ends the link and removes everything of the account from this computer. With `force`, removes it even if Signal
    /// can't be told.
    pub fn unlink(&self, force: bool) -> Result<()> {
        match &self.shared.state.lock().unwrap().phase {
            Phase::In(..) => {}
            Phase::Shut(..) if force => {}
            Phase::Shut(..) => return Err(impossible("The account can't be opened, so Signal can't be told.")),
            _ => return Err(impossible("No account is open.")),
        }
        self.start(Busy::Unlinking, Order::Unlink { force })
    }

    /// The hub read our chats, so it is connected.
    pub fn hub_reads(&self) {
        self.shared.state.lock().unwrap().hub_read = Some(Instant::now());
    }

    /// Tries again to open an account that couldn't be opened.
    pub fn retry(&self) -> Result<()> {
        {
            let mut state = self.shared.state.lock().unwrap();
            let Phase::Shut(account, _) = &state.phase else {
                return Err(impossible("There is nothing to try again."));
            };
            state.phase = Phase::Opening(account.clone());
        }
        self.shared.events.settings_changed();
        self.order(Order::Reopen)
    }
}

impl Drop for Adapter {
    fn drop(&mut self) {
        self.shared.cancel.send_replace(());
        let _ = self.orders.send(Order::Stop);
        let _ = self.stopped.lock().unwrap().recv_timeout(Duration::from_secs(5));
    }
}

impl Provider for Adapter {
    fn info(&self) -> Result<Info> {
        Ok(Info {
            contract: VERSION.into(),
            protocol: "Signal".into(),
            settings_app: SETTINGS_APP.into(),
            address_hint: "+41791234567 or name.01".into(),
            // Signal's server says whose key a number has.
            address_is_key: false,
            icon: include_str!("icon.b64").into(),
            group_address: None,
        })
    }

    fn accounts(&self) -> Result<Vec<Account>> {
        let shut = |a: &Known, state| Account {
            id: a.user.clone(),
            address: a.phone.clone(),
            name: None,
            state,
            new_groups: Invites::None,
            temporary: false,
            sends_images: true,
            max_file: 0,
            run: String::new(),
        };
        Ok(match &self.shared.state.lock().unwrap().phase {
            Phase::Empty => vec![],
            Phase::Opening(a) => vec![shut(a, AccountState::Connecting)],
            Phase::Shut(a, why) => vec![shut(a, AccountState::Attention(why.clone()))],
            Phase::In(_, s) => vec![s.account()],
        })
    }

    fn conversations(&self, account: &str) -> Result<Vec<Conversation>> {
        self.present(account)?.map_or(Ok(vec![]), |s| s.conversations())
    }

    fn spaces(&self, account: &str) -> Result<Vec<Space>> {
        self.present(account).map(|_| vec![])
    }

    fn threads(&self, account: &str, conversation: &str) -> Result<Vec<Message>> {
        self.session(account)?.state(conversation).map(|_| vec![])
    }

    fn members(&self, account: &str, conversation: &str) -> Result<Vec<Member>> {
        self.session(account)?.members(conversation)
    }

    fn window(&self, account: &str, conversation: &str, before: Option<&str>, limit: u32) -> Result<Window> {
        self.session(account)?.window(conversation, before, limit)
    }

    fn image(&self, account: &str, conversation: &str, key: &str) -> Result<String> {
        let session = self.session(account)?;
        let (row, mut file) = session.picture(conversation, key)?;
        if file.is_none() {
            let (answer, fetched) = blocking::channel();
            self.order(Order::Fetch { session: session.clone(), row, answer })?;
            match fetched.recv_timeout(SERVER) {
                Ok(Ok(())) => {}
                Ok(Err(Trouble::TooLarge)) => return Err(impossible("This picture is too large to show here.")),
                Ok(Err(trouble)) if session.link() == Link::Online => return Err(Error::new(Code::Failed, say(trouble))),
                Ok(Err(trouble)) => return Err(unavailable(say(trouble))),
                // The download goes on.
                Err(_) => return Err(unavailable("This picture takes a while to load. Try again later.")),
            }
            // Its message may be gone by now.
            (_, file) = session.picture(conversation, key)?;
        }
        file.map(|f| BASE64.encode(f)).ok_or_else(|| Error::new(Code::NotFound, "no such message"))
    }

    fn act(&self, account: &str, conversation: &str, action: Action) -> Result<Option<String>> {
        self.session(account)?.act(conversation, action)
    }

    fn open_chat(&self, account: &str, address: &str) -> Result<String> {
        let session = self.session(account)?;
        if let Some(person) = session.person(address)? {
            return session.show(&person);
        }
        if session.link() != Link::Online {
            return Err(unavailable("Signal can't be reached to look up this username."));
        }
        let (answer, found) = blocking::channel();
        self.order(Order::Find { username: address.trim().into(), answer })?;
        match found.recv_timeout(SERVER) {
            Ok(Ok(Some(person))) => session.show(&person.service_id_string()),
            Ok(Ok(None)) => Err(Error::new(Code::NotFound, "Nobody on Signal has this username.")),
            Ok(Err(trouble)) => Err(Error::new(Code::Failed, say(trouble))),
            Err(_) => Err(unavailable("Signal didn't answer.")),
        }
    }

    fn create_group(&self, account: &str, _: &str) -> Result<String> {
        self.session(account)?;
        Err(impossible("Make groups in Signal on your phone. They show up here."))
    }

    fn invite(&self, account: &str, conversation: &str, _: &[String]) -> Result<()> {
        self.session(account)?.state(conversation)?;
        Err(impossible("Invite people in Signal on your phone."))
    }

    fn invite_link(&self, account: &str, conversation: &str) -> Result<InviteLink> {
        self.session(account)?.state(conversation)?;
        Err(impossible("Invite people in Signal on your phone."))
    }

    fn accept_invite(&self, account: &str, conversation: &str) -> Result<()> {
        self.session(account)?.state(conversation)?;
        Err(impossible("Accept invitations in Signal on your phone."))
    }

    fn leave(&self, account: &str, conversation: &str) -> Result<()> {
        self.session(account)?.leave(conversation)
    }
}

fn say(trouble: Trouble) -> String {
    match trouble {
        Trouble::Expired => "The code was not scanned in time. Try again.".into(),
        Trouble::Unlinked => "Signal refused this device.".into(),
        Trouble::Outdated => "Signal no longer accepts this version. Update the Signal adapter.".into(),
        Trouble::NoSuchPerson => "This person has no Signal account any more.".into(),
        Trouble::TooLarge => "This file is too large.".into(),
        Trouble::Other(why) => format!("Signal: {why}"),
    }
}

/// An account whose connection runs until this is dropped.
struct Running<L> {
    line: L,
    store: SqliteStore,
    task: tokio::task::JoinHandle<()>,
}

impl<L: Line> Running<L> {
    fn new(session: Arc<Session>, line: L, store: SqliteStore) -> Self {
        let (l, s) = (line.clone(), store.clone());
        Self { line, store, task: spawn_local(async move { session.run(l, s).await }) }
    }

    async fn stop(self) {
        self.task.abort();
        let _ = self.task.await;
        let _ = timeout(Duration::from_secs(3), self.store.close()).await;
    }
}

impl Shared {
    /// The thread's whole life.
    async fn work<N: Network>(self: Arc<Self>, network: N, known: Option<Known>, mut orders: mpsc::UnboundedReceiver<Order>) {
        let mut running = match known {
            Some(account) => self.reopen(&network, account).await,
            None => {
                let keyring = secrets::keyring_present().await;
                self.state.lock().unwrap().keyring = Some(keyring);
                self.events.settings_changed();
                None
            }
        };
        while let Some(order) = orders.recv().await {
            match order {
                Order::Link(name) => {
                    let done = self.link(&network, name).await;
                    self.finish(done.map(|linked| running = Some(linked)));
                }
                Order::Unlink { force } => {
                    let done = self.unlink(&mut running, force).await;
                    self.finish(done);
                }
                Order::Reopen => {
                    let account = match &self.state.lock().unwrap().phase {
                        Phase::Opening(account) => account.clone(),
                        _ => continue,
                    };
                    running = self.reopen(&network, account).await;
                }
                Order::Find { username, answer } => {
                    let line = running.as_ref().map(|r| r.line.clone());
                    spawn_local(async move {
                        let found = match line {
                            Some(line) => line.find(&username).await,
                            None => Err(Trouble::Unlinked),
                        };
                        let _ = answer.send(found);
                    });
                }
                Order::Fetch { session, row, answer } => {
                    if let Some(line) = running.as_ref().map(|r| r.line.clone()) {
                        spawn_local(async move { session.fetch(&line, row, answer).await });
                    }
                }
                Order::Stop => break,
            }
        }
        if let Some(running) = running {
            running.stop().await;
        }
    }

    fn finish(&self, done: Told<()>) {
        {
            let mut state = self.state.lock().unwrap();
            state.busy = None;
            state.link = None;
            state.error = done.err();
        }
        self.events.settings_changed();
    }

    /// Removes what a linking or unlinking that was cut short left behind.
    fn remove_leftovers(&self, known: Option<&Known>) {
        for entry in fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with("account-") && known.is_none_or(|a| a.id != name) {
                let _ = fs::remove_dir_all(entry.path());
            }
        }
    }

    async fn reopen<N: Network>(&self, network: &N, mut account: Known) -> Option<Running<N::Line>> {
        let opened = async {
            let dir = self.dir.join(&account.id);
            let moved = serde_json::to_vec(&Known { key_in: KeyIn::Keyring, ..account.clone() }).map_err(text)?;
            let (key, key_in) = secrets::load(&dir, &account.id, account.key_in, (self.dir.join("account.json"), moved)).await?;
            account.key_in = key_in;
            let store = store(&dir, &key).await?;
            let chats = Chats::open(&dir.join("chats.db"), &key).map_err(text)?;
            let session = Session::new(&store, chats, self.events.clone()).await?;
            let line = network.open(store.clone()).await.map_err(say)?;
            Ok::<_, String>((session.clone(), Running::new(session, line, store)))
        }
        .await;
        let (phase, running) = match opened {
            Ok((session, running)) => (Phase::In(account.clone(), session), Some(running)),
            Err(why) => (Phase::Shut(account.clone(), why), None),
        };
        self.state.lock().unwrap().phase = phase;
        self.announce(&account.user);
        running
    }

    async fn cancellable<T>(&self, work: impl Future<Output = Told<T>>) -> Told<T> {
        let mut cancel = self.cancel.subscribe();
        tokio::select! {
            done = work => done,
            _ = cancel.changed() => Err("Cancelled. If your phone already lists this device, remove it there.".into()),
        }
    }

    /// Links into a directory of its own, and only then makes it the adapter's account.
    async fn link<N: Network>(&self, network: &N, device: String) -> Told<Running<N::Line>> {
        let id = format!("account-{:016x}", SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64));
        let dir = self.dir.join(&id);
        fs::create_dir_all(&dir).map_err(text)?;
        let mut key_in = None;
        let mut opened = None;
        let done = async {
            let (key, place, line, store) = self
                .cancellable(async {
                    let (key, place) = secrets::create(&dir, &id).await?;
                    key_in = Some(place);
                    let store = store(&dir, &key).await?;
                    opened = Some(store.clone());
                    let line = self.wait_for_scan(network, &store, &device).await?;
                    Ok((key, place, line, store))
                })
                .await?;
            self.state.lock().unwrap().link = None;
            self.events.settings_changed();
            let finish = async {
                let chats = Chats::open(&dir.join("chats.db"), &key).map_err(text)?;
                let archive = line.history_key().map(|key| (key, now_ms() + HISTORY.as_millis() as u64));
                let declined = || "Your phone didn't offer them, or you chose not to send them.".to_owned();
                chats.expect_history(archive.ok_or_else(declined)).map_err(text)?;
                let session = Session::new(&store, chats, self.events.clone()).await?;
                let account = Known { user: session.me.id.clone(), phone: session.me.phone.clone(), id: id.clone(), key_in: place };
                let marker = serde_json::to_vec(&account).map_err(text)?;
                secrets::write_private(&self.dir.join("account.json"), &marker).map_err(text)?;
                Ok::<_, String>((account, session))
            }
            .await;
            if finish.is_err() {
                let _ = timeout(Duration::from_secs(20), line.unlink()).await;
            }
            finish.map(|(account, session)| (account, session.clone(), Running::new(session, line, store)))
        }
        .await;
        match done {
            Ok((account, session, running)) => {
                let user = account.user.clone();
                self.state.lock().unwrap().phase = Phase::In(account, session);
                self.announce(&user);
                Ok(running)
            }
            Err(why) => {
                if let Some(store) = opened {
                    let _ = timeout(Duration::from_secs(3), store.close()).await;
                }
                let _ = fs::remove_dir_all(&dir);
                if key_in != Some(KeyIn::File) {
                    let _ = secrets::delete(&id).await;
                }
                Err(why)
            }
        }
    }

    /// Shows one code after the other, as each is only good for a short time.
    async fn wait_for_scan<N: Network>(&self, network: &N, store: &SqliteStore, device: &str) -> Told<N::Line> {
        let began = Instant::now();
        loop {
            let (url, shown) = oneshot::channel::<String>();
            let show = async {
                if let Ok(url) = shown.await {
                    self.state.lock().unwrap().link = Some(url);
                    self.events.settings_changed();
                }
            };
            let (linked, ()) = tokio::join!(network.link(store.clone(), device.into(), url), show);
            match linked {
                Err(Trouble::Expired) if began.elapsed() < LINKING => tokio::time::sleep(Duration::from_secs(1)).await,
                linked => return linked.map_err(say),
            }
        }
    }

    async fn unlink<L: Line>(&self, running: &mut Option<Running<L>>, force: bool) -> Told<()> {
        let account = match &self.state.lock().unwrap().phase {
            Phase::In(a, s) => (a.clone(), s.link() == Link::Unlinked),
            Phase::Shut(a, _) => (a.clone(), true),
            _ => return Err("No account is open.".into()),
        };
        let (account, gone) = account;
        if let Some(r) = running.as_ref().filter(|_| !gone) {
            match timeout(Duration::from_secs(20), r.line.unlink()).await {
                Ok(Ok(()) | Err(Trouble::Unlinked)) => {}
                _ if force => {}
                _ => return Err("Signal couldn't be told. This device is still linked.".into()),
            }
        }
        if let Some(running) = running.take() {
            running.stop().await;
        }
        self.state.lock().unwrap().phase = Phase::Empty;
        self.events.accounts_changed();
        // The marker goes first: without it the rest is only leftovers.
        fs::remove_file(self.dir.join("account.json")).map_err(text)?;
        let key = if account.key_in == KeyIn::Keyring { secrets::delete(&account.id).await } else { Ok(()) };
        fs::remove_dir_all(self.dir.join(&account.id)).map_err(text)?;
        self.state.lock().unwrap().keyring = Some(secrets::keyring_present().await);
        key.map_err(|e| format!("Unlinked, but the old key is still in the keyring. {e}"))
    }

    fn announce(&self, account: &str) {
        self.events.accounts_changed();
        self.events.conversations_changed(account);
        self.events.settings_changed();
    }
}

async fn store(dir: &Path, key: &Key) -> Told<SqliteStore> {
    let options = SqliteConnectOptions::new()
        .filename(dir.join("signal.db"))
        .create_if_missing(true)
        .foreign_keys(true)
        // A raw key, so that nothing has to be derived from it each time.
        .pragma("key", format!("\"x'{}'\"", hex::encode(key)))
        .pragma("secure_delete", "on");
    // As Signal's own apps do. A changed key of a contact is not shown yet.
    SqliteStore::open_with_options(options, OnNewIdentity::Trust).await.map_err(|e| format!("Signal's store can't be opened: {e}"))
}
