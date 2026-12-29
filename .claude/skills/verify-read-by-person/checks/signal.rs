
// ---- .claude/skills/verify-read-by-person/checks/signal.rs, which check.sh adds to a copy of the adapter's tests ----
//! The Signal adapter over its stand-in for Signal's servers, through every order of events up to a length.
//! Each order has a person to chat with of its own, and all chats of a batch take their next step together.

#[path = "judge.rs"]
mod judge;

const EVENTS: [&str; 12] = [
    "a message arrives",
    "a message arrives late, which was sent before the last one",
    "you read up to the newest message shown",
    "you read up to the first new message only",
    "a message arrives just before the adapter hears that you read what was shown",
    "a late one, sent before the last, arrives just before the adapter hears that you read what was shown",
    "you send a message",
    "you send a message from your phone",
    "you read the chat on your phone",
    "the last message is deleted by its sender",
    "the last message is edited",
    "someone reacts to the last message",
];

struct Case {
    who: Uuid,
    order: Vec<usize>,
    person: judge::Person,
    texts: u32,
    /// What they wrote: the text, when it was sent, and its newest edit.
    theirs: Vec<(String, u64, u64)>,
    last: u64,
    skipped: bool,
}

struct Batch {
    world: World,
    cases: Vec<Case>,
    clock: u64,
}

impl Batch {
    fn new(orders: &[Vec<usize>]) -> Batch {
        let case = |(i, order): (usize, &Vec<usize>)| Case {
            who: Uuid::from_u128(0x10000 + i as u128),
            order: order.clone(),
            person: Default::default(),
            texts: 0,
            theirs: vec![],
            last: 0,
            skipped: false,
        };
        let batch = Batch { world: World::linked(), cases: orders.iter().enumerate().map(case).collect(), clock: now_ms() };
        batch.cases.iter().for_each(|c| drop(batch.world.a().open_chat(&id(ME), &id(c.who)).unwrap()));
        batch
    }

    fn restart(&mut self) {
        self.cases.iter_mut().for_each(|c| c.person.step("the adapter restarts"));
        *self.world.server.arriving.lock().unwrap() = None;
        self.world.start();
        until("online again", || self.world.online() && self.world.server.arriving.lock().unwrap().is_some());
    }

    /// Everything arrives in order, so what is sent last being there means that all is.
    fn settle(&mut self) {
        self.clock += 1;
        let mark = format!("mark{}", self.clock);
        self.world.arrive(EVE, self.clock, text(&mark));
        until("settled", || self.world.texts(&id(EVE)).last() == Some(&mark));
    }

    fn look(&mut self, found: &mut judge::Found) {
        let a = self.world.a();
        let all: std::collections::HashMap<_, _> = a.conversations(&id(ME)).unwrap().into_iter().map(|c| (c.id, c.unread)).collect();
        for c in self.cases.iter_mut().filter(|c| !c.skipped) {
            c.person.judge(Some(&a.window(&id(ME), &id(c.who), None, 200).unwrap()), all[&id(c.who)], found);
        }
    }

    fn step(&mut self, at: usize, found: &mut judge::Found) {
        // Ours are timed by the real clock, so theirs are too. The pause leaves room for late ones in between, and for
        // ours, which are all timed differently: many at once are timed up to that many milliseconds ahead.
        sleep(Duration::from_millis(200));
        self.clock = now_ms();
        let (w, now) = (&self.world, self.clock);
        let mut late = Vec::new();
        for c in self.cases.iter_mut().filter(|c| !c.skipped) {
            let event = c.order[at];
            let arrives = |c: &mut Case, ts: u64| {
                c.texts += 1;
                let said = format!("m{}", c.texts);
                c.person.news(&said);
                w.arrive(c.who, ts, text(&said));
                c.theirs.push((said, ts, ts));
                c.last = c.last.max(ts);
            };
            let key = match event {
                3 => c.person.first_new(),
                _ => c.person.newest(false),
            };
            let theirs = c.person.last_news().and_then(|t| c.theirs.iter().position(|(said, ..)| *said == t));
            c.person.step(EVENTS[event]);
            match (event, key, theirs) {
                (0, ..) => arrives(c, now),
                // 10 for each step, so that no two have the same time.
                (1, Some(_), _) => arrives(c, c.last - 10 - at as u64),
                (2 | 3, Some(key), _) => {
                    c.person.read(&key, false, found);
                    w.act(&id(c.who), Action::MarkRead { key });
                }
                (4 | 5, Some(key), _) => {
                    c.person.read(&key, false, found);
                    arrives(c, if event == 4 { now } else { c.last - 10 - at as u64 });
                    late.push((c.who, key));
                }
                (6, ..) => {
                    c.texts += 1;
                    let key = w.say(&id(c.who), &format!("m{}", c.texts));
                    c.last = c.last.max(w.message(&id(c.who), &key).timestamp_ms);
                }
                (7, ..) => {
                    c.texts += 1;
                    c.last = c.last.max(now);
                    let sent = sync_message::Sent {
                        destination_service_id: Some(id(c.who)),
                        timestamp: Some(now),
                        message: Some(text(&format!("m{}", c.texts))),
                        ..Default::default()
                    };
                    w.arrive(ME, now, sync(sync_message::Content::Sent(sent)));
                }
                (8, _, Some(i)) => {
                    let read = sync_message::Read { sender_aci_binary: aci(c.who), timestamp: Some(c.theirs[i].2), ..Default::default() };
                    w.arrive(ME, now, SyncMessage { read: vec![read], ..Default::default() });
                }
                (9, _, Some(i)) => {
                    c.person.gone(&c.theirs[i].0);
                    let delete = Delete { target_sent_timestamp: Some(c.theirs[i].1) };
                    w.arrive(c.who, now, DataMessage { delete: Some(delete), ..Default::default() });
                }
                (10, _, Some(i)) => {
                    let edit = EditMessage {
                        target_sent_timestamp: Some(c.theirs[i].2),
                        data_message: Some(DataMessage { timestamp: Some(now), ..text(&format!("{} edited", c.theirs[i].0)) }),
                    };
                    c.theirs[i].2 = now;
                    w.arrive(c.who, now, edit);
                }
                (11, _, Some(i)) => {
                    let reaction = Reaction {
                        emoji: Some("👍".into()),
                        remove: Some(false),
                        target_author_aci_binary: aci(c.who),
                        target_sent_timestamp: Some(c.theirs[i].1),
                        ..Default::default()
                    };
                    w.arrive(c.who, now, DataMessage { reaction: Some(reaction), ..Default::default() });
                }
                _ => c.skipped = true,
            }
        }
        self.settle();
        late.into_iter().for_each(|(who, key)| drop(self.world.act(&id(who), Action::MarkRead { key })));
        self.look(found);
    }
}

#[test]
fn read_only_by_the_person() {
    let length = std::env::var("LENGTH").map_or(3, |n| n.parse().unwrap());
    let mut work = Vec::new();
    // The adapter restarts after the step `restart`, or at the last one not at all.
    for restart in 1..=length {
        for orders in judge::orders(EVENTS.len(), length).collect::<Vec<_>>().chunks(64) {
            work.push((restart, orders.to_vec()));
        }
    }
    let (next, all) = (AtomicU64::new(0), Mutex::new(judge::Found::default()));
    std::thread::scope(|s| {
        for _ in 0..std::thread::available_parallelism().map_or(4, |n| n.get()) {
            s.spawn(|| {
                while let Some((restart, orders)) = work.get(next.fetch_add(1, SeqCst) as usize) {
                    let mut found = judge::Found::default();
                    let mut batch = Batch::new(orders);
                    batch.look(&mut found);
                    for at in 0..length {
                        batch.step(at, &mut found);
                        if at + 1 == *restart && *restart < length {
                            batch.restart();
                            batch.look(&mut found);
                        }
                    }
                    found.orders += batch.cases.iter().filter(|c| !c.skipped).count() as u64;
                    all.lock().unwrap().add(found);
                }
            });
        }
    });
    all.into_inner().unwrap().report("signal");
}
