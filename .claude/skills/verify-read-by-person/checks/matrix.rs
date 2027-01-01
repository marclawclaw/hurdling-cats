//! The Matrix adapter on a real, throwaway homeserver (see experiments/matrix/homeserver.sh), through every order of
//! events up to a length. Each order has a room of its own, and all rooms take their next step together.
//! check.sh puts this beside a copy of the live tests.
#![recursion_limit = "256"]

mod common;
#[path = "judge.rs"]
mod judge;

use common::*;
use futures_util::{StreamExt as _, stream};
use hurdling_cats_interface::{contract::*, *};
use matrix_sdk::{
    Client, Room,
    config::SyncSettings,
    room::edit::EditedContent,
    ruma::{
        OwnedEventId, OwnedUserId, RoomId, UserId,
        api::client::{receipt::create_receipt::v3::ReceiptType, room::create_room},
        events::{
            reaction::ReactionEventContent,
            receipt::ReceiptThread,
            relation::Annotation,
            room::message::{RoomMessageEventContent, RoomMessageEventContentWithoutRelation},
        },
    },
};
use std::time::{Duration, Instant};

const EVENTS: [&str; 10] = [
    "a message arrives",
    "you read up to the newest message shown",
    "you read up to the first new message only",
    "a message arrives just before the adapter hears that you read what was shown",
    "you send a message",
    "you send a message from another device",
    "you read the chat on another device",
    "the last message is deleted by its sender",
    "the last message is edited",
    "someone reacts to the last message",
];

/// How many requests are made of the server at once.
const AT_ONCE: usize = 16;

struct Case {
    order: Vec<usize>,
    room: String,
    /// The room as the other person and as our other device have it.
    theirs: Room,
    other: Room,
    person: judge::Person,
    texts: u32,
    sent: Vec<(String, OwnedEventId)>,
    /// What must show before anyone looks.
    awaited: Option<String>,
    skipped: bool,
    late: Option<String>,
}

async fn log_in(user: &str) -> Client {
    let client = Client::builder().homeserver_url(server()).build().await.unwrap();
    client.matrix_auth().login_username(user, "pw").send().await.unwrap();
    client
}

async fn sync(client: &Client) {
    client.sync_once(SyncSettings::new().timeout(Duration::from_millis(300))).await.unwrap();
}

impl Case {
    fn text(&mut self) -> String {
        self.texts += 1;
        format!("m{}", self.texts)
    }

    async fn arrives(&mut self) {
        let text = self.text();
        self.person.news(&text);
        let sent = self.theirs.send(RoomMessageEventContent::text_plain(&text)).await.unwrap();
        self.sent.push((text.clone(), sent.response.event_id));
        self.awaited = Some(text);
    }

    async fn step(&mut self, at: usize, me: &Device, found: &std::sync::Mutex<judge::Found>) {
        if self.skipped {
            return;
        }
        let event = self.order[at];
        let last = self.person.last_news().and_then(|t| self.sent.iter().find(|(said, _)| *said == t).cloned());
        let key = if event == 2 { self.person.first_new() } else { self.person.newest(false) };
        self.person.step(EVENTS[event]);
        let act = |action| me.adapter.act(&me.me, &self.room, action).unwrap();
        match (event, key, last) {
            (0, ..) => self.arrives().await,
            (1 | 2, Some(key), _) => {
                self.person.read(&key, false, &mut found.lock().unwrap());
                tokio::task::block_in_place(|| act(Action::MarkRead { key }));
            }
            (3, Some(key), _) => {
                self.person.read(&key, false, &mut found.lock().unwrap());
                self.arrives().await;
                self.late = Some(key);
            }
            (4, ..) => {
                let text = format!("m{}", self.texts + 1);
                let request = format!("{} {text}", self.room);
                let run = me.adapter.accounts().unwrap()[0].run.clone();
                tokio::task::block_in_place(|| act(Action::Send { text: text.clone(), reply_to: None, request, run, image: None }));
                self.texts += 1;
                self.awaited = Some(text);
            }
            (5, ..) => {
                let text = self.text();
                self.other.send(RoomMessageEventContent::text_plain(&text)).await.unwrap();
                self.awaited = Some(text);
            }
            (6, _, Some((_, id))) => self.other.send_single_receipt(ReceiptType::Read, ReceiptThread::Main, id).await.unwrap(),
            (7, _, Some((text, id))) => {
                self.person.gone(&text);
                self.theirs.redact(&id, None, None).await.unwrap();
            }
            (8, _, Some((text, id))) => {
                let new = RoomMessageEventContentWithoutRelation::text_plain(format!("{text} edited"));
                let edit = self.theirs.make_edit_event(&id, EditedContent::RoomMessage(new)).await.unwrap();
                self.theirs.send_queue().send(edit).await.unwrap();
            }
            (9, _, Some((_, id))) => {
                self.theirs.send(ReactionEventContent::new(Annotation::new(id, "👍".into()))).await.unwrap();
            }
            _ => self.skipped = true,
        }
    }
}

/// What the adapter says of all rooms, once it has everything and has said the same for a while.
fn settled(me: &Device, cases: &mut [Case]) -> Vec<(Window, u32)> {
    for c in cases.iter_mut().filter(|c| !c.skipped) {
        if let Some(text) = c.awaited.take() {
            me.see(&c.room, &text, |m| says(m, &text) && m.sent != Some(Sent::Queued));
        }
    }
    let read = || -> Vec<(Window, u32)> {
        let all: std::collections::HashMap<_, _> =
            me.adapter.conversations(&me.me).unwrap().into_iter().map(|c| (c.id, c.unread)).collect();
        cases.iter().map(|c| (me.window(&c.room), all[&c.room])).collect()
    };
    let (mut now, mut since) = (read(), Instant::now());
    while since.elapsed() < Duration::from_millis(1500) {
        std::thread::sleep(Duration::from_millis(250));
        let next = read();
        let same = now.iter().zip(&next).all(|(a, b)| a.1 == b.1 && a.0.read_to == b.0.read_to && a.0.messages.len() == b.0.messages.len());
        if !same {
            (now, since) = (next, Instant::now());
        }
    }
    now
}

fn look(me: &Device, cases: &mut [Case], found: &std::sync::Mutex<judge::Found>) {
    let all = settled(me, cases);
    for (c, (window, unread)) in cases.iter_mut().zip(all).filter(|(c, _)| !c.skipped) {
        // Joining and the like show as notices, which nobody has to read.
        c.person.judge(Some(&window), unread, &mut found.lock().unwrap());
    }
}

/// `restart`: after which step the adapter restarts. Every run has two accounts of its own.
fn run(them: &str, me: &str, length: usize, restart: usize, found: &std::sync::Mutex<judge::Found>) {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let dir = format!("read-{me}");
    let mut device = Device::log_in(&dir, me);
    let (theirs, other) = rt.block_on(async { (log_in(them).await, log_in(me).await) });
    let invited: OwnedUserId = UserId::parse(&device.me).unwrap();
    let orders: Vec<_> = judge::orders(EVENTS.len(), length).collect();
    let rooms: Vec<String> = rt.block_on(async {
        let make = |_| {
            let (client, invited) = (theirs.clone(), invited.clone());
            async move {
                let mut request = create_room::v3::Request::new();
                request.invite = vec![invited];
                client.send(request).await.unwrap().room_id.to_string()
            }
        };
        stream::iter(&orders).map(make).buffered(AT_ONCE).collect().await
    });
    until("the invites", || {
        let listed = device.adapter.conversations(&device.me).ok()?;
        rooms.iter().all(|r| listed.iter().any(|c| c.id == *r)).then_some(())
    });
    rooms.iter().for_each(|r| device.adapter.accept_invite(&device.me, r).unwrap());
    until("having joined", || {
        let listed = device.adapter.conversations(&device.me).ok()?;
        listed.iter().all(|c| c.state == ConversationState::Joined).then_some(())
    });
    rt.block_on(async {
        for _ in 0..3 {
            tokio::join!(sync(&theirs), sync(&other));
        }
    });
    let mut cases: Vec<Case> = orders
        .into_iter()
        .zip(rooms)
        .map(|(order, room)| {
            let id = RoomId::parse(&room).unwrap();
            Case {
                order,
                theirs: theirs.get_room(&id).unwrap(),
                other: other.get_room(&id).unwrap(),
                room,
                person: Default::default(),
                texts: 0,
                sent: vec![],
                awaited: None,
                skipped: false,
                late: None,
            }
        })
        .collect();
    look(&device, &mut cases, found);
    for at in 0..length {
        let me = &device;
        rt.block_on(stream::iter(cases.iter_mut()).for_each_concurrent(AT_ONCE, |c| c.step(at, me, found)));
        let late: Vec<_> = cases.iter_mut().filter_map(|c| Some((c.room.clone(), c.late.take()?, c.awaited.clone()?))).collect();
        for (room, key, text) in late {
            me.see_text(&room, &text);
            me.act(&room, Action::MarkRead { key });
        }
        look(me, &mut cases, found);
        if at + 1 == restart && restart < length {
            cases.iter_mut().for_each(|c| c.person.step("the adapter restarts"));
            drop(device);
            device = Device::open(&dir);
            device.online();
            look(&device, &mut cases, found);
        }
    }
    found.lock().unwrap().orders += cases.iter().filter(|c| !c.skipped).count() as u64;
}

#[test]
#[ignore = "needs HOMESERVER"]
fn read_only_by_the_person() {
    let length = std::env::var("LENGTH").map_or(2, |n| n.parse().unwrap());
    let found = std::sync::Mutex::new(judge::Found::default());
    let users = [("alice", "bob"), ("carol", "dave"), ("erin", "frank")];
    std::thread::scope(|s| {
        for (restart, (them, me)) in (1..=length).rev().zip(users) {
            let found = &found;
            s.spawn(move || run(them, me, length, restart, found));
        }
    });
    found.into_inner().unwrap().report("matrix");
}
