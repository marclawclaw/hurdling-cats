//! The adapter over a stand-in for Signal's servers, and the real stores. Messages arrive as the protobufs
//! Signal's apps send.

use futures_util::StreamExt as _;
use hurdling_cats_signal::{
    Events, adapter::Adapter, chats::now_ms,
    interface::{*, Reaction as Reaction_, conformance, contract::*},
    network::{Arriving, Line, Live, Network, Trouble}, translate::chat_id,
};
use presage::{
    libsignal_service::{
        content::{ContentBody, Metadata, sync_message},
        groups_v2::Role,
        prelude::{Content, ProfileKey, Uuid},
        protocol::{Aci, ServiceId},
    },
    model::{contacts::Contact, groups::{Group, Member}, messages::Received},
    proto::{
        AttachmentPointer, BodyRange, DataMessage, EditMessage, GroupContextV2, ReceiptMessage, SyncMessage,
        body_range::AssociatedValue, data_message::{AdminDelete, Delete, Quote, Reaction},
    },
    store::{ContentsStore as _, StateStore as _, Thread},
};
use presage_store_sqlite::{OnNewIdentity, SqliteConnectOptions, SqliteStore};
use std::{
    collections::VecDeque, fs, path::{Path, PathBuf}, result::Result, sync::{Arc, Mutex, Once, atomic::{AtomicU64, Ordering::SeqCst}},
    thread::sleep, time::{Duration, Instant},
};
use tokio::sync::{mpsc, oneshot};

const ME: Uuid = Uuid::from_u128(0xaaaa);
const BOB: Uuid = Uuid::from_u128(0xbbbb);
const EVE: Uuid = Uuid::from_u128(0xeeee);
const GROUP: [u8; 32] = [7; 32];
const LEFT: [u8; 32] = [8; 32];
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
    arriving: Mutex<Option<mpsc::UnboundedSender<Received>>>,
    refuse_sending: Mutex<Option<Trouble>>,
    refuse_receiving: Mutex<Option<Trouble>>,
    unlinked: AtomicU64,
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
        // presage stores a message before it hands it on.
        Ok(Box::pin(futures_util::stream::poll_fn(move |cx| rx.poll_recv(cx)).then(move |r| {
            let store = store.clone();
            async move {
                if let Received::Content(c) = &r {
                    store.save_message(&Thread::try_from(&**c).unwrap(), (**c).clone()).await.unwrap();
                }
                r
            }
        })))
    }

    async fn send(&self, to: &Thread, body: ContentBody, timestamp: u64) -> Result<(), Trouble> {
        if let Some(trouble) = self.0.refuse_sending.lock().unwrap().clone() {
            return Err(trouble);
        }
        self.0.sent.lock().unwrap().push((to.clone(), body, timestamp));
        Ok(())
    }

    async fn find(&self, username: &str) -> Result<Option<ServiceId>, Trouble> {
        Ok((username == "eve.01").then(|| sid(EVE)))
    }

    async fn name(&self, person: Uuid, _: ProfileKey) -> Result<Option<String>, Trouble> {
        Ok((person == ME).then(|| "Marmalade".into()))
    }

    async fn unlink(&self) -> Result<(), Trouble> {
        self.0.unlinked.fetch_add(1, SeqCst);
        self.0.refuse_sending.lock().unwrap().clone().map_or(Ok(()), Err)
    }
}

fn phone(number: &str) -> serde_json::Value {
    serde_json::to_value(number.parse::<presage::libsignal_service::prelude::phonenumber::PhoneNumber>().unwrap()).unwrap()
}

fn contact(uuid: Uuid, name: &str, number: Option<&str>) -> Contact {
    Contact {
        uuid, phone_number: number.map(|n| n.parse().unwrap()), name: name.into(), verified: Default::default(), profile_key: vec![],
        expire_timer: 0, expire_timer_version: 1, inbox_position: 0, avatar: None,
    }
}

fn a_group(title: &str, members: &[Uuid]) -> Group {
    Group {
        title: title.into(), avatar: String::new(), disappearing_messages_timer: None, access_control: None, revision: 3,
        members: members.iter().map(|&m| Member {
            aci: m.into(), role: if m == BOB { Role::Administrator } else { Role::Default },
            profile_key: ProfileKey::create([1; 32]), joined_at_revision: 0, label: None, label_emoji: None,
        }).collect(),
        pending_members: vec![], requesting_members: vec![], invite_link_password: vec![], description: None,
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
        ONCE.call_once(|| if std::env::var_os("KEYRING").is_none() {
            unsafe { std::env::set_var("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent") }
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
        until("linked", || self.online());
    }

    fn online(&self) -> bool {
        self.a().accounts().unwrap().iter().any(|a| a.state == AccountState::Online) && self.a().settings().busy.is_none()
    }

    fn a(&self) -> &Adapter {
        self.adapter.as_ref().unwrap()
    }

    fn arrive(&self, from: Uuid, ts: u64, body: impl Into<ContentBody>) {
        let content = content(from, ts, body);
        self.server.arriving.lock().unwrap().as_ref().unwrap().send(Received::Content(content.into())).unwrap();
    }

    fn window(&self, chat: &str) -> Vec<Message> {
        self.a().window(&id(ME), chat, None, 50).map(|w| w.messages).unwrap_or_default()
    }

    fn act(&self, chat: &str, action: Action) -> Option<String> {
        self.a().act(&id(ME), chat, action).unwrap()
    }

    fn say(&self, chat: &str, text: &str) -> String {
        self.act(chat, Action::Send { text: text.into(), reply_to: None, request: format!("{text}{}", now_ms()) }).unwrap()
    }

    fn message(&self, chat: &str, key: &str) -> Message {
        self.window(chat).into_iter().find(|m| m.key == key).unwrap_or_else(|| panic!("no {key}"))
    }

    fn texts(&self, chat: &str) -> Vec<String> {
        self.window(chat).iter().map(|m| match &m.body {
            Body::Text { plain, .. } => plain.clone(),
            Body::Media { kind, name, .. } => format!("<{kind} {name}>"),
            other => format!("{other:?}"),
        }).collect()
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
    let at = presage_chrono(ts);
    Content {
        metadata: Metadata {
            sender: sid(from), destination: sid(ME), sender_device: 1u32.try_into().unwrap(), pni_verified: None,
            client_timestamp: at, server_timestamp: at, needs_receipt: false, unidentified_sender: false, was_plaintext: false, server_guid: None,
        },
        body: body.into(),
    }
}

fn presage_chrono(ts: u64) -> chrono::DateTime<chrono::Utc> {
    chrono::DateTime::from_timestamp_millis(ts as i64).unwrap()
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
    until("all there", || w.window(&id(BOB)).len() == 20 && w.window(&group()).len() == 20);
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
    assert_eq!(a("bob tabby").unwrap(), id(BOB));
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
    w.arrive(EVE, t, in_group(DataMessage {
        body: Some("🐈 \u{fffc} look".into()),
        body_ranges: vec![BodyRange { start: Some(3), length: Some(1), associated_value: Some(AssociatedValue::MentionAciBinary(ME.as_bytes().to_vec())) }],
        attachments: vec![AttachmentPointer { content_type: Some("image/png".into()), file_name: Some("cat.png".into()), ..Default::default() }],
        ..Default::default()
    }));
    until("own name", || w.a().accounts().unwrap()[0].name.is_some());
    until("two rows", || w.window(&g).len() == 2);
    let texts = w.texts(&g);
    assert!(texts[0] == format!("🐈 @{} look", id(ME)) || texts[0] == "🐈 @Marmalade look", "{texts:?}");
    assert_eq!(texts[1], "<image cat.png>");
    assert!(w.window(&g)[1].can.is_empty());
    let c = w.conversation(&g);
    assert_eq!((c.unread, c.mentions), (1, 1));

    let on_first = |emoji: &str, remove| in_group(DataMessage {
        reaction: Some(Reaction { emoji: Some(emoji.into()), remove: Some(remove), target_author_aci_binary: aci(EVE), target_sent_timestamp: Some(t), ..Default::default() }),
        ..Default::default()
    });
    w.arrive(BOB, t + 1, on_first("😻", false));
    w.arrive(BOB, t + 2, on_first("🙀", false));
    until("one reaction a person", || w.window(&g)[0].reactions == [Reaction_ { emoji: "🙀".into(), count: 1, mine: false }]);
    w.arrive(BOB, t + 3, on_first("🙀", true));
    until("taken back", || w.window(&g)[0].reactions.is_empty());

    // An edit, and an answer that names the message by the edit.
    w.arrive(EVE, t + 4, EditMessage { target_sent_timestamp: Some(t), data_message: Some(in_group(text("edited"))) });
    until("edited", || w.window(&g)[0].edited && w.texts(&g)[0] == "edited");
    w.arrive(BOB, t + 5, EditMessage { target_sent_timestamp: Some(t), data_message: Some(in_group(text("not mine to edit"))) });
    w.arrive(BOB, t + 6, in_group(DataMessage {
        quote: Some(Quote { id: Some(t + 4), author_aci_binary: aci(EVE), text: Some("as I say".into()), ..Default::default() }), ..text("answer")
    }));
    until("answer", || w.window(&g).len() == 3);
    let m = w.window(&g);
    assert_eq!(w.texts(&g)[0], "edited");
    let q = m[2].reply_to.as_ref().unwrap();
    assert_eq!((q.key.as_ref(), q.sender.as_deref(), q.preview.as_deref()), (Some(&m[0].key), Some("+41790000000"), Some("edited")));

    // Only its author can take a message back, or an admin, which Bob is and Eve is not.
    let delete = |ts| in_group(DataMessage { delete: Some(Delete { target_sent_timestamp: Some(ts) }), ..Default::default() });
    let admin = |who, ts| in_group(DataMessage {
        admin_delete: Some(AdminDelete { target_author_aci_binary: aci(who), target_sent_timestamp: Some(ts) }), ..Default::default()
    });
    w.arrive(EVE, t + 7, delete(t + 6));
    w.arrive(EVE, t + 8, admin(BOB, t + 6));
    w.arrive(BOB, t + 9, admin(EVE, t));
    until("deleted, with its picture", || w.window(&g).len() == 2 && w.window(&g)[0].body == Body::Deleted);
    assert_eq!(w.texts(&g)[1], "answer");
    w.arrive(BOB, t + 10, delete(t + 6));
    until("both deleted", || w.window(&g).iter().all(|m| m.body == Body::Deleted));

    // Never what can be seen once, not even its name.
    w.arrive(BOB, t + 11, DataMessage {
        is_view_once: Some(true), attachments: vec![AttachmentPointer { file_name: Some("secret.png".into()), ..Default::default() }], ..Default::default()
    });
    until("said", || matches!(&w.window(&id(BOB))[..], [m] if matches!(&m.body, Body::Unsupported(s) if !s.contains("secret"))));
}


#[test]
fn only_members_write_to_a_group() {
    let w = World::linked();
    let stranger = Uuid::from_u128(0x5555);
    w.arrive(stranger, now_ms() - 2, in_group(text("let me in")));
    w.arrive(BOB, now_ms() - 1, in_group(text("hello")));
    w.reads(&group(), &["hello"]);
    // Nor may anyone but us say what we did.
    w.arrive(BOB, now_ms(), sync(sync_message::Content::Sent(sync_message::Sent {
        destination_service_id: Some(id(EVE)), timestamp: Some(1), message: Some(text("forged")), ..Default::default()
    })));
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
    let key = w.act(&g, Action::Send { text: "meow".into(), reply_to: Some(theirs.clone()), request: "1".into() }).unwrap();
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
    assert_eq!((m.body.as_deref(), m.timestamp, q.id, q.author_aci.clone(), q.text.as_deref()), (Some("meow"), Some(ts), Some(t), Some(id(EVE)), Some("meow?")));
    let edit = |n: usize| { let ContentBody::EditMessage(e) = &sent[n].1 else { panic!() }; (e.target_sent_timestamp.unwrap(), e.data_message.clone().unwrap(), sent[n].2) };
    let (first, second) = (edit(1), edit(2));
    // Each edit names the one before it, and says the group, which presage adds only to new messages.
    assert_eq!((first.0, second.0), (ts, first.2));
    assert_eq!((second.1.body.as_deref(), second.1.group_v2.unwrap().revision), (Some("purr!"), Some(3)));
    let ContentBody::DataMessage(m) = &sent[3].1 else { panic!() };
    let r = m.reaction.as_ref().unwrap();
    assert_eq!((r.emoji.as_deref(), r.remove, r.target_author_aci.clone(), r.target_sent_timestamp), (Some("😻"), Some(false), Some(id(EVE)), Some(t)));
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
    assert_eq!((w.sent()[1].0.clone(), s.read.iter().map(|r| r.timestamp.unwrap()).collect::<Vec<_>>()), (Thread::Contact(sid(ME)), vec![ts + 10, ts + 11]));
    let ContentBody::ReceiptMessage(r) = &w.sent()[2].1 else { panic!() };
    assert_eq!((w.sent()[2].0.clone(), r.r#type, r.timestamp.clone()), (Thread::Contact(sid(BOB)), Some(1), vec![ts + 10, ts + 11]));

    // Read on the phone.
    w.arrive(ME, ts + 20, SyncMessage {
        read: vec![sync_message::Read { sender_aci_binary: aci(BOB), timestamp: Some(ts + 12), ..Default::default() }], ..Default::default()
    });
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
    w.arrive(ME, t, sync(sync_message::Content::Sent(sync_message::Sent {
        destination_service_id: Some(id(BOB)), timestamp: Some(t), message: Some(text("from the phone")), ..Default::default()
    })));
    w.arrive(BOB, t + 1, text("got it"));
    w.reads(&bob, &["from the phone", "got it"]);
    let m = &w.window(&bob)[0];
    assert!(m.sender.me && m.sent == Some(Sent::Accepted));
    use presage::proto::{AddressableMessage, ConversationIdentifier, addressable_message::Author, conversation_identifier::Identifier};
    w.arrive(ME, t + 2, sync(sync_message::Content::DeleteForMe(sync_message::DeleteForMe {
        message_deletes: vec![sync_message::delete_for_me::MessageDeletes {
            conversation: Some(ConversationIdentifier { identifier: Some(Identifier::ThreadServiceId(id(BOB))) }),
            messages: vec![AddressableMessage { author: Some(Author::AuthorServiceId(id(BOB))), sent_timestamp: Some(t + 1) }],
        }],
        ..Default::default()
    })));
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
    w.arrive(ME, t, sync(sync_message::Content::Sent(sync_message::Sent {
        destination_service_id: Some(id(BOB)), timestamp: Some(t + 1), message: Some(soon("old")), expiration_start_timestamp: Some(t + 1), ..Default::default()
    })));
    w.arrive(BOB, t + 2, text("still here"));
    w.reads(&bob, &["still here"]);

    // It runs on while the adapter doesn't.
    w.arrive(BOB, t + 3, soon("before the restart"));
    w.reads(&bob, &["still here", "before the restart"]);
    w.act(&bob, Action::MarkRead { key: w.window(&bob)[1].key.clone() });
    w.adapter = None;
    sleep(Duration::from_millis(1100));
    w.start();
    until("open", || w.online());
    assert_eq!(w.texts(&bob), ["still here"]);

    w.arrive(BOB, t + 4, DataMessage { flags: Some(2), expire_timer: Some(86_400), expire_timer_version: Some(3), ..Default::default() });
    until("said", || w.window(&bob).last().unwrap().body == Body::Notice("Messages now disappear 1 day after they are read.".into()));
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
    until("put back", || { let m = w.message(&bob, &kept); m.body == Body::text("kept") && !m.edited });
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
    let second = w.say(&bob, "second");
    sleep(Duration::from_millis(200));
    assert!(w.message(&bob, &first).sent == Some(Sent::Queued) && w.sent().is_empty());
    // Not even a restart loses them, and they keep their order.
    w.start();
    until("offline", || w.a().accounts().unwrap().iter().any(|a| matches!(a.state, AccountState::Offline(_))));
    *w.server.refuse_receiving.lock().unwrap() = None;
    until("sent", || w.message(&bob, &second).sent == Some(Sent::Accepted));
    let texts: Vec<_> = w.sent().into_iter().map(|(_, b, _)| match b { ContentBody::DataMessage(m) => m.body, _ => None }).collect();
    assert_eq!(texts, [Some("first".into()), Some("second".into())]);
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
    let look = |w: &World| for file in w.dir.files() {
        let bytes = fs::read(&file).unwrap();
        for word in ["marmalade", "tortoiseshell", "Kittens", "Tabby", "secret-password"] {
            assert!(!bytes.windows(word.len()).any(|b| b == word.as_bytes()), "{word} is in {}", file.display());
        }
        assert!(!bytes.starts_with(b"SQLite format 3"), "{} is not encrypted", file.display());
    };
    look(&w);
    w.adapter = None;
    look(&w);

    // One that presage had stored, and the adapter not yet taken, when it stopped.
    if std::env::var_os("KEYRING").is_none() {
        let account = w.dir.files().into_iter().find(|f| f.ends_with("signal.db")).unwrap();
        let secret = fs::read(account.with_file_name("key")).unwrap();
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
            let options = SqliteConnectOptions::new().filename(&account).pragma("key", format!("\"x'{}'\"", hex(&secret)));
            let store = SqliteStore::open_with_options(options, OnNewIdentity::Trust).await.unwrap();
            let bobs = Thread::Contact(sid(BOB));
            assert_eq!(store.messages(&bobs, ..).await.unwrap().count(), 0, "presage keeps a second copy");
            store.save_message(&bobs, content(BOB, t + 1, text("left behind"))).await.unwrap();
            presage::store::Store::close(&store).await.unwrap();
        });
        w.start();
        until("open", || w.online());
        w.reads(&bob, &["marmalade", "left behind", "tortoiseshell"]);
    }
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
    let send = Action::Send { text: "x".into(), reply_to: None, request: "x".into() };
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
