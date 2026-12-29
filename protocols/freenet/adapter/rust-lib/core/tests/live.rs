//! The adapter against a real Freenet node, with River's own `riverctl` as the other person.
//!
//! `experiments/freenet/live.sh` runs these where nothing but this computer can be reached. The node is in local mode,
//! which has no network either.

#[path = "person/mod.rs"]
mod person;

use hurdling_cats_freenet::{
    adapter::ACCOUNT,
    interface::{conformance, contract::*, *},
    node::Live,
};
use person::{Person, wait_for};
use serde_json::Value;
use std::{
    fs::{self, File},
    net::{TcpListener, TcpStream},
    path::PathBuf,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

struct Daemon {
    dir: PathBuf,
    port: u16,
    child: Child,
}

fn program(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set: run experiments/freenet/live.sh"))
}

impl Daemon {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("hc-freenet-node-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let child = Self::spawn(&dir, port);
        let daemon = Self { dir, port, child };
        daemon.wait();
        daemon
    }

    fn spawn(dir: &PathBuf, port: u16) -> Child {
        let mut node = Command::new(program("HC_FREENET_NODE"));
        node.args(["local", "--ws-api-address", "127.0.0.1", "--ws-api-port", &port.to_string()]);
        node.args(["--telemetry-enabled=false", "--disable-auto-update"]);
        for (flag, sub) in [("--config-dir", "config"), ("--data-dir", "data"), ("--log-dir", "log")] {
            fs::create_dir_all(dir.join(sub)).unwrap();
            node.arg(flag).arg(dir.join(sub));
        }
        let log = File::options().create(true).append(true).open(dir.join("out.log")).unwrap();
        node.env("HOME", dir).stdin(Stdio::null()).stdout(log.try_clone().unwrap()).stderr(log).spawn().unwrap()
    }

    fn wait(&self) {
        wait_for("the node to start", || TcpStream::connect(("127.0.0.1", self.port)).ok());
    }

    fn stop(&mut self) {
        Command::new("kill").arg(self.child.id().to_string()).status().unwrap();
        self.child.wait().unwrap();
    }

    fn start(&mut self) {
        self.child = Self::spawn(&self.dir, self.port);
        self.wait();
    }

    fn person(&self, name: &str) -> Person<Live> {
        let person = Person::new(&Live, name);
        person.set_node(&self.port.to_string()).unwrap();
        person.online();
        person
    }

    /// Somebody who uses `riverctl`.
    fn riverctl(&self, name: &'static str) -> Riverctl {
        let dir = self.dir.join(name);
        fs::create_dir_all(&dir).unwrap();
        Riverctl { dir, port: self.port, name }
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if !std::thread::panicking() {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }
}

struct Riverctl {
    dir: PathBuf,
    port: u16,
    name: &'static str,
}

impl Riverctl {
    fn run(&self, args: &[&str]) -> Value {
        let url = format!("ws://127.0.0.1:{}/v1/contract/command?encodingProtocol=native", self.port);
        let out = Command::new(program("HC_RIVERCTL"))
            .args(["-f", "json", "--no-version-check", "--node-url", &url, "--config-dir"])
            .arg(&self.dir)
            .args(args)
            .env("HOME", &self.dir)
            .output()
            .unwrap();
        let (text, problem) = (String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert!(out.status.success(), "riverctl {}: {problem}", args[..2].join(" "));
        let json = text.find(['{', '[']).map_or("null", |at| &text[at..]);
        serde_json::Deserializer::from_str(json).into_iter().next().unwrap().unwrap()
    }

    fn create(&self, more: &[&str]) -> String {
        let made = self.run(&[&["room", "create", "-n", "Square", "-N", self.name], more].concat());
        made["owner_key"].as_str().unwrap().into()
    }

    fn invitation(&self, room: &str) -> String {
        self.run(&["invite", "create", room])["invitation_code"].as_str().unwrap().into()
    }

    /// riverctl takes the code, and not the link around it.
    fn join(&self, link: &str) {
        let code = link.split_once("invitation=").map_or(link, |l| l.1);
        self.run(&["invite", "accept", code, "-N", self.name]);
    }

    fn say(&self, room: &str, text: &str) -> String {
        self.run(&["message", "send", room, text])["message_id"].as_str().unwrap().into()
    }

    fn sees(&self, room: &str, what: &str, wanted: impl Fn(&Value) -> bool) -> Value {
        let start = Instant::now();
        loop {
            let all = self.run(&["message", "list", room]);
            if let Some(m) = all.as_array().unwrap().iter().find(|m| wanted(m)) {
                return m.clone();
            }
            assert!(start.elapsed() < Duration::from_secs(30), "{} is still waiting: {what}", self.name);
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    fn reads(&self, room: &str, text: &str) -> Value {
        self.sees(room, text, |m| m["content"] == text)
    }
}

/// Both ways, with everything that can be done to a message.
fn talk(ann: &Person<Live>, olga: &Riverctl, room: &str) {
    let mine = ann.say(room, "Who has seeds?");
    ann.sent(room, &mine, Sent::Accepted);
    let theirs = olga.reads(room, "Who has seeds?");
    assert_eq!(theirs["nickname"], "Ann");
    let id = theirs["message_id"].as_str().unwrap();

    olga.run(&["message", "reply", room, id, "I do"]);
    let reply = ann.sees(room, "I do");
    assert_eq!((reply.sender.name.as_deref(), reply.sent.clone()), (Some(olga.name), None));
    assert_eq!(reply.reply_to.unwrap().key.as_deref(), Some(mine.as_str()));
    olga.run(&["message", "react", room, id, "🌱"]);
    wait_for("Olga's reaction", || {
        ann.message(room, &mine).reactions.first().filter(|r| (r.emoji.as_str(), r.count, r.mine) == ("🌱", 1, false)).map(drop)
    });
    let slip = olga.say(room, "a slpi");
    let key = ann.sees(room, "a slpi").key;
    olga.run(&["message", "edit", room, &slip, "a slip"]);
    assert_eq!(ann.sees(room, "a slip").key, key);
    olga.run(&["message", "delete", room, &slip]);
    wait_for("Olga's deletion", || (ann.message(room, &key).body == Body::Deleted).then_some(()));

    ann.act(ACCOUNT, room, Action::React { key: reply.key.clone(), emoji: "👍".into(), on: true }).unwrap();
    olga.sees(room, "Ann's reaction", |m| m["content"] == "I do" && m["reactions"]["👍"] == 1);
    ann.act(ACCOUNT, room, Action::React { key: reply.key.clone(), emoji: "👍".into(), on: false }).unwrap();
    olga.sees(room, "no reaction", |m| m["content"] == "I do" && m["reactions"].as_object().unwrap().is_empty());
    let answer = ann.answer(room, "Tomatoes?", Some(&reply.key));
    let seen = olga.reads(room, "Tomatoes?");
    assert!(seen["reply_to"].to_string().contains("I do"), "{seen}");
    ann.act(ACCOUNT, room, Action::Edit { key: answer.clone(), text: "Tomatoes, please".into() }).unwrap();
    assert_eq!(olga.reads(room, "Tomatoes, please")["edited"], true);
    ann.act(ACCOUNT, room, Action::Delete { key: answer.clone() }).unwrap();
    wait_for("Ann's deletion", || {
        let all = olga.run(&["message", "list", room]);
        (!all.to_string().contains("Tomatoes, please")).then_some(())
    });
    ann.sent(room, &answer, Sent::Accepted);
}

#[test]
#[ignore = "needs a Freenet node: experiments/freenet/live.sh"]
fn riverctl_joins_our_room() {
    let node = Daemon::new("ours");
    let ann = node.person("Ann");
    let room = ann.create_group(ACCOUNT, "Garden").unwrap();
    let olga = node.riverctl("Olga");
    olga.join(&ann.link(&room));
    wait_for("Olga among the members", || {
        ann.members(ACCOUNT, &room).unwrap().iter().any(|m| m.name.as_deref() == Some("Olga")).then_some(())
    });
    talk(&ann, &olga, &room);
    // With the key that Olga's coming brought, somebody else can still come.
    let ben = node.person("Ben");
    ben.join(&ann.link(&room)).unwrap();
    ben.joined(&room);
    ben.say(&room, "me too");
    olga.reads(&room, "me too");
    conformance::reading(&*ann).unwrap();
    conformance::sending(&*ann, ACCOUNT, &room).unwrap();
}

#[test]
#[ignore = "needs a Freenet node: experiments/freenet/live.sh"]
fn we_join_rooms_of_riverctl() {
    let node = Daemon::new("theirs");
    let (ann, olga) = (node.person("Ann"), node.riverctl("Olga"));
    for (more, security) in [(&["-p"][..], "encrypted"), (&[], "Public")] {
        let room = olga.create(more);
        olga.say(&room, "welcome");
        assert_eq!(ann.join(&olga.invitation(&room)).unwrap(), room);
        ann.joined(&room);
        let shown = ann.room(&room);
        assert_eq!((shown.name.as_str(), shown.unread), ("Square", 0));
        assert!(shown.security.contains(security), "{}", shown.security);
        ann.sees(&room, "welcome");
        talk(&ann, &olga, &room);
        // And somebody in with an invitation of ours.
        let pia = node.riverctl("Pia");
        pia.join(&ann.link(&room));
        pia.say(&room, "Ann let me in");
        ann.sees(&room, "Ann let me in");
    }
}

#[test]
#[ignore = "needs a Freenet node: experiments/freenet/live.sh"]
fn goes_on_after_the_node_or_the_adapter_was_away() {
    let mut node = Daemon::new("restart");
    let (mut ann, olga) = (node.person("Ann"), node.riverctl("Olga"));
    let room = olga.create(&["-p"]);
    ann.join(&olga.invitation(&room)).unwrap();
    olga.say(&room, "before");
    ann.sees(&room, "before");
    node.stop();
    wait_for("offline", || matches!(ann.accounts().unwrap()[0].state, AccountState::Offline(_)).then_some(()));
    let waits = ann.say(&room, "written while the node was away");
    assert_eq!(ann.message(&room, &waits).sent, Some(Sent::Queued));
    ann.stop();
    node.start();
    olga.say(&room, "said while Ann was away");
    ann.start();
    ann.sent(&room, &waits, Sent::Accepted);
    olga.reads(&room, "written while the node was away");
    // Live again, without anything being asked for.
    olga.say(&room, "after");
    ann.sees(&room, "after");
    let texts = ["before", "said while Ann was away", "written while the node was away", "after"];
    assert_eq!(ann.texts(&room), texts);
}

#[test]
#[ignore = "needs a Freenet node: experiments/freenet/live.sh"]
fn keeps_more_than_a_room_does() {
    let node = Daemon::new("many");
    let (ann, ben) = (node.person("Ann"), node.person("Ben"));
    let room = ann.create_group(ACCOUNT, "Garden").unwrap();
    ben.join(&ann.link(&room)).unwrap();
    let keys: Vec<String> = (0..130).map(|n| ann.say(&room, &format!("message {n}"))).collect();
    ann.sent(&room, &keys[129], Sent::Accepted);
    ben.sees(&room, "message 129");
    assert_eq!(ann.texts(&room).len(), 130);
    assert_eq!(ann.texts(&room)[0], "message 0");
    // River's own program has only what the room does.
    let olga = node.riverctl("Olga");
    olga.join(&ann.link(&room));
    olga.reads(&room, "message 129");
    let all = olga.run(&["message", "list", &room, "-l", "1000"]).to_string();
    assert!(!all.contains("\"message 0\""));
    ben.say(&room, "still here");
    ann.sees(&room, "still here");
}

#[test]
#[ignore = "needs a Freenet node: experiments/freenet/live.sh"]
fn a_message_the_room_does_not_take_is_shown_as_failed() {
    let node = Daemon::new("refused");
    let (ann, olga) = (node.person("Ann"), node.riverctl("Olga"));
    let room = olga.create(&["-p"]);
    ann.join(&olga.invitation(&room)).unwrap();
    // Cut off, Ann can't know that the room takes only shorter messages by now.
    ann.set_node("1").unwrap();
    wait_for("offline", || matches!(ann.accounts().unwrap()[0].state, AccountState::Offline(_)).then_some(()));
    olga.run(&["room", "config", &room, "--max-message-size", "100"]);
    let key = ann.say(&room, &"long ".repeat(50));
    ann.set_node(&node.port.to_string()).unwrap();
    ann.sent(&room, &key, Sent::Failed { retry: true });
    let short = ann.say(&room, "short");
    ann.sent(&room, &short, Sent::Accepted);
    olga.reads(&room, "short");

    // Banned, Ann can still read what was here, and is told why there is no more.
    let id = ann.members(ACCOUNT, &room).unwrap().into_iter().find(|m| m.me).unwrap().address;
    olga.run(&["member", "ban", &room, &id]);
    wait_for("the ban", || matches!(ann.room(&room).state, ConversationState::ReadOnly(_)).then_some(()));
    assert_eq!(ann.texts(&room).last().map(String::as_str), Some("short"));
}
