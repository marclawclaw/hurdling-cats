//! What `hurdling_cats_module` does, without Logos: it reaches adapters through a `Connector`.
//!
//! Each adapter has a thread that keeps its conversation list current in memory, so the merged list
//! never waits for an adapter. Messages and members are asked for when the UI wants them. No lock is
//! held while an adapter is asked.

mod desktop;
mod files;
mod kept;
mod link;
mod pictures;
mod sound;
mod store;
mod voice;

pub use desktop::{Desktop, bring_forward};
pub use kept::{Key, Keyring, SystemKeyring};

use hurdling_cats_interface::contract::*;
use hurdling_cats_interface::hub::*;
use hurdling_cats_interface::{Message, Older, Window, check};
use kept::Keeper;
use link::{Link, View};
use sound::Sounds;
use std::any::Any;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use store::{Saved, Store};

const MAX_LOCAL_NAME: usize = 200;
const MAX_ADDRESS: usize = 500;

/// The way to adapters.
pub trait Connector: Send + Sync + 'static {
    /// The module need not be running. A call that gets no answer must end as `Unavailable`.
    fn provider(&self, module: &str) -> Arc<dyn Provider>;
    /// Tells of the module's events until the answer is dropped, and of `Up` first if it is running.
    fn subscribe(&self, module: &str, tell: Arc<dyn Fn(AdapterEvent) + Send + Sync>) -> Box<dyn Any + Send>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AdapterEvent {
    /// The module can be called, for the first time or again.
    Up,
    /// The module stopped. Events after this and before the next `Up` are lost.
    Down,
    AccountsChanged,
    ConversationsChanged {
        account: String,
    },
    Changed {
        account: String,
        conversation: String,
    },
}

/// The hub's own events.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    AdaptersChanged,
    ConversationsChanged,
    Changed(Place),
}

/// How often adapters are asked without an event.
#[derive(Clone, Copy)]
pub struct Pace {
    /// One that is up and didn't answer.
    pub retry: Duration,
    /// One that is running, which may have hung.
    pub check: Duration,
}

impl Default for Pace {
    fn default() -> Self {
        Pace { retry: Duration::from_secs(2), check: Duration::from_secs(30) }
    }
}

pub struct Hub(Arc<Shared>);

struct Shared {
    connector: Box<dyn Connector>,
    emit: Box<dyn Fn(Event) + Send + Sync>,
    pace: Pace,
    store: Store,
    kept: Keeper,
    sounds: Sounds,
    state: Mutex<State>,
}

struct State {
    saved: Saved,
    links: BTreeMap<String, Arc<Link>>,
    /// Every temporary account seen, by module. What is known of their chats is only in memory.
    temporary: BTreeSet<(String, String)>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl State {
    /// Changes what is saved, unless it can't be written.
    fn save(&mut self, store: &Store, change: impl FnOnce(&mut Saved)) -> Result<()> {
        for link in self.links.values() {
            let accounts = link.view().accounts.into_iter().filter(|a| a.temporary);
            self.temporary.extend(accounts.map(|a| (link.module.clone(), a.id)));
        }
        let mut saved = self.saved.clone();
        change(&mut saved);
        store.save(&saved.without(&self.temporary))?;
        self.saved = saved;
        Ok(())
    }
}

impl Shared {
    fn save_info(&self, module: &str, info: &Info) {
        let mut state = lock(&self.state);
        if state.links.contains_key(module) {
            // Only what a stopped adapter is called depends on this, so failing is no reason to stop.
            let _ = state.save(&self.store, |s| {
                s.adapters.insert(module.into(), info.clone());
            });
        }
    }
}

impl Hub {
    /// Asks nothing of the adapters itself, so it may run where calls to them can't.
    pub fn start(
        dir: &Path,
        connector: Box<dyn Connector>,
        keyring: Box<dyn Keyring>,
        pace: Pace,
        emit: Box<dyn Fn(Event) + Send + Sync>,
    ) -> Self {
        let store = Store::new(dir);
        let kept = Keeper::open(dir, keyring);
        let saved = store.load();
        let links: BTreeMap<_, _> = saved
            .adapters
            .iter()
            .map(|(module, info)| {
                let view = View::empty(info.clone(), AdapterState::NotRunning);
                (module.clone(), Link::new(module, connector.provider(module), view))
            })
            .collect();
        let hub = Hub(Arc::new(Shared {
            connector,
            emit,
            pace,
            store,
            kept,
            sounds: Sounds::default(),
            state: Mutex::new(State { saved, links, temporary: BTreeSet::new() }),
        }));
        hub.links().into_iter().for_each(|link| hub.spawn(link));
        hub
    }

    fn spawn(&self, link: Arc<Link>) {
        let shared = self.0.clone();
        std::thread::spawn(move || link.work(shared));
    }

    fn links(&self) -> Vec<Arc<Link>> {
        lock(&self.0.state).links.values().cloned().collect()
    }

    fn link(&self, module: &str) -> Result<Arc<Link>> {
        let link = lock(&self.0.state).links.get(module).cloned();
        link.ok_or_else(|| Error::new(Code::NotFound, format!("{module} is not connected")))
    }

    pub fn adapters(&self) -> Vec<Adapter> {
        self.links()
            .iter()
            .map(|link| {
                let View { info, state, accounts, .. } = link.view();
                Adapter { module: link.module.clone(), info, state, accounts }
            })
            .collect()
    }

    pub fn inspect_adapter(&self, module: &str) -> Result<Info> {
        if module.is_empty() || module.len() > 100 || !module.chars().all(|c| c.is_ascii_alphanumeric() || "_-".contains(c)) {
            return Err(Error::new(Code::Invalid, "not a module name"));
        }
        if self.link(module).is_ok_and(|l| l.state() == AdapterState::NotRunning) {
            return Err(Error::new(Code::Unavailable, format!("{module} is not running")));
        }
        link::read_info(&*self.0.connector.provider(module))
    }

    pub fn connect_adapter(&self, module: &str) -> Result<()> {
        if self.link(module).is_ok() {
            return Ok(());
        }
        let info = self.inspect_adapter(module)?;
        if !compatible(&info.contract) {
            let versions = format!("{module} speaks version {} of the contract, not {VERSION}", info.contract);
            return Err(Error::new(Code::NotPossible, versions));
        }
        let link = Link::new(module, self.0.connector.provider(module), View::empty(info.clone(), AdapterState::Running));
        {
            let mut state = lock(&self.0.state);
            if state.links.contains_key(module) {
                return Ok(());
            }
            state.save(&self.0.store, |s| {
                s.adapters.insert(module.into(), info);
            })?;
            state.links.insert(module.into(), link.clone());
        }
        (self.0.emit)(Event::AdaptersChanged);
        link.publish(&self.0, link.read_all());
        self.spawn(link);
        Ok(())
    }

    /// Marks are kept, for when it is connected again.
    pub fn disconnect_adapter(&self, module: &str) -> Result<()> {
        let link = {
            let mut state = lock(&self.0.state);
            if !state.links.contains_key(module) {
                return Ok(());
            }
            state.save(&self.0.store, |s| {
                s.adapters.remove(module);
            })?;
            state.links.remove(module)
        };
        if let Some(link) = link {
            link.stop();
        }
        (self.0.emit)(Event::AdaptersChanged);
        (self.0.emit)(Event::ConversationsChanged);
        Ok(())
    }

    pub fn conversations(&self) -> Vec<Listed> {
        let (links, saved) = {
            let state = lock(&self.0.state);
            (state.links.values().cloned().collect::<Vec<_>>(), state.saved.clone())
        };
        let mut all = Vec::new();
        for link in links {
            let View { info, conversations, .. } = link.view();
            for (account, list) in conversations {
                all.extend(list.into_iter().map(|mut conversation| {
                    let place = Place { module: link.module.clone(), account: account.clone(), conversation: conversation.id.clone() };
                    conversation.marked_unread |= saved.unread.contains(&place);
                    let mark = saved.mark(&place, &conversation);
                    Listed { place, protocol: info.protocol.clone(), conversation, mark }
                }));
            }
        }
        let newest = |l: &Listed| std::cmp::Reverse(l.conversation.activity_ms);
        all.sort_by(|a, b| (!a.mark.pinned, newest(a), &a.place).cmp(&(!b.mark.pinned, newest(b), &b.place)));
        all
    }

    /// Channels a space names but doesn't list are left out.
    pub fn spaces(&self) -> Vec<ListedSpace> {
        let marks = lock(&self.0.state).saved.spaces.clone();
        let mut all = Vec::new();
        for link in self.links() {
            let View { info, conversations, spaces, .. } = link.view();
            for (account, spaces) in spaces {
                let listed: HashSet<&str> = conversations.get(&account).into_iter().flatten().map(|c| c.id.as_str()).collect();
                all.extend(spaces.into_iter().map(|mut space| {
                    space.sections.iter_mut().for_each(|s| s.conversations.retain(|id| listed.contains(id.as_str())));
                    let mark = marks.get(&place(&link.module, &account, &space.id)).cloned().unwrap_or_default();
                    ListedSpace { module: link.module.clone(), account: account.clone(), protocol: info.protocol.clone(), space, mark }
                }));
            }
        }
        all
    }

    pub fn threads(&self, place: &Place) -> Result<Vec<Message>> {
        let all = self.link(&place.module)?.call(|p| p.threads(&place.account, &place.conversation))?;
        // The same rules as in a window, which this is not.
        check::window(&Window { messages: all.clone(), older: Older::More, read_to: None })
            .map_err(|why| Error::new(Code::Failed, format!("{} answered with broken threads: {why}", place.module)))?;
        Ok(all.into_iter().filter(|m| m.thread.is_some()).take(MAX_THREADS).collect())
    }

    pub fn members(&self, place: &Place) -> Result<Vec<Member>> {
        self.link(&place.module)?.call(|p| p.members(&place.account, &place.conversation))
    }

    pub fn window(&self, place: &Place, before: Option<&str>, limit: i64) -> Result<Window> {
        let limit = u32::try_from(limit.min(MAX_WINDOW.into())).map_err(|_| Error::new(Code::Invalid, "a negative limit"))?;
        let window = self.link(&place.module)?.call(|p| p.window(&place.account, &place.conversation, before, limit))?;
        let broken = |why| Error::new(Code::Failed, format!("{} answered with a broken window: {why}", place.module));
        if window.messages.len() > limit as usize {
            return Err(broken("more messages than asked for".into()));
        }
        check::window(&window).map_err(broken)?;
        Ok(window)
    }

    pub fn image(&self, place: &Place, key: &str) -> Result<String> {
        let file = self.link(&place.module)?.call(|p| p.image(&place.account, &place.conversation, key))?;
        pictures::shown(&file)
    }

    pub fn open_image(&self, path: &str) -> Result<NewImage> {
        pictures::to_send(Path::new(path))
    }

    pub fn open_file(&self, path: &str, most: u64) -> Result<NewFile> {
        files::to_send(Path::new(path), most)
    }

    pub fn save_file(&self, place: &Place, key: &str, folder: &str, name: &str) -> Result<String> {
        files::save(Path::new(folder), name, &self.file(place, key)?)
    }

    fn file(&self, place: &Place, key: &str) -> Result<Vec<u8>> {
        files::read(&self.link(&place.module)?.call(|p| p.image(&place.account, &place.conversation, key))?)
    }

    pub fn record(&self, most: usize) -> Result<()> {
        self.0.sounds.record(most)
    }

    pub fn recorded(&self, most: usize) -> Result<NewFile> {
        let (file, duration_ms) = self.0.sounds.recorded(most)?;
        Ok(files::voice(&file, duration_ms))
    }

    pub fn discard_recording(&self) {
        self.0.sounds.discard()
    }

    pub fn play(&self, place: &Place, key: &str) -> Result<()> {
        self.0.sounds.play(&self.file(place, key)?)
    }

    pub fn play_file(&self, data: &str) -> Result<()> {
        self.0.sounds.play(&files::read(data)?)
    }

    pub fn stop_playing(&self) {
        self.0.sounds.stop()
    }

    pub fn sound(&self) -> Sound {
        self.0.sounds.now()
    }

    pub fn act(&self, place: &Place, action: Action) -> Result<Option<String>> {
        let marks = match action {
            Action::MarkUnread { on } => Some(on),
            Action::MarkRead { .. } => Some(false),
            _ => None,
        };
        let local = matches!(action, Action::MarkUnread { .. });
        let done = self.link(&place.module)?.call(|p| p.act(&place.account, &place.conversation, action));
        let Some(on) = marks else { return done };
        match &done {
            Ok(_) => self.mark_unread(place, false)?,
            // The protocol has no such mark, or can't be told now.
            Err(e) if local && (e.code == Code::NotPossible || on && e.code == Code::Unavailable) => {
                self.mark_unread(place, on)?;
                return Ok(None);
            }
            Err(_) => {}
        }
        done
    }

    fn mark_unread(&self, place: &Place, on: bool) -> Result<()> {
        {
            let mut state = lock(&self.0.state);
            if state.saved.unread.contains(place) == on {
                return Ok(());
            }
            state.save(&self.0.store, |s| {
                if on {
                    s.unread.insert(place.clone())
                } else {
                    s.unread.remove(place)
                };
            })?;
        }
        (self.0.emit)(Event::ConversationsChanged);
        Ok(())
    }

    pub fn open_chat(&self, module: &str, account: &str, address: &str) -> Result<Place> {
        let conversation = self.link(module)?.call(|p| p.open_chat(account, address))?;
        Ok(Place { module: module.into(), account: account.into(), conversation })
    }

    pub fn create_group(&self, module: &str, account: &str, name: &str) -> Result<Place> {
        let conversation = self.link(module)?.call(|p| p.create_group(account, name))?;
        Ok(place(module, account, &conversation))
    }

    pub fn invite(&self, place: &Place, addresses: &[String]) -> Result<()> {
        if addresses.is_empty() {
            return Err(Error::new(Code::Invalid, "nobody to invite"));
        }
        self.link(&place.module)?.call(|p| p.invite(&place.account, &place.conversation, addresses))
    }

    pub fn invite_link(&self, place: &Place) -> Result<InviteLink> {
        self.link(&place.module)?.call(|p| p.invite_link(&place.account, &place.conversation))
    }

    pub fn accept_invite(&self, place: &Place) -> Result<()> {
        self.link(&place.module)?.call(|p| p.accept_invite(&place.account, &place.conversation))
    }

    pub fn leave(&self, place: &Place) -> Result<()> {
        self.link(&place.module)?.call(|p| p.leave(&place.account, &place.conversation))
    }

    pub fn manage(&self, place: &Place, change: Change) -> Result<()> {
        self.link(&place.module)?.call(|p| p.manage(&place.account, &place.conversation, change))
    }

    pub fn set_mark(&self, at: &Place, mark: Mark) -> Result<()> {
        let view = self.link(&at.module)?.view();
        let mut mark = checked(mark)?;
        let listed = view.conversations.get(&at.account).into_iter().flatten().find(|c| c.id == at.conversation);
        let peer = listed.and_then(|c| c.peer.clone());
        self.save(|s| match peer {
            Some(peer) => {
                s.marks.remove(at);
                s.name(&at.module, &peer, mark.name.take());
                put(&mut s.direct, place(&at.module, &at.account, &peer), mark);
            }
            None => put(&mut s.marks, at.clone(), mark),
        })
    }

    pub fn set_space_mark(&self, module: &str, account: &str, space: &str, mark: Mark) -> Result<()> {
        self.link(module)?;
        let mark = checked(mark)?;
        self.save(|s| put(&mut s.spaces, place(module, account, space), mark))
    }

    pub fn people(&self) -> Vec<Person> {
        let state = lock(&self.0.state);
        let Saved { people, verified, .. } = &state.saved;
        let named = people.iter().flat_map(|(module, names)| names.keys().map(move |address| (module, address)));
        let compared = verified.iter().flat_map(|(module, addresses)| addresses.iter().map(move |address| (module, address)));
        let all: BTreeSet<_> = named.chain(compared).collect();
        let person = |(module, address): (&String, &String)| Person {
            module: module.clone(),
            address: address.clone(),
            name: people.get(module).and_then(|p| p.get(address)).cloned().unwrap_or_default(),
            verified: verified.get(module).is_some_and(|v| v.contains(address)),
        };
        all.into_iter().map(person).collect()
    }

    pub fn name_person(&self, module: &str, address: &str, name: &str) -> Result<()> {
        self.link(module)?;
        plausible(address)?;
        let name = checked(Mark { name: Some(name.into()), ..Mark::default() })?.name;
        self.save(|s| s.name(module, address, name))
    }

    pub fn verify_person(&self, module: &str, address: &str, on: bool) -> Result<()> {
        let link = self.link(module)?;
        plausible(address)?;
        if on && !link.view().info.address_is_key {
            return Err(Error::new(Code::NotPossible, "an address doesn't prove who it is here"));
        }
        self.save(|s| s.verify(module, address, on))
    }

    pub fn ui_state(&self) -> String {
        lock(&self.0.state).saved.ui_state.clone()
    }

    pub fn set_ui_state(&self, state: String) -> Result<()> {
        if state.len() > MAX_UI_STATE {
            return Err(Error::new(Code::Invalid, "too much to keep"));
        }
        lock(&self.0.state).save(&self.0.store, |s| s.ui_state = state)
    }

    /// `Unavailable` until the keyring has answered.
    pub fn kept(&self) -> Result<Kept> {
        self.0.kept.kept()
    }

    /// One call at a time: of two at once, either may be the last.
    pub fn set_kept(&self, text: String) -> Result<()> {
        self.0.kept.set(text)
    }

    fn save(&self, change: impl FnOnce(&mut Saved)) -> Result<()> {
        lock(&self.0.state).save(&self.0.store, change)?;
        (self.0.emit)(Event::ConversationsChanged);
        Ok(())
    }
}

fn place(module: &str, account: &str, conversation: &str) -> Place {
    Place { module: module.into(), account: account.into(), conversation: conversation.into() }
}

fn plausible(address: &str) -> Result<()> {
    if address.is_empty() || address.len() > MAX_ADDRESS {
        return Err(Error::new(Code::Invalid, "not an address"));
    }
    Ok(())
}

fn put(marks: &mut BTreeMap<Place, Mark>, at: Place, mark: Mark) {
    if mark == Mark::default() {
        marks.remove(&at);
    } else {
        marks.insert(at, mark);
    }
}

fn checked(mut mark: Mark) -> Result<Mark> {
    mark.name = mark.name.map(|n| n.trim().to_owned()).filter(|n| !n.is_empty());
    if mark.name.as_ref().is_some_and(|n| n.len() > MAX_LOCAL_NAME) {
        return Err(Error::new(Code::Invalid, "that name is too long"));
    }
    Ok(mark)
}

impl Saved {
    /// Without what belongs to these accounts, by module.
    fn without(&self, accounts: &BTreeSet<(String, String)>) -> Saved {
        let mut kept = self.clone();
        if !accounts.is_empty() {
            let stays = |at: &Place| !accounts.contains(&(at.module.clone(), at.account.clone()));
            for marks in [&mut kept.marks, &mut kept.direct, &mut kept.spaces] {
                marks.retain(|at, _| stays(at));
            }
            kept.unread.retain(stays);
        }
        kept
    }

    fn mark(&self, at: &Place, conversation: &Conversation) -> Mark {
        // Before 0.2, a direct chat's mark was kept like any other's.
        let own = self.marks.get(at).cloned().unwrap_or_default();
        let Some(peer) = &conversation.peer else { return own };
        let mut mark = self.direct.get(&place(&at.module, &at.account, peer)).cloned().unwrap_or(own);
        let name = self.people.get(&at.module).and_then(|p| p.get(peer));
        mark.name = name.cloned().or(mark.name);
        mark
    }

    fn name(&mut self, module: &str, address: &str, name: Option<String>) {
        let people = self.people.entry(module.into()).or_default();
        match name {
            Some(name) => drop(people.insert(address.into(), name)),
            None => drop(people.remove(address)),
        }
        self.people.retain(|_, people| !people.is_empty());
    }

    fn verify(&mut self, module: &str, address: &str, on: bool) {
        let verified = self.verified.entry(module.into()).or_default();
        if on {
            verified.insert(address.into())
        } else {
            verified.remove(address)
        };
        self.verified.retain(|_, verified| !verified.is_empty());
    }
}

impl Drop for Hub {
    fn drop(&mut self) {
        self.links().iter().for_each(|link| link.stop());
    }
}
