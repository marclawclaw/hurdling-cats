//! Accounts on a real homeserver, given by HOMESERVER: see `homeserver.sh`. Run on one thread.
#![recursion_limit = "256"]

mod common;

use common::*;
use hurdling_cats_interface::{contract::*, *};
use hurdling_cats_matrix::{adapter::{Login, Method, Recovery}, secrets::{self, KeyIn}};
use futures_util::{StreamExt as _, stream};
use matrix_sdk::{
    Client, config::SyncSettings, encryption::EncryptionSettings,
    ruma::{TransactionId, serde::Raw, user_id, api::client::{message::send_message_event, room::create_room, session::logout_all}, events::room::message::RoomMessageEventContent},
};
use std::time::{Duration, Instant};

#[test]
#[ignore = "needs HOMESERVER"]
fn an_encrypted_chat_survives_a_restart() {
    let (alice, bob) = (Device::log_in("chat-alice", "alice"), Device::log_in("chat-bob", "bob"));
    let chat = chat(&alice, &bob);
    let c = alice.conversation(&chat).unwrap();
    assert!(c.direct, "{c:?}");

    let hello = alice.send(&chat, "hello bob");
    let seen = bob.see_text(&chat, "hello bob");
    assert!(bob.heard.count(&format!("{} {chat}", bob.me)) > 0, "bob was never told of a change");
    until("the row", || bob.conversation(&chat).filter(|c| c.preview.as_deref() == Some("hello bob") && c.unread > 0));
    bob.act(&chat, Action::MarkRead { key: seen.key.clone() });
    assert_eq!(bob.conversation(&chat).unwrap().unread, 0);
    alice.see(&chat, "that bob read it", |m| m.key == hello && m.sent == Some(Sent::Delivered));

    // Everything that can be done to a message, seen from the other side.
    let reply = Action::Send { text: "a reply".into(), reply_to: Some(seen.key.clone()), request: "r".into() };
    let key = bob.act(&chat, reply.clone());
    assert_eq!(bob.act(&chat, reply), key, "the same request sent twice");
    let got = alice.see_text(&chat, "a reply");
    assert_eq!(got.reply_to.unwrap().key, Some(hello.clone()));
    bob.act(&chat, Action::React { key: seen.key.clone(), emoji: "👍".into(), on: true });
    alice.see(&chat, "the reaction", |m| m.key == hello && m.reactions.iter().any(|r| r.emoji == "👍" && !r.mine));
    until("alice's own copy", || alice.window(&chat).messages.iter().find(|m| m.key == hello && m.can.contains(&Can::Edit)).map(drop));
    alice.act(&chat, Action::Edit { key: hello.clone(), text: "hello, bob".into() });
    assert!(bob.see_text(&chat, "hello, bob").edited);
    let gone = alice.send(&chat, "a mistake");
    bob.see_text(&chat, "a mistake");
    alice.act(&chat, Action::Delete { key: gone });
    bob.see(&chat, "the deletion", |m| m.body == Body::Deleted);
    // Alice made the room, so she may delete what others say in it.
    assert!(got.can.contains(&Can::Delete) && !got.can.contains(&Can::Edit), "{:?}", got.can);
    alice.act(&chat, Action::Delete { key: got.key });
    bob.see(&chat, "that alice deleted it", |m| m.key == key.clone().unwrap() && m.body == Body::Deleted);
    assert!(alice.adapter.members(&alice.me, &chat).unwrap().iter().any(|m| m.address == bob.me));

    let before = bob.window(&chat);
    drop(bob);
    let bob = Device::open("chat-bob");
    alice.send(&chat, "still there?");
    bob.see_text(&chat, "still there?");
    bob.see_text(&chat, "hello, bob");
    until("the messages from before", || (bob.window(&chat).messages.len() >= before.messages.len()).then_some(()));

    bob.adapter.leave(&bob.me, &chat).unwrap();
    assert!(bob.conversation(&chat).is_none());
}

/// The suite reads all history at once and compares, so history is fetched first, and a message it
/// just sent has to have reached the server before what it offers is tried.
struct Settled<'a>(&'a Device);

impl Settled<'_> {
    fn settle(&self, conversation: &str) {
        until("messages to be sent", || {
            let w = self.0.adapter.window(&self.0.me, conversation, None, MAX_WINDOW).ok()?;
            w.messages.iter().all(|m| m.sent != Some(Sent::Queued)).then_some(())
        });
        std::thread::sleep(Duration::from_millis(400));
    }
}

impl Provider for Settled<'_> {
    fn info(&self) -> Result<Info> { self.0.adapter.info() }
    fn accounts(&self) -> Result<Vec<Account>> { self.0.adapter.accounts() }
    fn conversations(&self, a: &str) -> Result<Vec<Conversation>> { self.0.adapter.conversations(a) }
    fn members(&self, a: &str, c: &str) -> Result<Vec<Sender>> { self.0.adapter.members(a, c) }
    fn window(&self, a: &str, c: &str, before: Option<&str>, limit: u32) -> Result<Window> { self.0.adapter.window(a, c, before, limit) }
    fn act(&self, a: &str, c: &str, action: Action) -> Result<Option<String>> {
        let sends = matches!(action, Action::Send { .. });
        let done = self.0.adapter.act(a, c, action)?;
        if sends {
            self.settle(c);
        }
        Ok(done)
    }
    fn open_chat(&self, a: &str, address: &str) -> Result<String> { self.0.adapter.open_chat(a, address) }
    fn accept_invite(&self, a: &str, c: &str) -> Result<()> { self.0.adapter.accept_invite(a, c) }
    fn leave(&self, a: &str, c: &str) -> Result<()> { self.0.adapter.leave(a, c) }
}

/// Reads back to the start, as someone scrolling would. Answers how many messages there are.
fn read_all(d: &Device, chat: &str) -> usize {
    let (mut before, mut all) = (None::<String>, 0);
    loop {
        let w = until("older messages", || match d.adapter.window(&d.me, chat, before.as_deref(), 40) {
            Err(e) if e.code == Code::Unavailable => None,
            w => Some(w.unwrap()),
        });
        all += w.messages.len();
        if w.older != Older::More {
            return all;
        }
        before = w.messages.first().map(|m| m.key.clone()).or(before);
    }
}

#[test]
#[ignore = "needs HOMESERVER"]
fn the_adapter_keeps_the_contract() {
    let (alice, bob) = (Device::log_in("suite-alice", "alice"), Device::log_in("suite-bob", "bob"));
    let chat = chat(&alice, &bob);
    for i in 0..120 {
        bob.send(&chat, &format!("message {i}"));
    }
    alice.see_text(&chat, "message 119");
    drop(alice);

    // A new device has none of the history yet, so it all comes from the server.
    let alice = Device::log_in("suite-alice-2", "alice");
    until("the chat", || alice.conversation(&chat));
    assert!(read_all(&alice, &chat) >= 120);
    for c in alice.adapter.conversations(&alice.me).unwrap() {
        read_all(&alice, &c.id);
    }
    let p = Settled(&alice);
    conformance::reading(&p).unwrap();
    conformance::sending(&p, &alice.me, &chat).unwrap();
    conformance::reading(&p).unwrap();
}

/// Stops or continues the homeserver's process.
fn server_process(signal: &str) {
    let pid = std::env::var("SERVER_PID").unwrap();
    assert!(std::process::Command::new("kill").args([signal, &pid]).status().unwrap().success());
}

#[test]
#[ignore = "needs HOMESERVER"]
fn no_call_waits_for_a_stuck_server() {
    let (alice, bob) = (Device::log_in("stuck-alice", "alice"), Device::log_in("stuck-bob", "bob"));
    let chat = chat(&alice, &bob);
    bob.send(&chat, "before");
    let first = alice.see_text(&chat, "before");
    // The rest of the history, so that nothing is being fetched when the server stops.
    read_all(&alice, &chat);
    drop(alice);

    server_process("-STOP");
    let started = Instant::now();
    let alice = Device::open("stuck-alice");
    until("the cached list", || alice.conversation(&chat));
    let cached = alice.see_text(&chat, "before");
    assert_eq!(cached.key, first.key);
    assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());

    // One call that does wait, beside the others.
    let mut slowest = Duration::ZERO;
    std::thread::scope(|s| {
        let slow = s.spawn(|| alice.adapter.open_chat(&alice.me, "#nowhere:localhost"));
        std::thread::sleep(Duration::from_millis(200));
        let mut timed = |what: &str, f: &dyn Fn()| {
            let t = Instant::now();
            f();
            println!("{what}: {:?}", t.elapsed());
            slowest = slowest.max(t.elapsed());
        };
        timed("accounts", &|| drop(alice.adapter.accounts().unwrap()));
        timed("conversations", &|| drop(alice.adapter.conversations(&alice.me).unwrap()));
        timed("members", &|| drop(alice.adapter.members(&alice.me, &chat).unwrap()));
        timed("window", &|| drop(alice.window(&chat)));
        timed("send", &|| drop(alice.send(&chat, "while stuck")));
        timed("react", &|| drop(alice.act(&chat, Action::React { key: first.key.clone(), emoji: "🐈".into(), on: true })));
        timed("mark read", &|| drop(alice.act(&chat, Action::MarkRead { key: first.key.clone() })));
        timed("settings", &|| drop(alice.adapter.settings()));
        let queued = alice.see_text(&chat, "while stuck");
        assert_eq!(queued.sent, Some(Sent::Queued));
        assert!(!slow.is_finished(), "open_chat answered without a server");
        server_process("-CONT");
        println!("open_chat: {:?}", slow.join().unwrap());
    });
    assert!(slowest < Duration::from_secs(1), "{slowest:?}");
    bob.see_text(&chat, "while stuck");
}

#[test]
#[ignore = "needs HOMESERVER"]
fn a_recovery_key_brings_back_old_messages() {
    // The app that made carol's keys and her recovery key, as Element would have.
    let rt = tokio::runtime::Runtime::new().unwrap();
    let element = rt.block_on(log_in_plainly("carol"));
    let key = rt.block_on(async { element.encryption().recovery().enable().await.unwrap() });
    let bob = Device::log_in("key-bob", "bob");
    let chat = bob.adapter.open_chat(&bob.me, "@carol:localhost").unwrap();
    rt.block_on(async {
        let id = matrix_sdk::ruma::RoomId::parse(&chat).unwrap();
        let once = || element.sync_once(SyncSettings::new().timeout(Duration::from_secs(1)));
        while element.get_room(&id).is_none() {
            once().await.unwrap();
        }
        element.get_room(&id).unwrap().join().await.unwrap();
        once().await.unwrap();
    });
    until("carol to join", || bob.adapter.members(&bob.me, &chat).unwrap().iter().any(|m| m.address == "@carol:localhost").then_some(()));
    bob.send(&chat, "an old secret");
    bob.see(&chat, "it accepted", |m| says(m, "an old secret") && m.sent == Some(Sent::Accepted));
    rt.block_on(async {
        for _ in 0..3 {
            element.sync_once(SyncSettings::new().timeout(Duration::from_secs(1))).await.unwrap();
        }
        element.encryption().backups().wait_for_steady_state().await.unwrap();
    });

    let carol = Device::log_in("key-carol-2", "carol");
    until("the chat", || carol.conversation(&chat));
    carol.see(&chat, "a locked message", |m| m.body == Body::Locked);
    until("to be told it isn't verified", || matches!(carol.state(), AccountState::Attention(_)).then_some(()));
    until("recovery to be offered", || carol.adapter.settings().account.filter(|a| a.recovery == Some(Recovery::Needed)));

    carol.adapter.recover("EsTc not a key".into()).unwrap();
    let s = carol.settled();
    assert_eq!(s.error.as_deref(), Some("That isn't this account's recovery key."));
    carol.adapter.recover(key).unwrap();
    assert_eq!(carol.settled().error, None);
    carol.see_text(&chat, "an old secret");
    until("to be verified", || (carol.state() == AccountState::Online).then_some(()));
    assert_eq!(carol.adapter.settings().account.unwrap().recovery, Some(Recovery::Done));
}

/// Another device of the account, with another app.
async fn log_in_plainly(user: &str) -> Client {
    let client = Client::builder().homeserver_url(server())
        .with_encryption_settings(EncryptionSettings { auto_enable_cross_signing: true, ..Default::default() })
        .build().await.unwrap();
    client.matrix_auth().login_username(user, "pw").send().await.unwrap();
    client.encryption().wait_for_e2ee_initialization_tasks().await;
    client
}

#[test]
#[ignore = "needs HOMESERVER"]
fn logging_in_and_out_leaves_nothing() {
    let d = Device::open("clean");
    let left = || std::fs::read_dir(dir("clean")).unwrap().map(|e| e.unwrap().file_name()).collect::<Vec<_>>();
    d.adapter.discover("http://matrix.example").unwrap_err();
    d.adapter.discover(&server()).unwrap();
    assert!(matches!(d.settled().login, Login::Ready { method: Method::Password, .. }));
    d.adapter.login_password("alice".into(), "wrong".into()).unwrap();
    assert_eq!(d.settled().error.as_deref(), Some("The server refused this user name and password."));
    assert!(left().is_empty(), "{:?}", left());
    drop(d);

    let d = Device::log_in("clean", "alice");
    assert_eq!(d.settled().key_in, Some(if std::env::var_os("KEYRING").is_some() { KeyIn::Keyring } else { KeyIn::File }));
    d.adapter.log_out(false).unwrap();
    assert_eq!(d.settled().error, None);
    assert!(d.adapter.accounts().unwrap().is_empty());
    assert!(left().is_empty(), "{:?}", left());

    // Ended by the server, or from another device.
    let d = Device::log_in("clean", "dave");
    tokio::runtime::Runtime::new().unwrap().block_on(async {
        log_in_plainly("dave").await.send(logout_all::v3::Request::new()).await.unwrap();
    });
    until("to be told", || matches!(d.state(), AccountState::Attention(w) if w.contains("ended")).then_some(()));
    d.adapter.log_out(false).unwrap();
    assert_eq!(d.settled().error, None);
    assert!(left().is_empty(), "{:?}", left());
}

/// The files under a directory that hold `what`.
fn holding(what: &str, dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(holding(what, &path));
        } else if std::fs::read(&path).unwrap().windows(what.len()).any(|w| w == what.as_bytes()) {
            found.push(path);
        }
    }
    found
}

#[test]
#[ignore = "needs HOMESERVER"]
fn nothing_secret_is_readable_on_disk() {
    let (alice, bob) = (Device::log_in("disk-alice", "alice"), Device::log_in("disk-bob", "bob"));
    let chat = chat(&alice, &bob);
    alice.send(&chat, "xylophone at midnight");
    bob.see_text(&chat, "xylophone at midnight");
    until("the preview", || bob.conversation(&chat).filter(|c| c.preview.as_deref() == Some("xylophone at midnight")));
    let settings = bob.adapter.settings();
    drop((alice, bob));

    let at = dir("disk-bob");
    let marker: serde_json::Value = serde_json::from_slice(&std::fs::read(at.join("account.json")).unwrap()).unwrap();
    let id = marker["id"].as_str().unwrap();
    let key = tokio::runtime::Runtime::new().unwrap().block_on(secrets::load(&at.join(id), id, settings.key_in.unwrap())).unwrap();
    let saved: serde_json::Value = secrets::unseal(&at.join(id).join("session"), &key).unwrap();
    let token = saved["session"]["password"]["access_token"].as_str().unwrap();
    // That the search finds what is there.
    assert!(holding("@bob", &at).contains(&at.join("account.json")));
    for what in ["xylophone", "midnight", token, "access_token", "alice"] {
        assert_eq!(holding(what, &at), Vec::<std::path::PathBuf>::new(), "{what}");
    }
    let hex: String = key.iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(holding(&hex, &at), Vec::<std::path::PathBuf>::new());
    use std::os::unix::fs::PermissionsExt as _;
    let mode = |p: std::path::PathBuf| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(at.join(id).join("session")), 0o600);
    match settings.key_in.unwrap() {
        KeyIn::File => assert_eq!(mode(at.join(id).join("key")), 0o600),
        KeyIn::Keyring => assert!(!at.join(id).join("key").exists()),
    }
}

#[test]
#[ignore = "needs HOMESERVER and KEYRING"]
fn a_keyring_that_is_gone_keeps_the_account() {
    if std::env::var_os("KEYRING").is_none() {
        return println!("skipped: no KEYRING");
    }
    drop(Device::log_in("ring-alice", "alice"));
    let bus = std::env::var("DBUS_SESSION_BUS_ADDRESS").unwrap();
    // SAFETY: the tests run on one thread, and no adapter is open.
    unsafe { std::env::set_var("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent") };
    let d = Device::open("ring-alice");
    until("the account to say what is wrong", || matches!(d.state(), AccountState::Attention(w) if w.contains("keyring")).then_some(()));
    assert_eq!(d.adapter.conversations(&d.me).unwrap_err().code, Code::Unavailable);
    // SAFETY: as above, and this adapter has stopped trying.
    unsafe { std::env::set_var("DBUS_SESSION_BUS_ADDRESS", bus) };
    d.adapter.retry().unwrap();
    d.online();
}

#[test]
#[ignore = "needs HOMESERVER"]
fn hundreds_of_rooms_are_listed() {
    const ROOMS: usize = 400;
    tokio::runtime::Runtime::new().unwrap().block_on(async {
        let client = log_in_plainly("erin").await;
        stream::iter(0..ROOMS).for_each_concurrent(8, |i| {
            let client = client.clone();
            async move {
                let mut request = create_room::v3::Request::new();
                request.name = Some(format!("room {i}"));
                let room = client.send(request).await.unwrap().room_id;
                let content = RoomMessageEventContent::text_plain(format!("news {i}"));
                client.send(send_message_event::v3::Request::new(room, TransactionId::new(), &content).unwrap()).await.unwrap();
            }
        }).await;
    });
    let started = Instant::now();
    let erin = Device::log_in("many", "erin");
    let complete = |erin: &Device| erin.adapter.conversations(&erin.me).is_ok_and(|all| all.len() == ROOMS
        && all.iter().all(|c| c.preview.as_deref().is_some_and(|p| p.replace("You: news", "room") == c.name))).then_some(());
    until("all rooms, named and with their news", || complete(&erin));
    println!("first sync: {:?}", started.elapsed());
    let t = Instant::now();
    erin.adapter.conversations(&erin.me).unwrap();
    println!("conversations: {:?}, announced {} times", t.elapsed(), erin.heard.count(&format!("conversations {}", erin.me)));
    assert!(t.elapsed() < Duration::from_millis(100));
    drop(erin);
    let t = Instant::now();
    let erin = Device::open("many");
    until("the cached list", || complete(&erin));
    println!("opened again: {:?}", t.elapsed());
}

#[test]
#[ignore = "needs HOMESERVER"]
fn a_message_the_server_refuses_and_a_room_that_may_only_be_read() {
    let (alice, bob) = (Device::log_in("no-alice", "alice"), Device::log_in("no-bob", "bob"));
    let chat = chat(&alice, &bob);
    let key = alice.send(&chat, &"much too long ".repeat(6000));
    let failed = |m: &Message| m.key == key && m.sent == Some(Sent::Failed { retry: true });
    assert!(alice.see(&chat, "that it failed", failed).can.contains(&Can::Delete));
    alice.act(&chat, Action::Retry { key: key.clone() });
    alice.see(&chat, "that it failed again", failed);
    let after = alice.send(&chat, "a short one");
    // The SDK keeps the order, so what follows waits until the failed one is dealt with.
    alice.act(&chat, Action::Delete { key: key.clone() });
    assert!(alice.window(&chat).messages.iter().all(|m| m.key != key));
    bob.see_text(&chat, "a short one");
    alice.see(&chat, "it accepted", |m| m.key == after && m.sent != Some(Sent::Queued));
    alice.act(&chat, Action::Edit { key: after.clone(), text: "much too long ".repeat(6000) });
    alice.see(&chat, "the refused edit taken back", |m| m.key == after && says(m, "a short one"));
    alice.send(&chat, "and on");
    bob.see_text(&chat, "and on");
    // Nobody but its author may do this here.
    let theirs = bob.see_text(&chat, "a short one");
    assert!(!theirs.can.contains(&Can::Edit));
    assert_eq!(bob.adapter.act(&bob.me, &chat, Action::Edit { key: theirs.key, text: "x".into() }).unwrap_err().code, Code::NotPossible);
    assert!(alice.window(&chat).messages.iter().any(|m| m.key == after));

    let news = tokio::runtime::Runtime::new().unwrap().block_on(async {
        let mut request = create_room::v3::Request::new();
        request.name = Some("Announcements".into());
        request.invite = vec![user_id!("@bob:localhost").to_owned()];
        let levels = serde_json::json!({ "events_default": 50 });
        request.power_level_content_override = Some(Raw::from_json_string(levels.to_string()).unwrap());
        let client = log_in_plainly("dave").await;
        let room = client.send(request).await.unwrap().room_id;
        client.send(send_message_event::v3::Request::new(room.clone(), TransactionId::new(), &RoomMessageEventContent::text_plain("hear ye")).unwrap()).await.unwrap();
        room.to_string()
    });
    let invite = until("the invite", || bob.conversation(&news));
    assert_eq!((invite.state, invite.name.as_str()), (ConversationState::Invited, "Announcements"));
    bob.adapter.accept_invite(&bob.me, &news).unwrap();
    until("the room to say it can only be read", || bob.conversation(&news).filter(|c| matches!(c.state, ConversationState::ReadOnly(_)) && c.security.starts_with("Not encrypted")));
    let heard = bob.see_text(&news, "hear ye");
    assert_eq!(heard.can, []);
    let send = Action::Send { text: "me too".into(), reply_to: None, request: "x".into() };
    assert_eq!(bob.adapter.act(&bob.me, &news, send).unwrap_err().code, Code::NotPossible);
    conformance::closed_offer_nothing(&bob.adapter).unwrap();
}
