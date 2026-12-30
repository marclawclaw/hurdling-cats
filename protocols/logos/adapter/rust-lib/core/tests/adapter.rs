//! The adapter over a stand-in for chat_module.

use hurdling_cats_interface::contract::*;
use hurdling_cats_interface::{conformance, Older, Sent};
use hurdling_cats_logos::chat::{self, Chat, Conversation as Convo, Fail, Member, Message};
use hurdling_cats_logos::{Adapter, Events, Waits};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const ME: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const BOB: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const CAT: &str = "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc";
const EVE: &str = "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee";

#[derive(Default)]
struct Held {
    running: bool,
    convs: Vec<(Convo, Vec<Message>)>,
    inits: Vec<String>,
    deleted: Vec<String>,
    next: u64,
}

#[derive(Default)]
struct Fake {
    held: Mutex<Held>,
    refuse: AtomicBool,
    hang: AtomicBool,
    /// Sends get no answer: 1 before the message went, 2 after.
    silent: AtomicU64,
    /// Calls left to refuse without an answer, as Logos does just after loading a module.
    deaf: AtomicU64,
    /// The network node has not started. chat_module loses what it is asked to send, and says it went well.
    starting: AtomicBool,
    /// The next list takes until this is false again.
    slow_list: AtomicBool,
    /// It was read, and is not handed over yet.
    listing: AtomicBool,
    offline: AtomicBool,
    /// Who was invited, by one call each.
    added: Mutex<Vec<Vec<String>>>,
    /// When each message was handed over.
    sent_at: Mutex<Vec<Instant>>,
    clock: AtomicU64,
}

impl Fake {
    fn now(&self) -> u64 {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64;
        self.clock.fetch_max(now, Ordering::Relaxed).max(now)
    }

    fn add(&self, id: &str, info: Convo) {
        self.held.lock().unwrap().convs.push((Convo { id: id.into(), ..info }, vec![]));
    }

    fn receive(&self, id: &str, text: &str, at: u64) {
        let m = Message { content: text.into(), timestamp_ms: at, sender: Some(BOB.into()), ..Default::default() };
        self.push(id, m);
    }

    fn push(&self, id: &str, m: Message) {
        let mut held = self.held.lock().unwrap();
        let (c, messages) = held.convs.iter_mut().find(|(c, _)| c.id == id).unwrap();
        c.message_count += 1;
        c.last_activity_ms = m.timestamp_ms;
        messages.push(m);
    }

    fn hear(&self) -> chat::Result<()> {
        match self.deaf.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1)) {
            Ok(_) => Err(Fail::Unreachable),
            Err(_) => Ok(()),
        }
    }

    fn stall(&self) {
        while self.hang.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

impl Chat for Fake {
    fn init(&self, preset: &str) -> chat::Result<()> {
        self.hear()?;
        let mut held = self.held.lock().unwrap();
        held.inits.push(preset.into());
        held.running = true;
        Ok(())
    }
    fn status(&self) -> chat::Result<chat::Status> {
        self.hear()?;
        let state = match self.held.lock().unwrap().running {
            false => "stopped",
            true if self.starting.load(Ordering::Relaxed) => "initialising",
            true if self.offline.load(Ordering::Relaxed) => "offline",
            true => "online",
        };
        Ok(chat::Status { delivery_state: state.into(), detail: String::new() })
    }
    fn address(&self) -> chat::Result<String> {
        Ok(ME.into())
    }
    fn display_name(&self, address: &str) -> chat::Result<String> {
        Ok(if address == BOB { "Bob".into() } else { String::new() })
    }
    fn set_display_name(&self, name: &str) -> chat::Result<()> {
        if name.is_empty() {
            Err(Fail::Refused("nothing visible is left".into()))
        } else {
            Ok(())
        }
    }
    fn conversations(&self) -> chat::Result<Vec<Convo>> {
        let list = self.held.lock().unwrap().convs.iter().map(|(c, _)| c.clone()).collect();
        while self.slow_list.load(Ordering::Relaxed) {
            self.listing.store(true, Ordering::Relaxed);
            std::thread::sleep(Duration::from_millis(1));
        }
        Ok(list)
    }
    fn messages(&self, id: &str) -> chat::Result<Vec<Message>> {
        Ok(self.held.lock().unwrap().convs.iter().find(|(c, _)| c.id == id).map(|c| c.1.clone()).unwrap_or_default())
    }
    fn members(&self, id: &str) -> chat::Result<Vec<Member>> {
        let mut all = vec![Member { address: ME.into(), pending: false }, Member { address: EVE.into(), pending: true }];
        // A new group has only us in it.
        all.truncate(if id == "made" { 1 } else { 2 });
        Ok(all)
    }
    fn create_direct(&self, address: &str) -> chat::Result<String> {
        let id = {
            let mut held = self.held.lock().unwrap();
            held.next += 1;
            format!("new{}", held.next)
        };
        self.add(&id, Convo { peer: Some(address.into()), ..Default::default() });
        Ok(id)
    }
    fn create_group(&self, name: &str) -> chat::Result<String> {
        self.add("made", Convo { group: true, name: Some(name.into()), ..Default::default() });
        Ok("made".into())
    }
    fn add_members(&self, _: &str, addresses: &[String]) -> chat::Result<()> {
        if self.refuse.load(Ordering::Relaxed) {
            return Err(Fail::Refused("an earlier add is still to be applied".into()));
        }
        self.added.lock().unwrap().push(addresses.to_vec());
        Ok(())
    }
    fn send(&self, id: &str, text: &str) -> chat::Result<()> {
        self.stall();
        self.sent_at.lock().unwrap().push(Instant::now());
        if self.refuse.load(Ordering::Relaxed) {
            return Err(Fail::Refused("no".into()));
        }
        let silent = self.silent.swap(0, Ordering::Relaxed);
        if silent == 1 {
            return Err(Fail::Unreachable);
        }
        let at = self.now();
        let message_id = {
            let mut held = self.held.lock().unwrap();
            held.next += 1;
            format!("id{}", held.next)
        };
        let m = Message { from_self: true, content: text.into(), timestamp_ms: at, message_id: Some(message_id), ..Default::default() };
        self.push(id, m);
        if silent == 2 {
            Err(Fail::Unreachable)
        } else {
            Ok(())
        }
    }
    fn delete(&self, id: &str) -> chat::Result<()> {
        let mut held = self.held.lock().unwrap();
        held.convs.retain(|(c, _)| c.id != id);
        held.deleted.push(id.into());
        Ok(())
    }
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
        self.0.lock().unwrap().push(format!("changed {conversation}"));
    }
    fn settings_changed(&self) {}
}

fn dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("hc-logos-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(8), "never {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A live direct chat with Bob, a group, and one of each from before a restart.
fn fake() -> Arc<Fake> {
    let fake = Arc::new(Fake::default());
    fake.held.lock().unwrap().running = true;
    fake.add("direct", Convo { peer: Some(BOB.into()), ..Default::default() });
    fake.add("group", Convo { group: true, name: Some("Cats".into()), ..Default::default() });
    fake.add("old", Convo { peer: Some(BOB.into()), history_only: true, ..Default::default() });
    for i in 0..20 {
        fake.receive("old", &format!("old {i}"), 1000 + i);
    }
    // Two that agree on sender, time and text.
    fake.receive("old", "same", 2000);
    fake.receive("old", "same", 2000);
    fake
}

const SHORT: Waits = Waits { first_message: Duration::from_millis(300), offline: Duration::from_millis(300) };

fn open(fake: &Arc<Fake>, dir: &std::path::Path) -> (Adapter, Arc<Heard>) {
    let heard = Arc::new(Heard::default());
    let adapter = Adapter::open(dir, fake.clone(), heard.clone(), SHORT);
    until("loaded", || adapter.conversations(ME).is_ok_and(|c| c.len() >= 3));
    (adapter, heard)
}

fn say(text: &str, request: &str) -> Action {
    Action::Send { text: text.into(), reply_to: None, request: request.into() }
}

fn find(a: &Adapter, conversation: &str) -> Conversation {
    a.conversations(ME).unwrap().into_iter().find(|c| c.id == conversation).unwrap()
}

fn sent(a: &Adapter, conversation: &str, key: &str) -> Sent {
    let w = a.window(ME, conversation, None, 200).unwrap();
    w.messages.into_iter().find(|m| m.key == key).unwrap().sent.unwrap()
}

#[test]
fn conforms() {
    let fake = fake();
    let (a, _) = open(&fake, &dir("conforms"));
    fake.receive("direct", "hello", fake.now());
    a.changed(Some("direct"));
    until("received", || !a.window(ME, "direct", None, 10).unwrap().messages.is_empty());
    conformance::reading(&a).unwrap();
    conformance::sending(&a, ME, "direct").unwrap();
    conformance::reading(&a).unwrap();
}

#[test]
fn a_sent_message_keeps_its_key() {
    let fake = fake();
    let (a, heard) = open(&fake, &dir("key"));
    fake.hang.store(true, Ordering::Relaxed);
    let key = a.act(ME, "direct", say("hi", "r1")).unwrap().unwrap();
    assert_eq!(sent(&a, "direct", &key), Sent::Queued);
    // chat_module is stuck, and everything still answers at once.
    let start = Instant::now();
    assert_eq!(a.act(ME, "direct", say("hi", "r1")).unwrap().unwrap(), key);
    a.conversations(ME).unwrap();
    assert!(start.elapsed() < Duration::from_millis(100));
    fake.hang.store(false, Ordering::Relaxed);
    until("handed off", || sent(&a, "direct", &key) == Sent::HandedOff);
    until("bound", || fake.held.lock().unwrap().convs[0].1.len() == 1);
    heard.0.lock().unwrap().clear();
    fake.held.lock().unwrap().convs[0].1[0].delivered = true;
    a.changed(Some("direct"));
    until("delivered", || sent(&a, "direct", &key) == Sent::Delivered);
    until("told", || heard.0.lock().unwrap().contains(&"changed direct".to_string()));
    let w = a.window(ME, "direct", None, 10).unwrap();
    assert_eq!(w.messages.len(), 1);
}

#[test]
fn the_same_text_twice_is_two_messages() {
    let fake = fake();
    let (a, _) = open(&fake, &dir("twice"));
    let one = a.act(ME, "direct", say("hi", "r1")).unwrap().unwrap();
    let two = a.act(ME, "direct", say("hi", "r2")).unwrap().unwrap();
    until("both", || fake.held.lock().unwrap().convs[0].1.len() == 2);
    until("both handed", || sent(&a, "direct", &two) == Sent::HandedOff);
    let keys: Vec<String> = a.window(ME, "direct", None, 10).unwrap().messages.into_iter().map(|m| m.key).collect();
    assert_eq!(keys, [one, two]);
}

#[test]
fn a_refused_send_can_be_retried() {
    let fake = fake();
    let (a, _) = open(&fake, &dir("retry"));
    fake.refuse.store(true, Ordering::Relaxed);
    let key = a.act(ME, "direct", say("hi", "r1")).unwrap().unwrap();
    until("failed", || sent(&a, "direct", &key) == Sent::Failed { retry: true });
    fake.refuse.store(false, Ordering::Relaxed);
    a.act(ME, "direct", Action::Retry { key: key.clone() }).unwrap();
    until("handed off", || sent(&a, "direct", &key) == Sent::HandedOff);
    assert_eq!(a.window(ME, "direct", None, 10).unwrap().messages.len(), 1);
}

#[test]
fn a_send_without_an_answer_is_settled_by_the_history() {
    let fake = fake();
    let (a, _) = open(&fake, &dir("silent"));
    fake.silent.store(1, Ordering::Relaxed);
    let lost = a.act(ME, "direct", say("lost", "r1")).unwrap().unwrap();
    until("failed", || sent(&a, "direct", &lost) == Sent::Failed { retry: true });
    fake.silent.store(2, Ordering::Relaxed);
    let went = a.act(ME, "direct", say("went", "r2")).unwrap().unwrap();
    until("handed off", || sent(&a, "direct", &went) == Sent::HandedOff);
    a.act(ME, "direct", Action::Retry { key: lost.clone() }).unwrap();
    until("sent again", || sent(&a, "direct", &lost) == Sent::HandedOff);
    assert_eq!(a.window(ME, "direct", None, 10).unwrap().messages.len(), 2);
}

#[test]
fn old_chats_are_read_only_and_a_new_one_can_be_started() {
    let fake = fake();
    let (a, _) = open(&fake, &dir("old"));
    let old = find(&a, "old");
    assert!(matches!(&old.state, ConversationState::Ended(why) if why.contains("start a new chat")), "{:?}", old.state);
    assert_eq!((old.name.as_str(), old.peer.as_deref()), ("Bob", Some(BOB)));
    assert_eq!(a.act(ME, "old", say("hi", "r")).unwrap_err().code, Code::NotPossible);
    let w = a.window(ME, "old", None, 200).unwrap();
    assert_eq!(w.messages.len(), 22);
    assert_ne!(w.messages[20].key, w.messages[21].key);
    assert!(!w.messages[20].key.contains("same"), "a key carries no text");
    // The live chat with Bob is found; without one, another is made.
    assert_eq!(a.open_chat(ME, &BOB.to_uppercase()).unwrap(), "direct");
    a.leave(ME, "direct").unwrap();
    let new = a.open_chat(ME, BOB).unwrap();
    assert_eq!(a.open_chat(ME, BOB).unwrap(), new);
    assert_eq!(find(&a, &new).state, ConversationState::Joined);
    assert_eq!(a.open_chat(ME, ME).unwrap_err().code, Code::Invalid);
    assert_eq!(a.open_chat(ME, "bob").unwrap_err().code, Code::Invalid);
}

#[test]
fn history_chat_module_no_longer_reads_back_is_gone() {
    let fake = fake();
    fake.held.lock().unwrap().convs[2].0.message_count = 700;
    let (a, _) = open(&fake, &dir("gone"));
    assert_eq!(a.window(ME, "old", None, 200).unwrap().older, Older::Gone);
    assert_eq!(a.window(ME, "old", None, 2).unwrap().older, Older::More);
}

#[test]
fn unread_and_the_read_position_outlive_a_restart_and_no_text_is_saved() {
    let fake = fake();
    let dir = dir("unread");
    let (a, _) = open(&fake, &dir);
    assert_eq!(find(&a, "old").unread, 0, "what was there before the adapter counts as read");
    let at = fake.now() + 1;
    fake.receive("direct", "secret one", at);
    fake.receive("direct", "secret two", at + 1);
    a.changed(None);
    until("unread", || find(&a, "direct").unread == 2);
    let w = a.window(ME, "direct", None, 10).unwrap();
    a.act(ME, "direct", Action::MarkRead { key: w.messages[0].key.clone() }).unwrap();
    assert_eq!(find(&a, "direct").unread, 1);
    drop(a);
    let (a, _) = open(&fake, &dir);
    assert_eq!(find(&a, "direct").unread, 1);
    a.act(ME, "direct", say("secret three", "r")).unwrap();
    for file in std::fs::read_dir(&dir).unwrap() {
        let text = std::fs::read_to_string(file.unwrap().path()).unwrap();
        assert!(!text.contains("secret"), "{text}");
    }
}

#[test]
fn starts_only_what_was_started_here_and_is_not_running() {
    let fake = Arc::new(Fake::default());
    let dir = dir("start");
    let a = Adapter::open(&dir, fake.clone(), Arc::new(Heard::default()), SHORT);
    until("stopped", || !a.settings().running);
    std::thread::sleep(Duration::from_millis(100));
    assert!(fake.held.lock().unwrap().inits.is_empty() && a.accounts().unwrap().is_empty());
    assert_eq!(a.start("elsewhere").unwrap_err().code, Code::Invalid);
    a.start("logos.dev").unwrap();
    until("started", || a.settings().running && !a.settings().busy);
    assert_eq!(a.accounts().unwrap()[0].state, AccountState::Online);

    // After a restart it starts again by itself, but leaves a running chat_module alone.
    drop(a);
    fake.held.lock().unwrap().running = false;
    let a = Adapter::open(&dir, fake.clone(), Arc::new(Heard::default()), SHORT);
    until("started again", || fake.held.lock().unwrap().inits.len() == 2);
    drop(a);
    let a = Adapter::open(&dir, fake.clone(), Arc::new(Heard::default()), SHORT);
    until("running", || a.settings().running);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(fake.held.lock().unwrap().inits.len(), 2);

    // Stopped by the stock app: nothing is writable and nothing is forgotten.
    a.start("logos.dev").unwrap();
    fake.add("direct", Convo { peer: Some(BOB.into()), ..Default::default() });
    a.changed(None);
    until("listed", || a.conversations(ME).is_ok_and(|c| c.len() == 1));
    fake.held.lock().unwrap().running = false;
    a.changed(None);
    until("shut", || matches!(a.accounts().unwrap()[0].state, AccountState::Attention(_)));
    assert_eq!(a.act(ME, "direct", say("hi", "r")).unwrap_err().code, Code::NotPossible);
}

#[test]
fn starts_again_soon_when_chat_module_was_not_ready() {
    let (fake, dir) = (fake(), dir("not-ready"));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("state.json"), r#"{"preset":"logos.dev","since":0,"read":{}}"#).unwrap();
    fake.held.lock().unwrap().running = false;
    fake.deaf.store(3, Ordering::Relaxed);
    let a = Adapter::open(&dir, fake.clone(), Arc::new(Heard::default()), SHORT);
    until("the account to start", || a.accounts().unwrap().iter().any(|a| a.state == AccountState::Online));
    assert_eq!(fake.held.lock().unwrap().inits, ["logos.dev"]);
}

#[test]
fn what_the_settings_app_can_do() {
    let fake = fake();
    let (a, _) = open(&fake, &dir("settings"));
    a.set_name(" Fry ").unwrap();
    until("named", || a.settings().name.as_deref() == Some("Fry"));
    a.set_name("  ").unwrap();
    until("refused", || a.settings().error.is_some());
    assert_eq!(a.settings().name.as_deref(), Some("Fry"));

    assert!(!a.settings().in_hub);
    a.hub_reads();
    assert!(a.settings().in_hub);

    let ended = a.settings().ended;
    let live = a.conversations(ME).unwrap().len() as u32 - ended;
    assert!(ended > 0);
    a.delete_ended().unwrap();
    until("deleted", || a.settings().ended == 0 && !a.settings().busy);
    assert_eq!(a.conversations(ME).unwrap().len() as u32, live);
}

#[test]
fn groups() {
    let fake = fake();
    let (a, _) = open(&fake, &dir("groups"));
    until("roster", || a.members(ME, "group").unwrap().len() == 2);
    assert!(a.members(ME, "group").unwrap()[1].name.as_deref().unwrap().contains("joining"));

    let made = a.create_group(ME, " Dogs ").unwrap();
    let group = find(&a, &made);
    assert_eq!((group.name.as_str(), group.kind, group.invites), ("Dogs", Kind::Group, Invites::Addresses));
    let invite = |to: &str, addresses: &[&str]| a.invite(ME, to, &addresses.iter().map(|a| a.to_string()).collect::<Vec<_>>());
    let bad = invite(&made, &[BOB, "bob"]).unwrap_err();
    assert!(bad.code == Code::Invalid && bad.message.starts_with("bob "), "{bad:?}");
    assert_eq!(invite(&made, &[BOB, ME]).unwrap_err().code, Code::Invalid);
    fake.refuse.store(true, Ordering::Relaxed);
    let refused = invite(&made, &[BOB]).unwrap_err();
    assert!(refused.code == Code::Failed && refused.message.contains("still to be applied"), "{refused:?}");
    assert!(fake.added.lock().unwrap().is_empty());
    fake.refuse.store(false, Ordering::Relaxed);
    invite(&made, &[&BOB.to_uppercase(), CAT]).unwrap();
    assert_eq!(*fake.added.lock().unwrap(), [[BOB, CAT]]);

    // Eve is joining this one already.
    invite("group", &[EVE]).unwrap();
    invite("group", &[EVE, BOB]).unwrap();
    assert_eq!(fake.added.lock().unwrap()[1..], [[BOB]]);
    for chat in ["direct", "old"] {
        assert_eq!(find(&a, chat).invites, Invites::None);
        assert_eq!(invite(chat, &[CAT]).unwrap_err().code, Code::NotPossible);
    }
}

#[test]
fn a_chat_that_was_left_does_not_come_back_with_an_older_list() {
    let fake = fake();
    let (a, _) = open(&fake, &dir("left"));
    fake.slow_list.store(true, Ordering::Relaxed);
    a.changed(None);
    until("the list was read", || fake.listing.load(Ordering::Relaxed));
    a.leave(ME, "group").unwrap();
    // Once this is there, that list was taken in.
    fake.receive("direct", "after", fake.now());
    fake.slow_list.store(false, Ordering::Relaxed);
    until("taken in", || {
        assert!(a.conversations(ME).unwrap().iter().all(|c| c.id != "group"));
        !a.window(ME, "direct", None, 10).unwrap().messages.is_empty()
    });
}

#[test]
fn nobody_can_be_invited_to_a_group_that_a_restart_ended() {
    let fake = fake();
    fake.add("over", Convo { group: true, history_only: true, ..Default::default() });
    let (a, _) = open(&fake, &dir("over"));
    until("listed", || a.conversations(ME).unwrap().iter().any(|c| c.id == "over"));
    assert_eq!(find(&a, "over").invites, Invites::None);
    assert_eq!(a.invite(ME, "over", &[CAT.into()]).unwrap_err().code, Code::NotPossible);
}

#[test]
fn nothing_is_started_with_anyone_before_the_network_is_there() {
    let fake = fake();
    fake.starting.store(true, Ordering::Relaxed);
    let (a, _) = open(&fake, &dir("starting"));
    let chats = || fake.held.lock().unwrap().convs.len();
    let before = chats();
    let refused = a.open_chat(ME, EVE).unwrap_err();
    assert!(refused.message.contains("connecting"), "{}", refused.message);
    assert!(a.create_group(ME, "Dogs").unwrap_err().message.contains("connecting"));
    assert!(a.invite(ME, "group", &[BOB.into()]).unwrap_err().message.contains("connecting"));
    assert!(fake.added.lock().unwrap().is_empty());
    assert_eq!(chats(), before);

    fake.starting.store(false, Ordering::Relaxed);
    a.changed(None);
    until("online", || a.accounts().unwrap()[0].state == AccountState::Online);
    a.open_chat(ME, EVE).unwrap();
    assert_eq!(chats(), before + 1);
}

#[test]
fn the_first_message_waits_until_the_other_side_listens() {
    let fake = fake();
    let (a, _) = open(&fake, &dir("first"));
    let id = a.open_chat(ME, EVE).unwrap();
    let opened = Instant::now();
    let one = a.act(ME, &id, say("one", "r1")).unwrap().unwrap();
    let two = a.act(ME, &id, say("two", "r2")).unwrap().unwrap();
    assert_eq!(sent(&a, &id, &one), Sent::Queued);
    until("handed over", || sent(&a, &id, &one) == Sent::HandedOff && sent(&a, &id, &two) == Sent::HandedOff);
    assert!(fake.sent_at.lock().unwrap()[0] >= opened + Duration::from_millis(250));
    let texts: Vec<String> = fake.messages(&id).unwrap().into_iter().map(|m| m.content).collect();
    assert_eq!(texts, ["one", "two"]);

    // A chat that has been there for a while doesn't wait.
    let asked = Instant::now();
    a.act(ME, "direct", say("now", "r3")).unwrap();
    until("sent", || fake.sent_at.lock().unwrap().len() == 3);
    assert!(asked.elapsed() < Duration::from_millis(250));
}

#[test]
fn a_short_time_offline_is_connecting_and_does_not_stop_sending() {
    let fake = fake();
    let (a, _) = open(&fake, &dir("offline"));
    let state = || a.accounts().unwrap()[0].state.clone();
    fake.offline.store(true, Ordering::Relaxed);
    a.changed(None);
    until("connecting", || state() == AccountState::Connecting);
    a.act(ME, "direct", say("still goes", "r1")).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    a.changed(None);
    until("offline", || matches!(state(), AccountState::Offline(_)));
    fake.offline.store(false, Ordering::Relaxed);
    a.changed(None);
    until("online", || state() == AccountState::Online);
}

#[test]
fn a_chat_without_its_first_message_says_so() {
    let fake = fake();
    fake.add("lost", Convo::default());
    let (a, _) = open(&fake, &dir("lost"));
    until("listed", || a.conversations(ME).unwrap().iter().any(|c| c.id == "lost"));
    assert!(find(&a, "lost").preview.unwrap().contains("nothing arrived"));
    assert_eq!(find(&a, "direct").preview, None);
}
