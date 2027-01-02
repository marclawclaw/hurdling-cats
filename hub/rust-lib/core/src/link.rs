//! One connected adapter: what it last said, and the thread that keeps that current.

use crate::{AdapterEvent, Event, Shared, lock};
use hurdling_cats_interface::contract::*;
use hurdling_cats_interface::hub::{AdapterState, Place};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// Calls the UI may have waiting on one adapter. The module's worker threads are shared, so without
/// this a hanging adapter could take them all.
const MAX_CALLS: usize = 6;
/// Events that come closer together than this are answered with one read.
const BATCH: Duration = Duration::from_millis(50);
/// More than any name or version needs. An `Info` is saved, and shown when asking to connect.
const MAX_INFO: usize = 200;

pub struct Link {
    pub module: String,
    pub provider: Arc<dyn Provider>,
    view: Mutex<View>,
    news: Mutex<News>,
    wake: Condvar,
    calls: AtomicUsize,
}

#[derive(Clone, PartialEq)]
pub struct View {
    pub info: Info,
    pub state: AdapterState,
    pub accounts: Vec<Account>,
    /// By account.
    pub conversations: BTreeMap<String, Vec<Conversation>>,
    /// By account.
    pub spaces: BTreeMap<String, Vec<Space>>,
}

/// What the adapter's events said since the thread last looked.
#[derive(Default)]
struct News {
    stop: bool,
    up: Option<bool>,
    all: bool,
    lists: BTreeSet<String>,
    changed: BTreeSet<(String, String)>,
}

impl View {
    pub fn empty(info: Info, state: AdapterState) -> Self {
        View { info, state, accounts: Vec::new(), conversations: BTreeMap::new(), spaces: BTreeMap::new() }
    }
}

impl Link {
    pub fn new(module: &str, provider: Arc<dyn Provider>, view: View) -> Arc<Self> {
        Arc::new(Link {
            module: module.into(),
            provider,
            view: Mutex::new(view),
            news: Mutex::default(),
            wake: Condvar::new(),
            calls: AtomicUsize::new(0),
        })
    }

    pub fn view(&self) -> View {
        lock(&self.view).clone()
    }

    pub fn state(&self) -> AdapterState {
        lock(&self.view).state
    }

    pub fn stop(&self) {
        lock(&self.news).stop = true;
        self.wake.notify_all();
    }

    fn stopped(&self) -> bool {
        lock(&self.news).stop
    }

    fn tell(&self, event: AdapterEvent) {
        let mut news = lock(&self.news);
        match event {
            AdapterEvent::Up => (news.up, news.all) = (Some(true), true),
            AdapterEvent::Down => news.up = Some(false),
            AdapterEvent::AccountsChanged => news.all = true,
            AdapterEvent::ConversationsChanged { account } => {
                news.lists.insert(account);
            }
            AdapterEvent::Changed { account, conversation } => {
                // Its preview and place in the list have probably changed too.
                news.lists.insert(account.clone());
                news.changed.insert((account, conversation));
            }
        }
        self.wake.notify_all();
    }

    /// Waits for news, or until it is time to read everything again. `None` when disconnected.
    fn next(&self, wait: Option<Duration>) -> Option<News> {
        let quiet = |n: &mut News| !n.stop && n.up.is_none() && !n.all && n.lists.is_empty();
        let news = lock(&self.news);
        let (mut news, timed_out) = match wait {
            Some(wait) => {
                let (news, r) = self.wake.wait_timeout_while(news, wait, quiet).unwrap_or_else(|e| e.into_inner());
                (news, r.timed_out())
            }
            None => (self.wake.wait_while(news, quiet).unwrap_or_else(|e| e.into_inner()), false),
        };
        if news.stop {
            return None;
        }
        let mut taken = std::mem::take(&mut *news);
        taken.all |= timed_out;
        Some(taken)
    }

    /// Runs one of the UI's calls, if the adapter can take it.
    pub fn call<T>(&self, f: impl FnOnce(&dyn Provider) -> Result<T>) -> Result<T> {
        struct Slot<'a>(&'a AtomicUsize);
        impl Drop for Slot<'_> {
            fn drop(&mut self) {
                self.0.fetch_sub(1, Ordering::Relaxed);
            }
        }
        match self.state() {
            AdapterState::Running => {}
            AdapterState::NotRunning => return Err(self.unavailable("is not running")),
            AdapterState::Incompatible => {
                return Err(Error::new(Code::NotPossible, format!("{} speaks another version of the contract", self.module)));
            }
        }
        let waiting = self.calls.fetch_add(1, Ordering::Relaxed);
        let _slot = Slot(&self.calls);
        if waiting >= MAX_CALLS {
            return Err(self.unavailable("is not keeping up"));
        }
        f(&*self.provider)
    }

    fn unavailable(&self, what: &str) -> Error {
        Error::new(Code::Unavailable, format!("{} {what}", self.module))
    }

    pub fn read_all(&self) -> View {
        let old = self.view();
        let info = match read_info(&*self.provider) {
            Ok(info) if compatible(&info.contract) => info,
            Ok(info) => return View::empty(info, AdapterState::Incompatible),
            Err(e) => return failed(old, e.code),
        };
        let accounts = match self.provider.accounts() {
            Ok(mut accounts) => {
                let mut seen = HashSet::new();
                accounts.retain(|a| seen.insert(a.id.clone()));
                accounts
            }
            Err(e) if e.code == Code::Unavailable => return failed(old, e.code),
            Err(_) => old.accounts,
        };
        let ids: Vec<_> = accounts.iter().map(|a| a.id.clone()).collect();
        let mut conversations = old.conversations;
        conversations.retain(|id, _| ids.contains(id));
        let mut spaces = old.spaces;
        spaces.retain(|id, _| ids.contains(id));
        self.read_lists(View { info, state: AdapterState::Running, accounts, conversations, spaces }, ids)
    }

    /// Reads these accounts' conversations again. A list that can't be read stays as it was.
    fn read_lists(&self, mut view: View, accounts: impl IntoIterator<Item = String>) -> View {
        for account in accounts {
            if !view.accounts.iter().any(|a| a.id == account) {
                continue;
            }
            match self.provider.conversations(&account) {
                Ok(mut list) => {
                    let mut seen = HashSet::new();
                    list.retain(|c| seen.insert(c.id.clone()));
                    view.conversations.insert(account.clone(), list);
                }
                Err(e) if e.code == Code::Unavailable => return failed(view, e.code),
                Err(_) => {}
            }
            match self.provider.spaces(&account) {
                Ok(mut spaces) => {
                    let mut seen = HashSet::new();
                    spaces.retain(|s| seen.insert(s.id.clone()));
                    view.spaces.insert(account, spaces);
                }
                Err(e) if e.code == Code::Unavailable => return failed(view, e.code),
                Err(_) => {}
            }
        }
        view
    }

    /// Shows a new view, and says what changed.
    pub fn publish(&self, shared: &Shared, new: View) {
        if self.stopped() {
            return;
        }
        let old = std::mem::replace(&mut *lock(&self.view), new.clone());
        if old.info != new.info {
            shared.save_info(&self.module, &new.info);
        }
        if (&old.info, old.state, &old.accounts) != (&new.info, new.state, &new.accounts) {
            (shared.emit)(Event::AdaptersChanged);
        }
        if (&old.info, &old.conversations, &old.spaces) != (&new.info, &new.conversations, &new.spaces) {
            (shared.emit)(Event::ConversationsChanged);
        }
    }

    /// The adapter's thread. Only it, and `connect_adapter` before it starts, writes the view.
    pub fn work(self: Arc<Self>, shared: Arc<Shared>) {
        let link = self.clone();
        let _events = shared.connector.subscribe(&self.module, Arc::new(move |event| link.tell(event)));
        let mut up = self.state() != AdapterState::NotRunning;
        loop {
            let wait = match (up, self.state()) {
                (false, _) => None,
                (true, AdapterState::NotRunning) => Some(shared.pace.retry),
                (true, _) => Some(shared.pace.check),
            };
            let Some(news) = self.next(wait) else { return };
            up = news.up.unwrap_or(up);
            let old = self.view();
            if up {
                for (account, conversation) in news.changed {
                    (shared.emit)(Event::Changed(Place { module: self.module.clone(), account, conversation }));
                }
            }
            let new = if !up {
                View::empty(old.info, AdapterState::NotRunning)
            } else if news.all || old.state != AdapterState::Running {
                self.read_all()
            } else {
                self.read_lists(old, news.lists)
            };
            self.publish(&shared, new);
            std::thread::sleep(BATCH);
        }
    }
}

/// An adapter whose `Info` makes no sense doesn't speak our contract, whatever it says.
fn failed(old: View, code: Code) -> View {
    let state = if code == Code::Unavailable { AdapterState::NotRunning } else { AdapterState::Incompatible };
    View::empty(old.info, state)
}

pub fn read_info(provider: &dyn Provider) -> Result<Info> {
    let info = provider.info()?;
    let bad = |s: &String| s.len() > MAX_INFO || s.chars().any(char::is_control);
    if [&info.contract, &info.protocol, &info.settings_app, &info.address_hint].into_iter().chain(&info.group_address).any(bad) {
        return Err(Error::new(Code::Failed, "unreadable reply: not a plausible description"));
    }
    Ok(info)
}
