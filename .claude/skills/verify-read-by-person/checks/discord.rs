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

const EVENTS: [&str; 16] = [
    "a message arrives",
    "you read up to the newest message shown",
    "you read up to the first new message only",
    "a message arrives just before the adapter hears that you read what was shown",
    "you send a message, and it is still on its way",
    "Discord confirms the message you sent",
    "you send a message from another device",
    "Discord confirms, late, something you read here",
    "you read the chat on another device",
    "you mark the chat unread on another device",
    "the last message is deleted by its sender",
    "the last message is edited",
    "history that was asked for comes in",
    "Discord says only that there is something new",
    "the connection is lost, a message is missed, and the connection is back",
    "the adapter restarts",
];

struct Server {
    person: bool,
    place: Where,
    chat: Id,
    since: u64,
    messages: Vec<Message>,
    /// What Discord holds as read, for a person's account.
    read: Option<Id>,
    /// Reads from here that it has yet to confirm.
    acks: std::collections::VecDeque<Id>,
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
        if self.person {
            let count = |read| self.messages.iter().filter(|m| m.id > read && m.author.id != ME).count() as u32;
            let read = |id| ReadState { id: self.chat, read_state_type: 0, last_message_id: id, mention_count: count(id) };
            w.has_read(self.read.map(read).into_iter().collect());
        }
        let last = self.messages.last().map(|m| m.id);
        let direct = Channel { id: self.chat, kind: 1, recipients: vec![user(THEM)], last_message_id: last, ..Channel::default() };
        match self.place {
            Where::Direct if self.person => w.chats(vec![direct]),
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
    fn new(person: bool, place: Where) -> Case {
        let since = 1_800_000_000_000;
        let chat = Id(5 << 30);
        let mut server = Server { person, place, chat, since, messages: vec![], read: None, acks: Default::default(), next: 0 };
        let mut saved = Saved { since, ..Saved::default() };
        if person {
            // One message from before, which the person read in Discord's own app.
            let old = server.write(THEM, "old".into(), Value::Null);
            server.read = Some(old.id);
        } else if place == Where::Direct {
            saved.dms.insert(chat);
        }
        let mut world = World::new(user(ME), saved, person);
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

    /// `Session::catch_up`: a bot fetches what it missed at once, and a person's account when they look.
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
        if let Ok((_, Some(Job::Read(_, id)))) = self.world.act(&chat, Action::MarkRead { key: key.into() }) {
            self.server.read = Some(id);
            self.server.acks.push_back(id);
        }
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
        let (place, person) = (self.server.place, self.server.person);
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
            7 => {
                let Some(id) = self.server.acks.pop_front() else { return false };
                self.world.read_elsewhere(chat, id, None, false);
            }
            8 | 9 => {
                let id = match event {
                    8 => self.server.messages.last().map(|m| m.id),
                    _ => self.server.messages.first().map(|m| Id(m.id.0 - 1)),
                };
                let Some(id) = id.filter(|_| person) else { return false };
                self.server.read = Some(id);
                self.world.read_elsewhere(chat, id, None, event == 9);
            }
            10 | 11 => {
                let Some(text) = self.person.last_news() else { return false };
                let Some(at) = self.server.messages.iter().position(|m| m.content.split(' ').next() == Some(&text)) else { return false };
                if event == 10 {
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
            12 => return self.answer(),
            13 => {
                if !person || matches!(place, Where::Direct | Where::Forum) {
                    return false;
                }
                let text = self.text();
                self.person.news(&text);
                let m = self.server.write(THEM, text, Value::Null);
                self.world.something_new(chat, m.id);
            }
            14 => {
                let text = self.text();
                self.person.news(&text);
                self.server.write(THEM, text, Value::Null);
                self.server.connect(&mut self.world);
                self.catch_up();
            }
            _ => {
                self.fetch = None;
                self.world = World::new(user(ME), self.world.saved.clone(), person);
                self.server.acks.clear();
                self.server.connect(&mut self.world);
                self.catch_up();
            }
        }
        true
    }
}

fn try_all(person: bool, place: Where, length: usize, worker: usize, workers: usize) -> Found {
    let mut found = Found::default();
    for order in orders(EVENTS.len(), length).skip(worker).step_by(workers) {
        let mut case = Case::new(person, place);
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
    for (person, who) in [(true, "person"), (false, "bot")] {
        for (place, what) in [(Where::Direct, "direct chat"), (Where::Channel, "channel"), (Where::Thread, "thread"), (Where::Forum, "forum")] {
            let mut found = Found::default();
            std::thread::scope(|s| {
                let all: Vec<_> = (0..workers).map(|n| s.spawn(move || try_all(person, place, length, n, workers))).collect();
                all.into_iter().for_each(|t| found.add(t.join().unwrap()));
            });
            found.report(&format!("discord {who}, {what}"));
        }
    }
}
