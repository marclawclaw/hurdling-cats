//! Accounts on a real homeserver, given by HOMESERVER: see `homeserver.sh`. Run on one thread.
#![recursion_limit = "256"]

mod common;

use base64::{Engine as _, prelude::BASE64_STANDARD};
use common::*;
use futures_util::{StreamExt as _, stream};
use hurdling_cats_interface::{contract::*, *};
use hurdling_cats_matrix::{
    adapter::{Login, Method, Recovery},
    secrets::{self, KeyIn},
    verify::Verification,
};
use matrix_sdk::{
    Client, Room,
    config::SyncSettings,
    encryption::EncryptionSettings,
    ruma::{
        OwnedRoomId, RoomId, TransactionId,
        api::client::{
            message::send_message_event,
            room::{Visibility, create_room},
            session::logout_all,
        },
        events::room::message::RoomMessageEventContent,
        serde::Raw,
        user_id,
    },
};
use std::{
    io::{Read as _, Write as _},
    net::{Shutdown, TcpListener, TcpStream},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

#[test]
#[ignore = "needs HOMESERVER"]
fn an_encrypted_chat_survives_a_restart() {
    let (alice, bob) = (Device::log_in("chat-alice", "alice"), Device::log_in("chat-bob", "bob"));
    let chat = chat(&alice, &bob);
    let c = alice.conversation(&chat).unwrap();
    assert_eq!((c.kind, c.peer.as_ref()), (Kind::Direct, Some(&bob.me)), "{c:?}");

    let hello = alice.send(&chat, "hello bob");
    let seen = bob.see_text(&chat, "hello bob");
    assert!(bob.heard.count(&format!("{} {chat}", bob.me)) > 0, "bob was never told of a change");
    until("the row", || bob.conversation(&chat).filter(|c| c.preview.as_deref() == Some("hello bob") && c.unread > 0));
    bob.act(&chat, Action::MarkRead { key: seen.key.clone() });
    assert_eq!(bob.conversation(&chat).unwrap().unread, 0);
    alice.see(&chat, "that bob read it", |m| m.key == hello && m.sent == Some(Sent::Delivered));

    // Everything that can be done to a message, seen from the other side.
    let reply = Action::Send { text: "a reply".into(), reply_to: Some(seen.key.clone()), request: "r".into(), run: bob.run(), image: None };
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
    fn info(&self) -> Result<Info> {
        self.0.adapter.info()
    }
    fn accounts(&self) -> Result<Vec<Account>> {
        self.0.adapter.accounts()
    }
    fn conversations(&self, a: &str) -> Result<Vec<Conversation>> {
        self.0.adapter.conversations(a)
    }
    fn spaces(&self, a: &str) -> Result<Vec<Space>> {
        self.0.adapter.spaces(a)
    }
    fn threads(&self, a: &str, c: &str) -> Result<Vec<Message>> {
        self.0.adapter.threads(a, c)
    }
    fn members(&self, a: &str, c: &str) -> Result<Vec<Member>> {
        self.0.adapter.members(a, c)
    }
    fn window(&self, a: &str, c: &str, before: Option<&str>, limit: u32) -> Result<Window> {
        self.0.adapter.window(a, c, before, limit)
    }
    fn image(&self, a: &str, c: &str, key: &str) -> Result<String> {
        self.0.adapter.image(a, c, key)
    }
    fn act(&self, a: &str, c: &str, action: Action) -> Result<Option<String>> {
        let sends = matches!(action, Action::Send { .. });
        let done = self.0.adapter.act(a, c, action)?;
        if sends {
            self.settle(c);
        }
        Ok(done)
    }
    fn open_chat(&self, a: &str, address: &str) -> Result<String> {
        self.0.adapter.open_chat(a, address)
    }
    fn create_group(&self, a: &str, name: &str) -> Result<String> {
        self.0.adapter.create_group(a, name)
    }
    fn invite(&self, a: &str, c: &str, addresses: &[String]) -> Result<()> {
        self.0.adapter.invite(a, c, addresses)
    }
    fn invite_link(&self, a: &str, c: &str) -> Result<InviteLink> {
        self.0.adapter.invite_link(a, c)
    }
    fn accept_invite(&self, a: &str, c: &str) -> Result<()> {
        self.0.adapter.accept_invite(a, c)
    }
    fn leave(&self, a: &str, c: &str) -> Result<()> {
        self.0.adapter.leave(a, c)
    }
    fn manage(&self, a: &str, c: &str, change: Change) -> Result<()> {
        self.0.adapter.manage(a, c, change)
    }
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
    conformance::members_managed(&p, &alice.me, "@carol:localhost").unwrap();
    // A thread is a conversation too, once it has begun.
    bob.send(&chat, "something to talk about");
    let root = alice.see_text(&chat, "something to talk about").key;
    let thread = alice.act(&chat, Action::Thread { key: root }).unwrap();
    conformance::send_once(&p, &alice.me, &thread).unwrap();
    conformance::can_matches_act(&p, &alice.me, &thread).unwrap();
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
    // Not their usual chat, which has messages this device can't read: see the next test.
    let chat = group(&alice, &bob, "stuck");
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
fn a_chat_with_locked_messages_shows_without_the_server() {
    let (alice, bob) = (Device::log_in("locked-alice", "alice"), Device::log_in("locked-bob", "bob"));
    let chat = chat(&alice, &bob);
    for i in 0..3 {
        bob.send(&chat, &format!("too early {i}"));
    }
    alice.see_text(&chat, "too early 2");
    let new = Device::log_in("locked-alice-2", "alice");
    until("the chat", || new.conversation(&chat));
    let locked = |w: &Window| w.messages.iter().filter(|m| m.body == Body::Locked).count();
    until("locked messages", || (locked(&new.window(&chat)) >= 3).then_some(()));
    // Bob has to know the new device first.
    let mut n = 0;
    until("a message that it can read", || {
        n += 1;
        bob.send(&chat, &format!("cached {n}"));
        std::thread::sleep(Duration::from_secs(1));
        new.window(&chat).messages.iter().any(|m| matches!(&m.body, Body::Text { plain, .. } if plain.starts_with("cached"))).then_some(())
    });
    bob.act(&chat, Action::Edit { key: bob.see_text(&chat, &format!("cached {n}")).key, text: "cached and edited".into() });
    let last = new.see_text(&chat, "cached and edited");
    read_all(&new, &chat);
    drop(new);

    server_process("-STOP");
    let new = Device::open("locked-alice-2");
    until("the cached list", || new.conversation(&chat));
    let started = Instant::now();
    let w = new.window(&chat);
    let took = started.elapsed();
    server_process("-CONT");
    println!("window: {took:?}\n{}", text_ui::render(&w));
    assert!(took < Duration::from_secs(4), "{took:?}");
    // After a restart only the newest part is held.
    assert!(locked(&w) >= 1);
    let cached = w.messages.last().unwrap();
    assert!(says(cached, "cached and edited") && cached.edited && cached.key == last.key, "{cached:?}");
    // Then the timeline opens, and what can be done comes back.
    new.see(&chat, "the opened chat", |m| m.key == last.key && m.can.contains(&Can::React));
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
    let client = Client::builder()
        .homeserver_url(server())
        .with_encryption_settings(EncryptionSettings { auto_enable_cross_signing: true, ..Default::default() })
        .build()
        .await
        .unwrap();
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
    let note = (at.join("unused"), vec![]);
    let (key, _) =
        tokio::runtime::Runtime::new().unwrap().block_on(secrets::load(&at.join(id), id, settings.key_in.unwrap(), note)).unwrap();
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
    // An error would hide that behind "the adapter isn't running".
    assert!(d.adapter.conversations(&d.me).unwrap().is_empty() && d.adapter.spaces(&d.me).unwrap().is_empty());
    assert_eq!(d.adapter.conversations("@nobody:localhost").unwrap_err().code, Code::NotFound);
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
        stream::iter(0..ROOMS)
            .for_each_concurrent(8, |i| {
                let client = client.clone();
                async move {
                    let mut request = create_room::v3::Request::new();
                    request.name = Some(format!("room {i}"));
                    let room = client.send(request).await.unwrap().room_id;
                    let content = RoomMessageEventContent::text_plain(format!("news {i}"));
                    client.send(send_message_event::v3::Request::new(room, TransactionId::new(), &content).unwrap()).await.unwrap();
                }
            })
            .await;
    });
    let started = Instant::now();
    let erin = Device::log_in("many", "erin");
    let complete = |erin: &Device| {
        erin.adapter
            .conversations(&erin.me)
            .is_ok_and(|all| {
                all.len() == ROOMS && all.iter().all(|c| c.preview.as_deref().is_some_and(|p| p.replace("You: news", "room") == c.name))
            })
            .then_some(())
    };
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
        let levels = serde_json::json!({ "events_default": 50, "invite": 50 });
        request.power_level_content_override = Some(Raw::from_json_string(levels.to_string()).unwrap());
        let client = log_in_plainly("dave").await;
        let room = client.send(request).await.unwrap().room_id;
        client
            .send(
                send_message_event::v3::Request::new(room.clone(), TransactionId::new(), &RoomMessageEventContent::text_plain("hear ye"))
                    .unwrap(),
            )
            .await
            .unwrap();
        room.to_string()
    });
    let invite = until("the invite", || bob.conversation(&news));
    assert_eq!((invite.state, invite.name.as_str()), (ConversationState::Invited, "Announcements"));
    bob.adapter.accept_invite(&bob.me, &news).unwrap();
    let news_row = until("the room to say it can only be read", || {
        bob.conversation(&news).filter(|c| matches!(c.state, ConversationState::ReadOnly(_)) && c.security.starts_with("Not encrypted"))
    });
    assert_eq!(news_row.invites, Invites::None);
    assert_eq!(bob.adapter.invite(&bob.me, &news, &["@carol:localhost".into()]).unwrap_err().code, Code::NotPossible);
    let heard = bob.see_text(&news, "hear ye");
    assert_eq!(heard.can, []);
    let send = Action::Send { text: "me too".into(), reply_to: None, request: "x".into(), run: bob.run(), image: None };
    assert_eq!(bob.adapter.act(&bob.me, &news, send).unwrap_err().code, Code::NotPossible);
    conformance::closed_offer_nothing(&bob.adapter).unwrap();
}

#[test]
#[ignore = "needs HOMESERVER"]
fn threads_are_conversations_of_their_own() {
    let (alice, bob) = (Device::log_in("thread-alice", "alice"), Device::log_in("thread-bob", "bob"));
    let bob2 = Device::log_in("thread-bob-2", "bob");
    let chat = chat(&alice, &bob);
    alice.send(&chat, "who feeds the cats?");
    let root = bob.see_text(&chat, "who feeds the cats?");
    bob.act(&chat, Action::MarkRead { key: root.key.clone() });
    let thread = bob.act(&chat, Action::Thread { key: root.key.clone() }).unwrap();
    assert!(bob.window(&thread).messages.is_empty());
    assert!(bob.window(&chat).messages.iter().all(|m| m.thread.is_none()), "asking for a thread started one");
    bob.send(&thread, "I do");

    let same = |m: &Message| m.thread.as_ref().is_some_and(|t| t.conversation == thread && t.count == 1 && t.unread == 1);
    let on = alice.see(&chat, "the thread", same);
    assert!(says(&on, "who feeds the cats?"));
    let reply = alice.see_text(&thread, "I do");
    assert!(alice.window(&chat).messages.iter().all(|m| !says(m, "I do")), "the chat shows what is in its thread");
    assert!(!reply.can.contains(&Can::Thread) && reply.can.contains(&Can::Reply));
    assert!(alice.heard.count(&format!("{} {thread}", alice.me)) > 0, "alice was never told of the thread");
    let c = until("the unread thread", || alice.conversation(&chat).filter(|c| c.unread_threads == 1));
    assert_eq!((c.unread, c.mentions), (0, 1), "{c:?}");

    // It outlives the adapter, whatever was opened before.
    drop(alice);
    let alice = Device::open("thread-alice");
    until("the unread thread again", || alice.conversation(&chat).filter(|c| c.unread_threads == 1));
    let listed = alice.adapter.threads(&alice.me, &chat).unwrap();
    assert_eq!(listed.iter().filter_map(|m| m.thread.as_ref()).map(|t| &t.conversation).collect::<Vec<_>>(), [&thread]);
    assert!(alice.window(&thread).read_to.is_none());
    let reply = alice.see_text(&thread, "I do");
    alice.act(&thread, Action::MarkRead { key: reply.key.clone() });
    assert_eq!(alice.conversation(&chat).unwrap().unread_threads, 0);
    assert_eq!(alice.window(&thread).read_to, Some(reply.key.clone()));
    bob.see(&thread, "that alice read it", |m| m.sent == Some(Sent::Delivered));

    alice.act(
        &thread,
        Action::Send { text: "thank you".into(), reply_to: Some(reply.key.clone()), request: "r".into(), run: alice.run(), image: None },
    );
    let answer = bob.see_text(&thread, "thank you");
    assert!(answer.reply_to.is_some_and(|q| q.key.is_some()), "a reply in a thread lost what it replies to");
    for d in [&bob, &bob2] {
        until("both of bob's devices to have it unread", || d.conversation(&chat).filter(|c| c.unread_threads == 1));
    }
    bob.act(&thread, Action::MarkRead { key: answer.key });
    until("bob's other device to know he read it", || bob2.conversation(&chat).filter(|c| c.unread_threads == 0));

    for i in 0..70 {
        alice.send(&thread, &format!("cat {i}"));
    }
    bob.see_text(&thread, "cat 69");
    let new = Device::log_in("thread-bob-3", "bob");
    until("the chat", || new.conversation(&chat));
    assert_eq!(read_all(&new, &thread), 72);
    let new_root = new.see(&chat, "the whole thread", |m| m.thread.as_ref().is_some_and(|t| t.conversation == thread && t.count == 72));
    assert_eq!(new_root.key, root.key);
    assert_eq!(new.adapter.leave(&new.me, &thread).unwrap_err().code, Code::NotPossible);
    assert_eq!(new.adapter.members(&new.me, &thread).unwrap().len(), 2);
}

/// Passes connections on to the homeserver, but gives the first one that asks for `what` this answer, and cuts it.
fn server_that_refuses(what: &'static str, answer: &'static str) -> (String, Arc<AtomicBool>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let (address, server) = (listener.local_addr().unwrap(), server().trim_start_matches("http://").to_owned());
    let refused = Arc::new(AtomicBool::new(false));
    let seen = refused.clone();
    std::thread::spawn(move || {
        for client in listener.incoming() {
            let (mut client, seen) = (client.unwrap(), seen.clone());
            let mut server = TcpStream::connect(&server).unwrap();
            let (mut back, mut answers) = (client.try_clone().unwrap(), server.try_clone().unwrap());
            std::thread::spawn(move || {
                let _ = std::io::copy(&mut answers, &mut back);
                let _ = back.shutdown(Shutdown::Both);
            });
            std::thread::spawn(move || {
                let mut data = vec![0; 1 << 16];
                while let Ok(n @ 1..) = client.read(&mut data) {
                    let asked = String::from_utf8_lossy(&data[..n]).contains(what);
                    if asked && !seen.swap(true, Ordering::SeqCst) {
                        let _ = client.write_all(answer.as_bytes());
                        break;
                    }
                    if server.write_all(&data[..n]).is_err() {
                        break;
                    }
                }
                let _ = (client.shutdown(Shutdown::Both), server.shutdown(Shutdown::Both));
            });
        }
    });
    (format!("http://{address}"), refused)
}

#[test]
#[ignore = "needs HOMESERVER"]
fn a_read_receipt_that_got_lost_is_sent_again() {
    let (proxy, dropped) = server_that_refuses("/receipt/m.read/", "");
    let (alice, bob) = (Device::log_in_at("lost-alice", "alice", &proxy), Device::log_in("lost-bob", "bob"));
    let chat = chat(&alice, &bob);
    bob.send(&chat, "the root");
    let root = alice.see_text(&chat, "the root");
    let thread = bob.act(&chat, Action::Thread { key: bob.see_text(&chat, "the root").key }).unwrap();
    bob.send(&thread, "did this arrive?");
    let reply = alice.see_text(&thread, "did this arrive?");
    assert!(root.can.contains(&Can::Thread));
    alice.act(&thread, Action::MarkRead { key: reply.key });
    until("the receipt to be dropped", || dropped.load(Ordering::SeqCst).then_some(()));
    // The connection as a whole stays up, or reconnecting would send it.
    assert!(matches!(alice.state(), AccountState::Online | AccountState::Attention(_)), "{:?}", alice.state());
    bob.see(&thread, "that alice read it", |m| m.sent == Some(Sent::Delivered));
}

/// The adapter doesn't look into files, so these only need to be recognised.
fn picture(of: &str, size: usize) -> Vec<u8> {
    of.bytes().cycle().take(size).collect()
}

fn attach(name: &str, file: &[u8]) -> Option<NewImage> {
    Some(NewImage { name: name.into(), mime: "image/png".into(), width: 4, height: 3, data: BASE64_STANDARD.encode(file) })
}

fn image(d: &Device, chat: &str, key: &str) -> Vec<u8> {
    BASE64_STANDARD.decode(d.adapter.image(&d.me, chat, key).unwrap()).unwrap()
}

fn shows(m: &Message, name: &str, caption: Option<&str>) -> bool {
    let size = Some(Size { width: 4, height: 3 });
    m.body == Body::Media { kind: "image".into(), name: name.into(), caption: caption.map(Into::into), image: size, file: None }
}

/// A group that both are in, with nothing in it that alice's other devices can't read.
fn group(alice: &Device, bob: &Device, name: &str) -> String {
    let chat = alice.adapter.create_group(&alice.me, name).unwrap();
    alice.adapter.invite(&alice.me, &chat, std::slice::from_ref(&bob.me)).unwrap();
    until("the invite", || bob.conversation(&chat));
    bob.adapter.accept_invite(&bob.me, &chat).unwrap();
    until("bob to be in", || alice.adapter.members(&alice.me, &chat).ok()?.iter().any(|m| m.address == bob.me).then_some(()));
    chat
}

/// Whether any file of the server, or of the adapters here, has this in it.
fn on_disk(text: &str) -> bool {
    let all = std::path::PathBuf::from(std::env::var("LIVE_DIR").unwrap()).parent().unwrap().to_owned();
    // In a process of its own, as SQLite loses its locks when its own process closes the file.
    let found = std::process::Command::new("grep").args(["-rqaF", text]).arg(all).status().unwrap();
    found.success()
}

#[test]
#[ignore = "needs HOMESERVER"]
fn pictures_go_both_ways() {
    const SECRET: &str = "nobody but alice and bob may read this";
    let (alice, bob) = (Device::log_in("picture-alice", "alice"), Device::log_in("picture-bob", "bob"));
    let chat = group(&alice, &bob, "pictures");
    bob.send(&chat, "where is the cat?");
    let question = alice.see_text(&chat, "where is the cat?");

    let cat = picture(SECRET, 1 << 20);
    let reply = Action::Send {
        text: "in the box".into(),
        reply_to: Some(question.key.clone()),
        request: "cat".into(),
        run: alice.run(),
        image: attach("cat.png", &cat),
    };
    let started = Instant::now();
    let key = alice.act(&chat, reply.clone()).unwrap();
    println!("send: {:?}", started.elapsed());
    assert_eq!(alice.act(&chat, reply), Some(key.clone()), "the same request sent twice");
    assert!(shows(&alice.see(&chat, "the local echo", |m| m.key == key), "cat.png", Some("in the box")));
    assert!(image(&alice, &chat, &key) == cat, "another file came back");
    let seen = bob.see(&chat, "the picture", |m| shows(m, "cat.png", Some("in the box")));
    assert!(seen.reply_to.is_some_and(|q| q.key.is_some()), "the picture lost what it replies to");
    assert!(image(&bob, &chat, &seen.key) == cat, "another file arrived");
    assert!(bob.conversation(&chat).unwrap().preview.unwrap().contains("in the box"));
    alice.see(&chat, "it accepted", |m| m.key == key && m.sent != Some(Sent::Queued));
    assert!(image(&alice, &chat, &key) == cat, "another file came back once it was sent");

    // Without words, and in a thread.
    let thread = bob.act(&chat, Action::Thread { key: seen.key.clone() }).unwrap();
    let paw = picture(SECRET, 5000);
    let send = |who: &Device, request: &str, text: &str, file: &[u8]| Action::Send {
        text: text.into(),
        reply_to: None,
        request: request.into(),
        run: who.run(),
        image: attach("paw.png", file),
    };
    bob.act(&thread, send(&bob, "paw", "", &paw));
    let got = alice.see(&thread, "the picture in the thread", |m| shows(m, "paw.png", None));
    assert!(image(&alice, &thread, &got.key) == paw, "another file arrived in the thread");
    assert!(!alice.window(&chat).messages.iter().any(|m| shows(m, "paw.png", None)), "the chat shows what is in its thread");
    assert_eq!(alice.window(&chat).messages.iter().filter(|m| shows(m, "cat.png", Some("in the box"))).count(), 1);

    let refused = |key: &str| alice.adapter.image(&alice.me, &chat, key).unwrap_err().code;
    assert_eq!((refused("nothing"), refused(&question.key)), (Code::NotFound, Code::NotPossible));
    let too_large = alice.adapter.act(&alice.me, &chat, send(&alice, "large", "", &picture(SECRET, MAX_IMAGE + 1)));
    assert_eq!(too_large.unwrap_err().code, Code::Invalid);
    assert_eq!(
        alice
            .adapter
            .act(
                &alice.me,
                &chat,
                Action::Send { text: " ".into(), reply_to: None, request: "empty".into(), run: alice.run(), image: None }
            )
            .unwrap_err()
            .code,
        Code::Invalid
    );

    // Neither the server nor what is kept here holds the file as it is, and a room that isn't encrypted shows that we'd see it.
    assert!(!on_disk(SECRET), "the picture is on disk, readable");
    tokio::runtime::Runtime::new().unwrap().block_on(async {
        log_in_plainly("dave").await.media().upload(&"image/png".parse().unwrap(), picture(SECRET, 5000), None).await.unwrap()
    });
    assert!(on_disk(SECRET));

    alice.act(&chat, Action::Delete { key: key.clone() });
    bob.see(&chat, "the deletion", |m| m.key == seen.key && m.body == Body::Deleted);
    assert_eq!(refused(&key), Code::NotPossible);
    // The suite reads all chats of alice's at once, and a new device of hers would have to fetch the thread first.
    alice.adapter.leave(&alice.me, &chat).unwrap();
}

#[test]
#[ignore = "needs HOMESERVER"]
fn pictures_without_the_server() {
    let (alice, bob) = (Device::log_in("offline-alice", "alice"), Device::log_in("offline-bob", "bob"));
    let chat = group(&alice, &bob, "offline");
    let send = |who: &Device, request: &str, file: &[u8]| Action::Send {
        text: request.into(),
        reply_to: None,
        request: request.into(),
        run: who.run(),
        image: attach("cat.png", file),
    };
    let cat = picture("a cat", 100_000);
    bob.act(&chat, send(&bob, "seen before", &cat));
    let before = alice.see(&chat, "bob's picture", |m| shows(m, "cat.png", Some("seen before")));
    assert!(image(&alice, &chat, &before.key) == cat);
    read_all(&alice, &chat);
    drop(alice);

    server_process("-STOP");
    let alice = Device::open("offline-alice");
    until("the cached list", || alice.conversation(&chat));
    alice.see(&chat, "bob's picture again", |m| m.key == before.key);
    assert!(image(&alice, &chat, &before.key) == cat, "a picture that was seen isn't there offline");
    let started = Instant::now();
    let wrong = alice.act(&chat, send(&alice, "wrong one", &picture("a cat", 1 << 20))).unwrap();
    println!("send: {:?}", started.elapsed());
    let right = alice.act(&chat, send(&alice, "right one", &cat)).unwrap();
    for key in [&wrong, &right] {
        assert_eq!(alice.see(&chat, "it queued", |m| m.key == *key).sent, Some(Sent::Queued));
    }
    assert!(image(&alice, &chat, &right) == cat, "what is being sent can't be seen");
    alice.act(&chat, Action::Delete { key: wrong.clone() });
    assert!(alice.window(&chat).messages.iter().all(|m| m.key != wrong));
    server_process("-CONT");
    let got = bob.see(&chat, "the other picture", |m| shows(m, "cat.png", Some("right one")));
    assert!(image(&bob, &chat, &got.key) == cat);
    alice.see(&chat, "it accepted", |m| m.key == right && m.sent != Some(Sent::Queued));
    assert!(bob.window(&chat).messages.iter().all(|m| !shows(m, "cat.png", Some("wrong one"))), "a deleted picture was sent");
}

#[test]
#[ignore = "needs HOMESERVER"]
fn a_picture_that_the_server_refuses() {
    const TOO_LARGE: &str = "HTTP/1.1 413 Too Large\r\nContent-Type: application/json\r\nContent-Length: 43\r\n\r\n{\"errcode\":\"M_TOO_LARGE\",\"error\":\"too big\"}";
    let (proxy, _) = server_that_refuses("/media/v3/upload", TOO_LARGE);
    let (alice, bob) = (Device::log_in_at("refused-alice", "alice", &proxy), Device::log_in("refused-bob", "bob"));
    let chat = group(&alice, &bob, "refused");
    let cat = picture("a cat", 5000);
    let send = |text: &str| Action::Send {
        text: text.into(),
        reply_to: None,
        request: text.into(),
        run: alice.run(),
        image: attach("cat.png", &cat),
    };
    // The upload is refused, and then it isn't.
    let key = alice.act(&chat, send("a cat")).unwrap();
    let failed = alice.see(&chat, "that it failed", |m| m.key == key && m.sent == Some(Sent::Failed { retry: true }));
    assert!(failed.can.contains(&Can::Delete));
    assert!(image(&alice, &chat, &key) == cat, "what failed can't be seen");
    alice.act(&chat, Action::Retry { key: key.clone() });
    let got = bob.see(&chat, "the picture", |m| shows(m, "cat.png", Some("a cat")));
    assert!(image(&bob, &chat, &got.key) == cat);
    alice.see(&chat, "it accepted", |m| m.key == key && m.sent != Some(Sent::Queued));

    // The file goes up, and the message is refused.
    let key = alice.act(&chat, send(&"much too long ".repeat(6000))).unwrap();
    alice.see(&chat, "that it failed", |m| m.key == key && m.sent == Some(Sent::Failed { retry: true }));
    alice.act(&chat, Action::Delete { key: key.clone() });
    assert!(alice.window(&chat).messages.iter().all(|m| m.key != key));
    alice.send(&chat, "and on");
    bob.see_text(&chat, "and on");
}

#[test]
#[ignore = "needs HOMESERVER"]
fn pictures_as_other_apps_send_them() {
    let alice = Device::log_in("apps-alice", "alice");
    let rt = tokio::runtime::Runtime::new().unwrap();
    let dave = rt.block_on(log_in_plainly("dave"));
    let (room, small) = rt.block_on(async {
        let room = make(&dave, "pictures", false, serde_json::json!({"alice": true})).await;
        let upload = async |size| {
            let mime = "image/png".parse().unwrap();
            dave.media().upload(&mime, picture("a cat", size), None).await.unwrap().content_uri.to_string()
        };
        let (small, large) = (upload(5000).await, upload(MAX_IMAGE + 1).await);
        for (kind, content) in [
            ("m.room.message", serde_json::json!({"msgtype": "m.image", "body": "bare.png", "url": small})),
            (
                "m.room.message",
                serde_json::json!({"msgtype": "m.image", "body": "honest.png", "url": large, "info": {"size": MAX_IMAGE + 1}}),
            ),
            (
                "m.room.message",
                serde_json::json!({"msgtype": "m.image", "body": "sly.png", "url": large, "info": {"w": 4, "h": 3, "size": 5}}),
            ),
            ("m.room.message", serde_json::json!({"msgtype": "m.video", "body": "look", "filename": "cat.mp4", "url": small})),
            ("m.sticker", serde_json::json!({"body": "purr", "url": small, "info": {"w": 4, "h": 3}})),
        ] {
            let content = Raw::from_json_string(content.to_string()).unwrap();
            let request = send_message_event::v3::Request::new_raw(room.clone(), TransactionId::new(), kind.into(), content);
            dave.send(request).await.unwrap();
        }
        (room.to_string(), picture("a cat", 5000))
    });
    until("the invite", || alice.conversation(&room));
    alice.adapter.accept_invite(&alice.me, &room).unwrap();
    let media = |kind: &str, name: &str, caption: Option<&str>, image| {
        let body = Body::Media { kind: kind.into(), name: name.into(), caption: caption.map(Into::into), image, file: None };
        alice.see(&room, name, |m| m.body == body).key
    };
    let (unsaid, said) = (Some(Size::default()), Some(Size { width: 4, height: 3 }));
    let get = |key: &str| alice.adapter.image(&alice.me, &room, key);
    for key in [media("image", "bare.png", None, unsaid), media("sticker", "purr", None, said)] {
        assert!(image(&alice, &room, &key) == small);
    }
    for key in
        [media("image", "honest.png", None, None), media("image", "sly.png", None, said), media("video", "cat.mp4", Some("look"), None)]
    {
        assert_eq!(get(&key).unwrap_err().code, Code::NotPossible);
    }
    // The suite takes every sender at their word.
    alice.adapter.leave(&alice.me, &room).unwrap();
}

/// A room of dave's, who runs a plain client.
async fn make(dave: &Client, name: &str, space: bool, more: serde_json::Value) -> OwnedRoomId {
    let mut request = create_room::v3::Request::new();
    request.name = Some(name.into());
    if space {
        request.creation_content = Some(Raw::from_json_string(r#"{"type":"m.space"}"#.into()).unwrap());
    }
    if more["public"] == true {
        request.visibility = Visibility::Public;
        request.preset = Some(create_room::v3::RoomPreset::PublicChat);
    }
    if let Some(space) = more["for"].as_str() {
        let rule = serde_json::json!({"type": "m.room.join_rules", "state_key": "",
            "content": {"join_rule": "restricted", "allow": [{"type": "m.room_membership", "room_id": space}]}});
        request.initial_state = vec![Raw::from_json_string(rule.to_string()).unwrap()];
    }
    if more["alice"] == true {
        request.invite = vec![user_id!("@alice:localhost").to_owned()];
    }
    dave.send(request).await.unwrap().room_id
}

async fn state(client: &Client, room: &RoomId, kind: &str, key: &str, content: serde_json::Value) {
    let url = format!("{}/_matrix/client/v3/rooms/{room}/state/{kind}/{key}", server()).replace('!', "%21");
    let sent = matrix_sdk::reqwest::Client::new()
        .put(url)
        .bearer_auth(client.access_token().unwrap())
        .body(content.to_string())
        .send()
        .await
        .unwrap();
    assert!(sent.status().is_success(), "{}", sent.text().await.unwrap());
}

async fn child(client: &Client, space: &RoomId, room: &RoomId, order: Option<&str>) {
    let mut content = serde_json::json!({"via": ["localhost"]});
    if let Some(order) = order {
        content["order"] = order.into();
    }
    state(client, space, "m.space.child", room.as_str(), content).await;
}

#[test]
#[ignore = "needs HOMESERVER"]
fn spaces_hold_what_is_joined_and_what_could_be() {
    use serde_json::json;
    let rt = tokio::runtime::Runtime::new().unwrap();
    let alice = Device::log_in("space-alice", "alice");
    let dave = rt.block_on(log_in_plainly("dave"));
    let (club, projects, rooms) = rt.block_on(async {
        let club = make(&dave, "Cat club", true, json!({"alice": true})).await;
        let projects = make(&dave, "Projects", true, json!({"public": true})).await;
        let general = make(&dave, "general", false, json!({"alice": true})).await;
        let lobby = make(&dave, "lobby", false, json!({"public": true})).await;
        let members = make(&dave, "members", false, json!({"for": club})).await;
        let secret = make(&dave, "secret", false, json!({})).await;
        let kittens = make(&dave, "kittens", false, json!({"public": true})).await;
        // Without an order they come last, by when they were added.
        child(&dave, &club, &members, None).await;
        child(&dave, &club, &secret, Some("0")).await;
        child(&dave, &club, &lobby, Some("b")).await;
        child(&dave, &club, &general, Some("a")).await;
        child(&dave, &club, &projects, Some("c")).await;
        child(&dave, &projects, &kittens, None).await;
        // Spaces may contain each other.
        child(&dave, &projects, &club, None).await;
        (club.to_string(), projects.to_string(), [general, lobby, members, secret, kittens].map(|r| r.to_string()))
    });
    let [general, lobby, members, secret, kittens] = rooms;

    let invite = until("the invite to the space", || alice.conversation(&club));
    assert_eq!((invite.state, invite.name.as_str(), invite.unread), (ConversationState::Invited, "Cat club", 1));
    assert!(alice.adapter.spaces(&alice.me).unwrap().is_empty());
    until("the invite", || alice.conversation(&general));
    alice.adapter.accept_invite(&alice.me, &general).unwrap();
    assert_eq!(alice.conversation(&general).unwrap().kind, Kind::Group);
    alice.adapter.accept_invite(&alice.me, &club).unwrap();
    assert!(alice.conversation(&club).is_none(), "a joined space is listed as a conversation");

    let sections = |alice: &Device| {
        let space = alice.adapter.spaces(&alice.me).ok()?.into_iter().find(|s| s.id == club)?;
        assert_eq!(space.name, "Cat club");
        Some(space.sections.into_iter().map(|s| (s.name, s.conversations)).collect::<Vec<_>>())
    };
    let expected =
        vec![(None, vec![general.clone(), lobby.clone(), members.clone()]), (Some("Projects".to_owned()), vec![kittens.clone()])];
    until("the space with all that is open to alice", || sections(&alice).filter(|s| *s == expected));
    assert_eq!(alice.conversation(&general).unwrap().kind, Kind::Channel);
    assert!(alice.conversation(&secret).is_none() && alice.conversation(&projects).is_none());
    for open in [&lobby, &members, &kittens] {
        assert_eq!(alice.conversation(open).unwrap().state, ConversationState::Joinable);
        assert!(alice.window(open).messages.is_empty());
    }
    assert_eq!(alice.conversation(&lobby).unwrap().name, "lobby");
    let send = Action::Send { text: "hi".into(), reply_to: None, request: "x".into(), run: alice.run(), image: None };
    assert_eq!(alice.adapter.act(&alice.me, &lobby, send).unwrap_err().code, Code::NotPossible);
    for c in alice.adapter.conversations(&alice.me).unwrap() {
        read_all(&alice, &c.id);
    }
    conformance::reading(&Settled(&alice)).unwrap();

    for open in [&members, &kittens] {
        alice.adapter.accept_invite(&alice.me, open).unwrap();
        assert_eq!(alice.conversation(open).unwrap().state, ConversationState::Joined);
    }
    assert_eq!(sections(&alice).unwrap(), expected, "joining moved something");
    alice.send(&kittens, "six weeks old");
    alice.adapter.leave(&alice.me, &kittens).unwrap();
    until("the room to be open again", || alice.conversation(&kittens).filter(|c| c.state == ConversationState::Joinable));

    let late = rt.block_on(async {
        let late = make(&dave, "late", false, json!({"public": true})).await;
        child(&dave, &RoomId::parse(&club).unwrap(), &late, Some("aa")).await;
        late.to_string()
    });
    until("a room added later", || sections(&alice).filter(|s| s[0].1 == [general.clone(), late.clone(), lobby.clone(), members.clone()]));
    drop(alice);
    let alice = Device::open("space-alice");
    until("the space after a restart", || sections(&alice).filter(|s| s.len() == 2 && s[0].1.len() == 4));
}

#[test]
#[ignore = "needs HOMESERVER"]
fn marks_and_private_receipts_reach_our_other_devices_only() {
    let (alice, bob) = (Device::log_in("mark-alice", "alice"), Device::log_in("mark-bob", "bob"));
    let chat = chat(&alice, &bob);
    let element = tokio::runtime::Runtime::new().unwrap();
    let client = element.block_on(log_in_plainly("alice"));
    let once = || element.block_on(client.sync_once(SyncSettings::new().timeout(Duration::from_secs(1)))).unwrap();
    once();
    let room: Room = client.get_room(&RoomId::parse(&chat).unwrap()).unwrap();

    alice.act(&chat, Action::MarkUnread { on: true });
    assert!(alice.conversation(&chat).unwrap().marked_unread);
    until("the other client to know", || {
        once();
        room.is_marked_unread().then_some(())
    });
    element.block_on(room.set_unread_flag(false)).unwrap();
    until("the other client's change", || alice.conversation(&chat).filter(|c| !c.marked_unread));
    until("the other client to have its own change back", || {
        once();
        (!room.is_marked_unread()).then_some(())
    });
    element.block_on(room.set_unread_flag(true)).unwrap();
    until("the other client's mark", || alice.conversation(&chat).filter(|c| c.marked_unread));

    alice.adapter.set_receipts(false).unwrap();
    let key = bob.send(&chat, "did you see this?");
    let seen = alice.see_text(&chat, "did you see this?");
    until("it to be unread", || alice.conversation(&chat).filter(|c| c.unread > 0));
    let w = alice.window(&chat);
    assert!(w.read_to.as_ref() != Some(&seen.key));
    alice.act(&chat, Action::MarkRead { key: seen.key.clone() });
    let c = alice.conversation(&chat).unwrap();
    assert_eq!((c.unread, c.mentions, c.marked_unread), (0, 0, false));
    assert_eq!(alice.window(&chat).read_to, Some(seen.key.clone()));
    until("the other client to know it is read", || {
        once();
        (!room.is_marked_unread()).then_some(())
    });
    drop(alice);
    let alice = Device::open("mark-alice");
    assert!(!until("the account", || alice.adapter.settings().account.filter(|a| a.open)).receipts);
    until("it to be read after a restart", || alice.conversation(&chat).filter(|c| c.unread == 0));
    assert_eq!(bob.window(&chat).messages.iter().find(|m| m.key == key).unwrap().sent, Some(Sent::Accepted), "bob was told");
    alice.adapter.set_receipts(true).unwrap();
    let key = bob.send(&chat, "and this?");
    let seen = alice.see_text(&chat, "and this?");
    alice.act(&chat, Action::MarkRead { key: seen.key });
    bob.see(&chat, "that alice read it", |m| m.key == key && m.sent == Some(Sent::Delivered));
}

#[test]
#[ignore = "needs HOMESERVER"]
fn two_devices_verify_each_other_by_emoji() {
    let step = |d: &Device| d.adapter.settings().account.and_then(|a| a.verification);
    let compare = |d: &Device| {
        until("the emoji", || match step(d) {
            Some(Verification::Compare { emoji }) => Some(emoji),
            _ => None,
        })
    };
    let verified = |d: &Device| d.adapter.settings().account.unwrap().verified;
    let old = Device::log_in("sas-1", "frank");
    until("the first device to be verified", || (verified(&old) == Some(true)).then_some(()));
    let new = Device::log_in("sas-2", "frank");
    until("the second not to be", || (verified(&new) == Some(false)).then_some(()));
    assert!(matches!(new.state(), AccountState::Attention(_)));
    assert_eq!(new.adapter.settings().account.unwrap().device_name.as_deref(), Some("Hurdling Cats"));

    // Cancelled, then not matching: nothing is verified.
    new.adapter.verify().unwrap();
    until("the old device to be asked", || matches!(step(&old), Some(Verification::Asked { .. })).then_some(()));
    new.adapter.verify_cancel().unwrap();
    until("the old device to hear it was cancelled", || (!matches!(step(&old), Some(Verification::Asked { .. }))).then_some(()));
    new.adapter.verify().unwrap();
    until("the old device to be asked again", || matches!(step(&old), Some(Verification::Asked { .. })).then_some(()));
    old.adapter.verify().unwrap();
    assert_eq!(compare(&old), compare(&new));
    new.adapter.verify_match(false).unwrap();
    for d in [&old, &new] {
        until("the failure", || matches!(step(d), Some(Verification::Failed { .. })).then_some(()));
    }
    assert_eq!(verified(&new), Some(false));

    // Asked by the other side this time.
    old.adapter.verify().unwrap();
    until("the new device to be asked", || matches!(step(&new), Some(Verification::Asked { .. })).then_some(()));
    new.adapter.verify().unwrap();
    assert_eq!(compare(&old), compare(&new));
    assert_eq!(compare(&new).len(), 7);
    new.adapter.verify_match(true).unwrap();
    until("the new device to wait", || (step(&new) == Some(Verification::Matched)).then_some(()));
    assert_eq!(verified(&new), Some(false));
    old.adapter.verify_match(true).unwrap();
    until("the new device to be verified", || (new.state() == AccountState::Online).then_some(()));
    for d in [&old, &new] {
        until("nothing to be left", || step(d).is_none().then_some(()));
    }
}

#[test]
#[ignore = "needs HOMESERVER"]
fn a_group_is_run_by_its_admins() {
    let (alice, bob) = (Device::log_in("run-alice", "alice"), Device::log_in("run-bob", "bob"));
    let id = alice.adapter.create_group(&alice.me, "Vet visits").unwrap();
    let manage = |by: &Device, change: Change| by.adapter.manage(&by.me, &id, change);
    let role = |by: &Device, role: Role| manage(by, Change::SetRole { address: bob.me.clone(), role });
    alice.adapter.invite(&alice.me, &id, std::slice::from_ref(&bob.me)).unwrap();
    until("the invite", || bob.conversation(&id));
    bob.adapter.accept_invite(&bob.me, &id).unwrap();
    let seen = |by: &Device, what: &str, test: &dyn Fn(&Conversation) -> bool| until(what, || by.conversation(&id).filter(|c| test(c)));
    let inside = seen(&bob, "bob to be in", &|c| c.state == ConversationState::Joined && c.inviters.is_some());
    assert_eq!((inside.can, inside.invites, inside.inviters), (vec![], Invites::Addresses, Some(Inviters::Everyone)));
    let as_bob_sees = || bob.adapter.members(&bob.me, &id).unwrap();
    until("the admin", || as_bob_sees().iter().any(|m| m.address == alice.me && m.role == Role::Admin && m.can.is_empty()).then_some(()));
    assert_eq!(manage(&bob, Change::Rename { name: "mine".into() }).unwrap_err().code, Code::NotPossible);

    manage(&alice, Change::Rename { name: " Vet and groomer ".into() }).unwrap();
    seen(&bob, "the new name", &|c| c.name == "Vet and groomer");
    manage(&alice, Change::SetInviters { who: Inviters::Admins }).unwrap();
    seen(&bob, "that bob may not invite", &|c| c.inviters == Some(Inviters::Admins) && c.invites == Invites::None);

    // The second change keeps the first, though the server tells of it only later.
    role(&alice, Role::Admin).unwrap();
    manage(&alice, Change::SetInviters { who: Inviters::Everyone }).unwrap();
    let admin = seen(&bob, "that bob is an admin", &|c| !c.can.is_empty() && c.inviters == Some(Inviters::Everyone));
    assert_eq!(admin.can, [GroupCan::Rename, GroupCan::SetInviters]);
    manage(&bob, Change::Rename { name: "Bob's visits".into() }).unwrap();
    seen(&alice, "bob's name for it", &|c| c.name == "Bob's visits");
    // Nobody is above who made the group, and what can't be done isn't offered.
    until("that bob can't touch alice", || as_bob_sees().iter().any(|m| m.address == alice.me && m.can.is_empty()).then_some(()));
    assert_eq!(manage(&bob, Change::Remove { address: alice.me.clone() }).unwrap_err().code, Code::NotPossible);

    alice.adapter.invite(&alice.me, &id, &["@carol:localhost".into()]).unwrap();
    let carol = || as_bob_sees().into_iter().find(|m| m.address == "@carol:localhost");
    until("carol", carol);
    manage(&bob, Change::Remove { address: "@carol:localhost".into() }).unwrap();
    until("carol to be gone", || carol().is_none().then_some(()));

    role(&alice, Role::Member).unwrap();
    seen(&bob, "that bob is no admin any more", &|c| c.can.is_empty() && c.inviters == Some(Inviters::Everyone));
    manage(&alice, Change::Remove { address: bob.me.clone() }).unwrap();
    until("that bob is out", || bob.conversation(&id).is_none_or(|c| c.state != ConversationState::Joined).then_some(()));
}

#[test]
#[ignore = "needs HOMESERVER"]
fn a_new_group_and_being_put_out_of_it() {
    let (alice, bob) = (Device::log_in("room-alice", "alice"), Device::log_in("room-bob", "bob"));
    let id = alice.adapter.create_group(&alice.me, " Vet visits ").unwrap();
    let invite = |by: &Device, people: &[&str]| by.adapter.invite(&by.me, &id, &people.iter().map(|p| p.to_string()).collect::<Vec<_>>());
    // At once, before the server has told us anything of the group.
    let bad = invite(&alice, &[&bob.me, "carol"]).unwrap_err();
    assert!(bad.code == Code::Invalid && bad.message.starts_with("carol "), "{bad:?}");
    assert_eq!(invite(&alice, &[&bob.me, &alice.me]).unwrap_err().code, Code::Invalid);
    let room = until("the group", || alice.conversation(&id).filter(|c| c.name == "Vet visits"));
    assert_eq!((room.security.as_str(), room.kind, room.invites), ("End-to-end encrypted", Kind::Group, Invites::Addresses));
    assert!(bob.conversation(&id).is_none());

    // The server knows no @nobody, and those after them are invited all the same.
    let refused = invite(&alice, &["@nobody:elsewhere.invalid", &bob.me]).unwrap_err();
    assert!(refused.code == Code::Failed && refused.message.contains("@nobody:elsewhere.invalid"), "{refused:?}");
    assert!(!refused.message.contains(&bob.me), "{refused:?}");
    let invited = until("the invite", || bob.conversation(&id));
    assert_eq!((invited.state, invited.invites), (ConversationState::Invited, Invites::None));
    bob.adapter.accept_invite(&bob.me, &room.id).unwrap();
    until("bob to be in", || alice.adapter.members(&alice.me, &room.id).unwrap().iter().any(|m| m.address == bob.me).then_some(()));
    // Bob is in, so only Carol is new.
    invite(&alice, &[&bob.me, "@carol:localhost"]).unwrap();
    until("carol to be invited", || {
        alice.adapter.members(&alice.me, &room.id).unwrap().iter().any(|m| m.address == "@carol:localhost").then_some(())
    });
    alice.send(&room.id, "tuesday at nine");
    bob.see_text(&room.id, "tuesday at nine");

    tokio::runtime::Runtime::new().unwrap().block_on(async {
        let client = log_in_plainly("alice").await;
        client.sync_once(SyncSettings::new()).await.unwrap();
        client.get_room(&RoomId::parse(&room.id).unwrap()).unwrap().kick_user(user_id!("@bob:localhost"), None).await.unwrap();
    });
    let ended = |bob: &Device| {
        until("the room to have ended", || bob.conversation(&room.id).filter(|c| matches!(c.state, ConversationState::Ended(_))))
    };
    ended(&bob);
    let kept = bob.see_text(&room.id, "tuesday at nine");
    assert_eq!(kept.can, []);
    conformance::closed_offer_nothing(&bob.adapter).unwrap();
    drop(bob);
    let bob = Device::open("room-bob");
    ended(&bob);
    bob.see_text(&room.id, "tuesday at nine");
    bob.online();
    bob.adapter.leave(&bob.me, &room.id).unwrap();
    assert!(bob.conversation(&room.id).is_none());
}
