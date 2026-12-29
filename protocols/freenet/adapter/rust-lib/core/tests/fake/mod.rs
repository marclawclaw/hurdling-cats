//! A node that holds rooms as a real one does: River's own rules decide what a change does. And a person at a computer.

use ed25519_dalek::SigningKey;
use freenet_scaffold::ComposableState as _;
use freenet_stdlib::prelude::{ContractInstanceId, ContractKey};
use hurdling_cats_freenet::{
    Events,
    adapter::{ACCOUNT, Adapter},
    interface::{contract::*, *},
    node::{Fail, Link, Node, Result as Answer},
    room::{Act, CONTRACT, GENERATION, Room, address, cbor, id_of, read_invitation},
};
use river_core::{
    ChatRoomStateV1 as State,
    invitation::Invitation,
    room_state::{
        ChatRoomParametersV1 as Params, ChatRoomStateV1Delta as Delta,
        configuration::{AuthorizedConfigurationV1, Configuration},
        member::{AuthorizedMember, Member},
        privacy::RoomDisplayMetadata,
    },
};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicU32, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::sync::watch;

#[derive(Default)]
pub struct World {
    pub rooms: HashMap<ContractInstanceId, (Params, State)>,
    pub other: HashMap<ContractInstanceId, Vec<u8>>,
    pub down: bool,
    /// Says yes to changes, and forgets the messages in them.
    pub drops: bool,
    /// Takes this many changes, and loses the connection before it can say so.
    pub breaks: u32,
    /// Goes down after it was read this many times.
    pub reads: Option<u32>,
    /// How many changes it was given.
    pub updates: u32,
}

#[derive(Clone)]
pub struct Fake {
    world: Arc<Mutex<World>>,
    tick: watch::Sender<()>,
}

/// Signs instead of River's author.
pub const AUTHOR: [u8; 32] = [7; 32];

impl Fake {
    pub fn new() -> Self {
        Self { world: Default::default(), tick: watch::Sender::new(()) }
    }

    pub fn world(&self) -> MutexGuard<'_, World> {
        self.world.lock().unwrap()
    }

    /// Changes the world and lets the connections notice.
    pub fn set(&self, change: impl FnOnce(&mut World)) {
        change(&mut self.world());
        self.tick.send_replace(());
    }
}

impl Node for Fake {
    // bs58 of AUTHOR's public key.
    const AUTHOR: &'static str = "GmaDrppBC7P5ARKV8g3djiwP89vz1jLK23V2GBjuAEGB";
    type Link = FakeLink;

    async fn connect(&self, _: &str) -> Answer<FakeLink> {
        let link = FakeLink { fake: self.clone(), tick: self.tick.subscribe(), follows: None, last: None };
        drop(link.world()?);
        Ok(link)
    }
}

pub struct FakeLink {
    fake: Fake,
    tick: watch::Receiver<()>,
    follows: Option<ContractInstanceId>,
    last: Option<Vec<u8>>,
}

impl FakeLink {
    fn world(&self) -> Answer<MutexGuard<'_, World>> {
        let world = self.fake.world();
        if world.down { Err(Fail::Silent) } else { Ok(world) }
    }

    fn state(&self) -> Answer<Option<Vec<u8>>> {
        let world = self.world()?;
        Ok(self.follows.and_then(|id| world.rooms.get(&id)).map(|r| cbor(&r.1)))
    }
}

impl Link for FakeLink {
    async fn get(&mut self, id: ContractInstanceId, _: bool) -> Answer<Option<Vec<u8>>> {
        let mut world = self.world()?;
        if let Some(reads) = &mut world.reads {
            *reads -= 1;
            world.down = world.reads == Some(0);
        }
        Ok(world.rooms.get(&id).map(|r| cbor(&r.1)).or_else(|| world.other.get(&id).cloned()))
    }

    async fn put(&mut self, code: &'static [u8], parameters: Vec<u8>, state: Vec<u8>) -> Answer<()> {
        assert_eq!(code, CONTRACT);
        let params: Params = ciborium::from_reader(&parameters[..]).unwrap();
        let theirs: State = ciborium::from_reader(&state[..]).unwrap();
        // What the contract itself checks.
        theirs.validate_whole_state(&params, &state).map_err(|e| Fail::Refused(format!("{e:?}")))?;
        let id = *address(&params.owner, &GENERATION).id();
        {
            let mut world = self.world()?;
            let held = world.rooms.entry(id).or_insert_with(|| (params.clone(), theirs.clone()));
            held.1.merge_from(&params, &theirs).map_err(Fail::Refused)?;
        }
        self.fake.tick.send_replace(());
        Ok(())
    }

    async fn subscribe(&mut self, id: ContractInstanceId) -> Answer<()> {
        if !self.world()?.rooms.contains_key(&id) {
            return Err(Fail::Refused("not subscribed".into()));
        }
        self.follows = Some(id);
        self.last = self.state()?;
        Ok(())
    }

    async fn update(&mut self, key: ContractKey, delta: Vec<u8>) -> Answer<()> {
        let mut delta: Delta = ciborium::from_reader(&delta[..]).unwrap();
        let breaks = {
            let mut world = self.world()?;
            world.updates += 1;
            if world.drops {
                delta.recent_messages = None;
            }
            let (params, state) = world.rooms.get_mut(key.id()).ok_or(Fail::Refused("missing contract".into()))?;
            let before = state.clone();
            state.apply_delta(&before, params, &Some(delta)).map_err(Fail::Refused)?;
            let breaks = world.breaks > 0;
            world.breaks = world.breaks.saturating_sub(1);
            breaks
        };
        self.fake.tick.send_replace(());
        if breaks { Err(Fail::Silent) } else { Ok(()) }
    }

    async fn changed(&mut self) -> Answer<Option<Vec<u8>>> {
        loop {
            self.tick.changed().await.map_err(|_| Fail::Silent)?;
            let now = self.state()?;
            if now != self.last {
                self.last = now.clone();
                return Ok(now);
            }
        }
    }
}

/// A public room, whose owner isn't there.
pub struct Public {
    owner: SigningKey,
    pub id: String,
}

impl Public {
    pub fn new(node: &Fake) -> Self {
        let owner = SigningKey::from_bytes(&rand::random());
        let params = Params { owner: owner.verifying_key() };
        let configuration = Configuration {
            owner_member_id: params.owner_id(),
            display: RoomDisplayMetadata::public("Square".into(), None),
            ..Default::default()
        };
        let state = State { configuration: AuthorizedConfigurationV1::new(configuration, &owner), ..Default::default() };
        let id = id_of(&params.owner);
        node.set(|w| drop(w.rooms.insert(place(&id, &GENERATION), (params, state))));
        Self { owner, id }
    }

    pub fn link(&self) -> String {
        let (room, theirs) = (self.owner.verifying_key(), SigningKey::from_bytes(&rand::random()));
        let member = Member { owner_member_id: room.into(), invited_by: room.into(), member_vk: theirs.verifying_key() };
        let invitee = AuthorizedMember::new(member, &self.owner);
        Invitation { room, invitee_signing_key: theirs, invitee, room_secrets: vec![] }.to_encoded_string().unwrap()
    }
}

/// Somebody comes in and makes noise. With 100 messages, everything said and everybody who came before drops out.
pub fn noise(node: &Fake, square: &Public, generation: &[u8; 32], messages: usize) {
    let place = place(&square.id, generation);
    node.set(|w| {
        let (params, state) = w.rooms.get_mut(&place).unwrap();
        let mut noise = Room::accept(read_invitation(&square.link()).unwrap(), state.clone(), *GENERATION, "Noise").unwrap();
        for n in 0..messages {
            noise.act(Act::Join, "Noise").unwrap();
            noise.act(Act::Say { text: format!("noise {n}"), reply: None }, "Noise").unwrap();
        }
        let owed: Delta = ciborium::from_reader(&noise.owed(state).unwrap()[..]).unwrap();
        state.apply_delta(&state.clone(), params, &Some(owed)).unwrap();
    });
}

/// The room's address under some room contract.
pub fn place(id: &str, generation: &[u8; 32]) -> ContractInstanceId {
    let mut key = [0; 32];
    bs58::decode(id).onto(&mut key).unwrap();
    *address(&ed25519_dalek::VerifyingKey::from_bytes(&key).unwrap(), generation).id()
}

#[derive(Default)]
struct Heard(Mutex<Vec<String>>);

impl Events for Heard {
    fn accounts_changed(&self) {
        self.0.lock().unwrap().push("accounts".into());
    }
    fn conversations_changed(&self, _: &str) {
        self.0.lock().unwrap().push("conversations".into());
    }
    fn changed(&self, _: &str, conversation: &str) {
        self.0.lock().unwrap().push(conversation.into());
    }
    fn settings_changed(&self) {
        self.0.lock().unwrap().push("settings".into());
    }
}

pub struct Person<N: Node + Clone> {
    adapter: Option<Adapter<N>>,
    pub dir: PathBuf,
    node: N,
    heard: Arc<Heard>,
}

impl<N: Node + Clone> std::ops::Deref for Person<N> {
    type Target = Adapter<N>;
    fn deref(&self) -> &Adapter<N> {
        self.adapter.as_ref().expect("the adapter is running")
    }
}

pub fn wait_for<T>(what: &str, mut look: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(t) = look() {
            return t;
        }
        assert!(start.elapsed() < Duration::from_secs(30), "still waiting: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

impl<N: Node + Clone> Person<N> {
    pub fn new(node: &N, nickname: &str) -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!("hc-freenet-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&dir).unwrap();
        // Chosen here, so that no test ever asks this computer's keyring.
        std::fs::write(dir.join("key"), [9; 32]).unwrap();
        std::fs::write(dir.join("key.json"), r#"{"id":"test","key_in":"file"}"#).unwrap();
        let mut person = Self { adapter: None, dir, node: node.clone(), heard: Default::default() };
        person.start();
        person.set_nickname(nickname).unwrap();
        person
    }

    pub fn start(&mut self) {
        let adapter = Adapter::open(&self.dir, self.heard.clone(), self.node.clone()).unwrap();
        wait_for("the files to open", || adapter.settings().open.then_some(()));
        self.adapter = Some(adapter);
    }

    pub fn stop(&mut self) {
        self.adapter = None;
    }

    pub fn online(&self) {
        wait_for("the node", || (self.accounts().unwrap()[0].state == AccountState::Online).then_some(()));
    }

    pub fn room(&self, id: &str) -> Conversation {
        self.conversations(ACCOUNT).unwrap().into_iter().find(|c| c.id == id).expect("the room is listed")
    }

    pub fn joined(&self, id: &str) {
        wait_for("being able to write", || (self.room(id).state == ConversationState::Joined).then_some(()));
    }

    pub fn messages(&self, id: &str) -> Vec<Message> {
        let window = Provider::window(&**self, ACCOUNT, id, None, 200).unwrap();
        check::window(&window).unwrap();
        window.messages
    }

    /// What can be read, without who came.
    pub fn texts(&self, id: &str) -> Vec<String> {
        self.messages(id).iter().filter_map(text).collect()
    }

    pub fn say(&self, id: &str, text: &str) -> String {
        self.answer(id, text, None)
    }

    pub fn answer(&self, id: &str, text: &str, to: Option<&str>) -> String {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let request = format!("r{}", COUNT.fetch_add(1, Ordering::Relaxed));
        self.act(ACCOUNT, id, Action::Send { text: text.into(), reply_to: to.map(Into::into), request }).unwrap().unwrap()
    }

    pub fn message(&self, id: &str, key: &str) -> Message {
        self.messages(id).into_iter().find(|m| m.key == key).expect("the message is there")
    }

    /// Waits until a text can be read, and answers its message.
    pub fn sees(&self, id: &str, wanted: &str) -> Message {
        wait_for(&format!("{wanted:?}"), || self.messages(id).into_iter().find(|m| text(m).as_deref() == Some(wanted)))
    }

    pub fn sent(&self, id: &str, key: &str, wanted: Sent) {
        wait_for(&format!("{key} to be {wanted:?}"), || (self.message(id, key).sent == Some(wanted.clone())).then_some(()));
    }

    pub fn link(&self, id: &str) -> String {
        self.invite_link(ACCOUNT, id).unwrap().link
    }

    pub fn join(&self, link: &str) -> Result<String> {
        self.open_chat(ACCOUNT, link)
    }

    pub fn told(&self) -> Vec<String> {
        std::mem::take(&mut self.heard.0.lock().unwrap())
    }
}

pub fn text(m: &Message) -> Option<String> {
    match &m.body {
        Body::Text { plain, .. } => Some(plain.clone()),
        _ => None,
    }
}

impl<N: Node + Clone> Drop for Person<N> {
    fn drop(&mut self) {
        self.adapter = None;
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
