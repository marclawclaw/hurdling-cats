//! Keeps the rooms here and those the node holds the same, for as long as the account is open.
//!
//! Every room has a connection and a task of its own, so that one the node takes long to find holds up no other.
//! One more connection tells whether the node is there, and whether River has moved to a newer room contract.

use crate::{
    Events,
    interface::contract::{AccountState, Code, Error},
    node::{Fail, Link, Node},
    room::{self, Act, Arrived, CONTRACT, GENERATION, Generation, Room, Standing, read_state},
    store::Store,
};
use ed25519_dalek::VerifyingKey;
use freenet_migrate::pointer::{PointerFetch, PointerFloor, PointerIo, resolve_app_pointer};
use freenet_stdlib::prelude::ContractInstanceId;
use river_core::ChatRoomStateV1 as State;
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, MutexGuard},
    time::Duration,
};
use tokio::{
    sync::{Notify, watch},
    task::JoinHandle,
    time::{Instant, sleep, timeout_at},
};

type Told<T> = crate::interface::contract::Result<T>;

/// Under this name `Node::AUTHOR` signs which room contract is the newest.
const RIVER_APP: &[u8] = b"river.room-contract";
/// The number that ours has there.
const OURS: u32 = 22;
const NODE_AGAIN: Duration = Duration::from_secs(2);
const ROOM_AGAIN: Duration = Duration::from_secs(10);
/// Notifications can be lost, so a room is read every so often even if none came.
const READ_AGAIN: Duration = Duration::from_secs(10 * 60);
const POINTER_AGAIN: Duration = Duration::from_secs(6 * 60 * 60);
/// The most a call may wait.
const PATIENCE: Duration = Duration::from_secs(50);
pub const OUTDATED: &str = "River has changed how rooms work. Update Hurdling Cats to write in them.";

pub struct Session<N> {
    node: Arc<N>,
    pub store: Store,
    events: Arc<dyn Events>,
    rooms: Mutex<BTreeMap<String, Arc<Open>>>,
    nick: Mutex<String>,
    state: Mutex<AccountState>,
    /// The node that the person chose instead of ours.
    chosen: Mutex<Option<String>>,
    /// Where the node is. Empty while ours can't be used.
    address: watch::Sender<String>,
    /// The newest room contract we know of: its number, its hash.
    newest: Mutex<(u32, Generation)>,
    /// One room is joined or made at a time, so that joining one twice finds the first.
    joining: tokio::sync::Mutex<()>,
    tasks: Mutex<Vec<JoinHandle<()>>>,
}

/// A room we are in.
pub struct Open {
    pub id: String,
    room: Mutex<Room>,
    /// There is something for the node.
    nudge: Notify,
    /// Bumped whenever the room was written down.
    kept: watch::Sender<()>,
    left: Mutex<bool>,
}

impl Open {
    pub fn room(&self) -> MutexGuard<'_, Room> {
        self.room.lock().unwrap()
    }
}

fn unavailable(why: impl Into<String>) -> Error {
    Error::new(Code::Unavailable, why)
}

fn said(fail: Fail) -> Error {
    match fail {
        Fail::Refused(why) => Error::new(Code::Failed, format!("The Freenet node could not do it: {why}")),
        Fail::Silent => unavailable("The Freenet node doesn't answer."),
    }
}

impl<N: Node> Session<N> {
    pub fn open(store: Store, events: Arc<dyn Events>, node: Arc<N>, chosen: Option<String>, nick: &str) -> Told<Arc<Self>> {
        let newest = match store.fact("newest")?.map(|f| serde_json::from_str(&f)) {
            Some(Ok(newest)) => newest,
            _ => (OURS, *GENERATION),
        };
        let mut rooms = BTreeMap::new();
        for (id, saved) in store.rooms()? {
            let room = Room::load(&saved).map_err(|e| Error::new(Code::Failed, e))?;
            rooms.insert(id.clone(), Arc::new(Open::new(id, room)));
        }
        let session = Arc::new(Self {
            node,
            store,
            events,
            rooms: Mutex::new(rooms),
            nick: Mutex::new(nick.into()),
            state: Mutex::new(AccountState::Connecting),
            address: watch::Sender::new(chosen.clone().unwrap_or_default()),
            chosen: Mutex::new(chosen),
            newest: Mutex::new(newest),
            joining: Default::default(),
            tasks: Default::default(),
        });
        for open in session.list() {
            session.follow(open);
        }
        let watching = tokio::spawn(session.clone().watch_node());
        session.tasks.lock().unwrap().push(watching);
        Ok(session)
    }

    pub fn close(&self) {
        self.tasks.lock().unwrap().drain(..).for_each(|t| t.abort());
    }

    pub fn list(&self) -> Vec<Arc<Open>> {
        self.rooms.lock().unwrap().values().cloned().collect()
    }

    pub fn find(&self, id: &str) -> Option<Arc<Open>> {
        self.rooms.lock().unwrap().get(id).cloned()
    }

    pub fn nick(&self) -> String {
        self.nick.lock().unwrap().clone()
    }

    pub fn state(&self) -> AccountState {
        self.state.lock().unwrap().clone()
    }

    pub fn outdated(&self) -> bool {
        let (number, hash) = *self.newest.lock().unwrap();
        number > OURS && hash != *GENERATION
    }

    pub fn set_nick(&self, nick: &str) {
        *self.nick.lock().unwrap() = nick.into();
        self.list().iter().for_each(|o| o.nudge.notify_one());
    }

    pub fn chosen(&self) -> Option<String> {
        self.chosen.lock().unwrap().clone()
    }

    pub fn choose(&self, node: Option<String>) {
        if let Some(address) = &node {
            self.set_address(address);
        }
        *self.chosen.lock().unwrap() = node;
    }

    pub fn set_address(&self, address: &str) {
        self.address.send_if_modified(|held| {
            let other = held != address;
            address.clone_into(held);
            other
        });
    }

    // What a person does.

    /// Changes a room at once. The node is told as soon as it can be.
    pub fn change<T>(&self, open: &Open, work: impl FnOnce(&mut Room, &str) -> Told<(T, Arrived)>) -> Told<T> {
        let answer = {
            let mut room = open.room();
            let (answer, arrived) = work(&mut room, &self.nick())?;
            self.keep(open, &room, &arrived)?;
            answer
        };
        open.nudge.notify_one();
        Ok(answer)
    }

    fn keep(&self, open: &Open, room: &Room, arrived: &Arrived) -> Told<()> {
        let left = open.left.lock().unwrap();
        if !*left && self.store.keep(&open.id, room, arrived)? {
            self.events.changed(crate::adapter::ACCOUNT, &open.id);
        }
        open.kept.send_replace(());
        Ok(())
    }

    pub async fn create(self: &Arc<Self>, name: &str) -> Told<String> {
        let until = Instant::now() + PATIENCE;
        let _one = self.joining.lock().await;
        let mut room = Room::create(name, &self.nick()).map_err(|e| Error::new(Code::Invalid, e))?;
        // A room that nobody could be invited to is no use, so the node has to have it first.
        let put = async {
            let mut link = self.reach().await?;
            let whole = room.whole().map_err(Fail::Refused)?;
            link.put(CONTRACT, room.parameters(), whole).await
        };
        timeout_at(until, put).await.map_err(|_| said(Fail::Silent))?.map_err(said)?;
        self.add(room)
    }

    pub async fn join(self: &Arc<Self>, typed: &str) -> Told<String> {
        let until = Instant::now() + PATIENCE;
        let _one = self.joining.lock().await;
        if self.find(typed.trim()).is_some() {
            return Ok(typed.trim().into());
        }
        let invitation =
            room::read_invitation(typed).ok_or_else(|| Error::new(Code::Invalid, "This is not an invitation to a River room."))?;
        let id = room::id_of(&invitation.room);
        let known = self.find(&id);
        if known.as_ref().is_some_and(|k| k.room().standing() != Standing::Removed) {
            return Ok(id);
        }
        let look = async {
            let mut link = self.reach().await?;
            for generation in std::iter::once(&*GENERATION).chain(room::earlier()) {
                if let Some(state) = read(&mut link, &invitation.room, generation).await? {
                    return Ok(Some((state, *generation)));
                }
            }
            Ok(None)
        };
        let found = timeout_at(until, look).await.map_err(|_| said(Fail::Silent))?.map_err(said)?;
        let (state, generation) =
            found.ok_or_else(|| Error::new(Code::Failed, "The room could not be found on Freenet. Try again in a while."))?;
        let room = Room::accept(invitation, state, generation, &self.nick()).map_err(|e| Error::new(Code::Failed, e))?;
        match known {
            // Back in, as somebody else.
            Some(open) => {
                self.change(&open, |r, _| {
                    *r = room;
                    Ok(((), Arrived::default()))
                })?;
            }
            None => drop(self.add(room)?),
        }
        if let Some(open) = self.find(&id) {
            // It is ours from here on, and goes on by itself if this takes longer.
            let _ = timeout_at(until, self.joined(&open)).await;
        }
        Ok(id)
    }

    /// An invitation can only be used while the room knows whoever made it.
    pub async fn invite(&self, open: &Open) -> Told<String> {
        if open.room().joining() {
            if !open.room().present() {
                self.change(open, |r, nick| {
                    r.act(Act::Join, nick).map(|_| ((), Arrived::default())).map_err(|e| Error::new(Code::Failed, e))
                })?;
            }
            timeout_at(Instant::now() + PATIENCE, self.joined(open)).await.map_err(|_| said(Fail::Silent))?;
        }
        open.room().invitation().map_err(|e| Error::new(Code::Failed, e))
    }

    async fn joined(&self, open: &Open) {
        let mut kept = open.kept.subscribe();
        while open.room().joining() && kept.changed().await.is_ok() {}
    }

    pub fn leave(&self, id: &str) -> Told<()> {
        let Some(open) = self.find(id) else { return Ok(()) };
        {
            // Nothing is written down of it from here on.
            let mut left = open.left.lock().unwrap();
            self.store.forget(id)?;
            *left = true;
        }
        open.nudge.notify_one();
        self.rooms.lock().unwrap().remove(id);
        self.events.conversations_changed(crate::adapter::ACCOUNT);
        Ok(())
    }

    fn add(self: &Arc<Self>, room: Room) -> Told<String> {
        let id = room::id_of(&room.owner());
        let open = Arc::new(Open::new(id.clone(), room));
        self.store.keep(&id, &open.room(), &Arrived::default())?;
        self.rooms.lock().unwrap().insert(id.clone(), open.clone());
        self.follow(open);
        self.events.conversations_changed(crate::adapter::ACCOUNT);
        Ok(id)
    }

    // The node.

    async fn connect(&self) -> Result<N::Link, Fail> {
        let address = self.address.borrow().clone();
        if address.is_empty() {
            return Err(Fail::Silent);
        }
        self.node.connect(&address).await
    }

    /// Waits for our own node to be there, as it may just have been started.
    async fn reach(&self) -> Result<N::Link, Fail> {
        let _ = self.address.subscribe().wait_for(|a| !a.is_empty()).await;
        self.connect().await
    }

    fn follow(self: &Arc<Self>, open: Arc<Open>) {
        let session = self.clone();
        let task = tokio::spawn(async move {
            let mut address = session.address.subscribe();
            while !*open.left.lock().unwrap() {
                let fail = tokio::select! {
                    fail = session.follow_once(&open) => fail,
                    _ = address.changed() => continue,
                };
                let wait = if fail == Err(Fail::Silent) { NODE_AGAIN } else { ROOM_AGAIN };
                tokio::select! {
                    _ = sleep(wait) => {}
                    _ = address.changed() => {}
                }
            }
        });
        let mut tasks = self.tasks.lock().unwrap();
        tasks.retain(|t| !t.is_finished());
        tasks.push(task);
    }

    /// Keeps a room the same until the connection fails or we leave.
    async fn follow_once(&self, open: &Open) -> Result<(), Fail> {
        let mut link = self.connect().await?;
        let owner = open.room().owner();
        self.settle_in(&mut link, open, &owner).await?;
        let id = *room::address(&owner, &GENERATION).id();
        link.subscribe(id).await?;
        // It may have changed before the subscription.
        let mut theirs = read(&mut link, &owner, &GENERATION).await?;
        let mut last = None;
        while !*open.left.lock().unwrap() {
            let state = theirs.ok_or(Fail::Refused("the room is gone".into()))?;
            self.even_out(&mut link, open, state, &mut last).await?;
            let told = tokio::select! {
                state = link.changed() => state?.and_then(|s| read_state(&owner, &s)),
                _ = open.nudge.notified() => None,
                _ = sleep(READ_AGAIN) => None,
            };
            theirs = match told {
                Some(state) => Some(state),
                None => read(&mut link, &owner, &GENERATION).await?,
            };
        }
        Ok(())
    }

    /// Sees to it that the node has the room under today's contract.
    async fn settle_in(&self, link: &mut N::Link, open: &Open, owner: &VerifyingKey) -> Result<(), Fail> {
        let found = read(link, owner, &GENERATION).await?.is_some();
        if !found {
            if self.outdated() {
                return Err(Fail::Refused(OUTDATED.into()));
            }
            // All since the one we last saw it under, as others may have gone on there.
            let last = open.room().generation();
            let since = room::earlier().copied().take_while(|g| *g != last).chain(std::iter::once(last)).filter(|_| last != *GENERATION);
            for generation in since {
                if let Some(old) = read(link, owner, &generation).await? {
                    open.room().carry(old).map_err(Fail::Refused)?;
                }
            }
            let (parameters, whole) = {
                let mut room = open.room();
                let whole = room.whole().map_err(Fail::Refused)?;
                self.written(open, &room, &Arrived::default())?;
                (room.parameters(), whole)
            };
            // A node may just not have found it. This is merged into what there is.
            link.put(CONTRACT, parameters, whole).await?;
        }
        let mut room = open.room();
        room.moved_to(*GENERATION);
        self.written(open, &room, &Arrived::default())
    }

    /// Takes in what the node has, and gives it what it lacks, until both have the same.
    async fn even_out(&self, link: &mut N::Link, open: &Open, mut theirs: State, last: &mut Option<Vec<u8>>) -> Result<(), Fail> {
        let owner = open.room().owner();
        let mut settled = false;
        // Our own change can call for another, such as a new secret after somebody came.
        for _ in 0..4 {
            let owed = {
                let mut room = open.room();
                let nick = self.nick();
                let arrived = room.arrive(&theirs, &nick, settled).map_err(Fail::Refused)?;
                let may = !self.outdated() && !*open.left.lock().unwrap();
                if may {
                    room.chores(&nick).map_err(Fail::Refused)?;
                }
                let owed = if may { room.owed(&theirs) } else { None };
                // Before it goes out: what may be out must be known to be.
                self.written(open, &room, &arrived)?;
                owed
            };
            // What the node dropped once it will drop again.
            let Some(owed) = owed.filter(|o| last.as_ref() != Some(o)) else { return Ok(()) };
            match link.update(room::address(&owner, &GENERATION), owed.clone()).await {
                Ok(()) | Err(Fail::Refused(_)) => {}
                Err(Fail::Silent) => return Err(Fail::Silent),
            }
            *last = Some(owed);
            theirs = read(link, &owner, &GENERATION).await?.ok_or(Fail::Refused("the room is gone".into()))?;
            settled = true;
        }
        Ok(())
    }

    fn written(&self, open: &Open, room: &Room, arrived: &Arrived) -> Result<(), Fail> {
        self.keep(open, room, arrived).map_err(|e| Fail::Refused(e.message))
    }

    async fn watch_node(self: Arc<Self>) {
        let mut address = self.address.subscribe();
        loop {
            let work = async {
                match self.connect().await {
                    Ok(link) => {
                        self.set_state(AccountState::Online);
                        self.stay(link).await;
                    }
                    Err(_) => {
                        let place = self.address.borrow().clone();
                        self.set_state(AccountState::Offline(format!("No Freenet node answers at {place}.")));
                    }
                }
                sleep(NODE_AGAIN).await;
            };
            tokio::select! {
                _ = work => {}
                _ = address.changed() => self.set_state(AccountState::Connecting),
            }
        }
    }

    /// Until the connection ends.
    async fn stay(&self, mut link: N::Link) {
        loop {
            self.look_for_newer(&mut link).await;
            tokio::select! {
                Err(Fail::Silent) = link.changed() => return,
                _ = sleep(POINTER_AGAIN) => {}
            }
        }
    }

    async fn look_for_newer(&self, link: &mut N::Link) {
        struct Io<'a, L>(&'a mut L);
        impl<L: Link> PointerIo for Io<'_, L> {
            type Error = Fail;
            async fn get_pointer(&mut self, id: ContractInstanceId) -> Result<PointerFetch, Fail> {
                Ok(match self.0.get(id, false).await {
                    Ok(Some(state)) => PointerFetch::State(state),
                    Ok(None) => PointerFetch::Absent,
                    Err(_) => PointerFetch::Unreachable,
                })
            }
        }
        let mut key = [0; 32];
        let known = *self.newest.lock().unwrap();
        // Ours may be newer than what we heard of before an update.
        let (number, hash) = if known.0 >= OURS { known } else { (OURS, *GENERATION) };
        let (Ok(_), Ok(floor)) = (bs58::decode(N::AUTHOR).onto(&mut key), PointerFloor::at(number, hash)) else { return };
        let Ok(author) = VerifyingKey::from_bytes(&key) else { return };
        let Ok(outcome) = resolve_app_pointer(&mut Io(link), &author, RIVER_APP, floor).await else { return };
        // Without an answer, or with one that says nothing new, we go on with what we know.
        let Some(next) = outcome.next_floor().map(|f| (f.version(), f.code_hash().unwrap_or_default())) else { return };
        if next != known {
            *self.newest.lock().unwrap() = next;
            let _ = self.store.set_fact("newest", &serde_json::to_string(&next).unwrap_or_default());
            self.events.conversations_changed(crate::adapter::ACCOUNT);
            self.events.settings_changed();
        }
    }

    fn set_state(&self, state: AccountState) {
        let mut held = self.state.lock().unwrap();
        if *held != state {
            *held = state;
            drop(held);
            self.events.accounts_changed();
            self.events.settings_changed();
        }
    }
}

impl Open {
    fn new(id: String, room: Room) -> Self {
        Self { id, room: Mutex::new(room), nudge: Notify::new(), kept: watch::Sender::new(()), left: Mutex::new(false) }
    }
}

async fn read(link: &mut impl Link, owner: &VerifyingKey, generation: &Generation) -> Result<Option<State>, Fail> {
    let id = *room::address(owner, generation).id();
    match link.get(id, *generation == *GENERATION).await? {
        // What another person can put there must not be taken for the room.
        Some(bytes) => read_state(owner, &bytes).map(Some).ok_or(Fail::Refused("the room can't be read".into())),
        None => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::node::Live;
    use freenet_migrate::pointer::{PointerRecord, pointer_params};

    /// The record as River's author published it.
    #[test]
    fn our_room_contract_is_the_one_river_signed() {
        let record = "00000016392571fc44bf854a9a809de9b938c2ec17501f4b152de3a916ff51f17e3d1bb9570c477707410e8d057433bb719bb92b\
            ced0c2c41f4419982cf88c0f1786f43e238bddd2fc6d2a40012e508e43d8c5f3b6633097b5cb0d35226a10ae64588209";
        let mut key = [0; 32];
        bs58::decode(Live::AUTHOR).onto(&mut key).unwrap();
        let author = VerifyingKey::from_bytes(&key).unwrap();
        let record = PointerRecord::decode(&hex::decode(record).unwrap()).unwrap();
        record.verify(&pointer_params(&author, RIVER_APP).unwrap(), &author).unwrap();
        assert_eq!((record.version, record.code_hash), (OURS, *GENERATION));
    }
}
