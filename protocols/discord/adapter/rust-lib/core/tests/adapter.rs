//! The adapter over a small Discord on localhost.

mod fake;

use fake::*;
use hurdling_cats_discord::{Adapter, Events, Settings};
use hurdling_cats_interface::contract::*;
use hurdling_cats_interface::{Body, Can, Message, Older, Sender, Sent, Window, conformance};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const GENERAL: &str = "810000000000000001";
const NEWS: &str = "810000000000000002";
const FORUM: &str = "810000000000000003";
const SECRET: &str = "810000000000000004";
const MUTE: &str = "810000000000000005";
const CATS: &str = "820000000000000001";
const HOUR: u64 = 3_600_000;

#[derive(Default)]
struct Heard(Mutex<Vec<String>>);

impl Events for Heard {
    fn accounts_changed(&self) {
        self.0.lock().unwrap().push("accounts".into());
    }
    fn conversations_changed(&self, _: &str) {
        self.0.lock().unwrap().push("list".into());
    }
    fn changed(&self, _: &str, conversation: &str) {
        self.0.lock().unwrap().push(conversation.into());
    }
    fn settings_changed(&self) {
        self.0.lock().unwrap().push("settings".into());
    }
}

struct Dir(PathBuf);

impl Dir {
    fn new() -> Dir {
        static N: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!("hc-discord-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&dir).unwrap();
        Dir(dir)
    }

    /// Every file, to look for what shouldn't be there.
    fn text(&self) -> String {
        let files = std::fs::read_dir(&self.0).unwrap().flatten();
        files.map(|f| format!("{:?} {}\n", f.file_name(), std::fs::read_to_string(f.path()).unwrap())).collect()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn until<T>(what: &str, mut f: impl FnMut() -> Option<T>) -> T {
    let end = Instant::now() + Duration::from_secs(15);
    loop {
        if let Some(t) = f() {
            return t;
        }
        assert!(Instant::now() < end, "never {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A server with something of everything, seeded some hours ago.
fn club() -> Fake {
    let fake = Fake::start();
    let old = now_ms() - 5 * HOUR;
    let mut h = fake.held();
    h.channel(CATS, 4, "Cats", json!({ "position": 1 }));
    h.channel("820000000000000002", 4, "Empty", json!({ "position": 0 }));
    h.channel(GENERAL, 0, "general", json!({ "position": 3 }));
    h.channel(NEWS, 5, "news", json!({ "position": 1, "parent_id": CATS }));
    h.channel(FORUM, 15, "ideas", json!({ "position": 0, "parent_id": CATS }));
    let nobody = |deny: u64| json!([{ "id": GUILD, "type": 0, "allow": "0", "deny": deny.to_string() }]);
    h.channel(SECRET, 0, "secret", json!({ "permission_overwrites": nobody(1 << 10) }));
    h.channel(MUTE, 0, "rules", json!({ "position": 2, "permission_overwrites": nobody(1 << 11) }));
    h.channel("810000000000000006", 2, "voice", json!({}));
    for n in 0..230 {
        let author = if n % 3 == 0 { bot() } else { ann() };
        h.post(GENERAL, author, old + n * 1000, false, json!({ "content": format!("Message {n}") }));
    }
    h.post(MUTE, ann(), old, false, json!({ "content": "Be kind" }));
    // A thread on a message, and one that hangs from no message.
    let root = h.post(NEWS, ann(), old, false, json!({ "content": "New post for <@900000000000000001>" }));
    thread(&mut h, NEWS, &root, "New post", 10);
    h.post(&root, ann(), old + 1000, false, json!({ "type": 21 }));
    h.channels.get_mut(&root).unwrap()["message_count"] = json!(0);
    h.post(&root, ann(), old + 2000, false, json!({ "content": "First!" }));
    let loose = h.id_at(old + 5000);
    thread(&mut h, NEWS, &loose, "Loose", 11);
    h.post(
        NEWS,
        ann(),
        old + 5001,
        false,
        json!({ "type": 18, "content": "Loose", "message_reference": { "channel_id": loose, "guild_id": GUILD } }),
    );
    h.post(&loose, ann(), old + 6000, false, json!({ "content": "in the loose one" }));
    // Four archived posts, which come three at a time, and one that is open.
    for n in 0..5 {
        let id = h.id_at(old + n * 1000);
        thread(&mut h, FORUM, &id, &format!("Idea {n}"), 11);
        h.post(&id, ann(), 0, false, json!({ "id": id, "content": format!("What about {n}?") }));
        h.post(&id, bot(), old + HOUR + n, false, json!({ "content": "No" }));
        if n < 4 {
            h.channels.get_mut(&id).unwrap()["thread_metadata"] =
                json!({ "archived": true, "locked": n == 0, "archive_timestamp": format!("2026-01-0{}T00:00:00+00:00", 9 - n) });
            h.archived.entry(FORUM.into()).or_default().push(id);
        }
    }
    drop(h);
    fake
}

fn open(fake: &Fake, dir: &Dir) -> (Adapter, Arc<Heard>) {
    let heard = Arc::new(Heard::default());
    (Adapter::open_at(&fake.base, &dir.0, heard.clone()).unwrap(), heard)
}

fn state(a: &Adapter) -> Option<AccountState> {
    a.settings().account.map(|b| b.state)
}

fn online(a: &Adapter) {
    until("online", || (state(a) == Some(AccountState::Online) && a.conversations(BOT).is_ok_and(|c| c.len() >= 4)).then_some(()));
}

fn signed_in(fake: &Fake, dir: &Dir) -> (Adapter, Arc<Heard>) {
    let (a, heard) = open(fake, dir);
    a.sign_in(TOKEN).unwrap();
    online(&a);
    (a, heard)
}

/// All that `Provider` answers, waiting where the adapter says that it is loading or sending.
struct Patient<'a>(&'a Adapter);

impl Provider for Patient<'_> {
    fn info(&self) -> Result<Info> {
        self.0.info()
    }
    fn accounts(&self) -> Result<Vec<Account>> {
        self.0.accounts()
    }
    fn conversations(&self, account: &str) -> Result<Vec<Conversation>> {
        self.0.conversations(account)
    }
    fn spaces(&self, account: &str) -> Result<Vec<Space>> {
        self.0.spaces(account)
    }
    fn threads(&self, account: &str, conversation: &str) -> Result<Vec<Message>> {
        self.0.threads(account, conversation)
    }
    fn members(&self, account: &str, conversation: &str) -> Result<Vec<Sender>> {
        self.0.members(account, conversation)
    }
    fn window(&self, account: &str, conversation: &str, before: Option<&str>, limit: u32) -> Result<Window> {
        until("loaded", || {
            Some(self.0.window(account, conversation, before, limit)).filter(|w| !matches!(w, Err(e) if e.code == Code::Unavailable))
        })
    }
    fn act(&self, account: &str, conversation: &str, action: Action) -> Result<Option<String>> {
        let sends = matches!(action, Action::Send { .. });
        let answer = self.0.act(account, conversation, action)?;
        if sends {
            let queued = || {
                self.0.window(account, conversation, None, 200).map_or(true, |w| w.messages.iter().any(|m| m.sent == Some(Sent::Queued)))
            };
            until("sent", || (!queued()).then_some(()));
        }
        Ok(answer)
    }
    fn open_chat(&self, account: &str, address: &str) -> Result<String> {
        self.0.open_chat(account, address)
    }
    fn create_group(&self, account: &str, name: &str) -> Result<String> {
        self.0.create_group(account, name)
    }
    fn invite(&self, account: &str, conversation: &str, addresses: &[String]) -> Result<()> {
        self.0.invite(account, conversation, addresses)
    }
    fn invite_link(&self, account: &str, conversation: &str) -> Result<InviteLink> {
        self.0.invite_link(account, conversation)
    }
    fn accept_invite(&self, account: &str, conversation: &str) -> Result<()> {
        self.0.accept_invite(account, conversation)
    }
    fn leave(&self, account: &str, conversation: &str) -> Result<()> {
        self.0.leave(account, conversation)
    }
}

fn plain(m: &Message) -> String {
    match &m.body {
        Body::Text { plain, .. } => plain.clone(),
        Body::Notice(text) => format!("* {text}"),
        other => format!("{other:?}"),
    }
}

fn texts(w: &Window) -> Vec<String> {
    w.messages.iter().map(plain).collect()
}

fn all(a: &Adapter, conversation: &str) -> Window {
    Patient(a).window(BOT, conversation, None, 200).unwrap()
}

fn row(a: &Adapter, conversation: &str) -> Conversation {
    a.conversations(BOT).unwrap().into_iter().find(|c| c.id == conversation).expect(conversation)
}

fn say(text: &str) -> Action {
    Action::Send { text: text.into(), reply_to: None, request: text.into() }
}

fn send(a: &Adapter, conversation: &str, text: &str) -> Message {
    let key = a.act(BOT, conversation, say(text)).unwrap().unwrap();
    until("sent", || all(a, conversation).messages.into_iter().find(|m| m.key == key && m.sent != Some(Sent::Queued)))
}

/// Walks all history until nothing is left to load, so that it holds still.
fn warm(a: &Adapter) {
    for c in a.conversations(BOT).unwrap() {
        let mut before: Option<String> = None;
        loop {
            let w = Patient(a).window(BOT, &c.id, before.as_deref(), 200).unwrap();
            if w.older != Older::More {
                break;
            }
            before = w.messages.first().map(|m| m.key.clone());
        }
    }
    until("first messages", || all(a, FORUM).messages.iter().all(|m| m.sender.address != "discord").then_some(()));
}

#[test]
fn conforms() {
    let (fake, dir) = (club(), Dir::new());
    let dm = {
        let mut h = fake.held();
        let id = h.id_at(now_ms());
        h.channels.insert(id.clone(), json!({ "id": id, "type": 1, "last_message_id": null, "recipients": [ann()] }));
        id
    };
    let (a, _) = signed_in(&fake, &dir);
    fake.held().says(&dm, "hello bot");
    until("direct chat", || a.conversations(BOT).unwrap().iter().any(|c| c.id == dm).then_some(()));
    warm(&a);
    let p = Patient(&a);
    conformance::reading(&p).unwrap();
    fake.held().says(GENERAL, "try replying to this");
    until("arrived", || texts(&all(&a, GENERAL)).contains(&"try replying to this".into()).then_some(()));
    for c in [GENERAL, NEWS, FORUM, &dm] {
        conformance::sending(&p, BOT, c).unwrap_or_else(|e| panic!("{c}: {e:?}"));
    }
    warm(&a);
    conformance::reading(&p).unwrap();
}

#[test]
fn spaces_follow_the_servers_order_and_permissions() {
    let (fake, dir) = (club(), Dir::new());
    let (a, _) = signed_in(&fake, &dir);
    let s = a.spaces(BOT).unwrap().remove(0);
    assert_eq!(s.name, "Cat club");
    let sections: Vec<(Option<&str>, Vec<&str>)> =
        s.sections.iter().map(|s| (s.name.as_deref(), s.conversations.iter().map(String::as_str).collect())).collect();
    assert_eq!(sections, [(None, vec![MUTE, GENERAL]), (Some("Cats"), vec![FORUM, NEWS])]);
    assert!(matches!(row(&a, MUTE).state, ConversationState::ReadOnly(_)));
    assert!(all(&a, MUTE).messages.iter().all(|m| m.can.is_empty()));
    assert_eq!(a.act(BOT, MUTE, say("x")).unwrap_err().code, Code::NotPossible);
    assert_eq!(a.window(BOT, SECRET, None, 5).unwrap_err().code, Code::NotFound);

    // The bot's role is let in and may delete, then may no longer read history.
    let role =
        |allow: u64, deny: u64| json!([{ "id": "700000000000000001", "type": 0, "allow": allow.to_string(), "deny": deny.to_string() }]);
    {
        let mut h = fake.held();
        h.channel(SECRET, 0, "secret", json!({ "permission_overwrites": role(1 << 13, 0) }));
        let c = h.channels[SECRET].clone();
        h.event("CHANNEL_UPDATE", c);
    }
    until("visible", || a.conversations(BOT).unwrap().iter().any(|c| c.id == SECRET).then_some(()));
    fake.held().says(SECRET, "psst");
    let theirs = until("there", || all(&a, SECRET).messages.pop());
    assert!(theirs.can.contains(&Can::Delete) && !theirs.can.contains(&Can::Edit));
    {
        let mut h = fake.held();
        h.channel(GENERAL, 0, "general", json!({ "permission_overwrites": role(0, 1 << 16) }));
        let c = h.channels[GENERAL].clone();
        h.event("CHANNEL_UPDATE", c);
    }
    until("hidden", || (all(&a, GENERAL).older == Older::Gone).then_some(()));
}

#[test]
fn unread_mentions_and_the_read_position_survive_a_restart() {
    let (fake, dir) = (club(), Dir::new());
    let (a, _) = signed_in(&fake, &dir);
    // What was there before the bot was signed in counts as read.
    assert!(a.conversations(BOT).unwrap().iter().all(|c| c.unread == 0));
    let me = json!([bot()]);
    let one = fake.held().says(GENERAL, "marmalade one");
    let two = fake.held().post(GENERAL, ann(), now_ms(), true, json!({ "content": "marmalade <@900000000000000001>", "mentions": me }));
    until("two unread", || (row(&a, GENERAL).unread == 2).then_some(()));
    assert_eq!((row(&a, GENERAL).mentions, row(&a, GENERAL).preview.unwrap()), (1, "marmalade @Hurdler".into()));
    let w = until("history", || Some(all(&a, GENERAL)).filter(|w| w.messages.len() > 50));
    let last_read = &w.messages[w.messages.len() - 3];
    assert_eq!(w.read_to.as_ref(), Some(&last_read.key));
    a.act(BOT, GENERAL, Action::MarkRead { key: one.clone() }).unwrap();
    assert_eq!((row(&a, GENERAL).unread, all(&a, GENERAL).read_to), (1, Some(one.clone())));
    assert_eq!(a.act(BOT, GENERAL, Action::MarkUnread { on: true }).unwrap_err().code, Code::NotPossible);

    let dm = {
        let mut h = fake.held();
        let id = h.id_at(now_ms());
        h.channels.insert(id.clone(), json!({ "id": id, "type": 1, "last_message_id": null, "recipients": [ann()] }));
        h.says(&id, "marmalade in private");
        id
    };
    until("direct chat", || a.conversations(BOT).unwrap().iter().any(|c| c.id == dm).then_some(()));
    let c = row(&a, &dm);
    assert_eq!((c.name.as_str(), c.peer.as_deref(), c.kind, c.unread, c.mentions), ("Ann", Some("ann"), Kind::Direct, 1, 1));
    assert_eq!(a.open_chat(BOT, "@Ann").unwrap(), dm);
    drop(a);

    fake.held().says(GENERAL, "marmalade three");
    let (a, _) = open(&fake, &dir);
    online(&a);
    until("counted again", || (row(&a, GENERAL).unread == 2).then_some(()));
    until("the direct chat again", || {
        a.conversations(BOT).unwrap().iter().any(|c| c.id == dm && c.unread == 1 && c.name == "Ann").then_some(())
    });
    let w = all(&a, GENERAL);
    assert_eq!(w.read_to, Some(one));
    assert!(w.messages.iter().any(|m| m.key == two));
    let kept = dir.text();
    assert!(!kept.contains("marmalade") && !kept.contains("Ann"), "{kept}");

    a.disconnect().unwrap();
    until("forgotten", || a.settings().account.is_none().then_some(()));
    until("done", || (!a.settings().busy).then_some(()));
    assert_eq!((a.accounts().unwrap(), dir.text().as_str(), a.settings().error), (vec![], "", None));
}

#[test]
fn a_lost_connection_is_resumed_or_read_again() {
    let (fake, dir) = (club(), Dir::new());
    let (a, _) = signed_in(&fake, &dir);
    all(&a, GENERAL);
    let asked = fake.held().asked("GET /channels");
    {
        let mut h = fake.held();
        h.says(GENERAL, "before");
    }
    fake.cut(true);
    fake.held().says(GENERAL, "while away");
    until("resumed", || (fake.held().resumed == 1).then_some(()));
    let w = until("caught up", || Some(all(&a, GENERAL)).filter(|w| texts(w).contains(&"while away".into())));
    assert_eq!(texts(&w).iter().filter(|t| *t == "while away" || *t == "before").count(), 2);
    assert_eq!(fake.held().identified, 1);
    // Resuming alone brought it, without fetching.
    assert!(fake.held().asked("GET /channels") <= asked + 1);

    // This time the session is gone, and with it what was edited and deleted meanwhile.
    fake.cut(false);
    let gone = {
        let mut h = fake.held();
        let last = h.says(GENERAL, "after all that");
        let list = h.messages.get_mut(GENERAL).unwrap();
        list[200]["content"] = json!("edited in silence");
        let gone = list.remove(201)["id"].as_str().unwrap().to_owned();
        assert!(!last.is_empty());
        gone
    };
    until("identified again", || (fake.held().identified == 2).then_some(()));
    let w = until("read again", || Some(all(&a, GENERAL)).filter(|w| texts(w).contains(&"after all that".into())));
    let w = if texts(&w).contains(&"edited in silence".into()) {
        w
    } else {
        until("replaced", || Some(all(&a, GENERAL)).filter(|w| texts(w).contains(&"edited in silence".into())))
    };
    assert!(w.messages.iter().all(|m| m.key != gone));
    assert_eq!(state(&a), Some(AccountState::Online));
}

#[test]
fn threads_hang_from_their_messages() {
    let (fake, dir) = (club(), Dir::new());
    let (a, heard) = signed_in(&fake, &dir);
    let w = all(&a, NEWS);
    assert_eq!(texts(&w), ["New post for @Hurdler", "* Ann started a thread: Loose"]);
    let t = w.messages[0].thread.clone().unwrap();
    assert_eq!((&t.conversation, t.count), (&w.messages[0].key, 1));
    assert_eq!(texts(&all(&a, &t.conversation)), ["First!"]);
    let loose = w.messages[1].thread.clone().unwrap();
    assert_eq!(texts(&all(&a, &loose.conversation)), ["in the loose one"]);
    let listed = a.threads(BOT, NEWS).unwrap();
    assert_eq!(listed.iter().map(|m| m.key.as_str()).collect::<Vec<_>>(), [&w.messages[1].key, &w.messages[0].key]);

    // Naming a thread tells nobody; the first message starts it.
    let root = fake.held().says(GENERAL, "Shall we meet?");
    until("arrived", || all(&a, GENERAL).messages.iter().any(|m| m.key == root).then_some(()));
    let id = a.act(BOT, GENERAL, Action::Thread { key: root.clone() }).unwrap().unwrap();
    assert_eq!((&id, all(&a, &id)), (&root, Window { messages: vec![], older: Older::Start, read_to: None }));
    assert_eq!(fake.held().asked("POST"), 0);
    heard.0.lock().unwrap().clear();
    assert_eq!(send(&a, &id, "Yes").sent, Some(Sent::Accepted));
    let of = |a: &Adapter| all(a, GENERAL).messages.into_iter().find(|m| m.key == root).unwrap().thread;
    assert_eq!(of(&a).unwrap().count, 1);
    let events = heard.0.lock().unwrap().clone();
    assert!(events.contains(&id) && events.contains(&GENERAL.into()), "{events:?}");
    assert_eq!(fake.held().channels[&root]["name"], "Shall we meet?");

    fake.held().post(&root, ann(), now_ms(), true, json!({ "content": "<@900000000000000001> when?", "mentions": [bot()] }));
    until("unread in the thread", || (row(&a, GENERAL).unread_threads == 1).then_some(()));
    let c = row(&a, GENERAL);
    assert_eq!((c.unread, c.mentions, of(&a).unwrap().unread, of(&a).unwrap().count), (1, 1, 1, 2));
    // The message is deleted, and its thread stays reachable.
    let mut h = fake.held();
    h.messages.get_mut(GENERAL).unwrap().retain(|m| m["id"] != root.as_str());
    h.event("MESSAGE_DELETE", json!({ "id": root, "channel_id": GENERAL }));
    drop(h);
    until("deleted", || {
        all(&a, GENERAL).messages.iter().any(|m| m.key == root && m.body == Body::Deleted && m.thread.is_some()).then_some(())
    });
    fake.cut(false);
    until("a thread by itself", || texts(&all(&a, GENERAL)).contains(&"* Thread: Shall we meet?".into()).then_some(()));
}

#[test]
fn forum_posts_are_messages_with_threads() {
    let (fake, dir) = (club(), Dir::new());
    let (a, _) = signed_in(&fake, &dir);
    let want: Vec<String> = (0..5).map(|n| format!("Idea {n}\nWhat about {n}?")).collect();
    let w = until("all posts", || Some(all(&a, FORUM)).filter(|w| texts(w) == want));
    assert_eq!(w.older, Older::Start);
    assert!(w.messages.iter().all(|m| m.thread.as_ref().unwrap().count == 1));
    let post = &w.messages[4];
    assert_eq!(texts(&all(&a, &post.key)), ["No"]);
    // The first is locked, the others only archived.
    assert_eq!(a.act(BOT, &w.messages[0].key, say("late")).unwrap_err().code, Code::NotPossible);
    assert_eq!(send(&a, &w.messages[1].key, "Yes after all").sent, Some(Sent::Accepted));

    let made = send(&a, FORUM, "A cat door\nwith a lock");
    assert_eq!(plain(&made), "A cat door\nwith a lock");
    assert!(made.can.contains(&Can::Thread) && made.thread.is_none());
    let id = a.act(BOT, FORUM, Action::Thread { key: made.key.clone() }).unwrap().unwrap();
    assert_eq!(send(&a, &id, "or two").sent, Some(Sent::Accepted));
    let made = all(&a, FORUM).messages.pop().unwrap();
    assert_eq!(made.thread.unwrap().count, 1);
}

#[test]
fn limits_are_waited_out() {
    let (fake, dir) = (club(), Dir::new());
    let (a, _) = signed_in(&fake, &dir);
    fake.held().answers.push(("POST /channels".into(), 429, json!({ "message": "slow down", "retry_after": 3.5, "global": false })));
    let key = a.act(BOT, GENERAL, say("patience")).unwrap().unwrap();
    until("said so", || a.settings().account.unwrap().limited);
    assert_eq!(all(&a, GENERAL).messages.pop().unwrap().sent, Some(Sent::Queued));
    // Other things go on meanwhile, and the order in a conversation is kept.
    assert_eq!(send(&a, NEWS, "elsewhere").sent, Some(Sent::Accepted));
    a.act(BOT, GENERAL, say("second")).unwrap();
    until("sent", || all(&a, GENERAL).messages.iter().any(|m| m.key == key && m.sent == Some(Sent::Accepted)).then_some(()));
    until("both", || Some(all(&a, GENERAL)).filter(|w| w.messages.iter().all(|m| m.sent != Some(Sent::Queued))));
    assert!(texts(&all(&a, GENERAL)).ends_with(&["patience".into(), "second".into()]));
    let h = fake.held();
    let times: Vec<Instant> =
        h.requests.iter().filter(|(_, r, _)| r.starts_with(&format!("POST /channels/{GENERAL}"))).map(|r| r.0).collect();
    assert!(times.len() == 3 && times[1] - times[0] >= Duration::from_millis(3400), "{times:?}");
}

#[test]
fn a_send_is_made_once_and_failures_show() {
    let (fake, dir) = (club(), Dir::new());
    let (a, _) = signed_in(&fake, &dir);
    // Discord takes it, and the answer is lost.
    fake.held().swallow = true;
    let sent = send(&a, GENERAL, "only once");
    assert_eq!(sent.sent, Some(Sent::Accepted));
    assert_eq!(texts(&all(&a, GENERAL)).iter().filter(|t| *t == "only once").count(), 1);
    until("asked again", || (fake.held().asked("POST") >= 2).then_some(()));
    fake.held().says(GENERAL, "next");
    until("next", || texts(&all(&a, GENERAL)).contains(&"next".into()).then_some(()));
    assert_eq!(texts(&all(&a, GENERAL)).iter().filter(|t| *t == "only once").count(), 1);
    assert_eq!(a.act(BOT, GENERAL, say("only once")).unwrap(), Some(sent.key));

    fake.held().answers.push(("POST".into(), 403, json!({ "code": 50013 })));
    let failed = send(&a, GENERAL, "not now");
    assert_eq!((failed.sent, failed.can), (Some(Sent::Failed { retry: true }), vec![Can::Delete]));
    a.act(BOT, GENERAL, Action::Retry { key: failed.key.clone() }).unwrap();
    until("retried", || all(&a, GENERAL).messages.iter().any(|m| m.key == failed.key && m.sent == Some(Sent::Accepted)).then_some(()));
    fake.held().answers.push(("POST".into(), 400, json!({ "code": 50035 })));
    let failed = send(&a, GENERAL, "never");
    assert_eq!(failed.sent, Some(Sent::Failed { retry: false }));
    a.act(BOT, GENERAL, Action::Delete { key: failed.key.clone() }).unwrap();
    assert!(all(&a, GENERAL).messages.iter().all(|m| m.key != failed.key));
    assert_eq!(a.act(BOT, GENERAL, say(&"x".repeat(2001))).unwrap_err().code, Code::Invalid);

    // An edit that Discord refuses is shown, then taken back.
    let mine = send(&a, GENERAL, "first version");
    fake.held().answers.push(("PATCH".into(), 403, json!({ "code": 50001 })));
    a.act(BOT, GENERAL, Action::Edit { key: mine.key.clone(), text: "second version".into() }).unwrap();
    let text = || all(&a, GENERAL).messages.iter().find(|m| m.key == mine.key).map(plain).unwrap();
    until("taken back", || (text() == "first version").then_some(()));
}

#[test]
fn reactions_and_replies() {
    let (fake, dir) = (club(), Dir::new());
    let (a, _) = signed_in(&fake, &dir);
    // The stand-in doesn't keep reactions, so a page still on its way would undo them.
    warm(&a);
    let reactions = json!([{ "count": 2, "me": false, "emoji": { "id": "55", "name": "cat" } }, { "count": 1, "me": false, "emoji": { "id": null, "name": "👍" } }]);
    let id = fake.held().post(GENERAL, ann(), now_ms(), true, json!({ "content": "vote", "reactions": reactions }));
    let get = |id: &str| until("there", || all(&a, GENERAL).messages.into_iter().find(|m| m.key == id));
    let count = |emoji: &str| get(&id).reactions.iter().find(|r| r.emoji == emoji).map(|r| (r.count, r.mine));
    assert_eq!((count(":cat:"), count("👍")), (Some((2, false)), Some((1, false))));
    for emoji in [":cat:", "👍"] {
        a.act(BOT, GENERAL, Action::React { key: id.clone(), emoji: emoji.into(), on: true }).unwrap();
    }
    assert_eq!((count(":cat:"), count("👍")), (Some((3, true)), Some((2, true))));
    until("asked", || (fake.held().asked("PUT") == 2).then_some(()));
    assert_eq!(fake.held().asked(&format!("PUT /channels/{GENERAL}/messages/{id}/reactions/cat%3A55/@me")), 1);
    // Its echo changes nothing, and someone else's does.
    fake.held().event(
        "MESSAGE_REACTION_ADD",
        json!({ "user_id": ANN, "channel_id": GENERAL, "message_id": id, "emoji": { "id": null, "name": "👍" } }),
    );
    until("theirs", || (count("👍") == Some((3, true))).then_some(()));
    assert_eq!(count(":cat:"), Some((3, true)));
    let odd = a.act(BOT, GENERAL, Action::React { key: id.clone(), emoji: ":dog:".into(), on: true });
    assert_eq!(odd.unwrap_err().code, Code::Invalid);

    let reply = Action::Send { text: "me too".into(), reply_to: Some(id.clone()), request: "r".into() };
    let key = a.act(BOT, GENERAL, reply).unwrap().unwrap();
    until("sent", || (get(&key).sent == Some(Sent::Accepted)).then_some(()));
    let quote = get(&key).reply_to.unwrap();
    assert_eq!((quote.key.as_deref(), quote.sender.as_deref(), quote.preview.as_deref()), (Some(id.as_str()), Some("Ann"), Some("vote")));
    let body = fake.held().requests.iter().rev().find(|(_, r, _)| r.starts_with("POST")).unwrap().2.clone();
    assert_eq!(body["allowed_mentions"]["parse"], json!(["users"]));
}

#[test]
fn a_webhook_cannot_pass_for_someone() {
    let (fake, dir) = (club(), Dir::new());
    let (a, _) = signed_in(&fake, &dir);
    let hook = json!({ "id": "950000000000000001", "username": "hurdler#0042", "discriminator": "0000", "bot": true });
    fake.held().post(GENERAL, hook, now_ms(), true, json!({ "content": "it's me", "webhook_id": "950000000000000001" }));
    let m = until("there", || all(&a, GENERAL).messages.into_iter().find(|m| plain(m) == "it's me"));
    assert_eq!((m.sender.address.as_str(), m.sender.me), ("webhook:950000000000000001", false));
}

fn settled(a: &Adapter) -> Settings {
    until("done", || Some(a.settings()).filter(|s| !s.busy))
}

#[test]
fn what_is_wrong_is_said() {
    let (fake, dir) = (club(), Dir::new());
    let (a, _) = open(&fake, &dir);
    for wrong in ["", "secret", "not a token at all", "a.b.c"] {
        assert_eq!(a.sign_in(wrong).unwrap_err().code, Code::Invalid);
    }
    assert_eq!(fake.held().requests.len(), 0);
    let other = format!("Bot {}x", TOKEN);
    a.sign_in(&other).unwrap();
    let s = settled(&a);
    assert!(s.account.is_none() && s.error.unwrap().contains("Reset it"));
    fake.held().answers.push(("GET /users/@me".into(), 429, json!({ "retry_after": 600.0, "global": true })));
    a.sign_in(TOKEN).unwrap();
    assert_eq!(settled(&a).error.unwrap(), "Discord is limiting this account. Try again in 10 min.");
    let mut person = bot();
    person["bot"] = Value::Null;
    person.as_object_mut().unwrap().remove("bot");
    fake.held().answers.push(("GET /users/@me".into(), 200, person));
    a.sign_in(TOKEN).unwrap();
    assert!(settled(&a).error.unwrap().contains("person's token"));

    // The intent is off, and then on.
    fake.held().close = Some(4014);
    a.sign_in(TOKEN).unwrap();
    let why = until("told", || match state(&a) {
        Some(AccountState::Attention(why)) => Some(why),
        _ => None,
    });
    assert!(why.contains("Message Content Intent"), "{why}");
    let s = a.settings();
    let bot = s.account.as_ref().unwrap();
    assert_eq!(
        bot.invite.clone().unwrap(),
        format!("https://discord.com/oauth2/authorize?client_id=600000000000000001&scope=bot&permissions={USUAL}")
    );
    assert!(!format!("{s:?}").contains("GabcdE"));
    fake.held().close = None;
    a.retry().unwrap();
    online(&a);
    assert_eq!(a.settings().account.unwrap().servers, ["Cat club"]);
    assert_eq!(a.sign_in(TOKEN).unwrap_err().code, Code::NotPossible);

    // The token is reset, which ends the connection.
    fake.held().close = Some(4004);
    fake.cut(false);
    until("noticed", || matches!(state(&a), Some(AccountState::Attention(why)) if why.contains("Enter a new one")).then_some(()));
    fake.held().close = None;
    a.sign_in(TOKEN).unwrap();
    online(&a);

    // No more connections today.
    drop(a);
    fake.held().starts_left = 0;
    let (a, _) = open(&fake, &dir);
    until("waiting", || matches!(state(&a), Some(AccountState::Offline(why)) if why.contains("too often")).then_some(()));
}

#[test]
fn the_token_is_kept_privately() {
    use std::os::unix::fs::PermissionsExt as _;
    let (fake, dir) = (club(), Dir::new());
    let (a, _) = signed_in(&fake, &dir);
    // experiments/matrix/keyring.sh sets KEYRING and runs one. Otherwise set DBUS_SESSION_BUS_ADDRESS to
    // nothing useful, or these tests use the person's own.
    let place = if std::env::var_os("KEYRING").is_some() { "keyring" } else { "file" };
    assert_eq!(serde_json::to_value(a.settings().token_in).unwrap(), place);
    assert_eq!(dir.0.join("token").exists(), place == "file");
    assert!(!a.settings().in_hub);
    a.hub_reads();
    assert!(a.settings().in_hub);
    for f in std::fs::read_dir(&dir.0).unwrap().flatten() {
        assert_eq!(f.metadata().unwrap().permissions().mode() & 0o777, 0o600, "{:?}", f.file_name());
    }
    assert!(!std::fs::read_to_string(dir.0.join("account.json")).unwrap().contains("GabcdE"));
}

#[test]
fn a_session_that_cannot_be_resumed_is_replaced() {
    for code in [4007, 4009] {
        let (fake, dir) = (club(), Dir::new());
        let (a, _) = signed_in(&fake, &dir);
        fake.held().close_resume = Some(code);
        fake.cut(true);
        fake.held().says(GENERAL, "meanwhile");
        until("a new session", || (fake.held().identified == 2).then_some(()));
        until("read", || texts(&all(&a, GENERAL)).contains(&"meanwhile".into()).then_some(()));
        until("online", || (state(&a) == Some(AccountState::Online)).then_some(()));
    }
}

#[test]
fn sessions_that_end_at_once_come_ever_slower() {
    let (fake, dir) = (club(), Dir::new());
    fake.held().close = Some(4000);
    let (a, _) = open(&fake, &dir);
    a.sign_in(TOKEN).unwrap();
    until("said", || matches!(state(&a), Some(AccountState::Offline(why)) if why.contains("keeps ending")).then_some(()));
    assert_eq!(fake.held().identified, 2);
    std::thread::sleep(Duration::from_secs(6));
    assert_eq!(fake.held().identified, 2);
}

#[test]
fn a_reset_token_is_not_tried_again() {
    let (fake, dir) = (club(), Dir::new());
    let (a, _) = signed_in(&fake, &dir);
    {
        let mut h = fake.held();
        h.revoked = true;
        h.requests.clear();
        // Something new to fetch in several places.
        for c in [GENERAL, NEWS, MUTE] {
            h.post(c, ann(), now_ms(), false, json!({ "content": "new" }));
        }
        let guild = h.guild();
        h.event("GUILD_CREATE", guild);
    }
    until("asked", || (fake.held().asked("GET") > 0).then_some(()));
    std::thread::sleep(Duration::from_millis(500));
    // As many as may be under way at once.
    assert!(fake.held().requests.len() <= 4, "{}", fake.held().requests.len());
    drop(a);
}

#[test]
fn a_timeout_takes_writing_until_it_ends() {
    let (fake, dir) = (club(), Dir::new());
    let (a, heard) = signed_in(&fake, &dir);
    all(&a, GENERAL);
    let end = (now_ms() + 3000) * 1000;
    let end = twilight_model::util::Timestamp::from_micros(end as i64).unwrap().iso_8601().to_string();
    fake.held().event("GUILD_MEMBER_UPDATE", json!({ "guild_id": GUILD, "user": bot(), "nick": "Hurdler", "roles": ["700000000000000001"], "communication_disabled_until": end }));
    until("timed out", || matches!(row(&a, GENERAL).state, ConversationState::ReadOnly(_)).then_some(()));
    assert_eq!(a.act(BOT, GENERAL, say("x")).unwrap_err().code, Code::NotPossible);
    assert!(all(&a, GENERAL).messages.iter().all(|m| m.can.is_empty()));
    // Whatever was being fetched has come by then.
    std::thread::sleep(Duration::from_millis(1000));
    heard.0.lock().unwrap().clear();
    assert!(matches!(row(&a, GENERAL).state, ConversationState::ReadOnly(_)));
    until("told of its end", || heard.0.lock().unwrap().contains(&"list".into()).then_some(()));
    assert_eq!(row(&a, GENERAL).state, ConversationState::Joined);
}

#[test]
fn a_used_up_limit_is_not_run_into() {
    let (fake, dir) = (club(), Dir::new());
    let (a, _) = signed_in(&fake, &dir);
    until("quiet", || Some(all(&a, GENERAL)));
    std::thread::sleep(Duration::from_millis(300));
    fake.held().used_up = Some(1.5);
    send(&a, GENERAL, "one");
    send(&a, GENERAL, "two");
    let h = fake.held();
    let times: Vec<Instant> = h.requests.iter().filter(|(_, r, _)| r.starts_with("POST")).map(|r| r.0).collect();
    assert!(times.len() == 2 && times[1] - times[0] >= Duration::from_millis(1400), "{times:?}");
}

#[test]
fn an_account_that_is_not_in_has_empty_lists() {
    let (fake, dir) = (club(), Dir::new());
    drop(signed_in(&fake, &dir));
    let known = std::fs::read_to_string(dir.0.join("account.json")).unwrap();
    std::fs::write(dir.0.join("account.json"), known.replace("\"keyring\"", "\"file\"")).unwrap();
    let _ = std::fs::remove_file(dir.0.join("token"));
    let (a, _) = open(&fake, &dir);
    let empty = |a: &Adapter| (a.conversations(BOT).unwrap(), a.spaces(BOT).unwrap()) == (vec![], vec![]);
    assert!(empty(&a));
    until("shut", || matches!(a.accounts().unwrap()[0].state, AccountState::Attention(_)).then_some(()));
    assert!(empty(&a));
    assert_eq!(a.conversations("1").unwrap_err().code, Code::NotFound);
}

#[test]
fn an_unseen_channels_name_is_not_made_up() {
    let (fake, dir) = (club(), Dir::new());
    let (a, _) = signed_in(&fake, &dir);
    fake.held().says(GENERAL, &format!("see <#{SECRET}>"));
    until("there", || texts(&all(&a, GENERAL)).contains(&"see #unknown channel".into()).then_some(()));
}

#[test]
fn many_channels_are_listed_quickly() {
    let (fake, dir) = (club(), Dir::new());
    {
        let mut h = fake.held();
        for n in 0..5000u64 {
            h.channel(&(830000000000000000 + n).to_string(), 0, "one of many", json!({ "parent_id": CATS }));
            h.channel(
                &(840000000000000000 + n).to_string(),
                11,
                "a thread",
                json!({ "parent_id": (830000000000000000 + n).to_string(), "thread_metadata": {} }),
            );
        }
    }
    let (a, _) = signed_in(&fake, &dir);
    until("all there", || (a.conversations(BOT).unwrap().len() > 5000).then_some(()));
    let began = Instant::now();
    a.conversations(BOT).unwrap();
    a.spaces(BOT).unwrap();
    assert!(began.elapsed() < Duration::from_secs(1), "{:?}", began.elapsed());
}

// --- a person's own account ---

const ANNS: &str = "830000000000000001";
const TRIO: &str = "830000000000000002";

/// The club, as a person sees it who is in it: with a chat, a group, and what they have read.
fn home() -> Fake {
    let fake = club();
    let mut h = fake.held();
    h.person = true;
    let old = now_ms() - 5 * HOUR;
    h.channels.insert(ANNS.into(), json!({ "id": ANNS, "type": 1, "last_message_id": null, "recipients": [ann()] }));
    let bea = json!({ "id": "900000000000000007", "username": "bea", "global_name": null, "discriminator": "0" });
    h.channels.insert(TRIO.into(), json!({ "id": TRIO, "type": 3, "name": null, "last_message_id": null, "recipients": [ann(), bea] }));
    let first = h.post(ANNS, ann(), old, false, json!({ "content": "one" }));
    h.post(ANNS, ann(), old + 1000, false, json!({ "content": "two" }));
    h.post(ANNS, ann(), old + 2000, false, json!({ "content": "three" }));
    let last = h.channels[GENERAL]["last_message_id"].clone();
    let rules = h.channels[MUTE]["last_message_id"].clone();
    h.read_state = vec![
        json!({ "id": ANNS, "last_message_id": first, "mention_count": 2 }),
        json!({ "id": GENERAL, "last_message_id": "1", "mention_count": 1 }),
        json!({ "id": MUTE, "last_message_id": rules, "mention_count": 0 }),
        json!({ "id": BOT, "read_state_type": 2, "last_acked_id": last, "badge_count": 4 }),
    ];
    drop(h);
    fake
}

fn at_home(fake: &Fake, dir: &Dir) -> (Adapter, Arc<Heard>) {
    let (a, heard) = open(fake, dir);
    a.sign_in_as_person(TOKEN).unwrap();
    online(&a);
    (a, heard)
}

#[test]
fn a_persons_account_conforms() {
    let (fake, dir) = (home(), Dir::new());
    let (a, _heard) = at_home(&fake, &dir);
    warm(&a);
    let p = Patient(&a);
    conformance::reading(&p).unwrap();
    fake.held().says(GENERAL, "try replying to this");
    until("arrived", || texts(&all(&a, GENERAL)).contains(&"try replying to this".into()).then_some(()));
    for c in [GENERAL, NEWS, FORUM, ANNS, TRIO] {
        conformance::sending(&p, BOT, c).unwrap_or_else(|e| panic!("{c}: {e:?}"));
    }
    warm(&a);
    conformance::reading(&p).unwrap();
}

#[test]
fn a_person_sees_their_chats_groups_and_servers() {
    let (fake, dir) = (home(), Dir::new());
    let (a, _heard) = at_home(&fake, &dir);
    let s = a.settings().account.unwrap();
    assert!(s.person && s.invite.is_none());
    assert_eq!((s.address.as_str(), &s.servers[..]), ("zoe", &["Cat club".to_string()][..]));
    let (chat, group) = (row(&a, ANNS), row(&a, TRIO));
    assert_eq!((chat.kind, chat.peer.as_deref(), chat.name.as_str()), (Kind::Direct, Some("ann"), "Ann"));
    assert_eq!((group.kind, group.peer, group.name.as_str()), (Kind::Group, None, "Ann, bea"));
    assert_eq!(a.spaces(BOT).unwrap()[0].name, "Cat club");
    // Rights come from the roles, wherever Discord says which they are.
    assert_eq!(row(&a, GENERAL).state, ConversationState::Joined);
    assert!(matches!(row(&a, MUTE).state, ConversationState::ReadOnly(_)));
}

#[test]
fn roles_that_are_left_out_are_asked_for() {
    let (fake, dir) = (home(), Dir::new());
    {
        let mut h = fake.held();
        h.coy = true;
        let only_herders = json!([{ "id": GUILD, "type": 0, "allow": "0", "deny": "2048" },
            { "id": "700000000000000001", "type": 0, "allow": "2048", "deny": "0" }]);
        h.channels.get_mut(MUTE).unwrap()["permission_overwrites"] = only_herders;
    }
    let (a, _heard) = at_home(&fake, &dir);
    until("the role counted", || (row(&a, MUTE).state == ConversationState::Joined).then_some(()));
}

#[test]
fn only_what_a_person_looks_at_is_fetched() {
    let (fake, dir) = (home(), Dir::new());
    let (a, _heard) = at_home(&fake, &dir);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(fake.held().asked("GET /channels"), 0);
    assert!(fake.held().watched.is_empty());
    // Unread all the same, because Discord says so.
    assert_eq!((row(&a, ANNS).unread, row(&a, ANNS).mentions), (2, 2));
    assert_eq!((row(&a, GENERAL).unread, row(&a, GENERAL).mentions), (1, 1));
    assert_eq!(row(&a, MUTE).unread, 0);
    all(&a, ANNS);
    assert!(fake.held().watched.is_empty());
    all(&a, GENERAL);
    until("watched", || fake.held().watched.first().map(|w| assert_eq!(w[GUILD]["threads"], true)));
    all(&a, GENERAL);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(fake.held().watched.len(), 1);
}

#[test]
fn reading_goes_to_and_comes_from_a_persons_other_apps() {
    let (fake, dir) = (home(), Dir::new());
    let (a, _heard) = at_home(&fake, &dir);
    let w = all(&a, ANNS);
    assert_eq!((texts(&w), w.read_to.as_ref()), (vec!["one".into(), "two".into(), "three".into()], Some(&w.messages[0].key)));
    a.act(BOT, ANNS, Action::MarkRead { key: w.messages[1].key.clone() }).unwrap();
    assert_eq!((row(&a, ANNS).unread, row(&a, ANNS).mentions), (1, 1));
    let ack = format!("POST /channels/{ANNS}/messages/{}/ack", w.messages[1].key);
    until("told Discord", || (fake.held().asked(&ack) == 1).then_some(()));
    // Read on the phone, then marked unread there.
    let mut h = fake.held();
    h.event("MESSAGE_ACK", json!({ "channel_id": ANNS, "message_id": w.messages[2].key, "version": 4 }));
    drop(h);
    until("read", || (row(&a, ANNS).unread == 0).then_some(()));
    let mut h = fake.held();
    h.event(
        "MESSAGE_ACK",
        json!({ "channel_id": ANNS, "message_id": w.messages[0].key, "manual": true, "mention_count": 2, "version": 5 }),
    );
    drop(h);
    until("unread", || (row(&a, ANNS).unread == 2).then_some(()));
    // Who writes has read.
    send(&a, ANNS, "hi");
    assert_eq!(row(&a, ANNS).unread, 0);
    fake.held().says(ANNS, "back");
    until("answered", || ((row(&a, ANNS).unread, row(&a, ANNS).mentions) == (1, 1)).then_some(()));
}

#[test]
fn a_channel_that_only_says_it_has_news_is_fetched_again() {
    let (fake, dir) = (home(), Dir::new());
    let (a, _heard) = at_home(&fake, &dir);
    all(&a, GENERAL);
    let id = {
        let mut h = fake.held();
        let id = h.post(GENERAL, ann(), now_ms(), false, json!({ "content": "told of only" }));
        h.event(
            "CHANNEL_UNREAD_UPDATE",
            json!({ "guild_id": GUILD, "channel_unread_updates": [{ "id": GENERAL, "last_message_id": id }] }),
        );
        id
    };
    let newest = || all(&a, GENERAL).messages.last().map(|m| m.key.clone());
    until("fetched", || (newest().as_ref() == Some(&id)).then_some(()));
}

#[test]
fn a_persons_lost_connection_is_resumed_or_read_again() {
    let (fake, dir) = (home(), Dir::new());
    let (a, _heard) = at_home(&fake, &dir);
    all(&a, GENERAL);
    fake.cut(true);
    fake.held().says(GENERAL, "while away");
    until("caught up", || texts(&all(&a, GENERAL)).contains(&"while away".into()).then_some(()));
    let (identified, resumed) = {
        let h = fake.held();
        (h.identified, h.resumed)
    };
    assert_eq!((identified, resumed), (1, 1));
    fake.cut(false);
    fake.held().post(GENERAL, ann(), now_ms(), false, json!({ "content": "missed" }));
    until("read again", || texts(&all(&a, GENERAL)).contains(&"missed".into()).then_some(()));
    assert_eq!(fake.held().identified, 2);
    // Its token is refused from now on, and it isn't tried again.
    fake.held().revoked = true;
    fake.cut(false);
    until("refused", || matches!(state(&a), Some(AccountState::Attention(_))).then_some(()));
    let tried = fake.held().identified;
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(fake.held().identified, tried);
}

#[test]
fn a_person_starts_chats_only_with_friends() {
    let (fake, dir) = (home(), Dir::new());
    let (a, _heard) = at_home(&fake, &dir);
    assert_eq!(a.open_chat(BOT, "ann").unwrap(), ANNS);
    // Bea is known from the group, and no friend.
    for who in ["bea", "900000000000000007", "900000000000000099"] {
        assert_eq!(a.open_chat(BOT, who).unwrap_err().code, Code::NotPossible);
    }
    a.leave(BOT, ANNS).unwrap();
    assert!(a.conversations(BOT).unwrap().iter().all(|c| c.id != ANNS));
    assert_eq!(fake.held().asked("POST /users"), 0);
    let new = a.open_chat(BOT, "ann").unwrap();
    assert_eq!(row(&a, &new).peer.as_deref(), Some("ann"));
    assert_eq!(a.leave(BOT, GENERAL).unwrap_err().code, Code::NotPossible);
}

#[test]
fn a_captcha_is_left_to_the_person() {
    let (fake, dir) = (home(), Dir::new());
    let (a, _heard) = at_home(&fake, &dir);
    a.leave(BOT, ANNS).unwrap();
    let captcha = json!({ "captcha_key": ["captcha-required"], "captcha_sitekey": "x", "captcha_service": "hcaptcha" });
    fake.held().answers.push(("POST /users/@me/channels".into(), 400, captcha));
    assert!(a.open_chat(BOT, "ann").unwrap_err().message.contains("captcha"));
    assert_eq!(fake.held().asked("POST /users/@me/channels"), 1);
}

#[test]
fn each_way_of_signing_in_takes_only_its_own_token() {
    let (person, bots, dir) = (home(), club(), Dir::new());
    // The stand-ins take a token however it is sent, as far as saying whose it is.
    let me = |who: Value| ("GET /users/@me".to_string(), 200, who);
    let (a, _heard) = open(&person, &dir);
    person.held().answers.push(me(zoe()));
    a.sign_in(TOKEN).unwrap();
    assert!(settled(&a).error.unwrap().contains("person's token"));
    assert!(!dir.text().contains(TOKEN));
    let dir = Dir::new();
    let (a, _heard) = open(&bots, &dir);
    bots.held().answers.push(me(bot()));
    a.sign_in_as_person(TOKEN).unwrap();
    assert!(settled(&a).error.unwrap().contains("bot's token"));
    assert!(!dir.text().contains(TOKEN));
    assert_eq!(a.sign_in_as_person("my password").unwrap_err().code, Code::Invalid);
}

#[test]
fn a_person_stays_signed_in_over_a_restart() {
    let (fake, dir) = (home(), Dir::new());
    drop(at_home(&fake, &dir));
    let (a, _heard) = open(&fake, &dir);
    online(&a);
    assert!(a.settings().account.unwrap().person);
    all(&a, ANNS);
    assert!(!dir.text().contains("three"));
}

#[test]
fn a_person_can_use_forums_and_threads() {
    let (fake, dir) = (home(), Dir::new());
    let (a, _heard) = at_home(&fake, &dir);
    let post = until("the posts", || all(&a, FORUM).messages.into_iter().find(|m| plain(m).contains("What about 4?")));
    let thread = a.act(BOT, FORUM, Action::Thread { key: post.key }).unwrap().unwrap();
    assert_eq!(texts(&all(&a, &thread)), vec!["No"]);
    send(&a, FORUM, "Mine");
    until("the new one", || all(&a, FORUM).messages.iter().any(|m| plain(m) == "Mine").then_some(()));
}

#[test]
fn a_late_echo_of_reading_undoes_nothing() {
    let (fake, dir) = (home(), Dir::new());
    let (a, _heard) = at_home(&fake, &dir);
    let w = all(&a, ANNS);
    let echo = |i: usize| {
        let mut h = fake.held();
        h.event("MESSAGE_ACK", json!({ "channel_id": ANNS, "message_id": w.messages[i].key, "version": 4 }));
        // Something after it, to know when it has been taken in.
        h.says(GENERAL, &format!("after {i}"));
    };
    let taken = |i: usize| until("taken in", || texts(&all(&a, GENERAL)).contains(&format!("after {i}")).then_some(()));
    all(&a, GENERAL);
    for m in &w.messages[1..] {
        a.act(BOT, ANNS, Action::MarkRead { key: m.key.clone() }).unwrap();
    }
    echo(1);
    taken(1);
    assert_eq!(row(&a, ANNS).unread, 0);
    fake.held().says(ANNS, "newer");
    until("newer", || (row(&a, ANNS).mentions == 1).then_some(()));
    echo(2);
    taken(2);
    assert_eq!((row(&a, ANNS).unread, row(&a, ANNS).mentions), (1, 1));
    // Discord is told in order, and last of the last.
    let last = format!("messages/{}/ack", w.messages[2].key);
    let acks = || fake.held().requests.iter().map(|r| r.1.clone()).filter(|r| r.ends_with("/ack")).collect::<Vec<_>>();
    until("told", || acks().last().is_some_and(|r| r.ends_with(&last)).then_some(()));
}

#[test]
fn a_message_fetched_before_it_is_told_is_unread() {
    let (fake, dir) = (home(), Dir::new());
    let (a, _heard) = at_home(&fake, &dir);
    let last = fake.held().channels[ANNS]["last_message_id"].clone();
    fake.held().event("MESSAGE_ACK", json!({ "channel_id": ANNS, "message_id": last, "version": 4 }));
    until("read", || (row(&a, ANNS).unread == 0).then_some(()));
    fake.held().post(ANNS, ann(), now_ms(), false, json!({ "content": "quick" }));
    assert_eq!(all(&a, ANNS).messages.len(), 4);
    assert_eq!(row(&a, ANNS).unread, 1);
    {
        let mut h = fake.held();
        let m = h.messages[ANNS].last().unwrap().clone();
        h.event("MESSAGE_CREATE", m);
    }
    until("counted once", || ((row(&a, ANNS).unread, row(&a, ANNS).mentions) == (1, 1)).then_some(()));
}

#[test]
fn a_person_opening_a_channel_makes_few_calls() {
    let (fake, dir) = (home(), Dir::new());
    let (a, _heard) = at_home(&fake, &dir);
    for n in 0..60u64 {
        let started = json!({ "type": 18, "content": "t", "message_reference": { "channel_id": (840000000000000000 + n).to_string() } });
        fake.held().post(GENERAL, ann(), now_ms(), false, started);
    }
    all(&a, GENERAL);
    let calls = || fake.held().asked("GET /channels");
    assert!(calls() <= 7, "{}", calls());
    let captcha = json!({ "captcha_key": ["captcha-required"] });
    let url = format!("GET /channels/{ANNS}/messages");
    fake.held().answers.push((url.clone(), 400, captcha));
    for _ in 0..5 {
        let _ = a.window(BOT, ANNS, None, 50);
        std::thread::sleep(Duration::from_millis(60));
    }
    assert_eq!(fake.held().asked(&url), 1);
}

#[test]
fn messages_that_discord_refuses_are_not_taken_for_an_empty_chat() {
    let (fake, dir) = (home(), Dir::new());
    let url = format!("GET /channels/{GENERAL}/messages");
    let no = json!({ "message": "Missing Access", "code": 50001 });
    fake.held().answers.push((url.clone(), 403, no.clone()));
    let (a, _heard) = at_home(&fake, &dir);
    let e = until("refused", || a.window(BOT, GENERAL, None, 50).err().filter(|e| e.code == Code::Failed));
    assert!(e.message.contains("isn't allowed"), "{}", e.message);
    assert_eq!(fake.held().asked(&url), 1);
    // What could be read before stays, without a claim that it is all there is.
    all(&a, ANNS);
    for n in 0..150 {
        fake.held().post(TRIO, ann(), now_ms() - 1000 + n, false, json!({ "content": "x" }));
    }
    fake.held().answers.push((format!("GET /channels/{TRIO}/messages?limit=100&before"), 403, no));
    let w = until("the end", || Some(all(&a, TRIO)).filter(|w| w.older != Older::More));
    assert_eq!((w.messages.len(), w.older), (100, Older::Gone));
}

#[test]
fn someone_unfriended_meanwhile_is_no_friend() {
    let (fake, dir) = (home(), Dir::new());
    let (a, _heard) = at_home(&fake, &dir);
    a.leave(BOT, ANNS).unwrap();
    fake.held().unfriended = true;
    fake.cut(false);
    until("again", || (fake.held().identified == 2).then_some(()));
    fake.held().says(GENERAL, "after");
    until("taken in", || texts(&all(&a, GENERAL)).contains(&"after".into()).then_some(()));
    until("no friend", || a.open_chat(BOT, "ann").is_err_and(|e| e.code == Code::NotPossible).then_some(()));
    assert_eq!(fake.held().asked("POST /users/@me/channels"), 0);
}

#[test]
fn a_server_looked_at_is_watched_again_after_a_cut() {
    let (fake, dir) = (home(), Dir::new());
    let (a, _heard) = at_home(&fake, &dir);
    let watched = |n: usize| until("watched", || (fake.held().watched.len() == n).then_some(()));
    all(&a, GENERAL);
    watched(1);
    fake.cut(true);
    watched(2);
    fake.cut(false);
    until("again", || (fake.held().identified == 2).then_some(()));
    all(&a, GENERAL);
    watched(3);
}
