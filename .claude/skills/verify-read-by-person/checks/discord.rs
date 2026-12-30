//! Discord's `World`, through every order of events up to a length. check.sh adds this to a copy of world.rs.
//! `Server` stands in for Discord: what it holds, and what it would say when asked or after a new connection.

use super::*;
use judge::{Found, Person, orders};

#[path = "judge.rs"]
mod judge;

const ME: Id = Id(1 << 30);
const THEM: Id = Id(2 << 30);
const GUILD: Id = Id(3 << 30);

#[derive(Clone, Copy, PartialEq, Debug)]
enum Where {
    Direct,
    Channel,
    Thread,
    Forum,
}

const EVENTS: [&str; 12] = [
    "a message arrives",
    "you read up to the newest message shown",
    "you read up to the first new message only",
    "a message arrives just before the adapter hears that you read what was shown",
    "you send a message, and it is still on its way",
    "Discord confirms the message you sent",
    "you send a message from another device",
    "the last message is deleted by its sender",
    "the last message is edited",
    "history that was asked for comes in",
    "the connection is lost, a message is missed, and the connection is back",
    "the adapter restarts",
];

struct Server {
    place: Where,
    chat: Id,
    since: u64,
    messages: Vec<Message>,
    next: u64,
}

fn user(id: Id) -> User {
    User { id, username: if id == ME { "me" } else { "them" }.into(), ..User::default() }
}

impl Server {
    fn id(&mut self) -> Id {
        self.next += 1;
        Id::at(self.since + self.next * 1000)
    }

    fn write(&mut self, author: Id, text: String, nonce: Value) -> Message {
        let id = self.id();
        let channel_id = if self.place == Where::Forum { id } else { self.chat };
        let guild_id = (self.place != Where::Direct).then_some(GUILD);
        let m = Message { id, channel_id, guild_id, author: user(author), content: text, nonce, ..Message::default() };
        self.messages.push(m.clone());
        m
    }

    fn posts(&self) -> Vec<Value> {
        let post = |m: &Message| json!({"id": m.id, "type": 11, "parent_id": self.chat, "guild_id": GUILD, "name": m.content, "last_message_id": m.id});
        self.messages.iter().filter(|_| self.place == Where::Forum).map(post).collect()
    }

    /// What Discord tells after connecting.
    fn connect(&self, w: &mut World) {
        w.new_session(&[GUILD]);
        let last = self.messages.last().map(|m| m.id);
        let direct = Channel { id: self.chat, kind: 1, recipients: vec![user(THEM)], last_message_id: last, ..Channel::default() };
        match self.place {
            Where::Direct => w.channel(direct),
            place => {
                let (parent, kind) = (Id(7 << 30), if place == Where::Forum { 15 } else { 0 });
                let top = if place == Where::Thread { parent } else { self.chat };
                let last = last.filter(|_| place == Where::Channel);
                let mut threads = self.posts();
                if place == Where::Thread {
                    threads.push(json!({"id": self.chat, "type": 11, "parent_id": top, "guild_id": GUILD, "name": "thread",
                        "last_message_id": self.messages.last().map(|m| m.id)}));
                }
                let everyone = json!({"id": GUILD, "name": "@everyone", "permissions": u64::MAX.to_string()});
                let guild = json!({"id": GUILD, "name": "Cats", "owner_id": THEM, "joined_at": "2020-01-01T00:00:00+00:00", "roles": [everyone],
                    "channels": [{"id": top, "type": kind, "name": "cats", "last_message_id": last}], "threads": threads,
                    "members": [{"user": user(ME), "roles": []}]});
                w.guild(serde_json::from_value(guild).unwrap());
            }
        }
        w.set_state(AccountState::Online);
        w.changes.clear();
    }

    /// The answer to a fetch, as things were when it was asked.
    fn page(&self, before: Option<Id>) -> Vec<Message> {
        self.messages.iter().filter(|m| before.is_none_or(|b| m.id < b)).cloned().collect()
    }
}

struct Case {
    server: Server,
    world: World,
    person: Person,
    /// A fetch under way: where from, when, and what it will answer.
    fetch: Option<(Option<Id>, u64, Vec<Message>)>,
    texts: u32,
}

impl Case {
    fn new(place: Where) -> Case {
        let since = 1_800_000_000_000;
        let chat = Id(5 << 30);
        let server = Server { place, chat, since, messages: vec![], next: 0 };
        let mut saved = Saved { since, ..Saved::default() };
        if place == Where::Direct {
            saved.dms.insert(chat);
        }
        let mut world = World::new(user(ME), saved);
        server.connect(&mut world);
        let mut case = Case { server, world, person: Person::default(), fetch: None, texts: 0 };
        case.look(&mut Found::default());
        case
    }

    fn text(&mut self) -> String {
        self.texts += 1;
        format!("m{}", self.texts)
    }

    fn begin(&mut self, count: bool) {
        match self.world.begin(self.server.chat, count) {
            Some(Fetch::Messages { before }) => self.fetch = Some((before, self.world.era, self.server.page(before))),
            Some(Fetch::Posts { .. }) => self.fetch = Some((None, self.world.era, vec![])),
            None => {}
        }
    }

    fn answer(&mut self) -> bool {
        let Some((before, era, page)) = self.fetch.take() else { return false };
        if self.server.place == Where::Forum {
            self.world.posts(self.server.chat, era, vec![], false);
        } else if self.world.page(self.server.chat, before, era, page) {
            self.begin(false);
        }
        true
    }

    /// `Session::catch_up`: what was missed is fetched at once.
    fn catch_up(&mut self) {
        for guild in [None, Some(GUILD)] {
            while self.world.behind(guild).contains(&self.server.chat) {
                self.begin(true);
                if !self.answer() {
                    break;
                }
            }
        }
    }

    fn look(&mut self, found: &mut Found) {
        let chat = self.server.chat.to_string();
        let (mut window, fetch, posts) = self.world.window(&chat, None, 200);
        if !posts.is_empty() {
            // The session fetches these at once. Until then, a post is only a title.
            for post in posts {
                if let Some(m) = self.server.messages.iter().find(|m| m.id == post) {
                    self.world.first_message(self.server.chat, m.clone());
                }
            }
            window = self.world.window(&chat, None, 200).0;
        }
        if fetch && self.fetch.is_none() {
            self.begin(false);
        }
        let id = self.server.chat;
        let unread = self.world.unread(id).0;
        self.person.judge(window.ok().as_ref(), unread, found);
    }

    fn mark(&mut self, key: &str, stale: bool, found: &mut Found) {
        self.person.read(key, stale, found);
        let chat = self.server.chat.to_string();
        let _ = self.world.act(&chat, Action::MarkRead { key: key.into() });
    }

    fn arrive(&mut self) {
        let text = self.text();
        self.person.news(&text);
        let m = self.server.write(THEM, text, Value::Null);
        self.tell(m);
    }

    fn tell(&mut self, m: Message) {
        if self.server.place == Where::Forum {
            let post = self.server.posts().into_iter().find(|p| p["id"] == json!(m.id)).unwrap();
            self.world.channel(serde_json::from_value(post).unwrap());
        }
        self.world.message(m);
    }

    /// Answers whether the event can happen now.
    fn happens(&mut self, event: usize, found: &mut Found) -> bool {
        let place = self.server.place;
        let chat = self.server.chat;
        self.person.step(EVENTS[event]);
        match event {
            0 => self.arrive(),
            1 => {
                let Some(key) = self.person.newest(false) else { return false };
                self.mark(&key, false, found);
            }
            2 => {
                let Some(key) = self.person.first_new() else { return false };
                self.mark(&key, false, found);
            }
            3 => {
                let Some(key) = self.person.newest(false) else { return false };
                self.arrive();
                self.mark(&key, false, found);
            }
            4 => {
                if place == Where::Forum {
                    return false;
                }
                let (text, request) = (self.text(), format!("r{}", self.texts));
                self.world.act(&chat.to_string(), Action::Send { text, reply_to: None, request }).unwrap();
            }
            5 => {
                let Some((out, ..)) = self.world.next_out(chat) else { return false };
                let m = self.server.write(ME, out.text.clone(), json!(out.nonce));
                self.world.sent(&out, m.clone());
                self.world.message(m);
            }
            6 => {
                let text = self.text();
                let m = self.server.write(ME, text, Value::Null);
                self.tell(m);
            }
            7 | 8 => {
                let Some(text) = self.person.last_news() else { return false };
                let Some(at) = self.server.messages.iter().position(|m| m.content.split(' ').next() == Some(&text)) else { return false };
                if event == 7 {
                    self.person.gone(&text);
                    let m = self.server.messages.remove(at);
                    self.world.deleted(m.channel_id, m.id);
                } else {
                    let m = &mut self.server.messages[at];
                    m.content = format!("{text} edited");
                    m.edited_timestamp = Some("2027-01-01T00:00:00+00:00".into());
                    let m = m.clone();
                    self.world.edited(m);
                }
            }
            9 => return self.answer(),
            10 => {
                let text = self.text();
                self.person.news(&text);
                self.server.write(THEM, text, Value::Null);
                self.server.connect(&mut self.world);
                self.catch_up();
            }
            _ => {
                self.fetch = None;
                self.world = World::new(user(ME), self.world.saved.clone());
                self.server.connect(&mut self.world);
                self.catch_up();
            }
        }
        true
    }
}

fn try_all(place: Where, length: usize, worker: usize, workers: usize) -> Found {
    let mut found = Found::default();
    for order in orders(EVENTS.len(), length).skip(worker).step_by(workers) {
        let mut case = Case::new(place);
        let mut all = true;
        for event in order {
            if !case.happens(event, &mut found) {
                all = false;
                break;
            }
            case.look(&mut found);
        }
        found.orders += u64::from(all);
    }
    found
}

#[test]
fn read_only_by_the_person() {
    let length = std::env::var("LENGTH").map_or(5, |n| n.parse().unwrap());
    let workers = std::thread::available_parallelism().map_or(4, |n| n.get());
    for (place, what) in [(Where::Direct, "direct chat"), (Where::Channel, "channel"), (Where::Thread, "thread"), (Where::Forum, "forum")] {
        let mut found = Found::default();
        std::thread::scope(|s| {
            let all: Vec<_> = (0..workers).map(|n| s.spawn(move || try_all(place, length, n, workers))).collect();
            all.into_iter().for_each(|t| found.add(t.join().unwrap()));
        });
        found.report(&format!("discord, {what}"));
    }
}
