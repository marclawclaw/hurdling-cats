//! The adapter over a stand-in for chat_module.

use base64::prelude::{Engine, BASE64_STANDARD};
use hurdling_cats_interface::contract::*;
use hurdling_cats_interface::{conformance, Body, Can, Disappears, Older, Sent};
use hurdling_cats_logos::chat::{
    self, Account as Ours, Chat, Conversation as Convo, Device, Fail, Message, Out, Progress, Reaction, Typed,
};
use hurdling_cats_logos::{Adapter, Events, Hiding, Waits};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const ME: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const BOB: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const CAT: &str = "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc";
/// Another identity of ours.
const ALT: &str = "dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd";
/// The chats with Bob and Cat.
const DIRECT: &str = "p-bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const OLD: &str = "p-cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc";
const EVE: &str = "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee";

#[derive(Default)]
struct Held {
    running: bool,
    convs: Vec<(Convo, Vec<Message>)>,
    /// Besides the primary one.
    accounts: Vec<Ours>,
    /// The computers of the primary one.
    devices: Vec<Device>,
    /// Another computer took this one off the primary one.
    removed: bool,
    /// The files and passphrases of backups that were saved.
    backups: Vec<(String, String)>,
    /// By group, and of one that isn't here there are two: ourselves and Eve, who is still joining.
    rosters: HashMap<String, Vec<chat::Member>>,
    /// Changes to groups that were taken and aren't made yet.
    taken: Vec<(String, Option<Change>)>,
    /// What the network node was made with.
    anonymity: String,
    private_network: String,
    why: String,
    resent: Vec<String>,
    reacted: u32,
    inits: Vec<String>,
    deleted: Vec<String>,
    /// How many chats were started with somebody.
    opened: u64,
    next: u64,
    /// How many texts were recorded.
    texts: i64,
    /// The messages that were said to be read.
    begun: Vec<String>,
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
    /// Starting a chat gets no: 1 as an answer, 2 for lack of one, after it was started.
    unopened: AtomicU64,
    /// Starting a chat takes until this is false again.
    slow_open: AtomicBool,
    /// The history of this conversation can't be read.
    unreadable: Mutex<Option<String>>,
    /// One chat can't be deleted.
    undeletable: Mutex<Option<String>>,
    /// Who was invited, by one call each.
    added: Mutex<Vec<Vec<String>>>,
    /// When each message was handed over.
    sent_at: Mutex<Vec<Instant>>,
    typed: Mutex<Vec<(String, Typed)>>,
    /// How many typed messages go before one is refused.
    typed_left: Mutex<Option<u32>>,
    clock: AtomicU64,
    /// Changes to groups stay taken, until `land`.
    slow_change: AtomicBool,
    /// Messages get to the network and no further: each is reported as failed.
    no_route: AtomicBool,
    /// These conversations still have an installation in them that its account revoked.
    revoked: Mutex<Vec<String>>,
    /// Whoever a chat is started with has an app that shows nothing but text.
    reads_text_only: AtomicBool,
}

impl Fake {
    fn now(&self) -> u64 {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64;
        self.clock.fetch_max(now, Ordering::Relaxed).max(now)
    }

    fn add(&self, id: &str, info: Convo) {
        let account = if info.account.is_empty() { ME.into() } else { info.account.clone() };
        self.held.lock().unwrap().convs.push((Convo { id: id.into(), account, ..info }, vec![]));
    }

    fn receive(&self, id: &str, text: &str, at: u64) {
        let m = Message { content: text.into(), timestamp_ms: at, sender: Some(BOB.into()), ..Default::default() };
        self.push(id, m);
    }

    fn push(&self, id: &str, m: Message) {
        let mut held = self.held.lock().unwrap();
        held.texts += 1;
        let m = Message { seq: held.texts, ..m };
        let (c, messages) = held.convs.iter_mut().find(|(c, _)| c.id == id).unwrap();
        c.message_count += 1;
        c.last_activity_ms = m.timestamp_ms;
        messages.push(m);
    }

    fn with<T>(&self, id: &str, change: impl FnOnce(&mut Convo, &mut Vec<Message>) -> T) -> T {
        let mut held = self.held.lock().unwrap();
        let (c, messages) = held.convs.iter_mut().find(|(c, _)| c.id == id).unwrap();
        change(c, messages)
    }

    fn with_text(&self, id: &str, message: &str, change: impl FnOnce(&mut Message)) {
        self.with(id, |_, all| change(all.iter_mut().find(|m| m.message_id.as_deref() == Some(message)).unwrap()));
    }

    /// Erases what has had its time, or all that has one.
    fn sweep(&self, id: &str, all: bool) {
        let now = self.now();
        let stays = |d: &Option<Disappears>| d.is_none_or(|d| !all && d.at_ms.is_none_or(|at| at > now));
        self.with(id, |c, messages| {
            messages.retain(|m| stays(&m.disappears));
            (c.message_count, c.last_activity_ms) = (messages.len() as u64, messages.last().map_or(0, |m| m.timestamp_ms));
        });
        self.typed.lock().unwrap().retain(|(c, m)| c != id || stays(&m.disappears));
    }

    /// Makes the changes that were taken.
    fn land(&self) {
        let mut held = self.held.lock().unwrap();
        for (id, change) in std::mem::take(&mut held.taken) {
            let c = held.convs.iter_mut().find(|(c, _)| c.id == id).map(|(c, _)| c).unwrap();
            match change {
                None => c.out = Some(Out::Left),
                Some(Change::Rename { name }) => c.name = Some(name),
                Some(Change::SetInviters { who }) => c.inviters = Some(who),
                Some(Change::SetRole { address, role }) => {
                    let roster = held.rosters.get_mut(&id).unwrap();
                    roster.iter_mut().filter(|m| m.address == address).for_each(|m| m.admin = role == Role::Admin);
                }
                Some(Change::Remove { address }) => held.rosters.get_mut(&id).unwrap().retain(|m| m.address != address),
                Some(Change::SetDisappearing { after_s }) => c.disappear_after_s = after_s,
            }
        }
    }

    fn take(&self, id: &str, change: Option<Change>) -> chat::Result<()> {
        if self.refuse.load(Ordering::Relaxed) {
            return Err(Fail::Refused("an earlier change is still to be applied".into()));
        }
        self.held.lock().unwrap().taken.push((id.into(), change));
        if !self.slow_change.load(Ordering::Relaxed) {
            self.land();
        }
        Ok(())
    }

    /// As if the pieces of a picture that another adapter sent came in this order.
    fn arrive(&self, id: &str, pieces: &[Typed]) {
        for m in pieces {
            self.record(id, Typed { from_self: false, sender: Some(BOB.into()), timestamp_ms: self.now(), ..m.clone() });
        }
    }

    fn record(&self, id: &str, m: Typed) {
        let mut typed = self.typed.lock().unwrap();
        let seq = typed.last().map_or(0, |(_, m)| m.seq) + 1;
        typed.push((id.into(), Typed { seq, message_id: m.message_id.clone().or(Some(format!("t{seq}"))), ..m }));
    }

    /// Whether there is a typed message with this id.
    fn with_typed(&self, message: &str, change: impl FnOnce(&mut Typed)) -> bool {
        self.typed.lock().unwrap().iter_mut().find(|(_, m)| m.message_id.as_deref() == Some(message)).map(|(_, m)| change(m)).is_some()
    }

    fn all_typed(&self, id: &str) -> Vec<Typed> {
        self.typed.lock().unwrap().iter().filter(|(c, _)| c == id).map(|(_, m)| m.clone()).collect()
    }

    /// Another session of chat_module: what there was is history.
    fn restart(&self) {
        self.held.lock().unwrap().convs.iter_mut().for_each(|(c, _)| c.history_only = true);
    }

    fn opened(&self) -> u64 {
        self.held.lock().unwrap().opened
    }

    fn texts(&self, id: &str) -> Vec<String> {
        self.messages(id).unwrap().into_iter().map(|m| m.content).collect()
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
    fn init(&self, network: &chat::Network, hide: bool) -> chat::Result<()> {
        self.hear()?;
        let mut held = self.held.lock().unwrap();
        let (name, id) = match network {
            chat::Network::Logos(preset) => (preset.clone(), String::new()),
            chat::Network::Private(n) => (n.entry_nodes[0].clone(), n.id.clone()),
        };
        held.inits.push(name);
        held.private_network = id;
        held.running = true;
        if held.anonymity.is_empty() {
            held.anonymity = if hide { "required" } else { "preferred" }.into();
        }
        Ok(())
    }
    fn status(&self) -> chat::Result<chat::Status> {
        self.hear()?;
        let held = self.held.lock().unwrap();
        let state = match held.running {
            false => "stopped",
            true if !held.why.is_empty() => "error",
            true if self.starting.load(Ordering::Relaxed) => "initialising",
            true if self.offline.load(Ordering::Relaxed) => "offline",
            true => "online",
        };
        Ok(chat::Status {
            delivery_state: state.into(),
            detail: held.why.clone(),
            anonymity: held.anonymity.clone(),
            private_network: held.private_network.clone(),
            key_in: if held.running { "keyring" } else { "" }.into(),
        })
    }
    fn accounts(&self) -> chat::Result<Vec<Ours>> {
        let held = self.held.lock().unwrap();
        let mut all = vec![Ours { address: ME.into(), primary: true, removed: held.removed, ..Default::default() }];
        all.extend(held.accounts.clone());
        Ok(all)
    }
    fn create_account(&self, name: &str, temporary: bool) -> chat::Result<()> {
        if self.refuse.load(Ordering::Relaxed) {
            return Err(Fail::Refused("the directory can't be reached".into()));
        }
        let name = Some(name.to_string()).filter(|n| !n.is_empty());
        self.held.lock().unwrap().accounts.push(Ours { address: ALT.into(), name, temporary, ..Default::default() });
        Ok(())
    }
    fn remove_account(&self, address: &str) -> chat::Result<()> {
        let mut held = self.held.lock().unwrap();
        held.accounts.retain(|a| a.address != address);
        held.convs.retain(|(c, _)| c.account != address);
        Ok(())
    }
    fn devices(&self, account: &str) -> chat::Result<Vec<Device>> {
        Ok(if account == ME { self.held.lock().unwrap().devices.clone() } else { Vec::new() })
    }
    fn remove_device(&self, _: &str, device: &str) -> chat::Result<()> {
        self.held.lock().unwrap().devices.retain(|d| d.id != device);
        Ok(())
    }
    fn rejoin(&self, _: &str) -> chat::Result<()> {
        self.held.lock().unwrap().removed = false;
        Ok(())
    }
    fn save_backup(&self, _: &str, path: &str, passphrase: &str) -> chat::Result<()> {
        if self.refuse.load(Ordering::Relaxed) {
            return Err(Fail::Refused("the disk is full".into()));
        }
        self.held.lock().unwrap().backups.push((path.into(), passphrase.into()));
        Ok(())
    }
    fn restore_backup(&self, path: &str, passphrase: &str) -> chat::Result<()> {
        let mut held = self.held.lock().unwrap();
        if !held.backups.contains(&(path.into(), passphrase.into())) {
            return Err(Fail::Refused("the passphrase is wrong, or this file is not a backup".into()));
        }
        held.accounts.push(Ours { address: ALT.into(), ..Default::default() });
        held.convs
            .push((Convo { id: "restored".into(), account: ALT.into(), group: true, history_only: true, ..Default::default() }, vec![]));
        Ok(())
    }
    fn display_name(&self, address: &str) -> chat::Result<String> {
        Ok(if address == BOB { "Bob".into() } else { String::new() })
    }
    fn set_display_name(&self, _: &str, name: &str) -> chat::Result<()> {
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
        if self.unreadable.lock().unwrap().as_deref() == Some(id) {
            return Err(Fail::Unreachable);
        }
        Ok(self.held.lock().unwrap().convs.iter().find(|(c, _)| c.id == id).map(|c| c.1.clone()).unwrap_or_default())
    }
    fn members(&self, id: &str) -> chat::Result<Vec<chat::Member>> {
        let member = |address: &str, pending| chat::Member { address: address.into(), pending, admin: false };
        let all = self.held.lock().unwrap().rosters.get(id).cloned();
        Ok(all.unwrap_or_else(|| vec![member(ME, false), member(EVE, true)]))
    }
    fn create_direct(&self, account: &str, address: &str) -> chat::Result<String> {
        while self.slow_open.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(1));
        }
        let unopened = self.unopened.swap(0, Ordering::Relaxed);
        if unopened == 1 {
            return Err(Fail::Refused("nobody has this address".into()));
        }
        let id = {
            let mut held = self.held.lock().unwrap();
            held.next += 1;
            held.opened += 1;
            format!("new{}", held.next)
        };
        let text_only = self.reads_text_only.load(Ordering::Relaxed);
        self.add(&id, Convo { account: account.into(), peer: Some(address.into()), text_only, ..Default::default() });
        if unopened == 2 {
            return Err(Fail::Unreachable);
        }
        Ok(id)
    }
    fn create_group(&self, account: &str, name: &str) -> chat::Result<String> {
        let inviters = Some(Inviters::Everyone);
        self.add(
            "made",
            Convo { account: account.into(), group: true, name: Some(name.into()), admin: true, inviters, ..Default::default() },
        );
        let us = chat::Member { address: account.into(), admin: true, ..Default::default() };
        self.held.lock().unwrap().rosters.insert("made".into(), vec![us]);
        Ok("made".into())
    }
    fn add_members(&self, id: &str, addresses: &[String]) -> chat::Result<()> {
        if self.refuse.load(Ordering::Relaxed) {
            return Err(Fail::Refused("an earlier add is still to be applied".into()));
        }
        self.added.lock().unwrap().push(addresses.to_vec());
        if let Some(roster) = self.held.lock().unwrap().rosters.get_mut(id) {
            roster.extend(addresses.iter().map(|a| chat::Member { address: a.clone(), ..Default::default() }));
        }
        Ok(())
    }
    fn send(&self, id: &str, text: &str, reply_to: Option<&str>) -> chat::Result<()> {
        self.stall();
        self.sent_at.lock().unwrap().push(Instant::now());
        let ended = self.held.lock().unwrap().convs.iter().any(|(c, _)| c.id == id && c.history_only);
        if ended || self.refuse.load(Ordering::Relaxed) {
            return Err(Fail::Refused("no".into()));
        }
        if self.revoked.lock().unwrap().iter().any(|c| c == id) {
            return Err(Fail::Revoked);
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
        let progress = if self.no_route.load(Ordering::Relaxed) { Progress::Failed } else { Progress::Sent };
        let (content, message_id, reply_to) = (text.into(), Some(message_id), reply_to.map(Into::into));
        let m = Message { from_self: true, content, timestamp_ms: at, message_id, progress, reply_to, ..Default::default() };
        self.push(id, m);
        if silent == 2 {
            Err(Fail::Unreachable)
        } else {
            Ok(())
        }
    }
    fn resend(&self, id: &str, message: &str) -> chat::Result<()> {
        self.stall();
        if self.refuse.load(Ordering::Relaxed) {
            return Err(Fail::Refused("the group changed since".into()));
        }
        self.held.lock().unwrap().resent.push(message.into());
        if !self.no_route.load(Ordering::Relaxed) && !self.with_typed(message, |m| m.progress = Progress::Sent) {
            self.with(id, |_, all| all.iter_mut().find(|m| m.message_id.as_deref() == Some(message)).unwrap().progress = Progress::Sent);
        }
        Ok(())
    }
    fn react(&self, id: &str, message: &str, emoji: &str, on: bool) -> chat::Result<()> {
        self.stall();
        self.held.lock().unwrap().reacted += 1;
        if self.refuse.load(Ordering::Relaxed) {
            return Err(Fail::Refused("no".into()));
        }
        let set = |reactions: &mut Vec<Reaction>| {
            reactions.retain(|r| r.emoji != emoji || !r.from_self);
            if on {
                reactions.push(Reaction { emoji: emoji.into(), from_self: true });
            }
        };
        if !self.with_typed(message, |m| set(&mut m.reactions)) {
            self.with(id, |_, all| set(&mut all.iter_mut().find(|m| m.message_id.as_deref() == Some(message)).unwrap().reactions));
        }
        Ok(())
    }
    fn edit(&self, id: &str, message: &str, text: &str) -> chat::Result<()> {
        self.stall();
        if self.refuse.load(Ordering::Relaxed) {
            return Err(Fail::Refused("no".into()));
        }
        let progress = if self.no_route.load(Ordering::Relaxed) { Progress::Failed } else { Progress::Sent };
        self.with_text(id, message, |m| (m.content, m.edited, m.progress) = (text.into(), true, progress));
        Ok(())
    }
    fn delete_messages(&self, id: &str, messages: &[String]) -> chat::Result<()> {
        self.stall();
        if self.refuse.load(Ordering::Relaxed) {
            return Err(Fail::Refused("no".into()));
        }
        let (first, also) = messages.split_first().unwrap();
        let empty = |m: &mut Typed| (m.payload_base64, m.deleted, m.reply_to, m.reactions) = (String::new(), true, None, vec![]);
        if !self.with_typed(first, empty) {
            self.with_text(id, first, |m| (m.content, m.deleted, m.reply_to, m.reactions) = (String::new(), true, None, vec![]));
        }
        self.typed.lock().unwrap().retain(|(_, m)| !also.contains(m.message_id.as_ref().unwrap()));
        Ok(())
    }
    fn mark_read(&self, id: &str, messages: &[String]) -> chat::Result<()> {
        let now = self.now();
        let begin = |d: &mut Option<Disappears>| {
            if let Some(d) = d {
                d.at_ms = d.at_ms.or(Some(now + u64::from(d.after_s) * 1000));
            }
        };
        for message in messages {
            self.held.lock().unwrap().begun.push(message.clone());
            if !self.with_typed(message, |m| begin(&mut m.disappears)) {
                self.with_text(id, message, |m| begin(&mut m.disappears));
            }
        }
        Ok(())
    }
    fn manage(&self, id: &str, change: &Change) -> chat::Result<()> {
        self.take(id, Some(change.clone()))
    }
    fn leave(&self, id: &str) -> chat::Result<()> {
        self.take(id, None)
    }
    fn send_typed(&self, id: &str, content_type: &str, payload_base64: &str, reply_to: Option<&str>) -> chat::Result<()> {
        self.stall();
        if let Some(left) = self.typed_left.lock().unwrap().as_mut() {
            *left = left.checked_sub(1).ok_or(Fail::Unreachable)?;
        }
        let (content_type, payload_base64, reply_to) = (content_type.into(), payload_base64.into(), reply_to.map(Into::into));
        let progress = if self.no_route.load(Ordering::Relaxed) { Progress::Failed } else { Progress::Sent };
        let m = Typed { from_self: true, content_type, payload_base64, reply_to, progress, ..Default::default() };
        self.record(id, Typed { timestamp_ms: self.now(), ..m });
        Ok(())
    }
    fn typed(&self, id: &str, after: i64) -> chat::Result<Vec<Typed>> {
        Ok(self.all_typed(id).into_iter().filter(|m| m.seq > after).take(7).collect())
    }
    fn delete(&self, id: &str) -> chat::Result<()> {
        if self.undeletable.lock().unwrap().as_deref() == Some(id) {
            return Err(Fail::Unreachable);
        }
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

/// A live chat with Bob, a group, and a chat with Cat from before a restart.
fn fake() -> Arc<Fake> {
    let fake = Arc::new(Fake::default());
    fake.held.lock().unwrap().running = true;
    fake.add("direct", Convo { peer: Some(BOB.into()), ..Default::default() });
    fake.add("group", Convo { group: true, name: Some("Cats".into()), ..Default::default() });
    fake.add("old", Convo { peer: Some(CAT.into()), history_only: true, ..Default::default() });
    for i in 0..20 {
        fake.receive("old", &format!("old {i}"), 1000 + i);
    }
    // Two that agree on sender, time and text.
    fake.receive("old", "same", 2000);
    fake.receive("old", "same", 2000);
    fake
}

/// The largest file that the account says it takes.
const MOST: usize = 40 << 10;

const SHORT: Waits = Waits {
    first_message: Duration::from_millis(300),
    offline: Duration::from_millis(300),
    change: Duration::from_millis(1500),
    let_in: Duration::ZERO,
    answer: Duration::from_millis(500),
};

fn open(fake: &Arc<Fake>, dir: &std::path::Path) -> (Adapter, Arc<Heard>) {
    let heard = Arc::new(Heard::default());
    let adapter = Adapter::open(dir, fake.clone(), heard.clone(), SHORT);
    until("loaded", || adapter.conversations(ME).is_ok_and(|c| c.len() >= 3));
    (adapter, heard)
}

fn say(a: &Adapter, text: &str, request: &str) -> Action {
    Action::Send { text: text.into(), reply_to: None, request: request.into(), run: conformance::run_of(a, ME), image: None }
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
    // The chat with Bob goes on from before a restart, and one group didn't outlive it.
    fake.add("before", Convo { peer: Some(BOB.into()), history_only: true, ..Default::default() });
    for i in 0..20 {
        fake.receive("before", &format!("before {i}"), 1000 + i);
    }
    fake.add("over", Convo { group: true, history_only: true, ..Default::default() });
    let (a, _) = open(&fake, &dir("conforms"));
    fake.receive("direct", "hello", fake.now());
    a.changed(Some("direct"));
    until("received", || a.window(ME, DIRECT, None, 200).unwrap().messages.len() == 21);
    conformance::reading(&a).unwrap();
    conformance::sending(&a, ME, DIRECT).unwrap();
    conformance::members_managed(&a, ME, BOB).unwrap();
    conformance::reading(&a).unwrap();
}

#[test]
fn a_sent_message_keeps_its_key() {
    let fake = fake();
    let (a, heard) = open(&fake, &dir("key"));
    fake.hang.store(true, Ordering::Relaxed);
    let key = a.act(ME, DIRECT, say(&a, "hi", "r1")).unwrap().unwrap();
    assert_eq!(sent(&a, DIRECT, &key), Sent::Queued);
    // chat_module is stuck, and everything still answers at once.
    let start = Instant::now();
    assert_eq!(a.act(ME, DIRECT, say(&a, "hi", "r1")).unwrap().unwrap(), key);
    a.conversations(ME).unwrap();
    assert!(start.elapsed() < Duration::from_millis(100));
    fake.hang.store(false, Ordering::Relaxed);
    until("handed off", || sent(&a, DIRECT, &key) == Sent::HandedOff);
    until("bound", || fake.held.lock().unwrap().convs[0].1.len() == 1);
    heard.0.lock().unwrap().clear();
    fake.held.lock().unwrap().convs[0].1[0].progress = Progress::Delivered;
    a.changed(Some("direct"));
    until("delivered", || sent(&a, DIRECT, &key) == Sent::Delivered);
    until("told", || heard.0.lock().unwrap().contains(&format!("changed {DIRECT}")));
    let w = a.window(ME, DIRECT, None, 10).unwrap();
    assert_eq!(w.messages.len(), 1);
}

#[test]
fn the_same_text_twice_is_two_messages() {
    let fake = fake();
    let (a, _) = open(&fake, &dir("twice"));
    let one = a.act(ME, DIRECT, say(&a, "hi", "r1")).unwrap().unwrap();
    let two = a.act(ME, DIRECT, say(&a, "hi", "r2")).unwrap().unwrap();
    until("both", || fake.held.lock().unwrap().convs[0].1.len() == 2);
    until("both handed", || sent(&a, DIRECT, &two) == Sent::HandedOff);
    let keys: Vec<String> = a.window(ME, DIRECT, None, 10).unwrap().messages.into_iter().map(|m| m.key).collect();
    assert_eq!(keys, [one, two]);
}

#[test]
fn a_refused_send_can_be_retried() {
    let fake = fake();
    let (a, _) = open(&fake, &dir("retry"));
    fake.refuse.store(true, Ordering::Relaxed);
    let key = a.act(ME, DIRECT, say(&a, "hi", "r1")).unwrap().unwrap();
    until("failed", || sent(&a, DIRECT, &key) == Sent::Failed { retry: true });
    fake.refuse.store(false, Ordering::Relaxed);
    a.act(ME, DIRECT, Action::Retry { key: key.clone() }).unwrap();
    until("handed off", || sent(&a, DIRECT, &key) == Sent::HandedOff);
    assert_eq!(a.window(ME, DIRECT, None, 10).unwrap().messages.len(), 1);
}

#[test]
fn a_send_without_an_answer_is_settled_by_the_history() {
    let fake = fake();
    let (a, _) = open(&fake, &dir("silent"));
    fake.silent.store(1, Ordering::Relaxed);
    let lost = a.act(ME, DIRECT, say(&a, "lost", "r1")).unwrap().unwrap();
    until("failed", || sent(&a, DIRECT, &lost) == Sent::Failed { retry: true });
    fake.silent.store(2, Ordering::Relaxed);
    let went = a.act(ME, DIRECT, say(&a, "went", "r2")).unwrap().unwrap();
    until("handed off", || sent(&a, DIRECT, &went) == Sent::HandedOff);
    a.act(ME, DIRECT, Action::Retry { key: lost.clone() }).unwrap();
    until("sent again", || sent(&a, DIRECT, &lost) == Sent::HandedOff);
    assert_eq!(a.window(ME, DIRECT, None, 10).unwrap().messages.len(), 2);
}

/// What a window shows, with the adapter's own notices in brackets.
fn shown(a: &Adapter, conversation: &str) -> Vec<String> {
    let say = |m: hurdling_cats_interface::Message| match m.body {
        Body::Text { plain, .. } => plain,
        Body::Notice(_) => format!("[{}]", m.key.split('-').next().unwrap()),
        other => format!("{other:?}"),
    };
    a.window(ME, conversation, None, 200).unwrap().messages.into_iter().map(say).collect()
}

#[test]
fn a_chat_with_somebody_outlives_restarts() {
    let (fake, dir) = (fake(), dir("lasting"));
    let (mut a, _) = open(&fake, &dir);
    fake.receive("direct", "before", fake.now());
    a.act(ME, DIRECT, say(&a, "and mine", "r1")).unwrap();
    until("said", || shown(&a, DIRECT) == ["before", "and mine"]);
    for round in 1..=3 {
        drop(a);
        fake.restart();
        let (b, _) = open(&fake, &dir);
        a = b;
        let mut texts = shown(&a, DIRECT);
        assert_eq!(texts.pop().unwrap(), "[restarted]");
        let chat = find(&a, DIRECT);
        assert_eq!((chat.state, chat.name.as_str(), chat.peer.as_deref()), (ConversationState::Joined, "Bob", Some(BOB)));
        assert_eq!(chat.preview.as_ref(), texts.last());
        // Bob would see an empty chat from nobody.
        assert_eq!(fake.opened(), round - 1, "nothing is started until we write");

        let asked = Instant::now();
        let one = a.act(ME, DIRECT, say(&a, &format!("one {round}"), "one")).unwrap().unwrap();
        let two = a.act(ME, DIRECT, say(&a, &format!("two {round}"), "two")).unwrap().unwrap();
        until("sent", || sent(&a, DIRECT, &one) == Sent::HandedOff && sent(&a, DIRECT, &two) == Sent::HandedOff);
        assert_eq!(fake.opened(), round, "both went into one");
        assert!(asked.elapsed() >= SHORT.first_message);
        texts.extend([format!("one {round}"), format!("two {round}")]);
        assert_eq!(shown(&a, DIRECT), texts);
        assert_eq!(fake.texts(&format!("new{}", fake.held.lock().unwrap().next - 2)), texts[texts.len() - 2..]);
    }
    let bobs = a.conversations(ME).unwrap().into_iter().filter(|c| c.peer.as_deref() == Some(BOB)).count();
    assert_eq!(bobs, 1);
}

#[test]
fn chat_module_restarting_alone_ends_no_chat_either() {
    let fake = fake();
    let (a, _) = open(&fake, &dir("alone"));
    fake.receive("direct", "before", fake.now());
    fake.restart();
    // Before the adapter knows.
    let key = a.act(ME, DIRECT, say(&a, "hi", "r1")).unwrap().unwrap();
    until("settled", || sent(&a, DIRECT, &key) != Sent::Queued);
    if sent(&a, DIRECT, &key) == (Sent::Failed { retry: true }) {
        until("known", || shown(&a, DIRECT).contains(&"[restarted]".to_string()));
        a.act(ME, DIRECT, Action::Retry { key: key.clone() }).unwrap();
    }
    until("sent", || sent(&a, DIRECT, &key) == Sent::HandedOff);
    assert_eq!((shown(&a, DIRECT), fake.opened()), (vec!["before".into(), "hi".into()], 1));
}

/// As Logos' released app does at each start.
#[test]
fn a_new_session_is_started_when_the_other_side_revoked_its_old_app() {
    let fake = fake();
    let (a, _) = open(&fake, &dir("revoked"));
    fake.receive("direct", "before", fake.now());
    a.changed(None);
    until("before", || shown(&a, DIRECT) == ["before"]);
    fake.revoked.lock().unwrap().push("direct".into());
    let one = a.act(ME, DIRECT, say(&a, "one", "r1")).unwrap().unwrap();
    let two = a.act(ME, DIRECT, say(&a, "two", "r2")).unwrap().unwrap();
    until("sent", || sent(&a, DIRECT, &one) == Sent::HandedOff && sent(&a, DIRECT, &two) == Sent::HandedOff);
    assert_eq!((fake.opened(), fake.texts("direct")), (1, vec!["before".to_string()]));
    assert_eq!(shown(&a, DIRECT), ["before", "one", "two"]);
}

#[test]
fn a_message_fails_while_a_revoked_app_is_in_the_group_or_in_a_session_just_started() {
    let fake = fake();
    let (a, _) = open(&fake, &dir("revoked-still"));
    *fake.revoked.lock().unwrap() = ["direct", "group"].iter().map(|c| c.to_string()).chain((0..9).map(|n| format!("new{n}"))).collect();
    a.changed(None);
    for (chat, opened) in [("group", 0), (DIRECT, 1)] {
        let key = a.act(ME, chat, say(&a, "hi", chat)).unwrap().unwrap();
        until("failed", || sent(&a, chat, &key) == Sent::Failed { retry: true });
        assert_eq!(fake.opened(), opened);
    }
}

#[test]
fn an_answer_goes_where_the_other_side_wrote_last() {
    let fake = fake();
    let (a, _) = open(&fake, &dir("theirs"));
    fake.receive("direct", "one", fake.now());
    a.changed(None);
    until("one", || shown(&a, DIRECT) == ["one"]);
    // Bob restarted, which nobody tells us, and wrote again. His first message says who it is.
    fake.add("theirs", Convo::default());
    a.changed(None);
    until("listed", || a.conversations(ME).unwrap().iter().any(|c| c.id == "theirs"));
    a.act(ME, "theirs", say(&a, "who is it", "r0")).unwrap();
    until("asked", || fake.texts("theirs") == ["who is it"]);
    fake.held.lock().unwrap().convs.iter_mut().find(|(c, _)| c.id == "theirs").unwrap().0.peer = Some(BOB.into());
    fake.receive("theirs", "it's me", fake.now() + 1);
    a.changed(None);
    until("one chat", || shown(&a, DIRECT) == ["one", "who is it", "it's me"]);
    assert!(a.conversations(ME).unwrap().iter().all(|c| c.id != "theirs"));
    assert_eq!(find(&a, DIRECT).unread, 2);
    // Somebody may still have it open under the id it had.
    assert_eq!(shown(&a, "theirs"), shown(&a, DIRECT));
    let key = a.act(ME, "theirs", say(&a, "hello again", "r1")).unwrap().unwrap();
    assert_eq!(a.act(ME, DIRECT, say(&a, "hello again", "r1")).unwrap().unwrap(), key);
    until("sent", || sent(&a, DIRECT, &key) == Sent::HandedOff);
    assert_eq!((fake.texts("theirs").pop().unwrap(), fake.texts("direct").len(), fake.opened()), ("hello again".into(), 1, 0));
}

#[test]
fn a_message_waits_for_a_retry_if_no_chat_can_be_started() {
    let fake = fake();
    let (a, _) = open(&fake, &dir("unopened"));
    fake.receive("direct", "before", fake.now());
    for how in [1, 2] {
        fake.restart();
        a.changed(None);
        until("ended", || shown(&a, DIRECT).contains(&"[restarted]".to_string()));
        let before = fake.opened();
        fake.unopened.store(how, Ordering::Relaxed);
        let key = a.act(ME, DIRECT, say(&a, &format!("try {how}"), &format!("r{how}"))).unwrap().unwrap();
        until("failed", || sent(&a, DIRECT, &key) == Sent::Failed { retry: true });
        a.changed(None);
        a.act(ME, DIRECT, Action::Retry { key: key.clone() }).unwrap();
        until("sent", || sent(&a, DIRECT, &key) == Sent::HandedOff);
        assert_eq!(fake.opened() - before, 1, "the one that was started without an answer is used");
        assert_eq!(shown(&a, DIRECT).iter().filter(|t| **t == format!("try {how}")).count(), 1);
    }
}

#[test]
fn history_from_before_a_restart_is_kept_in_order() {
    let fake = fake();
    // The clock was set back in this one, and the next began before it was over.
    for (session, times) in [("one", [5000, 4000, 9000]), ("two", [6000, 6000, 10_000])] {
        fake.add(session, Convo { peer: Some(EVE.into()), history_only: true, ..Default::default() });
        times.iter().enumerate().for_each(|(i, at)| fake.receive(session, &format!("{session} {i}"), *at));
    }
    // chat_module reads back only the newest.
    fake.held.lock().unwrap().convs.iter_mut().find(|(c, _)| c.id == "two").unwrap().0.message_count = 700;
    fake.receive("one", "same", 9500);
    fake.receive("two", "same", 9500);
    let (a, _) = open(&fake, &dir("order"));
    let eve = a.open_chat(ME, EVE).unwrap();
    assert_eq!(shown(&a, &eve), ["one 0", "one 1", "[cut]", "two 0", "two 1", "one 2", "same", "two 2", "same", "[restarted]"]);
    assert_eq!(a.window(ME, &eve, None, 200).unwrap().older, Older::Start);
    conformance::reading(&a).unwrap();
}

#[test]
fn a_chat_with_ended_sessions_is_found_without_the_network() {
    let fake = fake();
    fake.starting.store(true, Ordering::Relaxed);
    let (a, _) = open(&fake, &dir("found"));
    let chats = a.conversations(ME).unwrap().len();
    assert_eq!(a.open_chat(ME, &CAT.to_uppercase()).unwrap(), OLD);
    assert_eq!((a.conversations(ME).unwrap().len(), fake.opened()), (chats, 0));
    assert!(a.act(ME, OLD, say(&a, "hi", "r")).unwrap_err().message.contains("connecting"));
    let w = a.window(ME, OLD, None, 200).unwrap();
    assert_eq!(w.messages.len(), 23);
    assert_ne!(w.messages[20].key, w.messages[21].key);
    assert!(!w.messages[20].key.contains("same"), "a key carries no text");
}

#[test]
fn a_chat_is_started_with_somebody_new() {
    let fake = fake();
    let (a, _) = open(&fake, &dir("new"));
    assert_eq!(a.open_chat(ME, &BOB.to_uppercase()).unwrap(), DIRECT);
    a.leave(ME, DIRECT).unwrap();
    assert_eq!(a.open_chat(ME, BOB).unwrap(), DIRECT);
    assert_eq!(a.open_chat(ME, BOB).unwrap(), DIRECT);
    assert_eq!((find(&a, DIRECT).state, fake.opened()), (ConversationState::Joined, 1));
    fake.unopened.store(1, Ordering::Relaxed);
    assert_eq!(a.open_chat(ME, EVE).unwrap_err().code, Code::Failed);
    assert_eq!(a.open_chat(ME, ME).unwrap_err().code, Code::Invalid);
    assert_eq!(a.open_chat(ME, "bob").unwrap_err().code, Code::Invalid);
}

#[test]
fn leaving_a_chat_deletes_all_of_it() {
    let fake = fake();
    fake.add("before", Convo { peer: Some(BOB.into()), history_only: true, ..Default::default() });
    let (a, _) = open(&fake, &dir("leave"));
    *fake.undeletable.lock().unwrap() = Some("before".into());
    assert_eq!(a.leave(ME, DIRECT).unwrap_err().code, Code::Unavailable);
    *fake.undeletable.lock().unwrap() = None;
    a.leave(ME, DIRECT).unwrap();
    let mut deleted = fake.held.lock().unwrap().deleted.clone();
    deleted.sort();
    assert_eq!(deleted, ["before", "direct"]);
    assert_eq!(a.leave(ME, DIRECT).unwrap_err().code, Code::NotFound);
}

#[test]
fn what_was_read_is_known_across_sessions() {
    let (fake, dir) = (fake(), dir("read"));
    fake.add("before", Convo { peer: Some(BOB.into()), history_only: true, ..Default::default() });
    // As written before a chat had several sessions.
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("state.json"), r#"{"preset":null,"since":100,"read":{"before":2000,"old":3000}}"#).unwrap();
    for (session, at) in [("before", 1000), ("before", 3000), ("direct", 4000), ("direct", 5000)] {
        fake.receive(session, &format!("at {at}"), at);
    }
    let (a, _) = open(&fake, &dir);
    until("read", || shown(&a, DIRECT).len() == 4);
    assert_eq!((find(&a, DIRECT).unread, find(&a, OLD).unread), (3, 0));
    let w = a.window(ME, DIRECT, None, 10).unwrap();
    assert_eq!(w.read_to.as_ref(), Some(&w.messages[0].key));
    a.act(ME, DIRECT, Action::MarkRead { key: w.messages[2].key.clone() }).unwrap();
    drop(a);
    let (a, _) = open(&fake, &dir);
    until("read", || shown(&a, DIRECT).len() == 4);
    assert_eq!(find(&a, DIRECT).unread, 1);
    assert_eq!(a.window(ME, DIRECT, None, 10).unwrap().read_to.as_ref(), Some(&w.messages[2].key));
    // The notice at the end stands for all above it.
    fake.restart();
    a.changed(None);
    until("ended", || shown(&a, DIRECT).len() == 5);
    assert_eq!(find(&a, DIRECT).unread, 1);
    let last = a.window(ME, DIRECT, None, 1).unwrap().messages.remove(0);
    a.act(ME, DIRECT, Action::MarkRead { key: last.key }).unwrap();
    assert_eq!(find(&a, DIRECT).unread, 0);
}

#[test]
fn history_chat_module_no_longer_reads_back_is_gone() {
    let fake = fake();
    fake.held.lock().unwrap().convs[2].0.message_count = 700;
    let (a, _) = open(&fake, &dir("gone"));
    assert_eq!(a.window(ME, OLD, None, 200).unwrap().older, Older::Gone);
    assert_eq!(a.window(ME, OLD, None, 2).unwrap().older, Older::More);
}

#[test]
fn unread_and_the_read_position_outlive_a_restart_and_no_text_is_saved() {
    let fake = fake();
    let dir = dir("unread");
    let (a, _) = open(&fake, &dir);
    assert_eq!(find(&a, OLD).unread, 0, "what was there before the adapter counts as read");
    let at = fake.now() + 1;
    fake.receive("direct", "secret one", at);
    fake.receive("direct", "secret two", at + 1);
    a.changed(None);
    until("unread", || find(&a, DIRECT).unread == 2);
    let w = a.window(ME, DIRECT, None, 10).unwrap();
    a.act(ME, DIRECT, Action::MarkRead { key: w.messages[0].key.clone() }).unwrap();
    assert_eq!(find(&a, DIRECT).unread, 1);
    drop(a);
    let (a, _) = open(&fake, &dir);
    assert_eq!(find(&a, DIRECT).unread, 1);
    a.act(ME, DIRECT, say(&a, "secret three", "r")).unwrap();
    for file in std::fs::read_dir(&dir).unwrap() {
        let text = std::fs::read_to_string(file.unwrap().path()).unwrap();
        assert!(!text.contains("secret"), "{text}");
    }
}

/// As when chat_module hangs in its start. Its account would look as if it were gone.
#[test]
fn an_account_is_shown_while_chat_module_does_not_answer() {
    let fake = Arc::new(Fake::default());
    let dir = dir("silent");
    let open = || Adapter::open(&dir, fake.clone(), Arc::new(Heard::default()), SHORT);
    let a = open();
    assert!(!a.settings().known);
    a.start("logos.dev").unwrap();
    until("started", || a.accounts().unwrap().iter().any(|a| a.state == AccountState::Online));
    a.new_identity("", true).unwrap();
    until("made", || a.accounts().unwrap().len() == 2);
    drop(a);

    fake.held.lock().unwrap().running = false;
    fake.deaf.store(u64::MAX, Ordering::Relaxed);
    let a = open();
    let shown = || a.accounts().unwrap();
    // Not the temporary one, which ended.
    assert_eq!(shown().iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), [ME]);
    // Its calls are refused for a moment when it has just been loaded, which needs nobody's attention.
    until("asked", || fake.deaf.load(Ordering::Relaxed) < u64::MAX);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!((&shown()[0].state, &a.settings().connection), (&AccountState::Connecting, &AccountState::Connecting));
    until("said", || matches!(&shown()[0].state, AccountState::Attention(why) if why.contains("not answering")));
    // Nothing can be sent, and that no chats are listed doesn't mean that there are none.
    assert_eq!((shown()[0].run.as_str(), shown()[0].new_groups), ("", Invites::None));
    assert!(a.conversations(ME).is_err());
    let s = a.settings();
    assert!(s.known && s.identities.is_empty() && matches!(s.connection, AccountState::Offline(_)), "{s:?}");

    fake.deaf.store(0, Ordering::Relaxed);
    until("back", || shown()[0].state == AccountState::Online && !shown()[0].run.is_empty());
    assert!(a.conversations(ME).is_ok());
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
    assert_eq!(a.act(ME, DIRECT, say(&a, "hi", "r")).unwrap_err().code, Code::NotPossible);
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
    fake.add("over", Convo { group: true, out: Some(Out::Removed), ..Default::default() });
    let (a, _) = open(&fake, &dir("settings"));
    a.set_name(ME, " Fry ").unwrap();
    until("named", || a.settings().identities[0].name.as_deref() == Some("Fry"));
    a.set_name(ME, "  ").unwrap();
    until("refused", || a.settings().error.is_some());
    assert_eq!(a.settings().identities[0].name.as_deref(), Some("Fry"));

    assert!(!a.settings().in_hub);
    a.hub_reads();
    assert!(a.settings().in_hub);

    let ended = a.settings().ended;
    assert_eq!(ended, 1, "a chat with somebody goes on");
    let live = a.conversations(ME).unwrap().len() as u32 - ended;
    a.delete_ended().unwrap();
    until("deleted", || a.settings().ended == 0 && !a.settings().busy);
    assert_eq!(a.conversations(ME).unwrap().len() as u32, live);
}

#[test]
fn an_identity_runs_on_several_computers() {
    let fake = fake();
    let device = |id: &str, own| Device { id: id.into(), own };
    fake.held.lock().unwrap().devices = vec![device("desk", true), device("lap", false)];
    let (a, _) = open(&fake, &dir("computers"));
    let computers = || a.settings().identities[0].computers.iter().map(|c| (c.id.clone(), c.here)).collect::<Vec<_>>();
    until("both", || computers() == [("desk".into(), true), ("lap".into(), false)]);

    assert_eq!(a.remove_device(ME, "desk").unwrap_err().code, Code::NotPossible);
    assert_eq!(a.remove_device(ME, "phone").unwrap_err().code, Code::NotFound);
    a.remove_device(ME, "lap").unwrap();
    until("one", || computers() == [("desk".into(), true)]);

    assert_eq!(a.rejoin(ME).unwrap_err().code, Code::NotPossible);
    fake.held.lock().unwrap().removed = true;
    a.changed(None);
    until("removed", || a.settings().identities[0].removed);
    assert!(matches!(&a.accounts().unwrap()[0].state, AccountState::Attention(why) if why.contains("removed from this identity")));
    let refused = a.act(ME, DIRECT, say(&a, "hi", "r")).unwrap_err();
    assert!(refused.message.contains("removed from this identity"), "{refused:?}");
    a.rejoin(ME).unwrap();
    until("back", || !a.settings().identities[0].removed);
}

#[test]
fn a_backup_says_where_it_is_and_brings_its_groups_back() {
    let fake = fake();
    let (a, _) = open(&fake, &dir("backup"));
    until("listed", || !a.settings().identities.is_empty());
    let settled = || until("settled", || !a.settings().busy);

    fake.refuse.store(true, Ordering::Relaxed);
    a.save_backup(ME, "/b", "correct horse").unwrap();
    until("refused", || a.settings().error.is_some_and(|e| e.contains("full")));
    assert_eq!(a.settings().backed_up, None);
    fake.refuse.store(false, Ordering::Relaxed);
    a.save_backup(ME, "/b", "correct horse").unwrap();
    until("saved", || a.settings().backed_up.as_deref() == Some("/b"));
    settled();

    a.restore_backup("/b", "wrong").unwrap();
    until("refused", || a.settings().error.is_some_and(|e| e.contains("passphrase")));
    assert_eq!(a.settings().backed_up, None, "something else was asked for");
    let ended = a.settings().ended;
    a.restore_backup("/b", "correct horse").unwrap();
    until("here", || a.settings().identities.len() == 2);
    settled();
    assert_eq!(a.settings().ended, ended, "the group goes on, so it isn't offered for deletion");
}

#[test]
fn groups() {
    let fake = fake();
    let (a, _) = open(&fake, &dir("groups"));
    until("roster", || a.members(ME, "group").unwrap().len() == 2);
    assert!(a.members(ME, "group").unwrap()[1].name.as_deref().unwrap().ends_with("(joining, takes about two minutes)"));

    let made = a.create_group(ME, " Dogs ").unwrap();
    let group = find(&a, &made);
    assert_eq!((group.name.as_str(), group.kind, group.invites), ("Dogs", Kind::Group, Invites::Either));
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
    for chat in [DIRECT, OLD] {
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
    a.leave(ME, DIRECT).unwrap();
    // Once this is there, that list was taken in.
    fake.receive("group", "after", fake.now());
    fake.slow_list.store(false, Ordering::Relaxed);
    until("taken in", || {
        assert!(a.conversations(ME).unwrap().iter().all(|c| c.id != DIRECT));
        !a.window(ME, "group", None, 10).unwrap().messages.is_empty()
    });
}

#[test]
fn nobody_can_be_invited_to_a_group_that_a_restart_ended() {
    let fake = fake();
    fake.add("over", Convo { group: true, history_only: true, ..Default::default() });
    let (a, _) = open(&fake, &dir("over"));
    until("listed", || a.conversations(ME).unwrap().iter().any(|c| c.id == "over"));
    assert!(matches!(find(&a, "over").state, ConversationState::ReadOnly(why) if why.contains("invite you again")));
    assert_eq!(a.act(ME, "over", say(&a, "hi", "r")).unwrap_err().code, Code::NotPossible);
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
    let one = a.act(ME, &id, say(&a, "one", "r1")).unwrap().unwrap();
    let two = a.act(ME, &id, say(&a, "two", "r2")).unwrap().unwrap();
    assert_eq!(sent(&a, &id, &one), Sent::Queued);
    until("handed over", || sent(&a, &id, &one) == Sent::HandedOff && sent(&a, &id, &two) == Sent::HandedOff);
    assert!(fake.sent_at.lock().unwrap()[0] >= opened + Duration::from_millis(250));
    assert_eq!(fake.texts("new1"), ["one", "two"]);

    // A chat that has been there for a while doesn't wait.
    let asked = Instant::now();
    a.act(ME, DIRECT, say(&a, "now", "r3")).unwrap();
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
    a.act(ME, DIRECT, say(&a, "still goes", "r1")).unwrap();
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
    assert_eq!(find(&a, DIRECT).preview, None);
}

/// Chats with Bob and Cat that a restart ended, and a message to Bob whose chat is taking long to start.
fn slow_start(name: &str) -> (Arc<Fake>, Adapter, String) {
    let fake = fake();
    let (a, _) = open(&fake, &dir(name));
    fake.receive("direct", "before", fake.now());
    fake.restart();
    a.changed(None);
    until("ended", || shown(&a, DIRECT).contains(&"[restarted]".to_string()));
    fake.slow_open.store(true, Ordering::Relaxed);
    let key = a.act(ME, DIRECT, say(&a, "one", "r1")).unwrap().unwrap();
    (fake, a, key)
}

#[test]
fn a_chat_that_takes_long_to_start_holds_up_nothing_else() {
    let (fake, a, one) = slow_start("slow");
    let two = a.act(ME, DIRECT, say(&a, "two", "r2")).unwrap().unwrap();
    fake.add("cat", Convo { peer: Some(CAT.into()), ..Default::default() });
    a.changed(None);
    until("listed", || !shown(&a, OLD).contains(&"[restarted]".to_string()));
    let other = a.act(ME, OLD, say(&a, "hi", "r")).unwrap().unwrap();
    until("sent to Cat", || sent(&a, OLD, &other) == Sent::HandedOff);
    let asked = Instant::now();
    a.leave(ME, OLD).unwrap();
    assert_eq!(a.open_chat(ME, BOB).unwrap(), DIRECT);
    assert!(a.leave(ME, DIRECT).unwrap_err().message.contains("still being sent"));
    assert!(asked.elapsed() < Duration::from_secs(1));
    assert_eq!((sent(&a, DIRECT, &one), sent(&a, DIRECT, &two)), (Sent::Queued, Sent::Queued));
    fake.slow_open.store(false, Ordering::Relaxed);
    until("sent to Bob", || sent(&a, DIRECT, &one) == Sent::HandedOff && sent(&a, DIRECT, &two) == Sent::HandedOff);
    assert_eq!((shown(&a, DIRECT), fake.opened()), (vec!["before".into(), "one".into(), "two".into()], 1));
    a.leave(ME, DIRECT).unwrap();
}

#[test]
fn one_failed_start_settles_all_messages_that_wait_for_it() {
    let (fake, a, one) = slow_start("settled");
    let two = a.act(ME, DIRECT, say(&a, "two", "r2")).unwrap().unwrap();
    fake.unopened.store(1, Ordering::Relaxed);
    fake.slow_open.store(false, Ordering::Relaxed);
    let failed = Sent::Failed { retry: true };
    until("settled", || sent(&a, DIRECT, &one) == failed && sent(&a, DIRECT, &two) == failed);
    assert_eq!(fake.opened(), 0);
}

#[test]
fn a_history_that_could_not_be_read_is_read_again() {
    let fake = fake();
    let (a, _) = open(&fake, &dir("unreadable"));
    // Not gone, which only the history can say, and then chat_module restarts.
    *fake.unreadable.lock().unwrap() = Some("direct".into());
    fake.silent.store(1, Ordering::Relaxed);
    let key = a.act(ME, DIRECT, say(&a, "hi", "r")).unwrap().unwrap();
    until("handed over", || fake.sent_at.lock().unwrap().len() == 1);
    fake.restart();
    // Another change shows when that list was taken in.
    fake.receive("group", "seen", fake.now());
    a.changed(None);
    until("taken in", || shown(&a, "group") == ["seen"]);
    assert_eq!(sent(&a, DIRECT, &key), Sent::Queued);
    // Nothing about it changes any more.
    *fake.unreadable.lock().unwrap() = None;
    a.changed(None);
    until("settled", || sent(&a, DIRECT, &key) == Sent::Failed { retry: true });
}

#[test]
fn a_message_that_nothing_can_tell_about_any_more_fails() {
    let fake = fake();
    fake.add("before", Convo { peer: Some(BOB.into()), history_only: true, ..Default::default() });
    let (a, _) = open(&fake, &dir("untold"));
    *fake.unreadable.lock().unwrap() = Some("direct".into());
    fake.silent.store(2, Ordering::Relaxed);
    let key = a.act(ME, DIRECT, say(&a, "hi", "r")).unwrap().unwrap();
    until("sent", || fake.held.lock().unwrap().convs[0].1.len() == 1);
    // Deleted by another app.
    fake.delete("direct").unwrap();
    a.changed(None);
    until("settled", || sent(&a, DIRECT, &key) == Sent::Failed { retry: false });
}

#[test]
fn a_reader_with_the_former_id_hears_of_changes() {
    let fake = fake();
    fake.add("theirs", Convo::default());
    let (a, heard) = open(&fake, &dir("former"));
    until("listed", || a.conversations(ME).unwrap().iter().any(|c| c.id == "theirs"));
    fake.held.lock().unwrap().convs.iter_mut().find(|(c, _)| c.id == "theirs").unwrap().0.peer = Some(BOB.into());
    a.changed(None);
    until("one chat", || a.conversations(ME).unwrap().iter().all(|c| c.id != "theirs"));
    heard.0.lock().unwrap().clear();
    fake.receive("theirs", "it's me", fake.now());
    a.changed(None);
    until("told", || heard.0.lock().unwrap().contains(&"changed theirs".to_string()));
}

#[test]
fn a_clock_that_was_set_back_changes_neither_where_answers_go_nor_what_was_read() {
    let fake = fake();
    let (a, _) = open(&fake, &dir("clock"));
    let at = fake.now() + 60_000;
    fake.receive("direct", "one", at);
    a.changed(None);
    until("one", || shown(&a, DIRECT) == ["one"]);
    // Bob restarted, and the clock now shows an earlier time.
    fake.add("theirs", Convo { peer: Some(BOB.into()), ..Default::default() });
    fake.receive("theirs", "two", at - 2000);
    a.changed(None);
    until("two", || shown(&a, DIRECT) == ["two", "one"]);
    let one = a.window(ME, DIRECT, None, 10).unwrap().messages.pop().unwrap();
    a.act(ME, DIRECT, Action::MarkRead { key: one.key }).unwrap();
    assert_eq!(find(&a, DIRECT).unread, 0);
    fake.receive("theirs", "three", at - 1000);
    a.changed(None);
    until("three", || shown(&a, DIRECT).len() == 3);
    assert_eq!(find(&a, DIRECT).unread, 1);
    a.act(ME, DIRECT, say(&a, "answer", "r")).unwrap();
    until("sent", || fake.texts("theirs").contains(&"answer".to_string()));
}

fn message(a: &Adapter, conversation: &str, key: &str) -> hurdling_cats_interface::Message {
    a.window(ME, conversation, None, 200).unwrap().messages.into_iter().find(|m| m.key == key).unwrap()
}

#[test]
fn a_chat_that_chat_module_kept_just_goes_on() {
    let (fake, dir) = (fake(), dir("kept"));
    let (a, _) = open(&fake, &dir);
    fake.receive("direct", "before", fake.now());
    a.act(ME, DIRECT, say(&a, "mine", "r1")).unwrap();
    until("said", || shown(&a, DIRECT) == ["before", "mine"]);
    drop(a);
    // While it was closed.
    fake.receive("direct", "meanwhile", fake.now() + 1);
    fake.receive("group", "in the group", fake.now() + 1);
    let (a, _) = open(&fake, &dir);
    assert_eq!(shown(&a, DIRECT), ["before", "mine", "meanwhile"]);
    assert_eq!((find(&a, DIRECT).unread, find(&a, "group").unread), (2, 1));
    a.act(ME, DIRECT, say(&a, "here again", "r2")).unwrap();
    a.act(ME, "group", say(&a, "me too", "r3")).unwrap();
    until("sent", || fake.texts("direct").len() == 4 && fake.texts("group").len() == 2);
    assert_eq!(fake.opened(), 0);
}

#[test]
fn a_message_that_found_no_way_is_sent_again_under_its_id() {
    let fake = fake();
    let (a, _) = open(&fake, &dir("no-route"));
    fake.no_route.store(true, Ordering::Relaxed);
    let key = a.act(ME, DIRECT, say(&a, "hi", "r1")).unwrap().unwrap();
    let failed = Sent::Failed { retry: true };
    until("failed", || sent(&a, DIRECT, &key) == failed);
    let id = fake.with("direct", |_, all| all[0].message_id.clone().unwrap());

    // Pressed twice while it is on its way.
    fake.hang.store(true, Ordering::Relaxed);
    a.act(ME, DIRECT, Action::Retry { key: key.clone() }).unwrap();
    assert_eq!(sent(&a, DIRECT, &key), Sent::Queued);
    assert_eq!(a.act(ME, DIRECT, Action::Retry { key: key.clone() }).unwrap_err().code, Code::NotPossible);
    fake.hang.store(false, Ordering::Relaxed);
    until("failed again", || sent(&a, DIRECT, &key) == failed);

    // Refused twice, and said once.
    fake.refuse.store(true, Ordering::Relaxed);
    for _ in 0..2 {
        a.act(ME, DIRECT, Action::Retry { key: key.clone() }).unwrap();
        until("refused", || sent(&a, DIRECT, &key) == failed);
        assert_eq!(shown(&a, DIRECT), ["hi", "[unsent]"]);
    }
    fake.refuse.store(false, Ordering::Relaxed);

    fake.no_route.store(false, Ordering::Relaxed);
    a.act(ME, DIRECT, Action::Retry { key: key.clone() }).unwrap();
    until("sent", || sent(&a, DIRECT, &key) == Sent::HandedOff);
    assert_eq!(fake.held.lock().unwrap().resent, [id.clone(), id]);
    assert_eq!((fake.texts("direct"), shown(&a, DIRECT)), (vec!["hi".to_string()], vec!["hi".to_string(), "[unsent]".to_string()]));
    assert_eq!(a.act(ME, DIRECT, Action::Retry { key }).unwrap_err().code, Code::NotPossible);
}

#[test]
fn a_failed_message_from_before_a_restart_can_be_sent_again() {
    let fake = fake();
    fake.push(
        "direct",
        Message {
            from_self: true,
            content: "lost".into(),
            timestamp_ms: 5,
            message_id: Some("x".into()),
            progress: Progress::Failed,
            ..Default::default()
        },
    );
    // Nothing more can be sent in this one.
    fake.push(
        "old",
        Message {
            from_self: true,
            content: "lost".into(),
            timestamp_ms: 5,
            message_id: Some("y".into()),
            progress: Progress::Failed,
            ..Default::default()
        },
    );
    let (a, _) = open(&fake, &dir("failed-before"));
    assert_eq!(sent(&a, OLD, "m-y"), Sent::Failed { retry: false });
    a.act(ME, DIRECT, Action::Retry { key: "m-x".into() }).unwrap();
    until("sent", || sent(&a, DIRECT, "m-x") == Sent::HandedOff);
    assert_eq!(fake.held.lock().unwrap().resent, ["x"]);
}

#[test]
fn replies_name_what_they_answer() {
    let fake = fake();
    let (a, _) = open(&fake, &dir("replies"));
    let theirs = |text: &str, id: &str, to: Option<&str>| Message {
        content: text.into(),
        timestamp_ms: fake.now(),
        sender: Some(BOB.into()),
        message_id: Some(id.into()),
        reply_to: to.map(Into::into),
        ..Default::default()
    };
    fake.push("direct", theirs("question\nwith more", "q", None));
    a.changed(None);
    until("asked", || shown(&a, DIRECT).len() == 1);
    assert_eq!(message(&a, DIRECT, "m-q").can, [Can::Reply, Can::React]);
    let reply = |text: &str, to: &str| Action::Send {
        text: text.into(),
        reply_to: Some(to.into()),
        request: text.into(),
        run: conformance::run_of(&a, ME),
        image: None,
    };
    fake.hang.store(true, Ordering::Relaxed);
    let one = a.act(ME, DIRECT, reply("answer", "m-q")).unwrap().unwrap();
    // To one that has no id yet.
    let two = a.act(ME, DIRECT, reply("and more", &one)).unwrap().unwrap();
    let quote = |key: &str| message(&a, DIRECT, key).reply_to.unwrap();
    assert_eq!((quote(&one).key.as_deref(), quote(&one).preview.as_deref()), (Some("m-q"), Some("question")));
    assert_eq!(quote(&two).key.as_ref(), Some(&one));
    fake.hang.store(false, Ordering::Relaxed);
    until("sent", || sent(&a, DIRECT, &two) == Sent::HandedOff && fake.texts("direct").len() == 3);
    let (id, to): (Vec<_>, Vec<_>) = fake.messages("direct").unwrap().into_iter().map(|m| (m.message_id.unwrap(), m.reply_to)).unzip();
    assert_eq!(to, [None, Some("q".into()), Some(id[1].clone())]);
    until("bound", || quote(&two).key.as_ref() == Some(&one) && quote(&one).sender.as_deref() == Some(BOB));

    // What isn't here any more is said to be answered all the same.
    fake.push("direct", theirs("to what?", "z", Some("gone")));
    a.changed(None);
    until("there", || shown(&a, DIRECT).len() == 4);
    assert_eq!(message(&a, DIRECT, "m-z").reply_to.unwrap().key, None);
    // What was said in a chat that is history can't be found by the other side.
    let old = a.window(ME, OLD, None, 1).unwrap().messages.remove(0).key;
    assert_eq!(a.act(ME, OLD, reply("late", &old)).unwrap_err().code, Code::NotPossible);
}

#[test]
fn an_answer_to_a_message_that_failed_waits_for_it() {
    let fake = fake();
    let (a, _) = open(&fake, &dir("answer-failed"));
    fake.hang.store(true, Ordering::Relaxed);
    fake.refuse.store(true, Ordering::Relaxed);
    let one = a.act(ME, DIRECT, say(&a, "one", "r1")).unwrap().unwrap();
    let two = a
        .act(
            ME,
            DIRECT,
            Action::Send {
                text: "two".into(),
                reply_to: Some(one.clone()),
                request: "r2".into(),
                run: conformance::run_of(&a, ME),
                image: None,
            },
        )
        .unwrap()
        .unwrap();
    fake.hang.store(false, Ordering::Relaxed);
    let failed = Sent::Failed { retry: true };
    until("failed", || sent(&a, DIRECT, &one) == failed && sent(&a, DIRECT, &two) == failed);
    fake.refuse.store(false, Ordering::Relaxed);
    a.act(ME, DIRECT, Action::Retry { key: one }).unwrap();
    a.act(ME, DIRECT, Action::Retry { key: two.clone() }).unwrap();
    until("sent", || sent(&a, DIRECT, &two) == Sent::HandedOff);
    assert!(fake.messages("direct").unwrap()[1].reply_to.is_some());
}

#[test]
fn reactions_show_at_once_and_go_if_they_fail() {
    let fake = fake();
    let (a, _) = open(&fake, &dir("reactions"));
    let bobs = |emoji: &str| Reaction { emoji: emoji.into(), from_self: false };
    let m = Message {
        content: "hi".into(),
        timestamp_ms: fake.now(),
        sender: Some(BOB.into()),
        message_id: Some("h".into()),
        ..Default::default()
    };
    fake.push("direct", Message { reactions: vec![bobs("🐈"), bobs("👍")], ..m });
    a.changed(None);
    until("there", || shown(&a, DIRECT).len() == 1);
    let reactions =
        || message(&a, DIRECT, "m-h").reactions.into_iter().map(|r| format!("{} {} {}", r.emoji, r.count, r.mine)).collect::<Vec<_>>();
    assert_eq!(reactions(), ["🐈 1 false", "👍 1 false"]);
    let react = |on| a.act(ME, DIRECT, Action::React { key: "m-h".into(), emoji: "👍".into(), on }).unwrap();
    fake.hang.store(true, Ordering::Relaxed);
    react(true);
    assert_eq!(reactions(), ["🐈 1 false", "👍 2 true"]);
    fake.hang.store(false, Ordering::Relaxed);
    until("given", || fake.with("direct", |_, all| all[0].reactions.len() == 3));
    react(false);
    until("taken back", || fake.held.lock().unwrap().reacted == 2);
    until("settled", || reactions() == ["🐈 1 false", "👍 1 false"]);
    fake.refuse.store(true, Ordering::Relaxed);
    react(true);
    until("asked", || fake.held.lock().unwrap().reacted == 3);
    until("gone again", || reactions() == ["🐈 1 false", "👍 1 false"]);
    assert_eq!(shown(&a, DIRECT), ["hi", "[unreacted]"]);
    // Nobody hears of one to what is history.
    let old = a.window(ME, OLD, None, 1).unwrap().messages.remove(0).key;
    assert_eq!(a.act(ME, OLD, Action::React { key: old, emoji: "👍".into(), on: true }).unwrap_err().code, Code::NotPossible);
}

/// A group that we made, with Bob in it. Its changes take until they are told to land.
fn our_group(name: &str) -> (Arc<Fake>, Adapter, Arc<Heard>, String) {
    let fake = fake();
    let (a, heard) = open(&fake, &dir(name));
    let id = a.create_group(ME, "Cats").unwrap();
    a.invite(ME, &id, &[BOB.into()]).unwrap();
    until("joined", || a.members(ME, &id).unwrap().len() == 2);
    fake.slow_change.store(true, Ordering::Relaxed);
    (fake, a, heard, id)
}

#[test]
fn a_change_to_a_group_shows_once_it_is_made() {
    let (fake, a, heard, id) = our_group("changes");
    let bob = || a.members(ME, &id).unwrap().into_iter().find(|m| m.address == BOB);
    assert_eq!((bob().unwrap().role, bob().unwrap().can), (Role::Member, vec![MemberCan::SetRole, MemberCan::Remove]));
    let changes = [
        Change::Rename { name: "Dogs".into() },
        Change::SetInviters { who: Inviters::Admins },
        Change::SetRole { address: BOB.into(), role: Role::Admin },
    ];
    for change in &changes {
        // Asked twice, as after no answer.
        a.manage(ME, &id, change.clone()).unwrap();
        a.manage(ME, &id, change.clone()).unwrap();
    }
    assert_eq!(fake.held.lock().unwrap().taken.len(), 3);
    let group = find(&a, &id);
    assert_eq!((group.name.as_str(), group.inviters, group.changing.as_slice()), ("Cats", Some(Inviters::Everyone), &changes[..]));
    assert_eq!((bob().unwrap().role, bob().unwrap().can), (Role::Member, vec![]));
    heard.0.lock().unwrap().clear();
    fake.land();
    a.changed(Some(&id));
    until("made", || find(&a, &id).changing.is_empty());
    let group = find(&a, &id);
    assert_eq!((group.name.as_str(), group.inviters, bob().unwrap().role), ("Dogs", Some(Inviters::Admins), Role::Admin));
    // It is told after it shows.
    until("told", || heard.0.lock().unwrap().contains(&format!("changed {id}")));

    a.manage(ME, &id, Change::Remove { address: BOB.into() }).unwrap();
    a.changed(Some(&id));
    assert!(bob().is_some(), "not gone before it is so");
    fake.land();
    a.changed(Some(&id));
    until("gone", || bob().is_none() && find(&a, &id).changing.is_empty());
    assert!(shown(&a, &id).is_empty());
}

#[test]
fn a_change_that_never_comes_is_said_to_have_failed() {
    let (fake, a, _, id) = our_group("unchanged");
    a.manage(ME, &id, Change::Remove { address: BOB.into() }).unwrap();
    fake.held.lock().unwrap().taken.clear();
    std::thread::sleep(SHORT.change);
    a.changed(Some(&id));
    until("given up on", || find(&a, &id).changing.is_empty());
    assert_eq!(a.members(ME, &id).unwrap().len(), 2);
    let said = a.window(ME, &id, None, 10).unwrap().messages.remove(0).body;
    assert!(matches!(&said, Body::Notice(text) if text.starts_with("Bob wasn't removed and is still in this group")), "{said:?}");
    // It can be tried again.
    a.manage(ME, &id, Change::Remove { address: BOB.into() }).unwrap();
    assert_eq!(find(&a, &id).changing.len(), 1);
    fake.refuse.store(true, Ordering::Relaxed);
    assert!(a.manage(ME, &id, Change::Rename { name: "x".into() }).unwrap_err().message.contains("earlier change"));
    assert_eq!(find(&a, &id).changing.len(), 1);
}

#[test]
fn a_change_that_the_module_gives_up_is_said_at_once() {
    let (_, a, _, id) = our_group("given-up");
    a.manage(ME, &id, Change::Rename { name: "Cats".into() }).unwrap();
    a.manage(ME, &id, Change::SetRole { address: BOB.into(), role: Role::Admin }).unwrap();
    a.change_failed(&id, "metadata", "", "only an admin of this group can do that");
    a.change_failed(&id, "invite", CAT, "somebody else changed the group at the same time; invite them again");
    assert_eq!(find(&a, &id).changing, [Change::SetRole { address: BOB.into(), role: Role::Admin }]);
    let messages = a.window(ME, &id, None, 10).unwrap().messages;
    let said = |start: &str| messages.iter().any(|m| matches!(&m.body, Body::Notice(text) if text.starts_with(start)));
    assert!(said("This group wasn't renamed: only an admin"), "{messages:?}");
    assert!(said("cccccccc…cccccc wasn't added: somebody else changed") || said("Cat wasn't added"), "{messages:?}");
}

#[test]
fn a_group_that_we_left_or_were_put_out_of_stays_to_be_read() {
    let (fake, a, _, id) = our_group("left-group");
    fake.receive(&id, "hello", fake.now());
    a.changed(None);
    until("heard", || shown(&a, &id) == ["hello"]);
    a.leave(ME, &id).unwrap();
    assert_eq!(find(&a, &id).leaving, Leaving::None);
    assert_eq!(a.leave(ME, &id).unwrap_err().code, Code::NotPossible);
    conformance::reading(&a).unwrap();
    assert_eq!(fake.held.lock().unwrap().taken.len(), 1);
    assert!(matches!(find(&a, &id).state, ConversationState::ReadOnly(why) if why.contains("leaving")));
    assert!(fake.held.lock().unwrap().deleted.is_empty());
    fake.land();
    a.changed(None);
    until("out", || find(&a, &id).state == ConversationState::Ended("You left this group.".into()));
    assert_eq!(shown(&a, &id), ["hello"]);
    conformance::reading(&a).unwrap();
    a.leave(ME, &id).unwrap();
    assert_eq!(fake.held.lock().unwrap().deleted, [id]);

    fake.with("group", |c, _| c.out = Some(Out::Removed));
    a.changed(None);
    until("put out", || find(&a, "group").state == ConversationState::Ended("You were removed from this group.".into()));
}

#[test]
fn nothing_but_text_goes_to_an_app_that_reads_only_that() {
    let fake = fake();
    fake.add("direct", Convo { peer: Some(BOB.into()), text_only: true, ..Default::default() });
    let (a, _) = open(&fake, &dir("text-only"));
    fake.receive("direct", "hello", fake.now());
    a.changed(None);
    until("heard", || shown(&a, DIRECT) == ["hello"]);
    let heard = a.window(ME, DIRECT, None, 10).unwrap().messages.remove(0);
    assert!(heard.can.is_empty());
    let answer = Action::Send {
        text: "hi".into(),
        reply_to: Some(heard.key.clone()),
        request: "r".into(),
        run: conformance::run_of(&a, ME),
        image: None,
    };
    assert_eq!(a.act(ME, DIRECT, answer).unwrap_err().code, Code::NotPossible);
    let react = Action::React { key: heard.key, emoji: "x".into(), on: true };
    assert_eq!(a.act(ME, DIRECT, react).unwrap_err().code, Code::NotPossible);
    assert!(find(&a, DIRECT).text_only);
    assert!(a.act(ME, DIRECT, picture(&a, 10, "", "p")).unwrap_err().message.contains("can't show anything but text"));
    assert!(a.act(ME, DIRECT, file(&a, 10, None, "", "f")).unwrap_err().message.contains("can't show anything but text"));
    assert!(fake.all_typed("direct").is_empty());

    // A chat that was there only as history, as whoever it is with has no newer app than we knew.
    fake.restart();
    a.changed(None);
    until("ended", || shown(&a, DIRECT).contains(&"[restarted]".to_string()));
    fake.reads_text_only.store(true, Ordering::Relaxed);
    let key = a.act(ME, DIRECT, picture(&a, 10, "", "q")).unwrap().unwrap();
    until("not sent", || sent(&a, DIRECT, &key) == Sent::Failed { retry: false });
    assert!(shown(&a, DIRECT).contains(&"[unsent]".to_string()));
    assert!(fake.typed.lock().unwrap().is_empty());
}

#[test]
fn only_admins_are_offered_to_run_a_group() {
    let fake = fake();
    let all = [ME, BOB].map(|m| chat::Member { address: m.into(), admin: m == BOB, ..Default::default() });
    fake.held.lock().unwrap().rosters.insert("group".into(), all.to_vec());
    fake.with("group", |c, _| c.inviters = Some(Inviters::Admins));
    let (a, _) = open(&fake, &dir("member"));
    until("roster", || a.members(ME, "group").unwrap().len() == 2);
    let group = find(&a, "group");
    assert_eq!((group.can, group.inviters, group.invites, group.leaving), (vec![], Some(Inviters::Admins), Invites::None, Leaving::Kept));
    let bob = a.members(ME, "group").unwrap().remove(1);
    assert_eq!((bob.role, bob.can), (Role::Admin, vec![]));
    assert_eq!(a.manage(ME, "group", Change::Remove { address: BOB.into() }).unwrap_err().code, Code::NotPossible);
    conformance::reading(&a).unwrap();
}

/// Another identity, which talks with Bob too.
fn two(name: &str, temporary: bool) -> (Arc<Fake>, PathBuf, Adapter, Arc<Heard>) {
    let (fake, dir) = (fake(), dir(name));
    let (a, heard) = open(&fake, &dir);
    a.new_identity(" Alt ", temporary).unwrap();
    until("made", || a.accounts().unwrap().len() == 2 && !a.settings().busy);
    assert_eq!(a.open_chat(ALT, BOB).unwrap(), DIRECT);
    (fake, dir, a, heard)
}

#[test]
fn identities_are_kept_apart() {
    let (fake, _, a, heard) = two("two", false);
    let accounts: Vec<_> = a.accounts().unwrap().into_iter().map(|a| (a.id, a.name, a.temporary)).collect();
    assert_eq!(accounts, [(ME.into(), None, false), (ALT.into(), Some("Alt".into()), false)]);
    heard.0.lock().unwrap().clear();
    fake.receive("direct", "to the first", fake.now());
    fake.receive("new1", "to the other", fake.now());
    a.changed(None);
    let texts = |account: &str| -> Vec<Body> { a.window(account, DIRECT, None, 9).unwrap().messages.into_iter().map(|m| m.body).collect() };
    until("heard", || texts(ME).len() == 1 && texts(ALT).len() == 1);
    assert_eq!((texts(ME), texts(ALT)), (vec![Body::text("to the first")], vec![Body::text("to the other")]));
    assert_eq!(a.conversations(ALT).unwrap().len(), 1);
    a.act(ALT, DIRECT, say(&a, "from Alt", "r1")).unwrap();
    until("sent", || fake.texts("new1") == ["to the other", "from Alt"]);
    let mine = a.window(ALT, DIRECT, None, 1).unwrap().messages.remove(0);
    assert_eq!((mine.sender.address.as_str(), mine.sender.name.as_deref()), (ALT, Some("Alt")));
    assert_eq!(fake.texts("direct").len(), 1);
    let group = a.create_group(ALT, "Alts").unwrap();
    assert_eq!(
        (a.members(ALT, &group).unwrap()[0].address.as_str(), a.window(ME, &group, None, 1).unwrap_err().code),
        (ALT, Code::NotFound)
    );
    conformance::reading(&a).unwrap();

    assert_eq!(a.remove_identity(ME).unwrap_err().code, Code::NotPossible);
    a.remove_identity(ALT).unwrap();
    until("removed", || a.accounts().unwrap().len() == 1);
    assert_eq!(a.conversations(ALT).unwrap_err().code, Code::NotFound);
    assert_eq!(texts(ME).len(), 1);
}

#[test]
fn nothing_of_a_throwaway_identity_is_written_down() {
    for temporary in [true, false] {
        let (fake, dir, a, _) = two(&format!("throwaway-{temporary}"), temporary);
        fake.receive("new1", "hi", fake.now() + 1);
        a.changed(None);
        until("unread", || a.conversations(ALT).unwrap()[0].unread == 1);
        let key = a.window(ALT, DIRECT, None, 1).unwrap().messages.remove(0).key;
        a.act(ALT, DIRECT, Action::MarkRead { key }).unwrap();
        assert_eq!(a.conversations(ALT).unwrap()[0].unread, 0);
        let group = a.create_group(ALT, "Alts").unwrap();
        a.invite_link(ALT, &group).unwrap();
        // Something else that is saved.
        a.hide(false).unwrap();
        let saved = || std::fs::read_to_string(dir.join("state.json")).unwrap();
        assert_eq!([saved().contains("new1"), saved().contains(ALT)], [!temporary; 2], "{}", saved());
        a.remove_identity(ALT).unwrap();
        until("removed", || a.accounts().unwrap().len() == 1 && !a.settings().busy);
        assert!(!saved().contains("new1") && !saved().contains(ALT));
    }
}

#[test]
fn an_identity_that_did_not_start_says_why() {
    let fake = fake();
    fake.held.lock().unwrap().accounts.push(Ours {
        address: ALT.into(),
        error: Some("its files are damaged.".into()),
        ..Default::default()
    });
    let (a, _) = open(&fake, &dir("broken"));
    let alt = a.accounts().unwrap().remove(1);
    assert!(matches!(&alt.state, AccountState::Attention(why) if why.contains("files are damaged. Start")), "{alt:?}");
    assert_eq!(a.open_chat(ALT, BOB).unwrap_err().code, Code::NotPossible);
    conformance::reading(&a).unwrap();
}

#[test]
fn hiding_sends_nothing_until_the_network_node_does_it() {
    let (fake, dir) = (Arc::new(Fake::default()), dir("hide"));
    fake.add("direct", Convo { peer: Some(BOB.into()), ..Default::default() });
    let a = Adapter::open(&dir, fake.clone(), Arc::new(Heard::default()), SHORT);
    a.start("logos.dev").unwrap();
    let online = |a: &Adapter| a.accounts().unwrap().iter().any(|a| a.state == AccountState::Online);
    until("online", || online(&a));
    assert_eq!((a.settings().hide, a.settings().hiding), (false, Hiding::Off));
    a.hide(true).unwrap();
    assert_eq!((a.settings().hide, a.settings().hiding), (true, Hiding::AfterRestart));
    assert!(matches!(&a.accounts().unwrap()[0].state, AccountState::Attention(why) if why.contains("when you restart Basecamp")));
    assert!(a.act(ME, DIRECT, say(&a, "hi", "r")).unwrap_err().message.contains("isn't sent"));
    assert!(a.open_chat(ME, EVE).is_err() && a.create_group(ME, "Cats").is_err());
    a.hide(false).unwrap();
    assert!(online(&a));
    a.hide(true).unwrap();
    drop(a);

    // Basecamp restarts, and with it the node.
    let restart = |why: &str| {
        let mut held = fake.held.lock().unwrap();
        (held.running, held.anonymity, held.why) = (false, String::new(), why.into());
    };
    restart("");
    let a = Adapter::open(&dir, fake.clone(), Arc::new(Heard::default()), SHORT);
    until("online", || online(&a));
    assert_eq!((fake.held.lock().unwrap().anonymity.as_str(), a.settings().hiding), ("required", Hiding::On));
    a.act(ME, DIRECT, say(&a, "hidden", "r")).unwrap();
    until("sent", || fake.texts("direct") == ["hidden"]);
    a.hide(false).unwrap();
    assert_eq!(a.settings().hiding, Hiding::StillOn);
    a.hide(true).unwrap();
    drop(a);

    restart("another node is there");
    fake.held.lock().unwrap().anonymity = "unknown".into();
    let a = Adapter::open(&dir, fake.clone(), Arc::new(Heard::default()), SHORT);
    until("failed", || a.settings().hiding == Hiding::Failed("another node is there".into()));
    until(
        "said",
        || matches!(a.accounts().unwrap().first().map(|a| &a.state), Some(AccountState::Attention(why)) if why.contains("another node is there")),
    );
    assert!(a.act(ME, DIRECT, say(&a, "open", "r")).unwrap_err().message.contains("sends nothing"));
    fake.held.lock().unwrap().anonymity = "off".into();
    a.changed(None);
    until("said simply", || matches!(a.settings().hiding, Hiding::Failed(why) if why.contains("another app started the network first")));
    assert_eq!(fake.texts("direct"), ["hidden"]);
}

fn invitation(id: &str, host: &str) -> String {
    let node = format!("/dns4/{host}/tcp/60000/p2p/16Uiu2");
    serde_json::json!({"phi_chat_network": 1, "id": id, "name": format!("The {id}s"), "cluster_id": 31234, "shards": 8,
                       "entry_nodes": [node], "store_node": node, "directory": format!("http://{host}:8080/secret")})
    .to_string()
}

#[test]
fn a_private_network_is_joined_before_the_account_starts() {
    let (fake, dir) = (Arc::new(Fake::default()), dir("private-first"));
    let a = Adapter::open(&dir, fake.clone(), Arc::new(Heard::default()), SHORT);
    assert!(a.join("hello").is_err());
    let preview = a.read_invitation(&invitation("cat", "cats.example.org")).unwrap();
    assert_eq!((preview.name.as_str(), preview.hosts, preview.known), ("The cats", vec!["cats.example.org".to_string()], false));
    assert!(a.settings().networks.private.is_none() && fake.held.lock().unwrap().inits.is_empty(), "only looked at");

    assert_eq!(a.settings().key_in, None);
    a.join(&preview.text).unwrap();
    until("started", || a.settings().running && !a.settings().busy);
    assert_eq!(a.settings().key_in.as_deref(), Some("keyring"));
    let networks = a.settings().networks;
    assert_eq!((networks.private.unwrap().name.as_str(), networks.after_restart), ("The cats", false));
    assert_eq!(fake.held.lock().unwrap().inits, ["/dns4/cats.example.org/tcp/60000/p2p/16Uiu2"]);
    assert_eq!(a.invitation().unwrap(), preview.text);
    assert!(a.hide(true).unwrap_err().message.contains("can't hide"));
}

#[test]
fn another_network_waits_for_a_restart() {
    let (fake, dir) = (Arc::new(Fake::default()), dir("private-later"));
    let a = Adapter::open(&dir, fake.clone(), Arc::new(Heard::default()), SHORT);
    a.start("logos.dev").unwrap();
    until("started", || a.settings().running && !a.settings().busy);
    assert!(a.invitation().is_err());
    a.hide(true).unwrap();
    assert!(a.join(&invitation("cat", "cats.example.org")).unwrap_err().message.contains("Switch that off first"));
    a.hide(false).unwrap();

    a.join(&invitation("cat", "cats.example.org")).unwrap();
    assert!(a.settings().networks.after_restart);
    assert!(a.start("logos.dev").is_err());
    a.use_network("").unwrap();
    assert!(!a.settings().networks.after_restart, "changed their mind");
    assert!(a.use_network("dog").is_err());
    a.use_network("cat").unwrap();
    drop(a);

    fake.held.lock().unwrap().running = false;
    let a = Adapter::open(&dir, fake.clone(), Arc::new(Heard::default()), SHORT);
    until("started", || a.settings().running);
    assert!(!a.settings().networks.after_restart);
    a.join(&invitation("cat", "moved.example.org")).unwrap();
    assert!(a.settings().networks.after_restart, "the new address is for the next start");
    assert_eq!(a.settings().networks.joined.len(), 1);
    a.use_network("").unwrap();
    drop(a);

    fake.held.lock().unwrap().running = false;
    let a = Adapter::open(&dir, fake.clone(), Arc::new(Heard::default()), SHORT);
    until("back", || a.settings().running);
    assert_eq!(fake.held.lock().unwrap().inits, ["logos.dev", "/dns4/cats.example.org/tcp/60000/p2p/16Uiu2", "logos.dev"]);
    assert!(a.settings().networks.private.is_none());
}

/// A file of this many bytes, which is sent as it is.
fn picture(a: &Adapter, bytes: usize, text: &str, request: &str) -> Action {
    let data = BASE64_STANDARD.encode((0..bytes).map(|i| (i * i % 251) as u8).collect::<Vec<_>>());
    let image = NewImage { name: "cat.jpg".into(), mime: "image/jpeg".into(), width: 4, height: 3, data };
    Action::Send { text: text.into(), reply_to: None, request: request.into(), run: conformance::run_of(a, ME), image: Some(image) }
}

/// A file of this many bytes. A voice message if it has a duration.
fn file(a: &Adapter, bytes: usize, duration_ms: Option<u32>, text: &str, request: &str) -> Action {
    let data = BASE64_STANDARD.encode((0..bytes).map(|i| (i * i % 251) as u8).collect::<Vec<_>>());
    let file = NewFile { name: "trip.pdf".into(), mime: "application/pdf".into(), duration_ms, data };
    Action::SendFile { text: text.into(), reply_to: None, request: request.into(), run: conformance::run_of(a, ME), file }
}

/// The messages that are pictures or files.
fn pictures(a: &Adapter, conversation: &str) -> Vec<hurdling_cats_interface::Message> {
    let all = a.window(ME, conversation, None, 200).unwrap().messages;
    all.into_iter().filter(|m| matches!(m.body, Body::Media { .. })).collect()
}

/// What goes out for a picture.
fn pieces_of(bytes: usize, text: &str) -> Vec<Typed> {
    let fake = fake();
    let (a, _) = open(&fake, &dir(&format!("pieces-{bytes}-{text}")));
    let key = a.act(ME, DIRECT, picture(&a, bytes, text, "r")).unwrap().unwrap();
    until("sent", || sent(&a, DIRECT, &key) == Sent::HandedOff);
    fake.all_typed("direct")
}

#[test]
fn a_picture_arrives_in_any_order() {
    let mut pieces = pieces_of(40 << 10, "look");
    assert!(pieces.len() > 30);
    pieces.reverse();
    let last = pieces.split_off(pieces.len() - 1);
    let fake = fake();
    let (a, heard) = open(&fake, &dir("arrives"));
    fake.arrive("direct", &pieces);
    fake.arrive("direct", &pieces[..3]);
    a.changed(Some("direct"));
    until("begun", || pictures(&a, DIRECT).len() == 1);
    let part = pictures(&a, DIRECT).remove(0);
    let Body::Media { name, image: None, .. } = &part.body else { panic!("{:?}", part.body) };
    assert_eq!(name, &format!("{} of {} parts arrived", pieces.len(), pieces.len() + 1));
    assert_eq!(a.image(ME, DIRECT, &part.key).unwrap_err().code, Code::NotPossible);
    assert_eq!(find(&a, DIRECT).unread, 1);
    heard.0.lock().unwrap().clear();
    fake.arrive("direct", &last);
    a.changed(Some("direct"));
    until("whole", || a.image(ME, DIRECT, &part.key).is_ok());
    let whole = pictures(&a, DIRECT).remove(0);
    assert_eq!((&whole.key, whole.sender.address.as_str(), whole.sender.me), (&part.key, BOB, false));
    let Body::Media { name, caption, image: Some(size), .. } = &whole.body else { panic!("{:?}", whole.body) };
    assert_eq!((name.as_str(), caption.as_deref(), size.width, size.height), ("cat.jpg", Some("look"), 4, 3));
    let Action::Send { image: Some(was), .. } = picture(&a, 40 << 10, "", "") else { unreachable!() };
    assert_eq!(a.image(ME, DIRECT, &whole.key).unwrap(), was.data);
    until("told", || heard.0.lock().unwrap().contains(&format!("changed {DIRECT}")));
    assert_eq!((find(&a, DIRECT).unread, find(&a, DIRECT).preview.as_deref()), (1, Some("look")));
    a.act(ME, DIRECT, Action::MarkRead { key: whole.key }).unwrap();
    assert_eq!(find(&a, DIRECT).unread, 0);
}

#[test]
fn a_file_and_a_voice_message_arrive_in_any_order() {
    for (duration, what, kind) in [(None, "trip.pdf", "file"), (Some(7200), "Voice message", "audio")] {
        let here = fake();
        let (a, _) = open(&here, &dir(&format!("{kind}-here")));
        let key = a.act(ME, DIRECT, file(&a, MOST, duration, "", "r")).unwrap().unwrap();
        until("sent", || sent(&a, DIRECT, &key) == Sent::HandedOff);
        let mut pieces = here.all_typed("direct");
        assert!(pieces.iter().all(|p| p.content_type == "application/x-hurdling-cats-file"));
        pieces.reverse();
        let last = pieces.split_off(pieces.len() - 1);

        let there = fake();
        let (b, _) = open(&there, &dir(&format!("{kind}-there")));
        there.arrive("direct", &pieces);
        b.changed(Some("direct"));
        until("begun", || pictures(&b, DIRECT).len() == 1);
        let part = pictures(&b, DIRECT).remove(0);
        let Body::Media { name, file: None, image: None, .. } = &part.body else { panic!("{:?}", part.body) };
        assert_eq!(name, &format!("{} of {} parts arrived", pieces.len(), pieces.len() + 1));
        assert_eq!(b.image(ME, DIRECT, &part.key).unwrap_err().code, Code::NotPossible);
        there.arrive("direct", &last);
        b.changed(Some("direct"));
        until("whole", || b.image(ME, DIRECT, &part.key).is_ok());

        // It is the same to who sent it.
        for m in [pictures(&b, DIRECT).remove(0), pictures(&a, DIRECT).remove(0)] {
            let Body::Media { kind: of, name, caption: None, image: None, file: Some(about) } = &m.body else { panic!("{:?}", m.body) };
            assert_eq!((of.as_str(), name.as_str(), about.bytes, about.duration_ms), (kind, "trip.pdf", MOST as u32, duration));
        }
        let Action::SendFile { file: was, .. } = file(&a, MOST, duration, "", "") else { unreachable!() };
        assert_eq!(b.image(ME, DIRECT, &part.key).unwrap(), was.data);
        let chat = find(&b, DIRECT);
        assert_eq!(chat.unread, 1);
        assert!(chat.preview.as_deref().is_some_and(|p| p.contains(what)), "{:?}", chat.preview);
    }
}

#[test]
fn a_file_that_is_too_large_is_refused() {
    let fake = fake();
    let (a, _) = open(&fake, &dir("too-large"));
    assert_eq!(a.act(ME, DIRECT, file(&a, MOST + 1, None, "", "r")).unwrap_err().code, Code::NotPossible);
    assert!(fake.all_typed("direct").is_empty());
}

#[test]
fn a_picture_that_was_cut_short_is_sent_again_without_a_second_one() {
    let (here, dir) = (fake(), dir("cut-short"));
    *here.typed_left.lock().unwrap() = Some(5);
    let (a, _) = open(&here, &dir);
    let key = a.act(ME, DIRECT, picture(&a, 12_000, "", "r")).unwrap().unwrap();
    assert_eq!(a.act(ME, DIRECT, picture(&a, 12_000, "", "r")).unwrap().unwrap(), key);
    until("failed", || sent(&a, DIRECT, &key) == Sent::Failed { retry: true });
    *here.typed_left.lock().unwrap() = None;
    a.act(ME, DIRECT, Action::Retry { key: key.clone() }).unwrap();
    until("sent", || sent(&a, DIRECT, &key) == Sent::HandedOff);
    assert_eq!(pictures(&a, DIRECT).len(), 1);
    // The other side puts all that came together.
    let there = fake();
    let (b, _) = open(&there, &self::dir("cut-short-there"));
    there.arrive("direct", &here.all_typed("direct"));
    b.changed(Some("direct"));
    until("there", || pictures(&b, DIRECT).first().is_some_and(|m| b.image(ME, DIRECT, &m.key).is_ok()));
    assert_eq!(pictures(&b, DIRECT).len(), 1);
    // After a restart of ours too, under the same key.
    drop(a);
    let (a, _) = open(&here, &dir);
    until("read back", || pictures(&a, DIRECT).len() == 1);
    assert_eq!((&pictures(&a, DIRECT)[0].key, sent(&a, DIRECT, &key)), (&key, Sent::HandedOff));
}

#[test]
fn a_picture_that_a_restart_cut_short_says_so() {
    let fake = fake();
    for m in &pieces_of(12_000, "")[..4] {
        fake.record("direct", Typed { timestamp_ms: fake.now(), ..m.clone() });
    }
    let (a, _) = open(&fake, &dir("restart-short"));
    until("read", || pictures(&a, DIRECT).len() == 1);
    assert_eq!(pictures(&a, DIRECT)[0].sent, Some(Sent::Failed { retry: false }));
}

#[test]
fn a_picture_in_a_group_says_when_somebody_has_it_all() {
    let fake = fake();
    let (a, _) = open(&fake, &dir("group-picture"));
    let key = a.act(ME, "group", picture(&a, 3000, "", "r")).unwrap().unwrap();
    until("sent", || sent(&a, "group", &key) == Sent::HandedOff);
    assert_eq!(fake.all_typed("group").len(), 3);
    fake.typed.lock().unwrap().iter_mut().for_each(|(_, m)| m.progress = Progress::Delivered);
    // It is asked on a slow timer, so start again.
    drop(a);
    let (a, _) = open(&fake, &dir("group-picture"));
    until("delivered", || pictures(&a, "group").first().is_some_and(|m| m.sent == Some(Sent::Delivered)));
}

#[test]
fn a_typed_message_of_another_kind_is_ignored() {
    let fake = fake();
    let (a, _) = open(&fake, &dir("other-kind"));
    let odd = |content_type: &str, payload: &str| Typed {
        content_type: content_type.into(),
        payload_base64: payload.into(),
        ..Default::default()
    };
    fake.arrive(
        "direct",
        &[
            odd("image/webp", "AAAA"),
            odd("application/x-hurdling-cats-image", "no base64!"),
            odd("application/x-hurdling-cats-image", "AAAA"),
        ],
    );
    fake.receive("direct", "after", fake.now());
    a.changed(Some("direct"));
    until("read", || shown(&a, DIRECT) == ["after"]);
}

#[test]
fn a_picture_that_found_no_way_is_sent_again_under_its_ids() {
    for restarted in [false, true] {
        let (fake, dir) = (fake(), dir(&format!("picture-no-route-{restarted}")));
        let (mut a, _) = open(&fake, &dir);
        fake.no_route.store(true, Ordering::Relaxed);
        let key = a.act(ME, DIRECT, picture(&a, 3000, "", "r")).unwrap().unwrap();
        let failed = Sent::Failed { retry: true };
        until("failed", || sent(&a, DIRECT, &key) == failed);
        if restarted {
            drop(a);
            a = open(&fake, &dir).0;
            until("read back", || pictures(&a, DIRECT).len() == 1);
            assert_eq!(sent(&a, DIRECT, &key), failed);
        }
        fake.hang.store(true, Ordering::Relaxed);
        a.act(ME, DIRECT, Action::Retry { key: key.clone() }).unwrap();
        assert_eq!(sent(&a, DIRECT, &key), Sent::Queued);
        assert_eq!(a.act(ME, DIRECT, Action::Retry { key: key.clone() }).unwrap_err().code, Code::NotPossible);
        fake.hang.store(false, Ordering::Relaxed);
        until("failed again", || sent(&a, DIRECT, &key) == failed);

        fake.no_route.store(false, Ordering::Relaxed);
        a.act(ME, DIRECT, Action::Retry { key: key.clone() }).unwrap();
        until("sent", || sent(&a, DIRECT, &key) == Sent::HandedOff);
        assert_eq!(fake.held.lock().unwrap().resent, ["t1", "t2", "t3", "t1", "t2", "t3"]);
        assert_eq!((fake.all_typed("direct").len(), pictures(&a, DIRECT).len()), (3, 1));
    }
}

#[test]
fn a_picture_that_nobody_could_read_any_more_goes_anew_while_we_have_it() {
    let (fake, dir) = (fake(), dir("picture-anew"));
    let (a, _) = open(&fake, &dir);
    fake.no_route.store(true, Ordering::Relaxed);
    let key = a.act(ME, DIRECT, picture(&a, 3000, "", "r")).unwrap().unwrap();
    until("failed", || sent(&a, DIRECT, &key) == Sent::Failed { retry: true });
    drop(a);
    fake.refuse.store(true, Ordering::Relaxed);
    let (b, _) = open(&fake, &dir);
    until("read back", || pictures(&b, DIRECT).len() == 1);
    b.act(ME, DIRECT, Action::Retry { key: key.clone() }).unwrap();
    until("said", || shown(&b, DIRECT).contains(&"[unsent]".to_string()));
    let said = b.window(ME, DIRECT, None, 1).unwrap().messages.remove(0).body;
    assert!(matches!(&said, Body::Notice(t) if t.contains("attach it to a new message")), "{said:?}");

    fake.no_route.store(false, Ordering::Relaxed);
    let key = b.act(ME, DIRECT, picture(&b, 3000, "", "s")).unwrap().unwrap();
    until("sent", || sent(&b, DIRECT, &key) == Sent::HandedOff);
    for (_, m) in fake.typed.lock().unwrap().iter_mut().skip(3) {
        m.progress = Progress::Failed;
    }
    b.message_changed("direct", "t4");
    until("failed", || sent(&b, DIRECT, &key) == Sent::Failed { retry: true });
    b.act(ME, DIRECT, Action::Retry { key: key.clone() }).unwrap();
    until("sent anew", || sent(&b, DIRECT, &key) == Sent::HandedOff);
    assert_eq!((fake.all_typed("direct").len(), pictures(&b, DIRECT).len()), (9, 2));
}

#[test]
fn what_becomes_of_a_picture_shows_when_it_is_reported() {
    let fake = fake();
    let (a, _) = open(&fake, &dir("picture-reported"));
    let key = a.act(ME, DIRECT, picture(&a, 3000, "", "r")).unwrap().unwrap();
    until("sent", || sent(&a, DIRECT, &key) == Sent::HandedOff);
    for n in 1..=3 {
        assert_eq!(sent(&a, DIRECT, &key), Sent::HandedOff);
        fake.with_typed(&format!("t{n}"), |m| m.progress = Progress::Delivered);
        a.message_changed("direct", &format!("t{n}"));
    }
    until("delivered", || sent(&a, DIRECT, &key) == Sent::Delivered);
}

#[test]
fn pictures_are_answered_and_reacted_to() {
    let pieces = pieces_of(3000, "cat");
    let fake = fake();
    let (a, _) = open(&fake, &dir("picture-answers"));
    fake.receive("direct", "show me", fake.now());
    // Its first piece, which stands for it, comes last.
    fake.arrive("direct", &pieces.iter().rev().cloned().map(|m| Typed { message_id: None, ..m }).collect::<Vec<_>>());
    a.changed(Some("direct"));
    until("there", || pictures(&a, DIRECT).len() == 1);
    let theirs = pictures(&a, DIRECT).remove(0);
    assert_eq!(theirs.can, [Can::Reply, Can::React]);

    let react = |on| a.act(ME, DIRECT, Action::React { key: theirs.key.clone(), emoji: "👍".into(), on }).unwrap();
    react(true);
    until("reacted", || fake.all_typed("direct")[2].reactions.len() == 1);
    until("shown", || pictures(&a, DIRECT)[0].reactions.iter().any(|r| r.mine && r.count == 1));
    react(false);
    until("taken back", || fake.all_typed("direct")[2].reactions.is_empty() && pictures(&a, DIRECT)[0].reactions.is_empty());

    let answer = |a: &Adapter, to: &str, what: Action| match what {
        Action::Send { text, request, run, image, .. } => {
            a.act(ME, DIRECT, Action::Send { text, request, run, image, reply_to: Some(to.into()) })
        }
        _ => unreachable!(),
    };
    let text = answer(&a, &theirs.key, say(&a, "nice", "r1")).unwrap().unwrap();
    let ours = answer(&a, &text, picture(&a, 3000, "mine", "r2")).unwrap().unwrap();
    until("sent", || sent(&a, DIRECT, &ours) == Sent::HandedOff);
    assert_eq!(fake.messages("direct").unwrap()[1].reply_to.as_deref(), Some("t3"));
    let said = fake.messages("direct").unwrap()[1].message_id.clone();
    let went: Vec<_> = fake.all_typed("direct").into_iter().skip(3).map(|m| m.reply_to).collect();
    assert_eq!(went, [said, None, None]);
    let quote = |key: &str| message(&a, DIRECT, key).reply_to.unwrap();
    until("bound", || quote(&ours).key.as_deref() == Some(&text));
    assert_eq!((quote(&text).key.as_ref(), quote(&text).preview.as_deref()), (Some(&theirs.key), Some("cat")));
    assert_eq!(quote(&ours).preview.as_deref(), Some("nice"));
    assert!(message(&a, DIRECT, &ours).can.contains(&Can::Reply));
}

#[test]
fn identities_have_pictures_of_their_own() {
    let (fake, _, a, _) = two("picture-two", false);
    let Action::Send { text, request, image, .. } = picture(&a, 3000, "from Alt", "r") else { unreachable!() };
    let run = conformance::run_of(&a, ALT);
    let key = a.act(ALT, DIRECT, Action::Send { text, request, image, run, reply_to: None }).unwrap().unwrap();
    let of_alt = || a.window(ALT, DIRECT, None, 9).unwrap().messages;
    until("sent", || of_alt()[0].sent == Some(Sent::HandedOff));
    assert!(pictures(&a, DIRECT).is_empty());
    assert_eq!((of_alt()[0].sender.address.as_str(), fake.all_typed("new1").len()), (ALT, 3));
    a.image(ALT, DIRECT, &key).unwrap();
    assert_eq!(a.image(ME, DIRECT, &key).unwrap_err().code, Code::NotFound);
}

#[test]
fn what_was_written_before_what_was_read_and_came_after_it_is_new() {
    let (fake, dir) = (fake(), dir("late"));
    let (a, _) = open(&fake, &dir);
    let pieces = pieces_of(3000, "late");
    std::thread::sleep(Duration::from_millis(5));
    let before = fake.now();
    std::thread::sleep(Duration::from_millis(5));
    fake.receive("direct", "one", fake.now());
    a.changed(None);
    until("there", || shown(&a, DIRECT) == ["one"]);
    let key = a.window(ME, DIRECT, None, 1).unwrap().messages.remove(0).key;
    a.act(ME, DIRECT, Action::MarkRead { key }).unwrap();
    assert_eq!(find(&a, DIRECT).unread, 0);
    // Fetched from the network, with the time at which they were written.
    fake.receive("direct", "missed", before);
    for m in &pieces {
        fake.record("direct", Typed { from_self: false, sender: Some(BOB.into()), timestamp_ms: before, message_id: None, ..m.clone() });
    }
    a.changed(Some("direct"));
    until("fetched", || pictures(&a, DIRECT).len() == 1 && shown(&a, DIRECT).len() == 3);
    assert_eq!(find(&a, DIRECT).unread, 2);
    // Also after a restart, and until they are read.
    drop(a);
    let (a, _) = open(&fake, &dir);
    until("read back", || pictures(&a, DIRECT).len() == 1);
    assert_eq!(find(&a, DIRECT).unread, 2);
    let key = a.window(ME, DIRECT, None, 1).unwrap().messages.remove(0).key;
    a.act(ME, DIRECT, Action::MarkRead { key }).unwrap();
    assert_eq!(find(&a, DIRECT).unread, 0);
}

fn act_on(a: &Adapter, action: Action) {
    a.act(ME, DIRECT, action).unwrap();
}

fn read_up_to_the_end(a: &Adapter) {
    let last = a.window(ME, DIRECT, None, 200).unwrap().messages.pop().unwrap().key;
    act_on(a, Action::MarkRead { key: last });
}

#[test]
fn a_message_of_ours_is_edited_and_deleted() {
    let fake = fake();
    let (a, _) = open(&fake, &dir("revise"));
    fake.receive("direct", "theirs", fake.now());
    a.changed(Some("direct"));
    let key = a.act(ME, DIRECT, say(&a, "helo", "r1")).unwrap().unwrap();
    until("handed off", || sent(&a, DIRECT, &key) == Sent::HandedOff && message(&a, DIRECT, &key).can.contains(&Can::Edit));
    let theirs = a.window(ME, DIRECT, None, 200).unwrap().messages.remove(0);
    assert!(!theirs.can.contains(&Can::Edit) && !theirs.can.contains(&Can::Delete));
    assert!(a.act(ME, DIRECT, Action::Delete { key: theirs.key }).is_err());

    // It shows at once, though chat_module is stuck.
    fake.hang.store(true, Ordering::Relaxed);
    act_on(&a, Action::Edit { key: key.clone(), text: "hello".into() });
    let m = message(&a, DIRECT, &key);
    assert_eq!((m.body, m.edited, m.sent, m.can), (Body::text("hello"), true, Some(Sent::Queued), vec![]));
    fake.hang.store(false, Ordering::Relaxed);
    until("edited", || message(&a, DIRECT, &key).sent == Some(Sent::HandedOff));
    assert_eq!(shown(&a, DIRECT), ["theirs", "hello"]);

    // What is refused is as it was, and is said.
    fake.refuse.store(true, Ordering::Relaxed);
    act_on(&a, Action::Delete { key: key.clone() });
    until("refused", || shown(&a, DIRECT) == ["theirs", "hello", "[unrevised]"]);
    fake.refuse.store(false, Ordering::Relaxed);
    act_on(&a, Action::Delete { key: key.clone() });
    until("deleted", || message(&a, DIRECT, &key).sent == Some(Sent::HandedOff));
    let m = message(&a, DIRECT, &key);
    assert_eq!((m.body, m.can), (Body::Deleted, vec![]));
    assert_eq!(a.act(ME, DIRECT, say(&a, "helo", "r1")).unwrap().unwrap(), key, "it isn't sent once more");
    assert_eq!(fake.held.lock().unwrap().convs[0].1.len(), 2);
}

#[test]
fn an_edit_that_found_no_way_is_sent_again() {
    let fake = fake();
    let (a, _) = open(&fake, &dir("revise-again"));
    let key = a.act(ME, DIRECT, say(&a, "helo", "r1")).unwrap().unwrap();
    until("can", || message(&a, DIRECT, &key).can.contains(&Can::Edit));
    fake.no_route.store(true, Ordering::Relaxed);
    act_on(&a, Action::Edit { key: key.clone(), text: "hello".into() });
    until("failed", || message(&a, DIRECT, &key).sent == Some(Sent::Failed { retry: true }));
    assert_eq!(message(&a, DIRECT, &key).body, Body::text("hello"));
    fake.no_route.store(false, Ordering::Relaxed);
    act_on(&a, Action::Retry { key: key.clone() });
    until("sent", || message(&a, DIRECT, &key).sent == Some(Sent::HandedOff));
}

#[test]
fn a_picture_is_deleted() {
    let fake = fake();
    let (a, _) = open(&fake, &dir("revise-picture"));
    let key = a.act(ME, DIRECT, picture(&a, 20_000, "look", "r")).unwrap().unwrap();
    until("can", || message(&a, DIRECT, &key).can.contains(&Can::Delete));
    assert!(!message(&a, DIRECT, &key).can.contains(&Can::Edit));
    assert!(fake.typed.lock().unwrap().len() > 1);
    act_on(&a, Action::Delete { key: key.clone() });
    until("deleted", || message(&a, DIRECT, &key).sent == Some(Sent::HandedOff));
    assert_eq!(message(&a, DIRECT, &key).body, Body::Deleted);
    assert_eq!(a.window(ME, DIRECT, None, 200).unwrap().messages.len(), 1);
    assert_eq!(fake.typed.lock().unwrap().len(), 1);
}

#[test]
fn a_message_disappears_some_time_after_it_was_read() {
    let fake = fake();
    let (a, heard) = open(&fake, &dir("disappearing"));
    until("listed", || find(&a, DIRECT).disappearing.is_some_and(|d| d.can_set && d.after_s == 0));
    fake.receive("direct", "stays", fake.now());
    a.changed(Some("direct"));
    until("stays", || shown(&a, DIRECT) == ["stays"]);
    read_up_to_the_end(&a);
    a.manage(ME, DIRECT, Change::SetDisappearing { after_s: 2 }).unwrap();
    until("set", || find(&a, DIRECT).disappearing.is_some_and(|d| d.after_s == 2));

    let timed = Some(Disappears { after_s: 2, at_ms: None });
    for text in ["one", "two"] {
        fake.receive("direct", text, fake.now());
        fake.with("direct", |_, all| {
            let m = all.last_mut().unwrap();
            (m.message_id, m.disappears) = (Some(text.into()), timed);
        });
        a.changed(Some("direct"));
    }
    until("arrived", || shown(&a, DIRECT) == ["stays", "one", "two"]);
    assert_eq!(find(&a, DIRECT).unread, 2);
    assert_eq!(fake.held.lock().unwrap().begun, Vec::<String>::new(), "nobody has read them");
    let one = a.window(ME, DIRECT, None, 200).unwrap().messages.remove(1).key;
    act_on(&a, Action::MarkRead { key: one.clone() });
    until("begun", || message(&a, DIRECT, &one).disappears.is_some_and(|d| d.at_ms.is_some()));
    assert_eq!(fake.held.lock().unwrap().begun.len(), 1);
    assert_eq!(find(&a, DIRECT).unread, 1);

    // It is gone at its time, whether chat_module has erased it or not. The other waits for who reads it.
    until("disappeared", || shown(&a, DIRECT) == ["stays", "two"]);
    fake.sweep("direct", false);
    std::thread::sleep(Duration::from_millis(100));
    heard.0.lock().unwrap().clear();
    a.disappeared("direct");
    assert!(heard.0.lock().unwrap().contains(&format!("changed {DIRECT}")), "the UI asks again");
    until("read anew", || shown(&a, DIRECT) == ["stays", "two"]);
    assert_eq!(find(&a, DIRECT).unread, 1);
}

#[test]
fn what_we_sent_disappears_and_stays_away() {
    let (fake, dir) = (fake(), dir("disappearing-own"));
    let (a, _) = open(&fake, &dir);
    fake.receive("direct", "stays", fake.now());
    let text = a.act(ME, DIRECT, say(&a, "secret", "r1")).unwrap().unwrap();
    let image = a.act(ME, DIRECT, picture(&a, 20_000, "look", "r2")).unwrap().unwrap();
    until("sent", || [&text, &image].iter().all(|key| message(&a, DIRECT, key).sent == Some(Sent::HandedOff)));
    let soon = Some(Disappears { after_s: 1, at_ms: Some(fake.now() + 1000) });
    fake.with("direct", |_, all| all[1].disappears = soon);
    fake.typed.lock().unwrap().iter_mut().for_each(|(_, m)| m.disappears = soon);
    a.disappeared("direct");
    drop(a);
    let (a, _) = open(&fake, &dir);
    until("gone", || shown(&a, DIRECT) == ["stays"]);
    fake.sweep("direct", true);
    a.disappeared("direct");
    fake.receive("direct", "later", fake.now());
    a.changed(Some("direct"));
    until("later", || shown(&a, DIRECT) == ["stays", "later"]);
}

#[test]
fn the_outbox_forgets_what_disappeared() {
    let fake = fake();
    let (a, _) = open(&fake, &dir("disappearing-outbox"));
    let text = a.act(ME, DIRECT, say(&a, "secret", "r1")).unwrap().unwrap();
    let image = a.act(ME, DIRECT, picture(&a, 20_000, "look", "r2")).unwrap().unwrap();
    until("sent", || [&text, &image].iter().all(|key| message(&a, DIRECT, key).sent == Some(Sent::HandedOff)));
    let soon = Some(Disappears { after_s: 1, at_ms: Some(fake.now() + 300) });
    fake.with("direct", |_, all| all.iter_mut().for_each(|m| m.disappears = soon));
    fake.typed.lock().unwrap().iter_mut().for_each(|(_, m)| m.disappears = soon);
    for m in fake.typed.lock().unwrap().clone() {
        a.message_changed("direct", &m.1.message_id.unwrap());
    }
    until("gone", || shown(&a, DIRECT).is_empty());
    fake.sweep("direct", true);
    a.disappeared("direct");
    fake.receive("direct", "later", fake.now());
    a.changed(Some("direct"));
    until("later", || shown(&a, DIRECT) == ["later"]);
}

#[test]
fn who_chose_a_time_is_said() {
    let fake = fake();
    let (a, _) = open(&fake, &dir("disappearing-said"));
    for (seconds, from_self) in [(3600, false), (0, true)] {
        let choice = Typed {
            from_self,
            sender: (!from_self).then(|| BOB.to_string()),
            timestamp_ms: fake.now(),
            content_type: "text/x-disappearing".into(),
            payload_base64: BASE64_STANDARD.encode(format!(r#"{{"seconds":{seconds},"at":1}}"#)),
            progress: Progress::Sent,
            ..Default::default()
        };
        fake.record("direct", choice);
    }
    a.changed(Some("direct"));
    let said = || a.window(ME, DIRECT, None, 200).unwrap().messages.into_iter().map(|m| format!("{:?}", m.body)).collect::<Vec<_>>();
    until("said", || said().len() == 2);
    assert!(said()[0].contains("Bob set new messages to disappear 1 hour after they're read."), "{:?}", said());
    assert!(said()[1].contains("You turned off disappearing messages."));
    assert_eq!(find(&a, DIRECT).unread, 0);
}

/// The request that an app sends with this link, as it comes from that person in their chat with us.
fn ask(fake: &Fake, link: &str, from: &str, conversation: &str) {
    let payload_base64 = BASE64_STANDARD.encode(link.split_once('/').unwrap().1);
    let content_type = "application/x-hurdling-cats-join".into();
    fake.record(
        conversation,
        Typed { content_type, payload_base64, sender: Some(from.into()), timestamp_ms: fake.now(), ..Default::default() },
    );
}

fn notices(a: &Adapter, conversation: &str) -> Vec<String> {
    let all = a.window(ME, conversation, None, 200).unwrap().messages;
    all.into_iter().filter_map(|m| if let Body::Notice(text) = m.body { Some(text) } else { None }).collect()
}

#[test]
fn a_link_to_a_group_lets_in_whoever_uses_it_first() {
    let dir = dir("link");
    let fake = fake();
    let (a, _) = open(&fake, &dir);
    fake.add("cat", Convo { peer: Some(CAT.into()), ..Default::default() });
    let id = a.create_group(ME, "Dogs").unwrap();
    let link = a.invite_link(ME, &id).unwrap().link;
    let added = || fake.added.lock().unwrap().clone();

    // As long as chat_module can't, it is tried again.
    fake.refuse.store(true, Ordering::Relaxed);
    ask(&fake, &link, BOB, "direct");
    a.changed(Some("direct"));
    until("asked", || notices(&a, DIRECT) == ["They used your link to Dogs. Your app is letting them in."]);
    assert_eq!((added().len(), find(&a, DIRECT).unread), (0, 0));
    fake.refuse.store(false, Ordering::Relaxed);
    until("let in", || notices(&a, DIRECT) == ["They used your link to Dogs, and your app let them in."]);

    // Somebody else, and Bob again.
    ask(&fake, &link, CAT, "cat");
    ask(&fake, &link, BOB, "direct");
    a.changed(Some("cat"));
    a.changed(Some("direct"));
    until("refused", || notices(&a, OLD).iter().any(|n| n.contains("somebody else has used")));
    assert_eq!((added(), notices(&a, DIRECT).len()), (vec![vec![BOB.to_string()]], 1));

    // A restart reads the same requests again. Bob was removed meanwhile, and stays out.
    drop(a);
    fake.held.lock().unwrap().rosters.get_mut(&id).unwrap().retain(|m| m.address != BOB);
    let (a, _) = open(&fake, &dir);
    until("read", || notices(&a, DIRECT) == ["They used your link to Dogs, and your app let them in."]);
    a.changed(None);
    until("read all", || notices(&a, OLD).iter().any(|n| n.contains("somebody else has used")));
    assert_eq!(added().len(), 1);
    let saved = std::fs::read_to_string(dir.join("state.json")).unwrap();
    assert!(saved.contains(BOB) && !saved.contains(link.split_once('/').unwrap().1), "{saved}");
}

#[test]
fn a_link_made_up_or_sent_to_a_group_lets_nobody_in() {
    let (fake, a, _, id) = our_group("made-up");
    fake.added.lock().unwrap().clear();
    let link = a.invite_link(ME, &id).unwrap().link;
    ask(&fake, &format!("{ME}/{}", "0".repeat(32)), BOB, "direct");
    // Whoever is in a group could send it on from there, in front of all.
    ask(&fake, &link, EVE, &id);
    a.changed(Some("direct"));
    until("said", || notices(&a, DIRECT) == ["They asked to join a group with a link that doesn't work, or no longer."]);
    // Another computer of ours may have made it.
    let device = |id: &str, own| Device { id: id.into(), own };
    fake.held.lock().unwrap().devices = vec![device("desk", true), device("lap", false)];
    a.changed(None);
    until("said", || notices(&a, DIRECT).iter().all(|n| n.contains("another computer of yours")));
    a.changed(Some(&id));
    std::thread::sleep(Duration::from_millis(100));
    assert!(fake.added.lock().unwrap().is_empty());
    // Left: nobody can be let in with what was given out.
    a.leave(ME, &id).unwrap();
    until("left", || find(&a, &id).invites == Invites::None);
    assert_eq!(a.invite_link(ME, &id).unwrap_err().code, Code::NotPossible);
    ask(&fake, &link, BOB, "direct");
    a.changed(Some("direct"));
    until("too late", || notices(&a, DIRECT).iter().any(|n| n.ends_with("you can't invite people there any more.")));
    assert!(fake.added.lock().unwrap().is_empty());
}

#[test]
fn a_link_sends_its_code_to_whoever_made_it() {
    let fake = fake();
    let (a, _) = open(&fake, &dir("asking"));
    let code = "0123456789abcdef".repeat(2);
    for bad in [format!("{ME}/{code}"), format!("{EVE}/{}", &code[1..]), format!("eve/{code}"), format!("{EVE}/{code}0")] {
        let e = a.open_chat(ME, &bad).unwrap_err();
        assert!(e.code == Code::Invalid && !e.message.contains(&code[1..]), "{bad}: {e}");
    }
    assert_eq!(fake.opened(), 0);
    let asked = Instant::now();
    let chat = a.open_chat(ME, &format!(" {EVE}/{code}\n")).unwrap();
    assert_eq!(chat, format!("p-{EVE}"));
    assert!(notices(&a, &chat)[0].starts_with("You asked to join their group."));
    until("sent", || !fake.all_typed("new1").is_empty());
    assert!(asked.elapsed() >= SHORT.first_message, "they have to listen first");
    let sent = &fake.all_typed("new1")[0];
    assert_eq!(
        (sent.content_type.as_str(), BASE64_STANDARD.decode(&sent.payload_base64).unwrap()),
        ("application/x-hurdling-cats-join", code.clone().into())
    );
    a.changed(None);
    // Again, as somebody would who waits.
    a.open_chat(ME, &format!("{EVE}/{code}")).unwrap();
    until("sent again", || fake.all_typed("new1").len() == 2);
    a.changed(Some("new1"));
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!((notices(&a, &chat).len(), fake.opened()), (1, 1));

    // To somebody whose app can't read it.
    fake.reads_text_only.store(true, Ordering::Relaxed);
    let other = a.open_chat(ME, &format!("{ALT}/{code}")).unwrap();
    until("not sent", || notices(&a, &other)[0].contains("wasn't sent"));
    assert!(fake.all_typed("new2").is_empty());
}
