//! The adapter over a stand-in for Signal's servers, and the real stores. Messages arrive as the protobufs
//! Signal's apps send.

use base64::{Engine as _, prelude::BASE64_STANDARD as BASE64};
use futures_util::{StreamExt as _, io::Cursor};
use hurdling_cats_signal::{
    Events,
    adapter::Adapter,
    chats::now_ms,
    history::History,
    interface::{Reaction as Reaction_, conformance, contract::*, *},
    network::{Arriving, Line, Live, Network, Offer, Trouble},
    translate::{Timer, chat_id},
};
use libsignal_account_keys::BackupKey;
use libsignal_message_backup::{export, key::MessageBackupKey, proto::backup as old};
use presage::{
    libsignal_service::{
        content::{ContentBody, Metadata, sync_message},
        groups_v2::Role,
        prelude::{AttachmentIdentifier, Content, ProfileKey, Uuid},
        protocol::{Aci, ServiceId},
    },
    model::{
        contacts::Contact,
        groups::{Group, Member},
        messages::Received,
    },
    proto::{
        AddressableMessage, AttachmentPointer, BodyRange, ConversationIdentifier, DataMessage, EditMessage, GroupContextV2, ReceiptMessage,
        SyncMessage, addressable_message,
        body_range::AssociatedValue,
        conversation_identifier,
        data_message::{AdminDelete, Delete, Quote, Reaction},
    },
    store::{ContentsStore as _, StateStore as _, Thread},
};
use presage_store_sqlite::{OnNewIdentity, SqliteConnectOptions, SqliteStore};
use protobuf::{Message as _, MessageField};
use std::{
    collections::{HashMap, VecDeque},
    fs,
    path::{Path, PathBuf},
    result::Result,
    sync::{
        Arc, Mutex, Once,
        atomic::{AtomicU64, Ordering::SeqCst},
    },
    thread::sleep,
    time::{Duration, Instant},
};
use tokio::sync::{mpsc, oneshot};

const ME: Uuid = Uuid::from_u128(0xaaaa);
const BOB: Uuid = Uuid::from_u128(0xbbbb);
const EVE: Uuid = Uuid::from_u128(0xeeee);
const GROUP: [u8; 32] = [7; 32];
const LEFT: [u8; 32] = [8; 32];
/// Of the archive that the phone makes of its chats.
const ARCHIVE: [u8; 32] = *b"the key of the archive of chats!";
const URL: &str = "sgnl://linkdevice?uuid=AAAAAAAAAAAAAAAAAAAAAA&pub_key=BTestTestTestTestTestTestTestTestTestTestTest";

fn sid(person: Uuid) -> ServiceId {
    Aci::from(person).into()
}

fn id(person: Uuid) -> String {
    sid(person).service_id_string()
}

fn group() -> String {
    chat_id(&Thread::Group(GROUP))
}

#[derive(Default)]
struct Server {
    /// How the next links end, once each. Then they succeed.
    links: Mutex<VecDeque<Trouble>>,
    /// Links wait for ever, as if nobody scanned.
    nobody_scans: Mutex<bool>,
    sent: Mutex<Vec<(Thread, ContentBody, u64)>>,
    timed: Mutex<Vec<Option<u32>>>,
    arriving: Mutex<Option<mpsc::UnboundedSender<Received>>>,
    refuse_sending: Mutex<Option<Trouble>>,
    refuse_receiving: Mutex<Option<Trouble>>,
    unlinked: AtomicU64,
    /// What the phone's list of contacts says, and whether the phone is off.
    timers: Mutex<Vec<Timer>>,
    phone_off: Mutex<bool>,
    /// Receipts arrive before the answer to sending.
    fast_receipts: Mutex<bool>,
    /// What was uploaded, by name, or can be fetched, and how often that was done.
    files: Mutex<HashMap<String, Vec<u8>>>,
    fetched: AtomicU64,
    /// Files wait until this is false.
    slow_files: Mutex<bool>,
    refuse_uploading: Mutex<Option<Trouble>>,
    /// Connecting has presage write to its store while messages arrive, as it does with new keys.
    writes_keys: Mutex<bool>,
    /// The person chose to send the chats to new devices, and what the phone does about it, one after the other.
    sends_history: Mutex<bool>,
    history: Mutex<VecDeque<Result<Offer, Trouble>>>,
}

impl Server {
    fn arrive(&self, from: Uuid, ts: u64, body: impl Into<ContentBody>) {
        self.arriving.lock().unwrap().as_ref().unwrap().send(Received::Content(content(from, ts, body).into())).unwrap();
    }

    /// Puts a picture where it can be fetched.
    fn photo(&self, name: &str, file: &[u8]) -> AttachmentPointer {
        self.files.lock().unwrap().insert(name.into(), file.into());
        AttachmentPointer {
            content_type: Some("image/jpeg".into()),
            file_name: Some(name.into()),
            size: Some(file.len() as u32),
            width: Some(4),
            height: Some(3),
            ..at(name)
        }
    }
}

struct Fake(Arc<Server>);

#[derive(Clone)]
struct FakeLine(Arc<Server>, SqliteStore);

impl Network for Fake {
    type Line = FakeLine;

    async fn link(&self, mut store: SqliteStore, device: String, url: oneshot::Sender<String>) -> Result<FakeLine, Trouble> {
        url.send(URL.into()).unwrap();
        if *self.0.nobody_scans.lock().unwrap() {
            std::future::pending::<()>().await;
        }
        if let Some(trouble) = self.0.links.lock().unwrap().pop_front() {
            return Err(trouble);
        }
        let account = serde_json::json!({
            "signal_servers": "Production", "device_name": device, "phone_number": phone("+41791234567"), "uuid": ME, "password": "secret-password",
            "device_id": 2, "registration_id": 1, "profile_key": "BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=",
        }).to_string();
        store.save_registration_data(&serde_json::from_str(&account).unwrap()).await.unwrap();
        store.save_settings(&Default::default()).await.unwrap();
        store.save_contact(&contact(BOB, "Bob Tabby", Some("+41797654321"))).await.unwrap();
        // What presage gives for someone without a name.
        store.save_contact(&contact(EVE, "+41790000000", Some("+41790000000"))).await.unwrap();
        store.save_group(GROUP, a_group("Kittens", &[ME, BOB, EVE])).await.unwrap();
        store.save_group(LEFT, a_group("Dogs", &[BOB])).await.unwrap();
        Ok(FakeLine(self.0.clone(), store))
    }

    async fn open(&self, store: SqliteStore) -> Result<FakeLine, Trouble> {
        Ok(FakeLine(self.0.clone(), store))
    }
}

impl Line for FakeLine {
    async fn receive(&self) -> Result<Arriving, Trouble> {
        if let Some(trouble) = self.0.refuse_receiving.lock().unwrap().clone() {
            return Err(trouble);
        }
        let (tx, mut rx) = mpsc::unbounded_channel();
        tx.send(Received::QueueEmpty).unwrap();
        *self.0.arriving.lock().unwrap() = Some(tx);
        let store = self.1.clone();
        let mut keys = store.clone();
        let writes_keys = *self.0.writes_keys.lock().unwrap();
        // Goes on only while someone waits for the next message, and has the store locked much of the time.
        let writing = async move {
            if !writes_keys {
                std::future::pending::<()>().await;
            }
            loop {
                keys.save_contact(&contact(EVE, "+41790000000", None)).await.unwrap();
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        };
        // presage stores a message before it hands it on.
        let arriving = futures_util::stream::poll_fn(move |cx| rx.poll_recv(cx)).then(move |r| {
            let store = store.clone();
            async move {
                if let Received::Content(c) = &r {
                    store.save_message(&Thread::try_from(&**c).unwrap(), (**c).clone()).await.unwrap();
                }
                r
            }
        });
        Ok(Box::pin(arriving.take_until(Box::pin(writing))))
    }

    async fn send(&self, to: &Thread, body: ContentBody, timestamp: u64) -> Result<(), Trouble> {
        if let Some(trouble) = self.0.refuse_sending.lock().unwrap().clone() {
            return Err(trouble);
        }
        if let ContentBody::SynchronizeMessage(s) = &body
            && let Some(sync_message::Content::Request(r)) = &s.content
        {
            assert_eq!((to, r.r#type()), (&Thread::Contact(sid(ME)), sync_message::request::Type::Contacts));
            if !*self.0.phone_off.lock().unwrap() {
                let list = sync_message::Contacts { blob: Some(AttachmentPointer::default()), complete: Some(true) };
                self.0.arrive(ME, timestamp, sync(sync_message::Content::Contacts(list)));
            }
            return Ok(());
        }
        // What presage adds from its store.
        let timer = self.1.expire_timer(to).await.unwrap();
        self.0.timed.lock().unwrap().push(timer.map(|t| t.0));
        self.0.sent.lock().unwrap().push((to.clone(), body, timestamp));
        if *self.0.fast_receipts.lock().unwrap() {
            self.0.arrive(BOB, timestamp + 1, ReceiptMessage { r#type: Some(0), timestamp: vec![timestamp] });
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        Ok(())
    }

    async fn find(&self, username: &str) -> Result<Option<ServiceId>, Trouble> {
        Ok((username == "eve.01").then(|| sid(EVE)))
    }

    async fn name(&self, person: Uuid, _: ProfileKey) -> Result<Option<String>, Trouble> {
        Ok((person == ME).then(|| "Marmalade".into()))
    }

    async fn timers(&self, _: &AttachmentPointer) -> Result<Vec<Timer>, Trouble> {
        Ok(self.0.timers.lock().unwrap().clone())
    }

    async fn fetch(&self, picture: &AttachmentPointer) -> Result<Vec<u8>, Trouble> {
        self.0.fetched.fetch_add(1, SeqCst);
        while *self.0.slow_files.lock().unwrap() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let Some(AttachmentIdentifier::CdnKey(name)) = &picture.attachment_identifier else { panic!("{picture:?}") };
        self.0.files.lock().unwrap().get(name).cloned().ok_or(Trouble::Other("the picture is no longer there.".into()))
    }

    fn history_key(&self) -> Option<[u8; 32]> {
        self.0.sends_history.lock().unwrap().then_some(ARCHIVE)
    }

    async fn history(&self) -> Result<Offer, Trouble> {
        tokio::time::sleep(Duration::from_millis(5)).await;
        self.0.history.lock().unwrap().pop_front().unwrap_or(Ok(Offer::Later))
    }

    async fn upload(&self, described: &AttachmentPointer, file: Vec<u8>) -> Result<AttachmentPointer, Trouble> {
        while *self.0.slow_files.lock().unwrap() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        if let Some(trouble) = self.0.refuse_uploading.lock().unwrap().clone() {
            return Err(trouble);
        }
        let name = format!("upload {}", self.0.files.lock().unwrap().len());
        self.0.files.lock().unwrap().insert(name.clone(), file);
        let AttachmentPointer { attachment_identifier, key, digest, .. } = at(&name);
        Ok(AttachmentPointer { attachment_identifier, key, digest, ..described.clone() })
    }

    async fn unlink(&self) -> Result<(), Trouble> {
        self.0.unlinked.fetch_add(1, SeqCst);
        self.0.refuse_sending.lock().unwrap().clone().map_or(Ok(()), Err)
    }
}

/// Where a file is, and its key, which holds its name.
fn at(name: &str) -> AttachmentPointer {
    let mut key = format!("the key of {name}").into_bytes();
    key.resize(64, 0);
    AttachmentPointer {
        attachment_identifier: Some(AttachmentIdentifier::CdnKey(name.into())),
        key: Some(key),
        digest: Some(vec![1; 32]),
        ..Default::default()
    }
}

fn phone(number: &str) -> serde_json::Value {
    serde_json::to_value(number.parse::<presage::libsignal_service::prelude::phonenumber::PhoneNumber>().unwrap()).unwrap()
}

fn contact(uuid: Uuid, name: &str, number: Option<&str>) -> Contact {
    Contact {
        uuid,
        phone_number: number.map(|n| n.parse().unwrap()),
        name: name.into(),
        verified: Default::default(),
        profile_key: vec![],
        expire_timer: 0,
        expire_timer_version: 1,
        inbox_position: 0,
        avatar: None,
    }
}

fn a_group(title: &str, members: &[Uuid]) -> Group {
    Group {
        title: title.into(),
        avatar: String::new(),
        disappearing_messages_timer: None,
        access_control: None,
        revision: 3,
        members: members
            .iter()
            .map(|&m| Member {
                aci: m.into(),
                role: if m == BOB { Role::Administrator } else { Role::Default },
                profile_key: ProfileKey::create([1; 32]),
                joined_at_revision: 0,
                label: None,
                label_emoji: None,
            })
            .collect(),
        pending_members: vec![],
        requesting_members: vec![],
        invite_link_password: vec![],
        description: None,
    }
}

struct Silent;
impl Events for Silent {
    fn accounts_changed(&self) {}
    fn conversations_changed(&self, _: &str) {}
    fn changed(&self, _: &str, _: &str) {}
    fn settings_changed(&self) {}
}

struct Dir(PathBuf);

impl Dir {
    fn new() -> Self {
        static ONCE: Once = Once::new();
        // Not into the keyring of whoever runs this, unless it is one made for tests.
        ONCE.call_once(|| {
            if std::env::var_os("KEYRING").is_none() {
                unsafe { std::env::set_var("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent") }
            }
        });
        static N: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!("signal-test-{}-{}", std::process::id(), N.fetch_add(1, SeqCst)));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn files(&self) -> Vec<PathBuf> {
        fn all(dir: &Path, out: &mut Vec<PathBuf>) {
            for e in fs::read_dir(dir).unwrap().flatten() {
                if e.path().is_dir() { all(&e.path(), out) } else { out.push(e.path()) }
            }
        }
        let mut out = vec![];
        all(&self.0, &mut out);
        out
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct World {
    adapter: Option<Adapter>,
    server: Arc<Server>,
    dir: Dir,
}

impl World {
    fn new() -> Self {
        let (dir, server) = (Dir::new(), Arc::new(Server::default()));
        let mut w = Self { adapter: None, server, dir };
        w.start();
        w
    }

    fn start(&mut self) {
        self.adapter = None;
        self.adapter = Some(Adapter::open(&self.dir.0, Arc::new(Silent), Fake(self.server.clone())).unwrap());
    }

    fn linked() -> Self {
        let w = Self::new();
        w.link();
        w
    }

    fn link(&self) {
        self.a().link_device(" Hurdling Cats ").unwrap();
        until("linked", || self.online() && (*self.server.phone_off.lock().unwrap() || !self.a().settings().account.unwrap().waiting));
    }

    /// Linked with a phone that is to send its chats. Anything it says about that is still to come.
    fn expecting() -> Self {
        let w = Self::new();
        *w.server.sends_history.lock().unwrap() = true;
        w.link();
        assert_eq!(w.history(), History::Coming);
        w
    }

    fn phone_says(&self, offer: Result<Offer, Trouble>) {
        self.server.history.lock().unwrap().push_back(offer);
    }

    fn phone_sends(&self, frames: Vec<old::Frame>) {
        self.phone_says(Ok(Offer::Here(archive(ARCHIVE, frames))));
    }

    fn history(&self) -> History {
        self.a().settings().account.unwrap().history.unwrap()
    }

    fn here(&self) {
        until("the phone's chats", || self.history() != History::Coming);
        assert_eq!(self.history(), History::Here);
    }

    fn online(&self) -> bool {
        self.a().accounts().unwrap().iter().any(|a| a.state == AccountState::Online) && self.a().settings().busy.is_none()
    }

    fn a(&self) -> &Adapter {
        self.adapter.as_ref().unwrap()
    }

    fn arrive(&self, from: Uuid, ts: u64, body: impl Into<ContentBody>) {
        self.server.arrive(from, ts, body);
    }

    fn window(&self, chat: &str) -> Vec<Message> {
        self.a().window(&id(ME), chat, None, 50).map(|w| w.messages).unwrap_or_default()
    }

    fn run(&self) -> String {
        conformance::run_of(self.a(), &id(ME))
    }

    fn act(&self, chat: &str, action: Action) -> Option<String> {
        self.a().act(&id(ME), chat, action).unwrap()
    }

    fn say(&self, chat: &str, text: &str) -> String {
        self.act(
            chat,
            Action::Send { text: text.into(), reply_to: None, request: format!("{text}{}", now_ms()), run: self.run(), image: None },
        )
        .unwrap()
    }

    fn send_photo(&self, chat: &str, text: &str, file: &[u8]) -> String {
        self.act(chat, photo(self, text, file)).unwrap()
    }

    fn image(&self, chat: &str, key: &str) -> hurdling_cats_signal::interface::contract::Result<Vec<u8>> {
        self.a().image(&id(ME), chat, key).map(|file| BASE64.decode(file).unwrap())
    }

    /// The newest message with a picture.
    fn newest_photo(&self, chat: &str) -> String {
        let shown = |m: &Message| matches!(m.body, Body::Media { image: Some(_), .. });
        until("a picture", || self.window(chat).iter().any(shown));
        self.window(chat).into_iter().rfind(shown).unwrap().key
    }

    /// Puts a message from Bob into presage's store, as if the adapter had stopped before it took it. Answers how many
    /// were there. `None` where the key is in a keyring.
    fn leave_behind(&self, ts: u64, m: DataMessage) -> Option<usize> {
        let account = self.dir.files().into_iter().find(|f| f.ends_with("signal.db")).unwrap();
        let secret = fs::read(account.with_file_name("key")).ok()?;
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
            let options = SqliteConnectOptions::new().filename(&account).pragma("key", format!("\"x'{}'\"", hex(&secret)));
            let store = SqliteStore::open_with_options(options, OnNewIdentity::Trust).await.unwrap();
            let bobs = Thread::Contact(sid(BOB));
            let before = store.messages(&bobs, ..).await.unwrap().count();
            store.save_message(&bobs, content(BOB, ts, m)).await.unwrap();
            presage::store::Store::close(&store).await.unwrap();
            Some(before)
        })
    }

    /// Opens the account's file of chats. `None` where its key is in a keyring.
    fn chats(&self) -> Option<rusqlite::Connection> {
        let secret = self.dir.files().into_iter().find(|f| f.ends_with("key")).map(|f| fs::read(f).unwrap())?;
        let db = rusqlite::Connection::open(self.dir.files().into_iter().find(|f| f.ends_with("chats.db")).unwrap()).unwrap();
        db.pragma_update(None, "key", format!("x'{}'", hex(&secret))).unwrap();
        db.busy_timeout(Duration::from_secs(5)).unwrap();
        Some(db)
    }

    /// Whether these bytes are anywhere in the chats.
    fn keeps(&self, bytes: &[u8]) -> bool {
        let Some(db) = self.chats() else { return false };
        let columns: Vec<(String, String)> = db
            .prepare("SELECT t.name, c.name FROM sqlite_master t, pragma_table_info(t.name) c WHERE t.type = 'table'")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        columns.iter().any(|(table, column)| {
            let sql = format!("SELECT EXISTS (SELECT 1 FROM {table} WHERE instr(CAST({column} AS BLOB), ?))");
            db.query_row(&sql, [bytes], |r| r.get(0)).unwrap()
        })
    }

    fn message(&self, chat: &str, key: &str) -> Message {
        self.window(chat).into_iter().find(|m| m.key == key).unwrap_or_else(|| panic!("no {key}"))
    }

    fn texts(&self, chat: &str) -> Vec<String> {
        self.window(chat)
            .iter()
            .map(|m| match &m.body {
                Body::Text { plain, .. } => plain.clone(),
                Body::Media { kind, name, .. } => format!("<{kind} {name}>"),
                other => format!("{other:?}"),
            })
            .collect()
    }

    fn conversation(&self, chat: &str) -> Conversation {
        self.a().conversations(&id(ME)).unwrap().into_iter().find(|c| c.id == chat).unwrap()
    }

    fn sent(&self) -> Vec<(Thread, ContentBody, u64)> {
        self.server.sent.lock().unwrap().clone()
    }

    fn reads(&self, chat: &str, texts: &[&str]) {
        until(&format!("{texts:?}, but {:?}", self.texts(chat)), || self.texts(chat) == texts);
    }
}

fn content(from: Uuid, ts: u64, body: impl Into<ContentBody>) -> Content {
    let at = (std::time::UNIX_EPOCH + std::time::Duration::from_millis(ts)).into();
    Content {
        metadata: Metadata {
            sender: sid(from),
            destination: sid(ME),
            sender_device: 1u32.try_into().unwrap(),
            pni_verified: None,
            client_timestamp: at,
            server_timestamp: at,
            needs_receipt: false,
            unidentified_sender: false,
            was_plaintext: false,
            server_guid: None,
        },
        body: body.into(),
    }
}

fn until(what: &str, done: impl Fn() -> bool) {
    let began = Instant::now();
    while !done() {
        assert!(began.elapsed() < Duration::from_secs(15), "never: {what}");
        sleep(Duration::from_millis(10));
    }
}

fn text(body: &str) -> DataMessage {
    DataMessage { body: Some(body.into()), ..Default::default() }
}

fn photo(w: &World, text: &str, file: &[u8]) -> Action {
    static N: AtomicU64 = AtomicU64::new(0);
    Action::Send {
        text: text.into(),
        reply_to: None,
        request: format!("photo {}", N.fetch_add(1, SeqCst)),
        run: w.run(),
        image: Some(NewImage { name: "cat.png".into(), mime: "image/png".into(), width: 4, height: 3, data: BASE64.encode(file) }),
    }
}

fn in_group(m: DataMessage) -> DataMessage {
    DataMessage { group_v2: Some(GroupContextV2 { master_key: Some(GROUP.to_vec()), revision: Some(3), group_change: None }), ..m }
}

fn sync(content: sync_message::Content) -> SyncMessage {
    SyncMessage { content: Some(content), ..Default::default() }
}

fn aci(person: Uuid) -> Option<Vec<u8>> {
    Some(person.as_bytes().to_vec())
}

#[test]
fn linking_shows_a_code_and_a_new_one_when_it_expires() {
    let w = World::new();
    assert!(w.a().accounts().unwrap().is_empty());
    assert_eq!(w.a().link_device(" ").unwrap_err().code, Code::Invalid);
    w.server.links.lock().unwrap().push_back(Trouble::Expired);
    w.link();
    let s = w.a().settings();
    let account = s.account.unwrap();
    assert!((&*account.phone, account.device.as_deref(), account.open) == ("+41791234567", Some("Hurdling Cats"), true));
    assert!(s.link.is_none() && s.error.is_none());
    assert_eq!(account.read_receipts, Some(true));
    until("own name", || w.a().accounts().unwrap()[0].name.as_deref() == Some("Marmalade"));
    assert_eq!(w.a().link_device("x").unwrap_err().code, Code::NotPossible);
}

#[test]
fn linking_can_be_cancelled_or_refused_and_leaves_nothing() {
    let w = World::new();
    *w.server.nobody_scans.lock().unwrap() = true;
    w.a().link_device("cat").unwrap();
    until("a code", || w.a().settings().link.as_deref() == Some(URL));
    w.a().cancel_link();
    until("cancelled", || w.a().settings().busy.is_none());
    assert!(w.a().settings().error.unwrap().starts_with("Cancelled."));
    *w.server.nobody_scans.lock().unwrap() = false;
    w.server.links.lock().unwrap().push_back(Trouble::Other("Signal allows 5 linked devices.".into()));
    w.a().link_device("cat").unwrap();
    until("refused", || w.a().settings().error.is_some_and(|e| e.contains("5 linked")));
    assert!(w.a().settings().account.is_none() && w.dir.files().is_empty());
}

#[test]
fn conformance() {
    let w = World::linked();
    let now = now_ms();
    for n in 0..20 {
        w.arrive(BOB, now - 5000 + n, text(&format!("hello {n}")));
        w.arrive(EVE, now - 5000 + n, in_group(text(&format!("kitten {n}"))));
    }
    w.arrive(BOB, now - 4000, DataMessage { attachments: vec![w.server.photo("cat.jpg", b"cat")], ..text("look") });
    until("all there", || w.window(&id(BOB)).len() == 22 && w.window(&group()).len() == 20);
    conformance::reading(w.a()).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    for chat in [id(BOB), group()] {
        conformance::sending(w.a(), &id(ME), &chat).unwrap_or_else(|e| panic!("{chat}: {}", e.join("\n")));
    }
    conformance::reading(w.a()).unwrap_or_else(|e| panic!("{}", e.join("\n")));
}

#[test]
fn the_list_and_its_names() {
    let w = World::linked();
    let list = w.a().conversations(&id(ME)).unwrap();
    // Contacts we never wrote with, and groups we had left before, are not chats.
    assert_eq!(list.iter().map(|c| &*c.name).collect::<Vec<_>>(), ["Kittens"]);
    assert_eq!((list[0].kind, &list[0].peer), (Kind::Group, &None));
    assert!(!list[0].id.contains(&hex(&GROUP)));
    let members = w.a().members(&id(ME), &group()).unwrap();
    let eve = members.iter().find(|m| m.address == "+41790000000").unwrap();
    assert_eq!(eve.name, None);

    let a = |address: &str| w.a().open_chat(&id(ME), address);
    assert_eq!(a("+41 79 765 43 21").unwrap(), id(BOB));
    // Strangers can take the name of a contact.
    assert_eq!(a("Bob Tabby").unwrap_err().code, Code::Invalid);
    assert_eq!(a("eve.01").unwrap(), id(EVE));
    assert_eq!(a("dog.01").unwrap_err().code, Code::NotFound);
    assert_eq!(a("+41790001111").unwrap_err().code, Code::NotFound);
    assert_eq!(a("???").unwrap_err().code, Code::Invalid);
    let eve = w.conversation(&id(EVE));
    assert_eq!((&*eve.name, eve.peer.as_deref(), eve.kind), ("", Some("+41790000000"), Kind::Direct));
    assert_eq!(a("+41791234567").unwrap(), id(ME));
    assert_eq!(w.conversation(&id(ME)).name, "Note to Self");
    assert_eq!(w.a().leave(&id(ME), &group()).unwrap_err().code, Code::NotPossible);
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn what_others_send() {
    let w = World::linked();
    let (g, t) = (group(), now_ms() - 60_000);
    w.arrive(
        EVE,
        t,
        in_group(DataMessage {
            body: Some("🐈 \u{fffc} look".into()),
            body_ranges: vec![BodyRange {
                start: Some(3),
                length: Some(1),
                associated_value: Some(AssociatedValue::MentionAciBinary(ME.as_bytes().to_vec())),
            }],
            attachments: vec![AttachmentPointer {
                content_type: Some("image/png".into()),
                file_name: Some("cat.png".into()),
                ..Default::default()
            }],
            ..Default::default()
        }),
    );
    until("own name", || w.a().accounts().unwrap()[0].name.is_some());
    until("two rows", || w.window(&g).len() == 2);
    let texts = w.texts(&g);
    assert!(texts[0] == format!("🐈 @{} look", id(ME)) || texts[0] == "🐈 @Marmalade look", "{texts:?}");
    assert_eq!(texts[1], "<image cat.png>");
    assert!(w.window(&g)[1].can.is_empty());
    let c = w.conversation(&g);
    assert_eq!((c.unread, c.mentions), (1, 1));

    let on_first = |emoji: &str, remove| {
        in_group(DataMessage {
            reaction: Some(Reaction {
                emoji: Some(emoji.into()),
                remove: Some(remove),
                target_author_aci_binary: aci(EVE),
                target_sent_timestamp: Some(t),
                ..Default::default()
            }),
            ..Default::default()
        })
    };
    w.arrive(BOB, t + 1, on_first("😻", false));
    w.arrive(BOB, t + 2, on_first("🙀", false));
    until("one reaction a person", || w.window(&g)[0].reactions == [Reaction_ { emoji: "🙀".into(), count: 1, mine: false }]);
    w.arrive(BOB, t + 3, on_first("🙀", true));
    until("taken back", || w.window(&g)[0].reactions.is_empty());

    // An edit, and an answer that names the message by the edit.
    w.arrive(EVE, t + 4, EditMessage { target_sent_timestamp: Some(t), data_message: Some(in_group(text("edited"))) });
    until("edited", || w.window(&g)[0].edited && w.texts(&g)[0] == "edited");
    w.arrive(BOB, t + 5, EditMessage { target_sent_timestamp: Some(t), data_message: Some(in_group(text("not mine to edit"))) });
    w.arrive(
        BOB,
        t + 6,
        in_group(DataMessage {
            quote: Some(Quote { id: Some(t + 4), author_aci_binary: aci(EVE), text: Some("as I say".into()), ..Default::default() }),
            ..text("answer")
        }),
    );
    until("answer", || w.window(&g).len() == 3);
    let m = w.window(&g);
    assert_eq!(w.texts(&g)[0], "edited");
    let q = m[2].reply_to.as_ref().unwrap();
    assert_eq!((q.key.as_ref(), q.sender.as_deref(), q.preview.as_deref()), (Some(&m[0].key), Some("+41790000000"), Some("edited")));

    // Only its author can take a message back, or an admin, which Bob is and Eve is not.
    let delete = |ts| in_group(DataMessage { delete: Some(Delete { target_sent_timestamp: Some(ts) }), ..Default::default() });
    let admin = |who, ts| {
        in_group(DataMessage {
            admin_delete: Some(AdminDelete { target_author_aci_binary: aci(who), target_sent_timestamp: Some(ts) }),
            ..Default::default()
        })
    };
    w.arrive(EVE, t + 7, delete(t + 6));
    w.arrive(EVE, t + 8, admin(BOB, t + 6));
    w.arrive(BOB, t + 9, admin(EVE, t));
    until("deleted, with its picture", || w.window(&g).len() == 2 && w.window(&g)[0].body == Body::Deleted);
    assert_eq!(w.texts(&g)[1], "answer");
    w.arrive(BOB, t + 10, delete(t + 6));
    until("both deleted", || w.window(&g).iter().all(|m| m.body == Body::Deleted));

    // Never what can be seen once, not even its name.
    w.arrive(
        BOB,
        t + 11,
        DataMessage {
            is_view_once: Some(true),
            attachments: vec![AttachmentPointer { file_name: Some("secret.png".into()), ..Default::default() }],
            ..Default::default()
        },
    );
    until("said", || matches!(&w.window(&id(BOB))[..], [m] if matches!(&m.body, Body::Unsupported(s) if !s.contains("secret"))));
}

#[test]
fn nothing_from_outsiders_is_lost_or_passes_for_a_members() {
    let w = World::linked();
    let stranger = Uuid::from_u128(0x5555);
    w.arrive(stranger, now_ms() - 2, in_group(text("I have just left")));
    w.arrive(BOB, now_ms() - 1, in_group(text("hello")));
    until("all", || w.window(&group()).len() == 3);
    assert!(matches!(&w.window(&group())[0].body, Body::Notice(n) if n.contains("isn't in this group")));
    assert_eq!(w.texts(&group())[1..], ["I have just left", "hello"]);
    assert_eq!(w.conversation(&group()).unread, 2);
    // Nor may anyone but us say what we did.
    w.arrive(
        BOB,
        now_ms(),
        sync(sync_message::Content::Sent(sync_message::Sent {
            destination_service_id: Some(id(EVE)),
            timestamp: Some(1),
            message: Some(text("forged")),
            ..Default::default()
        })),
    );
    w.arrive(BOB, now_ms(), text("after"));
    w.reads(&id(BOB), &["after"]);
    assert!(w.window(&id(EVE)).is_empty());
}

#[test]
fn what_we_send() {
    let w = World::linked();
    let (g, t) = (group(), now_ms() - 1000);
    w.arrive(EVE, t, in_group(text("meow?")));
    w.reads(&g, &["meow?"]);
    let theirs = w.window(&g)[0].key.clone();
    let key = w
        .act(&g, Action::Send { text: "meow".into(), reply_to: Some(theirs.clone()), request: "1".into(), run: w.run(), image: None })
        .unwrap();
    until("accepted", || w.message(&g, &key).sent == Some(Sent::Accepted));
    w.act(&g, Action::Edit { key: key.clone(), text: "purr".into() });
    w.act(&g, Action::Edit { key: key.clone(), text: "purr!".into() });
    w.act(&g, Action::React { key: theirs.clone(), emoji: "😻".into(), on: true });
    until("four sent", || w.sent().len() == 4);
    w.act(&g, Action::Delete { key: key.clone() });
    until("all sent", || w.sent().len() == 5);
    let sent = w.sent();
    assert!(sent.iter().all(|(to, ..)| *to == Thread::Group(GROUP)));
    let ts = sent[0].2;
    assert_eq!(key, format!("{}.{ts}", id(ME)));
    let ContentBody::DataMessage(m) = &sent[0].1 else { panic!() };
    let q = m.quote.as_ref().unwrap();
    assert_eq!(
        (m.body.as_deref(), m.timestamp, q.id, q.author_aci.clone(), q.text.as_deref()),
        (Some("meow"), Some(ts), Some(t), Some(id(EVE)), Some("meow?"))
    );
    let edit = |n: usize| {
        let ContentBody::EditMessage(e) = &sent[n].1 else { panic!() };
        (e.target_sent_timestamp.unwrap(), e.data_message.clone().unwrap(), sent[n].2)
    };
    let (first, second) = (edit(1), edit(2));
    // Each edit names the one before it, and says the group, which presage adds only to new messages.
    assert_eq!((first.0, second.0), (ts, first.2));
    assert_eq!((second.1.body.as_deref(), second.1.group_v2.unwrap().revision), (Some("purr!"), Some(3)));
    let ContentBody::DataMessage(m) = &sent[3].1 else { panic!() };
    let r = m.reaction.as_ref().unwrap();
    assert_eq!(
        (r.emoji.as_deref(), r.remove, r.target_author_aci.clone(), r.target_sent_timestamp),
        (Some("😻"), Some(false), Some(id(EVE)), Some(t))
    );
    let ContentBody::DataMessage(m) = &sent[4].1 else { panic!() };
    assert_eq!(m.delete.as_ref().unwrap().target_sent_timestamp, Some(ts));
}

#[test]
fn receipts_and_reading() {
    let w = World::linked();
    let (bob, t) = (id(BOB), now_ms() - 10_000);
    w.a().open_chat(&id(ME), &bob).unwrap();
    let key = w.say(&bob, "are you there");
    until("accepted", || w.message(&bob, &key).sent == Some(Sent::Accepted));
    let ts = w.sent()[0].2;
    w.arrive(BOB, ts + 1, ReceiptMessage { r#type: Some(0), timestamp: vec![ts] });
    until("delivered", || w.message(&bob, &key).sent == Some(Sent::Delivered));

    for n in 0..3 {
        w.arrive(BOB, ts + 10 + n, text(&n.to_string()));
    }
    until("three", || w.conversation(&bob).unread == 3 && w.conversation(&bob).mentions == 3);
    let win = w.a().window(&id(ME), &bob, None, 50).unwrap();
    assert_eq!(win.read_to.as_ref(), Some(&key));
    assert_eq!(win.older, Older::Gone);
    // Read here: our phone is told, and so is Bob.
    w.act(&bob, Action::MarkRead { key: win.messages[2].key.clone() });
    assert_eq!(w.conversation(&bob).unread, 1);
    until("told", || w.sent().len() == 3);
    let ContentBody::SynchronizeMessage(s) = &w.sent()[1].1 else { panic!() };
    assert_eq!(
        (w.sent()[1].0.clone(), s.read.iter().map(|r| r.timestamp.unwrap()).collect::<Vec<_>>()),
        (Thread::Contact(sid(ME)), vec![ts + 10, ts + 11])
    );
    let ContentBody::ReceiptMessage(r) = &w.sent()[2].1 else { panic!() };
    assert_eq!((w.sent()[2].0.clone(), r.r#type, r.timestamp.clone()), (Thread::Contact(sid(BOB)), Some(1), vec![ts + 10, ts + 11]));

    // Read on the phone.
    w.arrive(
        ME,
        ts + 20,
        SyncMessage {
            read: vec![sync_message::Read { sender_aci_binary: aci(BOB), timestamp: Some(ts + 12), ..Default::default() }],
            ..Default::default()
        },
    );
    until("read there", || w.conversation(&bob).unread == 0);

    // Someone we never answered doesn't learn that we read them.
    w.arrive(EVE, t, text("psst"));
    w.reads(&id(EVE), &["psst"]);
    w.act(&id(EVE), Action::MarkRead { key: w.window(&id(EVE))[0].key.clone() });
    until("phone told", || w.sent().len() == 4);
    sleep(Duration::from_millis(100));
    assert_eq!(w.sent().len(), 4);
}

#[test]
fn our_other_devices() {
    let w = World::linked();
    let (bob, t) = (id(BOB), now_ms() - 10_000);
    w.arrive(
        ME,
        t,
        sync(sync_message::Content::Sent(sync_message::Sent {
            destination_service_id: Some(id(BOB)),
            timestamp: Some(t),
            message: Some(text("from the phone")),
            ..Default::default()
        })),
    );
    w.arrive(BOB, t + 1, text("got it"));
    w.reads(&bob, &["from the phone", "got it"]);
    let m = &w.window(&bob)[0];
    assert!(m.sender.me && m.sent == Some(Sent::Accepted));
    use presage::proto::{AddressableMessage, ConversationIdentifier, addressable_message::Author, conversation_identifier::Identifier};
    w.arrive(
        ME,
        t + 2,
        sync(sync_message::Content::DeleteForMe(sync_message::DeleteForMe {
            message_deletes: vec![sync_message::delete_for_me::MessageDeletes {
                conversation: Some(ConversationIdentifier { identifier: Some(Identifier::ThreadServiceId(id(BOB))) }),
                messages: vec![AddressableMessage { author: Some(Author::AuthorServiceId(id(BOB))), sent_timestamp: Some(t + 1) }],
            }],
            ..Default::default()
        })),
    );
    w.reads(&bob, &["from the phone"]);
}

#[test]
fn messages_disappear() {
    let mut w = World::linked();
    let (bob, t) = (id(BOB), now_ms() - 60_000);
    let soon = |body: &str| DataMessage { expire_timer: Some(1), expire_timer_version: Some(2), ..text(body) };
    w.arrive(BOB, t, soon("read me"));
    w.reads(&bob, &["read me"]);
    // The time starts when it is read.
    sleep(Duration::from_millis(1200));
    assert_eq!(w.texts(&bob), ["read me"]);
    w.act(&bob, Action::MarkRead { key: w.window(&bob)[0].key.clone() });
    assert_eq!(w.texts(&bob), ["read me"]);
    w.reads(&bob, &[]);

    // Read on the phone long ago, and one we sent from there: gone at once.
    w.arrive(
        ME,
        t,
        sync(sync_message::Content::Sent(sync_message::Sent {
            destination_service_id: Some(id(BOB)),
            timestamp: Some(t + 1),
            message: Some(soon("old")),
            expiration_start_timestamp: Some(t + 1),
            ..Default::default()
        })),
    );
    w.arrive(BOB, t + 2, text("still here"));
    w.reads(&bob, &["still here"]);

    // It runs on while the adapter doesn't.
    w.arrive(BOB, t + 3, soon("before the restart"));
    w.reads(&bob, &["still here", "before the restart"]);
    w.act(&bob, Action::MarkRead { key: w.window(&bob)[1].key.clone() });
    w.adapter = None;
    w.leave_behind(t + 3, soon("before the restart"));
    sleep(Duration::from_millis(1100));
    w.start();
    until("open", || w.online());
    assert_eq!(w.texts(&bob), ["still here"]);

    w.arrive(BOB, t + 4, DataMessage { flags: Some(2), expire_timer: Some(86_400), expire_timer_version: Some(3), ..Default::default() });
    until("said", || w.window(&bob).last().unwrap().body == Body::Notice("Messages now disappear 1 day after they are read.".into()));
}

#[test]
fn a_receipt_faster_than_sending_does_not_keep_a_message() {
    let w = World::new();
    w.server.timers.lock().unwrap().push(Timer { person: id(BOB), seconds: 1, version: Some(2) });
    *w.server.fast_receipts.lock().unwrap() = true;
    w.link();
    let bob = w.a().open_chat(&id(ME), &id(BOB)).unwrap();
    let key = w.say(&bob, "soon gone");
    until("delivered", || w.window(&bob).iter().any(|m| m.key == key && m.sent == Some(Sent::Delivered)));
    w.reads(&bob, &[]);
}

#[test]
fn nothing_is_sent_before_the_timer_is_known() {
    let w = World::new();
    *w.server.phone_off.lock().unwrap() = true;
    w.link();
    assert!(w.a().settings().account.unwrap().waiting);
    let bob = w.a().open_chat(&id(ME), &id(BOB)).unwrap();
    let send = |chat: &str, text: &str| {
        w.a().act(&id(ME), chat, Action::Send { text: text.into(), reply_to: None, request: text.into(), run: w.run(), image: None })
    };
    assert!(matches!(w.conversation(&bob).state, ConversationState::ReadOnly(why) if why.contains("your phone")));
    assert_eq!(send(&bob, "too early").unwrap_err().code, Code::NotPossible);
    // Groups bring theirs with them.
    send(&group(), "hello all").unwrap();
    until("sent", || w.sent().len() == 1);

    // A message tells it as well. presage doesn't take this one over, as its version is not newer.
    w.arrive(BOB, now_ms(), DataMessage { expire_timer: Some(60), expire_timer_version: Some(1), ..text("hello") });
    until("open", || w.conversation(&bob).state == ConversationState::Joined);
    send(&bob, "now").unwrap();
    until("sent", || w.sent().len() == 2);
    assert_eq!(w.server.timed.lock().unwrap()[1], Some(60));

    // Then the phone answers: older news about Bob, and the first about Eve.
    let timer = |person, seconds, version| Timer { person: id(person), seconds, version: Some(version) };
    *w.server.timers.lock().unwrap() = vec![timer(BOB, 5, 0), timer(EVE, 3600, 4)];
    let eve = w.a().open_chat(&id(ME), &id(EVE)).unwrap();
    assert_ne!(w.conversation(&eve).state, ConversationState::Joined);
    let list = sync_message::Contacts { blob: Some(AttachmentPointer::default()), complete: Some(true) };
    w.arrive(BOB, now_ms(), sync(sync_message::Content::Contacts(list.clone())));
    w.arrive(BOB, now_ms(), text("not from the phone"));
    until("told", || w.window(&bob).len() == 3);
    assert!(w.a().settings().account.unwrap().waiting);
    w.arrive(ME, now_ms(), sync(sync_message::Content::Contacts(list)));
    until("all known", || w.conversation(&eve).state == ConversationState::Joined);
    send(&eve, "hi").unwrap();
    until("sent", || w.sent().len() == 3);
    assert_eq!(w.server.timed.lock().unwrap()[2], Some(3600));
}

#[test]
fn what_part_of_a_group_got_is_not_undone() {
    let w = World::linked();
    let g = group();
    w.arrive(BOB, now_ms() - 10, in_group(text("vote")));
    w.reads(&g, &["vote"]);
    let theirs = w.window(&g)[0].key.clone();
    let (first, second) = (w.say(&g, "one"), w.say(&g, "two"));
    until("accepted", || w.message(&g, &second).sent == Some(Sent::Accepted));
    *w.server.refuse_sending.lock().unwrap() = Some(Trouble::Other("one member's phone is odd".into()));
    w.act(&g, Action::Edit { key: first.clone(), text: "changed".into() });
    w.act(&g, Action::Delete { key: second.clone() });
    w.act(&g, Action::React { key: theirs.clone(), emoji: "😻".into(), on: true });
    let told = |what: &str| {
        w.window(&g).iter().any(|m| matches!(&m.body, Body::Notice(n) if n.contains(what) && n.contains("may not have reached")))
    };
    until("told", || told("edit") && told("deletion") && told("reaction"));
    assert_eq!(w.message(&g, &first).body, Body::text("changed"));
    assert_eq!(w.message(&g, &second).body, Body::Deleted);
    assert_eq!(w.message(&g, &theirs).reactions.len(), 1);

    // A failed message may have reached some too, so taking it away tells them.
    let lost = w.say(&g, "three");
    until("failed", || w.message(&g, &lost).sent == Some(Sent::Failed { retry: true }));
    *w.server.refuse_sending.lock().unwrap() = None;
    let before = w.sent().len();
    w.act(&g, Action::Delete { key: lost });
    until("told", || w.sent().len() == before + 1);
    assert!(matches!(&w.sent()[before].1, ContentBody::DataMessage(m) if m.delete.is_some()));
}

#[test]
fn a_message_with_several_files_is_one_message() {
    let w = World::linked();
    let (bob, t) = (id(BOB), now_ms() - 60_000);
    let file =
        |name: &str| AttachmentPointer { content_type: Some("image/png".into()), file_name: Some(name.into()), ..Default::default() };
    let files = |body: &str| DataMessage { attachments: vec![file("a.png"), file("b.png")], ..text(body) };
    let read = |ts| SyncMessage {
        read: vec![sync_message::Read { sender_aci_binary: aci(BOB), timestamp: Some(ts), ..Default::default() }],
        ..Default::default()
    };
    // Read on the phone: all of it disappears.
    w.arrive(BOB, t, DataMessage { expire_timer: Some(1), expire_timer_version: Some(2), ..files("soon gone") });
    until("three rows", || w.window(&bob).len() == 3);
    w.arrive(ME, now_ms(), read(t));
    w.reads(&bob, &[]);
    // Ours, sent from the phone and deleted here.
    w.arrive(
        ME,
        t + 1,
        sync(sync_message::Content::Sent(sync_message::Sent {
            destination_service_id: Some(id(BOB)),
            timestamp: Some(t + 1),
            message: Some(DataMessage { expire_timer_version: Some(3), ..files("oops") }),
            ..Default::default()
        })),
    );
    until("three rows", || w.window(&bob).len() == 3);
    w.act(&bob, Action::Delete { key: w.window(&bob)[0].key.clone() });
    until("one mark", || matches!(&w.window(&bob)[..], [m] if m.body == Body::Deleted));
}

#[test]
fn pictures_from_others() {
    let mut w = World::linked();
    let (bob, t) = (id(BOB), now_ms() - 60_000);
    let code = |w: &World, key: &str| w.image(&bob, key).unwrap_err().code;
    w.arrive(BOB, t, DataMessage { attachments: vec![w.server.photo("cat.jpg", b"a cat")], ..text("look") });
    let key = w.newest_photo(&bob);
    let image = Some(Size { width: 4, height: 3 });
    assert_eq!(w.message(&bob, &key).body, Body::Media { kind: "image".into(), name: "cat.jpg".into(), caption: None, image, file: None });
    assert_eq!(w.texts(&bob), ["look", "<image cat.jpg>"]);
    assert_eq!(code(&w, &w.window(&bob)[0].key), Code::NotPossible);
    assert_eq!(code(&w, &format!("{bob}.1")), Code::NotFound);
    assert_eq!(w.image(&id(EVE), &key).unwrap_err().code, Code::NotFound);

    // Two ask at once, and the rest goes on meanwhile.
    *w.server.slow_files.lock().unwrap() = true;
    std::thread::scope(|s| {
        let asked: Vec<_> = (0..2).map(|_| s.spawn(|| w.image(&bob, &key))).collect();
        until("asked", || w.server.fetched.load(SeqCst) == 1);
        w.arrive(BOB, t + 1, text("and?"));
        w.reads(&bob, &["look", "<image cat.jpg>", "and?"]);
        w.say(&bob, "nice");
        until("sent", || w.sent().len() == 1);
        *w.server.slow_files.lock().unwrap() = false;
        asked.into_iter().for_each(|a| assert_eq!(a.join().unwrap().unwrap(), b"a cat"));
    });
    // Signal forgets it, and we don't.
    w.server.files.lock().unwrap().clear();
    w.start();
    until("open", || w.online());
    assert_eq!(w.image(&bob, &key).unwrap(), b"a cat");
    assert_eq!(w.server.fetched.load(SeqCst), 1);

    // One that can't be fetched now may be later.
    let photo = w.server.photo("late.jpg", b"another cat");
    let file = w.server.files.lock().unwrap().remove("late.jpg").unwrap();
    w.arrive(BOB, t + 2, DataMessage { attachments: vec![AttachmentPointer { width: None, height: None, ..photo }], ..Default::default() });
    until("there", || w.texts(&bob).iter().any(|t| t == "<image late.jpg>"));
    let key = w.newest_photo(&bob);
    assert!(matches!(w.message(&bob, &key).body, Body::Media { image: Some(Size { width: 0, height: 0 }), .. }));
    assert_eq!(code(&w, &key), Code::Failed);
    w.server.files.lock().unwrap().insert("late.jpg".into(), file);
    assert_eq!(w.image(&bob, &key).unwrap(), b"another cat");
}

#[test]
fn pictures_that_are_not_shown() {
    let w = World::linked();
    let (bob, t) = (id(BOB), now_ms() - 60_000);
    let large = vec![0; MAX_IMAGE + 1];
    // Larger than it says, as it turns out.
    let liar = AttachmentPointer { size: Some(5), ..w.server.photo("liar.jpg", &large) };
    w.arrive(BOB, t, DataMessage { attachments: vec![liar], ..Default::default() });
    assert_eq!(w.image(&bob, &w.newest_photo(&bob)).unwrap_err().code, Code::NotPossible);
    assert!(!w.keeps(&[0; 1000]));

    let named = |name: &str| AttachmentPointer { file_name: Some(name.into()), ..w.server.photo(name, b"a cat") };
    let hidden = [
        AttachmentPointer { size: Some(MAX_IMAGE as u32 + 1), ..named("large.jpg") },
        AttachmentPointer { attachment_identifier: None, ..named("nowhere.jpg") },
        AttachmentPointer { key: None, ..named("locked.jpg") },
        AttachmentPointer { content_type: Some("application/pdf".into()), ..named("cat.pdf") },
    ];
    w.arrive(BOB, t + 1, DataMessage { attachments: hidden.to_vec(), ..Default::default() });
    w.arrive(BOB, t + 2, DataMessage { attachments: vec![named("once.jpg")], is_view_once: Some(true), ..Default::default() });
    until("all", || w.window(&bob).len() == 6);
    let before = w.server.fetched.load(SeqCst);
    for m in &w.window(&bob)[1..] {
        assert!(!matches!(m.body, Body::Media { image: Some(_), .. }), "{:?}", m.body);
        assert_eq!(w.image(&bob, &m.key).unwrap_err().code, Code::NotPossible);
    }
    assert_eq!(w.server.fetched.load(SeqCst), before);
    assert!(!w.keeps(b"the key of once.jpg"));
}

#[test]
fn a_picture_goes_with_its_message() {
    use presage::proto::{AddressableMessage, ConversationIdentifier, addressable_message::Author, conversation_identifier::Identifier};
    let w = World::linked();
    let (bob, t) = (id(BOB), now_ms() - 60_000);
    let (file, pointer) = (b"bytes of a cat".as_slice(), b"the key of cat.jpg".as_slice());
    let send = |ts, m: DataMessage| w.arrive(BOB, ts, DataMessage { attachments: vec![w.server.photo("cat.jpg", file)], ..m });
    let fetched = |chat: &str| {
        let key = w.newest_photo(chat);
        assert_eq!(w.image(chat, &key).unwrap(), file);
        assert!(w.chats().is_none() || w.keeps(file) && w.keeps(pointer));
        key
    };
    let gone = |how: &str, chat: &str, key: &str| {
        until(how, || w.image(chat, key).is_err());
        until(how, || !w.keeps(file) && !w.keeps(pointer));
    };
    let from_phone = |content| w.arrive(ME, now_ms(), sync(content));
    let conversation = || Some(ConversationIdentifier { identifier: Some(Identifier::ThreadServiceId(id(BOB))) });
    let addressed = |ts| vec![AddressableMessage { author: Some(Author::AuthorServiceId(id(BOB))), sent_timestamp: Some(ts) }];
    let delete = |ts| DataMessage { delete: Some(Delete { target_sent_timestamp: Some(ts) }), ..Default::default() };

    send(t, DataMessage::default());
    let key = fetched(&bob);
    w.arrive(BOB, t + 1, delete(t));
    gone("taken back", &bob, &key);
    assert_eq!(w.window(&bob)[0].body, Body::Deleted);

    send(t + 2, text("with text"));
    let key = fetched(&bob);
    w.arrive(BOB, t + 3, delete(t + 2));
    gone("taken back with its text", &bob, &key);

    send(t + 4, DataMessage::default());
    let key = fetched(&bob);
    from_phone(sync_message::Content::DeleteForMe(sync_message::DeleteForMe {
        message_deletes: vec![sync_message::delete_for_me::MessageDeletes { conversation: conversation(), messages: addressed(t + 4) }],
        ..Default::default()
    }));
    gone("removed on the phone", &bob, &key);

    send(t + 5, DataMessage::default());
    let key = fetched(&bob);
    from_phone(sync_message::Content::DeleteForMe(sync_message::DeleteForMe {
        conversation_deletes: vec![sync_message::delete_for_me::ConversationDelete {
            conversation: conversation(),
            most_recent_messages: addressed(t + 5),
            ..Default::default()
        }],
        ..Default::default()
    }));
    gone("chat removed on the phone", &bob, &key);

    let left = chat_id(&Thread::Group(LEFT));
    let to_left = GroupContextV2 { master_key: Some(LEFT.to_vec()), revision: Some(3), group_change: None };
    send(t + 6, DataMessage { group_v2: Some(to_left), ..Default::default() });
    let key = fetched(&left);
    w.a().leave(&id(ME), &left).unwrap();
    gone("chat forgotten", &left, &key);

    let soon = || DataMessage { expire_timer: Some(1), expire_timer_version: Some(2), ..Default::default() };
    send(t + 7, soon());
    let key = fetched(&bob);
    w.act(&bob, Action::MarkRead { key: key.clone() });
    gone("disappeared", &bob, &key);

    // Also when the download ends after the message did.
    send(t + 8, soon());
    let key = w.newest_photo(&bob);
    *w.server.slow_files.lock().unwrap() = true;
    std::thread::scope(|s| {
        let before = w.server.fetched.load(SeqCst);
        let asked = s.spawn(|| w.image(&bob, &key));
        until("asked", || w.server.fetched.load(SeqCst) > before);
        w.act(&bob, Action::MarkRead { key: key.clone() });
        until("disappeared", || w.window(&bob).iter().all(|m| m.key != key));
        *w.server.slow_files.lock().unwrap() = false;
        assert_eq!(asked.join().unwrap().unwrap_err().code, Code::NotFound);
    });
    gone("disappeared while it loaded", &bob, &key);
}

#[test]
fn pictures_we_send() {
    let w = World::linked();
    let (bob, me, t) = (id(BOB), id(ME), now_ms() - 1000);
    w.a().open_chat(&me, &bob).unwrap();
    w.a().open_chat(&me, &me).unwrap();
    assert!(w.a().accounts().unwrap()[0].sends_images);
    w.arrive(EVE, t, in_group(text("meow?")));
    w.reads(&group(), &["meow?"]);
    let theirs = w.window(&group())[0].key.clone();
    let data = |n: usize| {
        let (to, ContentBody::DataMessage(m), ts) = w.sent()[n].clone() else { panic!() };
        (to, m, ts)
    };

    // With text: one message, of two rows.
    let Action::Send { text: words, request, run, image, .. } = photo(&w, "look", b"a cat") else { panic!() };
    let answer = Action::Send { text: words, request, run, image, reply_to: Some(theirs) };
    let key = w.act(&group(), answer.clone()).unwrap();
    assert_eq!(w.texts(&group()), ["meow?", "look", "<image cat.png>"]);
    until("sent", || w.window(&group()).iter().skip(1).all(|m| m.sent == Some(Sent::Accepted)));
    let (to, m, ts) = data(0);
    assert_eq!((to, m.timestamp, m.body.as_deref(), m.quote.unwrap().id), (Thread::Group(GROUP), Some(ts), Some("look"), Some(t)));
    let [a] = &m.attachments[..] else { panic!() };
    let as_told = (a.content_type(), a.file_name(), a.width(), a.height(), a.size());
    assert_eq!(as_told, ("image/png", "cat.png", 4, 3, 5));
    assert_eq!(a.attachment_identifier, Some(AttachmentIdentifier::CdnKey("upload 0".into())));
    assert_eq!(w.server.files.lock().unwrap()["upload 0"], b"a cat");
    assert_eq!(w.image(&group(), &w.newest_photo(&group())).unwrap(), b"a cat");
    assert_eq!(w.server.fetched.load(SeqCst), 0);
    // Asked again.
    assert_eq!(w.act(&group(), answer).unwrap(), key);

    // An edit of the text says the picture again, as it would be gone for others.
    w.act(&group(), Action::Edit { key: key.clone(), text: "look!".into() });
    until("edited", || w.sent().len() == 2);
    let ContentBody::EditMessage(e) = w.sent()[1].1.clone() else { panic!() };
    assert_eq!(e.data_message.unwrap().attachments, m.attachments);
    w.act(&group(), Action::Delete { key });
    until("deleted", || w.sent().len() == 3 && w.texts(&group()) == ["meow?", "Deleted"]);
    assert_eq!(data(2).1.delete.unwrap().target_sent_timestamp, Some(ts));
    assert!(!w.keeps(b"a cat"));

    // Without text, to a person and to ourselves.
    for chat in [&bob, &me] {
        let before = w.sent().len();
        let key = w.send_photo(chat, " ", b"a cat");
        assert_eq!(w.message(chat, &key).can, [Can::Reply, Can::React, Can::Delete]);
        until("sent", || w.message(chat, &key).sent == Some(Sent::Accepted));
        let (to, m, _) = data(before);
        assert_eq!((to, m.body, m.attachments.len()), (Thread::Contact(sid(if *chat == bob { BOB } else { ME })), None, 1));
        w.act(chat, Action::Delete { key });
        until("deleted", || w.sent().len() == before + 2 && w.texts(chat) == ["Deleted"]);
    }

    let refused = |action| w.a().act(&me, &bob, action).unwrap_err().code;
    assert_eq!(refused(Action::Send { text: " ".into(), reply_to: None, request: "x".into(), run: w.run(), image: None }), Code::Invalid);
    assert_eq!(refused(photo(&w, "empty", b"")), Code::Invalid);
    assert_eq!(refused(photo(&w, "large", &vec![0; MAX_IMAGE + 1])), Code::Invalid);
    assert_eq!(w.texts(&bob), ["Deleted"]);
}

#[test]
fn a_picture_that_failed_can_be_sent_again() {
    let w = World::linked();
    let bob = id(BOB);
    w.a().open_chat(&id(ME), &bob).unwrap();
    for (n, refuse) in [&w.server.refuse_uploading, &w.server.refuse_sending].into_iter().enumerate() {
        *refuse.lock().unwrap() = Some(Trouble::Other("no".into()));
        let key = w.send_photo(&bob, "", b"a cat");
        until("failed", || w.message(&bob, &key).sent == Some(Sent::Failed { retry: true }));
        assert_eq!(w.sent().len(), n);
        *refuse.lock().unwrap() = None;
        w.act(&bob, Action::Retry { key: key.clone() });
        until("accepted", || w.message(&bob, &key).sent == Some(Sent::Accepted));
        let (_, ContentBody::DataMessage(m), ts) = w.sent()[n].clone() else { panic!() };
        assert_eq!((key, m.attachments.len()), (format!("{}.{ts}", id(ME)), 1));
    }
}

#[test]
fn a_picture_deleted_while_it_uploads_is_not_sent() {
    let w = World::linked();
    let bob = id(BOB);
    w.a().open_chat(&id(ME), &bob).unwrap();
    *w.server.slow_files.lock().unwrap() = true;
    let key = w.send_photo(&bob, "", b"a cat");
    sleep(Duration::from_millis(100));
    w.act(&bob, Action::Delete { key });
    *w.server.slow_files.lock().unwrap() = false;
    until("deleted", || !w.sent().is_empty() && !w.keeps(b"a cat"));
    assert!(matches!(&w.sent()[..], [(_, ContentBody::DataMessage(m), _)] if m.delete.is_some()));
}

#[test]
fn what_the_last_version_kept_still_shows() {
    let mut w = World::linked();
    let Some(db) = w.chats() else { return };
    let (bob, t) = (id(BOB), now_ms() - 1000);
    w.arrive(BOB, t, text("hello"));
    w.reads(&bob, &["hello"]);
    w.adapter = None;
    // As it was before pictures could be shown.
    let old = r#"{"type":"media","value":{"kind":"image","name":"cat.png","media":""}}"#;
    db.execute_batch("DROP TABLE pictures").unwrap();
    db.execute("UPDATE messages SET body = ?", [old]).unwrap();
    drop(db);
    w.start();
    until("open", || w.online());
    let key = w.window(&bob)[0].key.clone();
    assert_eq!(
        w.message(&bob, &key).body,
        Body::Media { kind: "image".into(), name: "cat.png".into(), caption: None, image: None, file: None }
    );
    assert_eq!(w.image(&bob, &key).unwrap_err().code, Code::NotPossible);
    w.arrive(BOB, t + 1, DataMessage { attachments: vec![w.server.photo("new.jpg", b"a cat")], ..Default::default() });
    assert_eq!(w.image(&bob, &w.newest_photo(&bob)).unwrap(), b"a cat");
}

#[test]
fn a_failed_message_can_be_sent_again() {
    let w = World::linked();
    let bob = id(BOB);
    w.a().open_chat(&id(ME), &bob).unwrap();
    let kept = w.say(&bob, "kept");
    until("accepted", || w.message(&bob, &kept).sent == Some(Sent::Accepted));
    *w.server.refuse_sending.lock().unwrap() = Some(Trouble::Other("no".into()));
    let key = w.say(&bob, "lost");
    until("failed", || w.message(&bob, &key).sent == Some(Sent::Failed { retry: true }));
    assert_eq!(w.message(&bob, &key).can, [Can::Delete]);
    // What the contract can't show as failed goes back to what it was.
    w.act(&bob, Action::Edit { key: kept.clone(), text: "changed".into() });
    until("put back", || {
        let m = w.message(&bob, &kept);
        m.body == Body::text("kept") && !m.edited
    });
    w.act(&bob, Action::React { key: kept.clone(), emoji: "😻".into(), on: true });
    until("no reaction", || w.message(&bob, &kept).reactions.is_empty());
    *w.server.refuse_sending.lock().unwrap() = None;
    w.act(&bob, Action::Retry { key: key.clone() });
    until("accepted", || w.message(&bob, &key).sent == Some(Sent::Accepted));
    // The same timestamp, so whoever had it already doesn't see it twice.
    assert_eq!(key, format!("{}.{}", id(ME), w.sent().last().unwrap().2));
    *w.server.refuse_sending.lock().unwrap() = Some(Trouble::NoSuchPerson);
    let key = w.say(&bob, "gone");
    until("failed for good", || w.message(&bob, &key).sent == Some(Sent::Failed { retry: false }));
}

#[test]
fn what_is_written_offline_goes_out_later() {
    let mut w = World::linked();
    let bob = id(BOB);
    w.a().open_chat(&id(ME), &bob).unwrap();
    // The connection drops, and there is no new one yet.
    *w.server.refuse_receiving.lock().unwrap() = Some(Trouble::Other("offline".into()));
    *w.server.arriving.lock().unwrap() = None;
    until("offline", || matches!(w.a().accounts().unwrap()[0].state, AccountState::Offline(_)));
    let first = w.say(&bob, "first");
    let second = w.send_photo(&bob, "second", b"a cat");
    sleep(Duration::from_millis(200));
    assert!(w.message(&bob, &first).sent == Some(Sent::Queued) && w.sent().is_empty());
    // Not even a restart loses them, and they keep their order.
    w.start();
    until("offline", || w.a().accounts().unwrap().iter().any(|a| matches!(a.state, AccountState::Offline(_))));
    *w.server.refuse_receiving.lock().unwrap() = None;
    until("sent", || w.message(&bob, &second).sent == Some(Sent::Accepted));
    let sent: Vec<_> = w
        .sent()
        .into_iter()
        .map(|(_, b, _)| match b {
            ContentBody::DataMessage(m) => (m.body.unwrap(), m.attachments.len()),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(sent, [("first".into(), 0), ("second".into(), 1)]);
    assert_eq!(w.server.files.lock().unwrap().values().collect::<Vec<_>>(), [b"a cat"]);
}

#[test]
fn it_is_encrypted_and_still_there_after_a_restart() {
    let mut w = World::linked();
    let bob = id(BOB);
    let t = now_ms() - 100;
    w.arrive(BOB, t, text("marmalade"));
    w.reads(&bob, &["marmalade"]);
    let key = w.say(&bob, "tortoiseshell");
    until("accepted", || w.message(&bob, &key).sent == Some(Sent::Accepted));
    w.send_photo(&bob, "", b"a picture of a tortoiseshell");
    until("uploaded", || w.sent().len() == 2);
    let look = |w: &World| {
        for file in w.dir.files() {
            let bytes = fs::read(&file).unwrap();
            for word in ["marmalade", "tortoiseshell", "Kittens", "Tabby", "secret-password"] {
                assert!(!bytes.windows(word.len()).any(|b| b == word.as_bytes()), "{word} is in {}", file.display());
            }
            assert!(!bytes.starts_with(b"SQLite format 3"), "{} is not encrypted", file.display());
        }
    };
    look(&w);
    w.adapter = None;
    look(&w);

    // One that presage had stored, and the adapter not yet taken, when it stopped.
    if let Some(before) = w.leave_behind(t + 1, text("left behind")) {
        assert_eq!(before, 0, "presage keeps a second copy");
        w.start();
        until("open", || w.online());
        w.reads(&bob, &["marmalade", "left behind", "tortoiseshell", "<image cat.png>"]);
    }
}

#[test]
fn a_message_that_cannot_be_saved_is_tried_again() {
    let mut w = World::linked();
    let Some(db) = w.chats() else { return };
    let sql = |sql: &str| db.execute_batch(sql).unwrap();
    let (bob, t) = (id(BOB), now_ms() - 100);
    sql("CREATE TRIGGER full BEFORE INSERT ON messages WHEN NEW.body LIKE '%unlucky%' BEGIN SELECT RAISE(ABORT, 'disk full'); END");
    w.arrive(BOB, t, text("unlucky"));
    w.arrive(BOB, t + 1, text("lucky"));
    w.reads(&bob, &["lucky"]);
    // Ours clears up after itself too, and this one is not to come back.
    let gone = w.say(&bob, "mine");
    until("accepted", || w.message(&bob, &gone).sent == Some(Sent::Accepted));
    sql("DROP TRIGGER full");
    w.start();
    until("open", || w.online());
    w.reads(&bob, &["unlucky", "lucky", "mine"]);
}

#[test]
fn messages_arrive_while_presage_writes_its_keys() {
    let mut w = World::linked();
    *w.server.writes_keys.lock().unwrap() = true;
    w.start();
    until("open", || w.online());
    let t = now_ms() - 100;
    let texts: Vec<String> = (0..20).map(|n| format!("message {n}")).collect();
    for (n, body) in texts.iter().enumerate() {
        w.arrive(BOB, t + n as u64, text(body));
    }
    w.reads(&id(BOB), &texts.iter().map(String::as_str).collect::<Vec<_>>());
}

#[test]
fn an_account_that_cannot_be_opened_is_kept_and_says_why() {
    let mut w = World::linked();
    let kept = w.dir.files().len();
    w.adapter = None;
    let marker = w.dir.0.join("account.json");
    let aside = w.dir.0.join("aside");
    // Unreadable, whoever runs this: a directory.
    fs::rename(&marker, &aside).unwrap();
    fs::create_dir(&marker).unwrap();
    assert!(Adapter::open(&w.dir.0, Arc::new(Silent), Fake(w.server.clone())).is_err_and(|e| e.contains("can't be read")));
    fs::remove_dir(&marker).unwrap();
    fs::rename(&aside, &marker).unwrap();
    assert!(w.dir.files().len() >= kept - 4 && w.dir.files().iter().any(|f| f.ends_with("chats.db")));

    // Its chats can't be read, and the hub has to learn the reason from its state.
    let chats = w.dir.files().into_iter().find(|f| f.ends_with("chats.db")).unwrap();
    fs::write(&chats, "no database at all, but long enough to be looked at".repeat(100)).unwrap();
    w.start();
    until("shut", || matches!(&w.a().accounts().unwrap()[0].state, AccountState::Attention(_)));
    assert!(w.a().conversations(&id(ME)).unwrap().is_empty() && w.a().spaces(&id(ME)).unwrap().is_empty());
    assert_eq!(w.a().conversations("x").unwrap_err().code, Code::NotFound);
    assert_eq!(w.a().threads(&id(ME), &id(BOB)).unwrap_err().code, Code::Unavailable);
}

#[test]
fn a_device_signal_no_longer_knows() {
    let mut w = World::linked();
    let bob = id(BOB);
    w.arrive(BOB, now_ms() - 1, text("hello"));
    w.reads(&bob, &["hello"]);
    *w.server.refuse_receiving.lock().unwrap() = Some(Trouble::Unlinked);
    w.start();
    until("attention", || matches!(&w.a().accounts().unwrap()[0].state, AccountState::Attention(why) if why.contains("link it again")));
    // What there is can still be read.
    assert!(w.window(&bob)[0].can.is_empty());
    let send = Action::Send { text: "x".into(), reply_to: None, request: "x".into(), run: w.run(), image: None };
    assert_eq!(w.a().act(&id(ME), &bob, send).unwrap_err().code, Code::NotPossible);
    w.a().unlink(false).unwrap();
    until("gone", || w.a().settings().account.is_none() && w.a().settings().busy.is_none());
    assert_eq!(w.a().settings().error, None);
    assert!(w.dir.files().is_empty() && w.server.unlinked.load(SeqCst) == 0);
}

#[test]
fn unlinking() {
    let w = World::linked();
    *w.server.refuse_sending.lock().unwrap() = Some(Trouble::Other("offline".into()));
    w.a().unlink(false).unwrap();
    until("refused", || w.a().settings().error.is_some_and(|e| e.contains("still linked")));
    assert!(w.online());
    w.a().unlink(true).unwrap();
    until("gone", || w.a().settings().account.is_none() && w.a().settings().busy.is_none());
    assert!(w.dir.files().is_empty());
}

// The archive of old chats, as the phone makes it.

/// Encrypted as Signal's apps do it.
fn archive(key: [u8; 32], frames: Vec<old::Frame>) -> Vec<u8> {
    let info = old::BackupInfo { version: 1, backupTimeMs: now_ms(), ..Default::default() };
    let mut plain = info.write_length_delimited_to_bytes().unwrap();
    frames.iter().for_each(|f| plain.extend(f.write_length_delimited_to_bytes().unwrap()));
    let key: BackupKey = BackupKey(key);
    let key = MessageBackupKey::derive(&key, &key.derive_backup_id(&ME.into()), None);
    let mut file = export::gzip_compress(Cursor::new(plain));
    export::pad_gzipped_bucketed(&mut file);
    export::aes_cbc_encrypt(&key.aes_key, &[3; 16], &mut file);
    let mac = export::hmac_checksum(&key.hmac_key, &[3; 16], &file);
    [&[3; 16][..], &file, &mac].concat()
}

fn frame(item: old::frame::Item) -> old::Frame {
    old::Frame { item: Some(item), ..Default::default() }
}

const STRANGER: Uuid = Uuid::from_u128(0x5555);
/// The numbers of chats and people in the archive.
const A_ME: u64 = 1;
const A_BOB: u64 = 2;
const A_EVE: u64 = 3;
const A_STRANGER: u64 = 4;
const A_GROUP: u64 = 5;
const A_LEFT: u64 = 6;

/// Everybody, and a chat with each that has the number of who it is with. Bob's has this timer.
fn everybody(timer: u64) -> Vec<old::Frame> {
    use old::recipient::Destination;
    let person = |id: Uuid, name: &str| {
        Destination::Contact(old::Contact { aci: aci(id), profileGivenName: Some(name.into()), ..Default::default() })
    };
    let group = |key: [u8; 32], title: &str, members: &[Uuid]| {
        let title = old::group::group_attribute_blob::Content::Title(title.into());
        let member = |m: &Uuid| old::group::Member { userId: m.as_bytes().to_vec(), ..Default::default() };
        let snapshot = old::group::GroupSnapshot {
            title: MessageField::some(old::group::GroupAttributeBlob { content: Some(title), ..Default::default() }),
            members: members.iter().map(member).collect(),
            ..Default::default()
        };
        Destination::Group(old::Group { masterKey: key.into(), snapshot: MessageField::some(snapshot), ..Default::default() })
    };
    let recipients = [
        (A_ME, Destination::Self_(Default::default())),
        (A_BOB, person(BOB, "Bobby")),
        (A_EVE, person(EVE, "Eve")),
        (A_STRANGER, person(STRANGER, "Tom")),
        (A_GROUP, group(GROUP, "Kittens", &[ME, BOB, EVE])),
        (A_LEFT, group([9; 32], "Old friends", &[BOB])),
    ];
    let mut frames = vec![];
    for (id, destination) in recipients {
        frames.push(frame(old::frame::Item::Recipient(old::Recipient { id, destination: Some(destination), ..Default::default() })));
        let timer = (id == A_BOB && timer > 0).then_some(timer);
        let chat = old::Chat { id, recipientId: id, expirationTimerMs: timer, expireTimerVersion: 2, ..Default::default() };
        frames.push(frame(old::frame::Item::Chat(chat)));
    }
    frames
}

fn said(body: &str) -> old::chat_item::Item {
    let text = MessageField::some(old::Text { body: body.into(), ..Default::default() });
    old::chat_item::Item::StandardMessage(old::StandardMessage { text, ..Default::default() })
}

/// A message that the phone has read, or sent and delivered.
fn past(chat: u64, from: u64, ts: u64, item: old::chat_item::Item) -> old::ChatItem {
    use old::chat_item::{DirectionalDetails::*, IncomingMessageDetails, OutgoingMessageDetails};
    let details = if from == A_ME {
        let status = Some(old::send_status::DeliveryStatus::Delivered(Default::default()));
        let status = old::SendStatus { recipientId: chat, deliveryStatus: status, ..Default::default() };
        Outgoing(OutgoingMessageDetails { sendStatus: vec![status], ..Default::default() })
    } else {
        Incoming(IncomingMessageDetails { dateReceived: ts + 1, read: true, ..Default::default() })
    };
    old::ChatItem { chatId: chat, authorId: from, dateSent: ts, directionalDetails: Some(details), item: Some(item), ..Default::default() }
}

fn unread(mut m: old::ChatItem) -> old::ChatItem {
    let Some(old::chat_item::DirectionalDetails::Incoming(i)) = &mut m.directionalDetails else { panic!("it is ours") };
    i.read = false;
    m
}

/// With a timer of these milliseconds, which began then if it has.
fn vanishing(m: old::ChatItem, timer: u64, began: Option<u64>) -> old::ChatItem {
    old::ChatItem { expiresInMs: Some(timer), expireStartDate: began, ..m }
}

fn with(mut frames: Vec<old::Frame>, messages: impl IntoIterator<Item = old::ChatItem>) -> Vec<old::Frame> {
    frames.extend(messages.into_iter().map(|m| frame(old::frame::Item::ChatItem(m))));
    frames
}

#[test]
fn the_phones_chats_come_with_linking() {
    let w = World::expecting();
    assert!(w.a().conversations(&id(ME)).unwrap().iter().all(|c| c.id != id(BOB)));
    let t = now_ms() - 400 * 24 * 60 * 60 * 1000;
    let reaction = |from, emoji: &str| old::Reaction { emoji: emoji.into(), authorId: from, ..Default::default() };
    let answer = old::StandardMessage {
        text: MessageField::some(old::Text { body: "to that".into(), ..Default::default() }),
        quote: MessageField::some(old::Quote { targetSentTimestamp: Some(t), authorId: A_BOB, ..Default::default() }),
        reactions: vec![reaction(A_BOB, "😻"), reaction(A_ME, "😻")],
        ..Default::default()
    };
    let mention = old::body_range::AssociatedValue::MentionAci(EVE.as_bytes().to_vec());
    let range = old::BodyRange { start: 3, length: 1, associatedValue: Some(mention), ..Default::default() };
    let to_eve = old::StandardMessage {
        text: MessageField::some(old::Text { body: "hi \u{fffc}!".into(), bodyRanges: vec![range], ..Default::default() }),
        ..Default::default()
    };
    let edited = old::ChatItem {
        revisions: vec![past(A_BOB, A_BOB, t + 4, said("frist")), past(A_BOB, A_BOB, t + 5, said("firrst"))],
        ..past(A_BOB, A_BOB, t + 6, said("first"))
    };
    let once = old::MessageAttachment {
        pointer: MessageField::some(old::FilePointer { fileName: Some("secret.png".into()), ..Default::default() }),
        ..Default::default()
    };
    let once = old::ViewOnceMessage { attachment: MessageField::some(once), ..Default::default() };
    let messages = [
        // Not in order: the phone sorts them as it likes.
        past(A_BOB, A_ME, t + 2, old::chat_item::Item::StandardMessage(answer)),
        past(A_BOB, A_BOB, t, said("do you remember?")),
        edited,
        past(A_BOB, A_BOB, t + 8, old::chat_item::Item::RemoteDeletedMessage(Default::default())),
        past(A_BOB, A_BOB, t + 9, old::chat_item::Item::ViewOnceMessage(once)),
        unread(past(A_BOB, A_BOB, t + 10, said("you there?"))),
        past(A_GROUP, A_EVE, t + 1, said("meow")),
        past(A_GROUP, A_BOB, t + 2, old::chat_item::Item::StandardMessage(to_eve)),
        past(A_STRANGER, A_STRANGER, t, said("it's me")),
        past(A_LEFT, A_BOB, t, said("bye")),
        past(A_ME, A_ME, t, said("buy milk")),
    ];
    w.phone_sends(with(everybody(0), messages));
    w.here();

    let bob = id(BOB);
    let shown = w.window(&bob);
    assert_eq!(w.texts(&bob)[..3], ["do you remember?", "to that", "first"]);
    assert_eq!(shown.iter().map(|m| m.timestamp_ms - t).collect::<Vec<_>>(), [0, 2, 4, 8, 9, 10]);
    assert_eq!((shown[1].sender.me, shown[1].sent.clone(), shown[0].sent.clone()), (true, Some(Sent::Delivered), None));
    assert_eq!(shown[1].reply_to.as_ref().unwrap().preview.as_deref(), Some("do you remember?"));
    assert_eq!(shown[1].reactions, [Reaction_ { emoji: "😻".into(), count: 2, mine: true }]);
    assert!(shown[2].edited && shown[3].body == Body::Deleted);
    assert!(matches!(&shown[4].body, Body::Unsupported(what) if what.contains("once")) && !w.keeps(b"secret.png"));
    assert_eq!(w.texts(&group()), ["meow", "hi @Eve!"]);
    // A name saved on the phone counts for more than the one in the archive.
    until("names", || w.conversation(&id(STRANGER)).name == "Tom");
    assert_eq!(w.conversation(&bob).name, "Bob Tabby");
    assert_eq!((w.conversation(&id(ME)).name.as_str(), w.texts(&id(ME))), ("Note to Self", vec!["buy milk".to_owned()]));
    conformance::reading(w.a()).unwrap_or_else(|e| panic!("{}", e.join("\n")));

    // A group that we had left can be read and taken away, and nothing else.
    let left = chat_id(&Thread::Group([9; 32]));
    let c = w.conversation(&left);
    assert!(c.name == "Old friends" && matches!(c.state, ConversationState::Ended(_)));
    w.a().leave(&id(ME), &left).unwrap();
    assert!(w.a().conversations(&id(ME)).unwrap().iter().all(|c| c.id != left));

    // What the phone calls unread is marked so, and is no news that the person would be told of.
    let c = w.conversation(&bob);
    assert_eq!((c.unread, c.mentions, c.marked_unread), (0, 0, true));
    let c = w.conversation(&group());
    assert_eq!((c.unread, c.mentions, c.marked_unread), (0, 0, false));
    assert_eq!(w.a().window(&id(ME), &bob, None, 50).unwrap().read_to.as_ref(), Some(&shown[4].key));
    assert!(w.sent().is_empty(), "{:?}", w.sent());
    // Until they read it here. An edited message would be named by its last version.
    w.act(&bob, Action::MarkRead { key: shown[5].key.clone() });
    assert!(!w.conversation(&bob).marked_unread);
    until("the phone and Bob are told", || w.sent().len() == 2);
    assert!(matches!(&w.sent()[1], (Thread::Contact(to), ContentBody::ReceiptMessage(r), _) if *to == sid(BOB) && r.timestamp == [t + 10]));

    // Later changes find them.
    w.arrive(BOB, now_ms(), EditMessage { target_sent_timestamp: Some(t + 6), data_message: Some(text("the first")) });
    until("edited again", || w.texts(&bob)[2] == "the first");
}

#[test]
fn a_message_in_the_archive_and_the_queue_is_there_once() {
    let w = World::expecting();
    let (bob, t) = (id(BOB), now_ms() - 60_000);
    let reaction = |emoji: &str, ts| DataMessage {
        reaction: Some(Reaction {
            emoji: Some(emoji.into()),
            target_author_aci_binary: aci(BOB),
            target_sent_timestamp: Some(ts),
            ..Default::default()
        }),
        ..Default::default()
    };
    let name =
        |ts| AddressableMessage { author: Some(addressable_message::Author::AuthorServiceId(bob.clone())), sent_timestamp: Some(ts) };
    let bobs = ConversationIdentifier { identifier: Some(conversation_identifier::Identifier::ThreadServiceId(bob.clone())) };
    let forget = |ts| {
        let messages = vec![name(ts)];
        let deletes = vec![sync_message::delete_for_me::MessageDeletes { conversation: Some(bobs.clone()), messages }];
        sync(sync_message::Content::DeleteForMe(sync_message::DeleteForMe { message_deletes: deletes, ..Default::default() }))
    };
    // While the archive is on its way, the app goes on: messages come, and what is said of those it will bring.
    w.arrive(BOB, t + 30, text("new"));
    w.arrive(BOB, t + 31, text("new, and deleted here"));
    w.reads(&bob, &["new", "new, and deleted here"]);
    w.arrive(ME, now_ms(), forget(t + 31));
    w.reads(&bob, &["new"]);
    w.arrive(BOB, now_ms(), reaction("🙀", t));
    w.arrive(BOB, now_ms(), reaction("😻", t));
    w.arrive(BOB, now_ms(), EditMessage { target_sent_timestamp: Some(t + 1), data_message: Some(text("edited")) });
    w.arrive(BOB, now_ms(), DataMessage { delete: Some(Delete { target_sent_timestamp: Some(t + 2) }), ..Default::default() });
    w.arrive(ME, now_ms(), forget(t + 3));
    let read = sync_message::Read { sender_aci_binary: aci(BOB), timestamp: Some(t + 4), ..Default::default() };
    w.arrive(ME, now_ms(), SyncMessage { read: vec![read], ..Default::default() });
    w.arrive(EVE, now_ms(), text("the last"));
    w.reads(&id(EVE), &["the last"]);
    let key = w.say(&bob, "mine");
    until("accepted", || w.message(&bob, &key).sent == Some(Sent::Accepted));
    let mine: u64 = key.rsplit('.').next().unwrap().parse().unwrap();

    let messages = [
        past(A_BOB, A_BOB, t, said("liked")),
        past(A_BOB, A_BOB, t + 1, said("as written")),
        past(A_BOB, A_BOB, t + 2, said("taken back")),
        past(A_BOB, A_BOB, t + 3, said("removed on the phone")),
        unread(past(A_BOB, A_BOB, t + 4, said("read on the phone since"))),
        past(A_BOB, A_BOB, t + 30, said("new")),
        past(A_BOB, A_BOB, t + 31, said("new, and deleted here")),
        past(A_BOB, A_ME, mine, said("mine")),
    ];
    w.phone_sends(with(everybody(0), messages));
    w.here();
    w.reads(&bob, &["liked", "edited", "Deleted", "read on the phone since", "new", "mine"]);
    let c = w.conversation(&bob);
    assert_eq!(w.window(&bob)[0].reactions, [Reaction_ { emoji: "😻".into(), count: 1, mine: false }]);
    // What came while this was linked counts, whatever the archive says.
    assert_eq!((c.unread, c.marked_unread), (1, false));
    // And once more by the queue, which is how a server repeats itself.
    w.arrive(BOB, t, text("liked"));
    w.arrive(BOB, now_ms(), text("after"));
    w.reads(&bob, &["liked", "edited", "Deleted", "read on the phone since", "new", "mine", "after"]);
}

#[test]
fn a_chat_deleted_on_the_phone_before_its_archive_is_read_goes() {
    let w = World::expecting();
    let (bob, t) = (id(BOB), now_ms() - 60_000);
    w.arrive(BOB, t + 9, text("the newest"));
    w.reads(&bob, &["the newest"]);
    let author = Some(addressable_message::Author::AuthorServiceId(bob.clone()));
    let all = sync_message::delete_for_me::ConversationDelete {
        conversation: Some(ConversationIdentifier { identifier: Some(conversation_identifier::Identifier::ThreadServiceId(bob.clone())) }),
        most_recent_messages: vec![AddressableMessage { author, sent_timestamp: Some(t + 9) }],
        ..Default::default()
    };
    let all = sync_message::DeleteForMe { conversation_deletes: vec![all], ..Default::default() };
    w.arrive(ME, now_ms(), sync(sync_message::Content::DeleteForMe(all)));
    w.arrive(BOB, now_ms(), text("a new start"));
    until("the last", || w.texts(&bob).iter().any(|t| t == "a new start"));
    w.phone_sends(with(everybody(0), [past(A_BOB, A_BOB, t, said("old")), past(A_BOB, A_BOB, t + 9, said("the newest"))]));
    w.here();
    w.reads(&bob, &["a new start"]);
}

#[test]
fn old_messages_keep_their_time() {
    let w = World::expecting();
    let (bob, now) = (id(BOB), now_ms());
    let hour = 3_600_000;
    let old = |ts, body: &str| past(A_BOB, A_BOB, ts, said(body));
    // One that comes, is read and disappears before the archive, which still has it, is read.
    w.arrive(BOB, now - 100, DataMessage { expire_timer: Some(1), expire_timer_version: Some(3), ..text("blink") });
    w.reads(&bob, &["blink"]);
    w.act(&bob, Action::MarkRead { key: w.window(&bob)[0].key.clone() });
    w.reads(&bob, &[]);
    let messages = [
        vanishing(old(now - 2 * hour, "its time is over"), hour, Some(now - hour - 1)),
        vanishing(old(now - 2 * hour + 1, "read then, though nobody noted when"), hour, None),
        vanishing(old(now - hour, "nearly"), hour, Some(now - hour + 4000)),
        vanishing(old(now - 300, "an hour more"), hour, Some(now - 200)),
        unread(vanishing(old(now - 200, "not begun"), 1000, None)),
        unread(vanishing(old(now - 100, "blink"), 1000, None)),
    ];
    w.phone_sends(with(everybody(hour), messages));
    w.here();
    w.reads(&bob, &["nearly", "an hour more", "not begun"]);
    w.reads(&bob, &["an hour more", "not begun"]);
    assert!(!w.keeps(b"its time is over") && !w.keeps(b"nearly"));
    w.act(&bob, Action::MarkRead { key: w.window(&bob)[1].key.clone() });
    w.reads(&bob, &["an hour more"]);
    // The timer that came with a newer message isn't undone by the archive's.
    w.say(&bob, "mine");
    until("sent with the timer", || w.server.timed.lock().unwrap().last() == Some(&Some(1)));
}

#[test]
fn the_archive_tells_a_chats_timer() {
    let w = World::new();
    *w.server.phone_off.lock().unwrap() = true;
    *w.server.sends_history.lock().unwrap() = true;
    w.link();
    w.phone_sends(with(everybody(60_000), [past(A_BOB, A_BOB, now_ms() - 10, said("hello"))]));
    w.here();
    assert_eq!(w.conversation(&id(BOB)).state, ConversationState::Joined);
    w.say(&id(BOB), "hi");
    until("sent with the timer", || w.server.timed.lock().unwrap().last() == Some(&Some(60)));
}

#[test]
fn without_the_phones_chats_linking_still_works() {
    let missing = |w: &World, why: &str| {
        until(why, || matches!(w.history(), History::Missing(w) if w.contains(why)));
        w.arrive(BOB, now_ms(), text("hello"));
        w.reads(&id(BOB), &["hello"]);
        assert!(w.online() && w.a().settings().error.is_none());
    };
    let w = World::linked();
    missing(&w, "chose not to send them");

    let offers = [
        (Ok(Offer::None("Your phone couldn't send them.".into())), "couldn't send"),
        (Err(Trouble::TooLarge), "too large"),
        (Ok(Offer::Here(vec![])), "can't be read"),
        (Ok(Offer::Here(vec![7; 5000])), "can't be read"),
        (Ok(Offer::Here(archive([1; 32], everybody(0)))), "can't be read"),
        (
            Ok(Offer::Here({
                let mut damaged = archive(ARCHIVE, with(everybody(0), [past(A_BOB, A_BOB, 5, said("x"))]));
                damaged[60] ^= 1;
                damaged
            })),
            "can't be read",
        ),
    ];
    for (offer, why) in offers {
        let w = World::expecting();
        // It is usable before that is known.
        w.arrive(EVE, now_ms(), text("meow"));
        w.reads(&id(EVE), &["meow"]);
        w.phone_says(offer);
        missing(&w, why);
    }

    // The phone went away. Nobody waits for it for ever.
    let mut w = World::expecting();
    let Some(db) = w.chats() else { return };
    w.adapter = None;
    db.execute("UPDATE history SET until = 1", []).unwrap();
    w.start();
    until("online", || w.online());
    missing(&w, "in time");
}

#[test]
fn reading_the_archive_goes_on_after_a_stop() {
    let mut w = World::expecting();
    let Some(db) = w.chats() else { return };
    // Stopped before it came.
    w.start();
    until("online", || w.online());
    assert_eq!(w.history(), History::Coming);
    let t = now_ms() - 1_000_000;
    let all = || with(everybody(0), (0..6000).map(|n| past(A_BOB, A_BOB, t + n, said(&format!("old {n}")))));
    w.phone_sends(all());
    let done = || db.query_row("SELECT done FROM history", [], |r| r.get::<_, i64>(0)).unwrap();
    until("a part", || done() > 0);
    w.adapter = None;
    let part = done();
    assert!(part < 6000, "it was all read before it could be stopped");
    // One of those that are here is removed meanwhile.
    db.execute("DELETE FROM messages WHERE ts = ?", [t as i64]).unwrap();
    w.start();
    until("online", || w.online());
    assert_eq!(w.history(), History::Coming);
    w.phone_sends(all());
    w.here();
    let count = |what: &str| db.query_row(&format!("SELECT {what} FROM messages"), [], |r| r.get::<_, i64>(0)).unwrap();
    assert_eq!((count("count(*)"), count("count(DISTINCT ts)"), count("min(ts)")), (5999, 5999, t as i64 + 1));
    let newest = w.texts(&id(BOB));
    assert_eq!((newest.len(), &*newest[0], &*newest[49]), (50, "old 5950", "old 5999"));
}

#[test]
fn the_archive_and_its_key_are_never_readable_on_disk_and_go() {
    let w = World::expecting();
    let Some(db) = w.chats() else { return };
    let kept = || db.query_row("SELECT key FROM history", [], |r| r.get::<_, Option<Vec<u8>>>(0)).unwrap();
    assert_eq!(kept().as_deref(), Some(&ARCHIVE[..]));
    let file = archive(ARCHIVE, with(everybody(0), [past(A_BOB, A_BOB, now_ms() - 5, said("a secret of old"))]));
    let nowhere = |what: &str| {
        for path in w.dir.files() {
            let on_disk = fs::read(&path).unwrap();
            for secret in [&ARCHIVE[..], b"a secret of old", &file[..64]] {
                assert!(!on_disk.windows(secret.len()).any(|w| w == secret), "{what}: {}", path.display());
            }
        }
    };
    nowhere("before");
    w.phone_says(Ok(Offer::Here(file.clone())));
    w.here();
    w.reads(&id(BOB), &["a secret of old"]);
    nowhere("after");
    assert!(kept().is_none() && !w.keeps(&ARCHIVE));
}

#[test]
fn those_who_linked_before_are_told() {
    let mut w = World::linked();
    let Some(db) = w.chats() else { return };
    w.adapter = None;
    // As the last version left it.
    db.execute_batch("DROP TRIGGER stay_gone; DROP TABLE history; DROP TABLE gone; DROP TABLE left_groups;").unwrap();
    w.start();
    until("open", || w.a().settings().account.unwrap().open);
    assert_eq!(w.history(), History::NotAsked);
}

#[test]
fn old_pictures_can_be_seen() {
    use old::file_pointer::{LocatorInfo, locator_info::IntegrityCheck};
    let w = World::expecting();
    let at = w.server.photo("cat.jpg", b"a cat");
    let Some(AttachmentIdentifier::CdnKey(key)) = at.attachment_identifier.clone() else { panic!("{at:?}") };
    let locator = LocatorInfo {
        key: at.key().into(),
        size: at.size(),
        transitCdnKey: Some(key),
        transitCdnNumber: Some(3),
        integrityCheck: Some(IntegrityCheck::PlaintextHash(vec![1; 32])),
        ..Default::default()
    };
    let pointer = old::FilePointer {
        contentType: Some("image/jpeg".into()),
        fileName: Some("cat.jpg".into()),
        width: Some(4),
        height: Some(3),
        locatorInfo: MessageField::some(locator),
        ..Default::default()
    };
    let cat = old::MessageAttachment { pointer: MessageField::some(pointer), ..Default::default() };
    let m = old::StandardMessage { attachments: vec![cat], ..Default::default() };
    w.phone_sends(with(everybody(0), [past(A_BOB, A_BOB, now_ms() - 60_000, old::chat_item::Item::StandardMessage(m))]));
    w.here();
    let bob = id(BOB);
    assert_eq!(w.image(&bob, &w.newest_photo(&bob)).unwrap(), b"a cat");
}

#[test]
fn years_of_chats_come_while_others_write() {
    let w = World::expecting();
    let (bob, t, many) = (id(BOB), now_ms() - 1_000_000_000, 20_000);
    let messages = (0..many).map(|n| past(A_BOB, [A_ME, A_BOB][n as usize % 2], t + n, said(&format!("old {n}"))));
    w.phone_sends(with(everybody(0), messages));
    w.arrive(EVE, now_ms(), text("hello?"));
    until("read", || w.texts(&id(EVE)) == ["hello?"]);
    until("all there", || w.history() == History::Here);
    // It took minutes while each page read the whole chat.
    let began = Instant::now();
    let mut older: Vec<Message> = vec![];
    while older.len() < many as usize {
        let page = w.a().window(&id(ME), &bob, older.first().map(|m| &*m.key), 500).unwrap().messages;
        assert!(!page.is_empty());
        older.splice(..0, page);
    }
    assert!(older.iter().zip(t..).all(|(m, at)| m.timestamp_ms == at));
    assert!(began.elapsed() < Duration::from_secs(20));
}

#[test]
fn an_edit_that_would_lose_a_file_is_refused() {
    let w = World::expecting();
    let t = now_ms() - 1000;
    let video = old::MessageAttachment {
        pointer: MessageField::some(old::FilePointer { contentType: Some("video/mp4".into()), ..Default::default() }),
        ..Default::default()
    };
    let m = old::StandardMessage {
        text: MessageField::some(old::Text { body: "look".into(), ..Default::default() }),
        attachments: vec![video],
        ..Default::default()
    };
    w.phone_sends(with(everybody(0), [past(A_BOB, A_ME, t, old::chat_item::Item::StandardMessage(m))]));
    w.here();
    w.reads(&id(BOB), &["look", "<video Video>"]);
    let edit = Action::Edit { key: w.window(&id(BOB))[0].key.clone(), text: "see".into() };
    assert_eq!(w.a().act(&id(ME), &id(BOB), edit).unwrap_err().code, Code::NotPossible);
    assert!(w.sent().is_empty());
}

/// The real thing, as far as it goes without a network. Run it only where there is none:
/// `unshare -rn cargo test -- --ignored without_a_network`
#[test]
#[ignore]
fn the_live_link_fails_quietly_without_a_network() {
    let interfaces = fs::read_to_string("/proc/net/route").unwrap();
    assert!(interfaces.lines().count() <= 1, "there is a network here");
    let dir = Dir::new();
    let a = Adapter::open(&dir.0, Arc::new(Silent), Live).unwrap();
    a.link_device("cat").unwrap();
    until("an answer", || a.settings().busy.is_none());
    println!("{:?}", a.settings().error);
    assert!(a.settings().error.is_some_and(|e| e.starts_with("Signal: ")) && a.settings().account.is_none());
}
