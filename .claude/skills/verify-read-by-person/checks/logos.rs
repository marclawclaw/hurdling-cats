
// ---- .claude/skills/verify-read-by-person/checks/logos.rs, which check.sh adds to a copy of the adapter's tests ----
//! The Logos adapter over its stand-in for chat_module, through every order of events up to a length.
//! Each order has a chat of its own, and all chats of a batch take their next step together.

#[path = "judge.rs"]
mod judge;

const EVENTS: [&str; 13] = [
    "a message arrives",
    "a message arrives in the same millisecond as the last one",
    "a message arrives after the computer's clock was set back",
    "you read up to the newest message shown",
    "you read up to the first new message only",
    "a message arrives just before the adapter hears that you read what was shown",
    "you send a message",
    "a message arrives while yours is on its way, just before the adapter hears that you read what was shown",
    "Logos Chat restarts",
    "the oldest message disappears",
    "the newest message disappears",
    "the newest message is deleted by who wrote it",
    "the newest message is edited by who wrote it",
];

struct Case {
    /// Each chat is with somebody else, as those with one person are one.
    peer: String,
    id: String,
    order: Vec<usize>,
    person: judge::Person,
    texts: u32,
    skipped: bool,
}

struct Batch {
    fake: Arc<Fake>,
    dir: PathBuf,
    adapter: Option<Adapter>,
    cases: Vec<Case>,
}

/// What chat_module has with somebody, over all restarts, and whether a chat is open now.
fn has(fake: &Fake, peer: &str) -> (Vec<(String, u64)>, bool) {
    let held = fake.held.lock().unwrap();
    let theirs: Vec<_> = held.convs.iter().filter(|(c, _)| c.peer.as_deref() == Some(peer)).collect();
    let all = theirs.iter().flat_map(|(_, messages)| messages).map(|m| {
        (if m.deleted { "deleted".into() } else { m.content.clone() }, m.timestamp_ms)
    }).collect();
    (all, theirs.iter().any(|(c, _)| !c.history_only))
}

/// Changes the oldest or the newest message with somebody, or takes it away. Answers in which chat it is and what it said.
fn changes(fake: &Fake, peer: &str, oldest: bool, change: impl FnOnce(&mut Vec<Message>, usize)) -> Option<(String, String)> {
    let mut held = fake.held.lock().unwrap();
    let mut theirs = held.convs.iter_mut().filter(|(c, all)| c.peer.as_deref() == Some(peer) && !all.is_empty());
    let (c, all) = if oldest { theirs.next() } else { theirs.last() }?;
    let at = if oldest { 0 } else { all.len() - 1 };
    let said = all[at].content.split(' ').next().unwrap().to_string();
    change(all, at);
    (c.message_count, c.last_activity_ms) = (all.len() as u64, all.last().map_or(0, |m| m.timestamp_ms));
    Some((c.id.clone(), said))
}

/// Somebody writes, in a new chat if Logos Chat ended the last one.
fn arrives(fake: &Fake, peer: &str, text: &str, when: u64) {
    let open = |(c, _): &&(Convo, Vec<Message>)| c.peer.as_deref() == Some(peer) && !c.history_only;
    let id = fake.held.lock().unwrap().convs.iter().rev().find(open).map(|(c, _)| c.id.clone());
    let id = id.unwrap_or_else(|| {
        let id = format!("{text} from {peer}");
        fake.add(&id, Convo { peer: Some(peer.into()), ..Default::default() });
        id
    });
    fake.receive(&id, text, when);
}

impl Batch {
    fn new(orders: &[Vec<usize>], name: &str) -> Batch {
        let fake = Arc::new(Fake::default());
        fake.held.lock().unwrap().running = true;
        let case = |(i, order): (usize, &Vec<usize>)| {
            let peer = format!("{i:064x}");
            fake.add(&format!("c{i}"), Convo { peer: Some(peer.clone()), ..Default::default() });
            Case { id: format!("p-{peer}"), peer, order: order.clone(), person: Default::default(), texts: 0, skipped: false }
        };
        let cases = orders.iter().enumerate().map(case).collect();
        let mut batch = Batch { fake, dir: dir(name), adapter: None, cases };
        batch.start();
        batch
    }

    fn start(&mut self) {
        self.adapter = None;
        self.adapter = Some(Adapter::open(&self.dir, self.fake.clone(), Arc::new(Heard::default()), Waits { first_message: Duration::ZERO, ..SHORT }));
        let (a, n) = (self.adapter.as_ref().unwrap(), self.cases.len());
        until("loaded", || a.conversations(ME).is_ok_and(|c| c.len() == n));
        self.settle();
    }

    /// Waits until the adapter shows everything chat_module has, and nothing is on its way. Until it has read ours
    /// back, it shows them with the time at which they were written.
    fn settle(&self) {
        let a = self.adapter.as_ref().unwrap();
        a.changed(None);
        for c in &self.cases {
            until("settled", || {
                let (mut there, open) = has(&self.fake, &c.peer);
                let messages = a.window(ME, &c.id, None, 200).unwrap().messages;
                let said = messages.iter().any(|m| matches!(m.body, Body::Notice(_)));
                let mut shown: Vec<_> = messages.into_iter().filter(|m| !matches!(m.body, Body::Notice(_))).map(|m| match m.body {
                    Body::Text { plain, .. } if m.sent != Some(Sent::Queued) => (plain, m.timestamp_ms),
                    Body::Deleted => ("deleted".into(), m.timestamp_ms),
                    other => (format!("{other:?}"), 0),
                }).collect();
                shown.sort();
                there.sort();
                shown == there && said == (!open && !there.is_empty())
            });
        }
    }

    fn look(&mut self, found: &mut judge::Found) {
        let a = self.adapter.as_ref().unwrap();
        let all: std::collections::HashMap<_, _> = a.conversations(ME).unwrap().into_iter().map(|c| (c.id, c.unread)).collect();
        for c in self.cases.iter_mut().filter(|c| !c.skipped) {
            c.person.judge(Some(&a.window(ME, &c.id, None, 200).unwrap()), all[&c.id], found);
        }
    }

    fn step(&mut self, at: usize, found: &mut judge::Found) {
        std::thread::sleep(Duration::from_millis(3));
        let a = self.adapter.take().unwrap();
        // Ours that are on their way while something arrives.
        self.fake.hang.store(true, Ordering::Relaxed);
        let (fake, mut late, mut told) = (self.fake.clone(), Vec::new(), Vec::new());
        for c in self.cases.iter_mut().filter(|c| !c.skipped) {
            let event = c.order[at];
            let news = |c: &mut Case, when: u64| {
                c.texts += 1;
                let text = format!("m{}", c.texts);
                c.person.news(&text);
                arrives(&fake, &c.peer, &text, when);
            };
            let last = has(&fake, &c.peer).0.last().map(|m| m.1);
            let key = match event {
                4 => c.person.first_new(),
                _ => c.person.newest(false),
            };
            c.person.step(EVENTS[event]);
            match (event, last, key) {
                (0, ..) => news(c, self.fake.now()),
                (1, Some(last), _) => news(c, last),
                (2, Some(last), _) => news(c, last - 2),
                (3 | 4, _, Some(key)) => {
                    c.person.read(&key, false, found);
                    a.act(ME, &c.id, Action::MarkRead { key }).unwrap();
                }
                (5, _, Some(key)) => {
                    c.person.read(&key, false, found);
                    news(c, self.fake.now());
                    late.push((c.id.clone(), key));
                }
                (6 | 7, ..) => {
                    c.texts += 1;
                    let text = format!("m{}", c.texts);
                    let key = a.act(ME, &c.id, say(&a, &text, &format!("{}-{}", c.id, c.texts))).unwrap().unwrap();
                    if event == 7 {
                        // The person sees it at once, below what was there.
                        c.person.look(&a.window(ME, &c.id, None, 200).unwrap());
                        c.person.read(&key, false, found);
                        std::thread::sleep(Duration::from_millis(2));
                        news(c, self.fake.now());
                        late.push((c.id.clone(), key));
                    }
                }
                (8, Some(_), _) => {
                    let mut held = self.fake.held.lock().unwrap();
                    held.convs.iter_mut().filter(|(v, _)| v.peer.as_ref() == Some(&c.peer)).for_each(|(v, _)| v.history_only = true);
                }
                (9..=12, Some(_), _) => {
                    let (chat, said) = changes(&fake, &c.peer, event == 9, |all, at| match event {
                        9 | 10 => drop(all.remove(at)),
                        11 => (all[at].deleted, all[at].content) = (true, String::new()),
                        _ if all[at].deleted => {}
                        _ => all[at].content += " edited",
                    })
                    .unwrap();
                    if event < 12 {
                        c.person.gone(&said);
                    }
                    told.push((chat, event < 11));
                }
                _ => c.skipped = true,
            }
        }
        std::thread::sleep(Duration::from_millis(3));
        self.fake.hang.store(false, Ordering::Relaxed);
        for (chat, disappeared) in told {
            if disappeared { a.disappeared(&chat) } else { a.changed(Some(&chat)) }
        }
        self.adapter = Some(a);
        self.settle();
        for (id, key) in late {
            // The notice of a restart may be gone by then. The UI goes on with what is there a second later.
            match self.adapter.as_ref().unwrap().act(ME, &id, Action::MarkRead { key: key.clone() }) {
                Err(e) if key.starts_with("restarted-") => assert_eq!(e.code, Code::NotFound),
                done => drop(done.unwrap()),
            }
        }
        self.look(found);
    }
}

#[test]
fn read_only_by_the_person() {
    let length = std::env::var("LENGTH").map_or(4, |n| n.parse().unwrap());
    let mut work = Vec::new();
    // The adapter restarts after the step `restart`, or at the last one not at all.
    for restart in 1..=length {
        // One change to a message in each, or it takes several minutes.
        let few = |order: &Vec<usize>| order.iter().filter(|e| **e >= 9).count() < 2;
        for orders in judge::orders(EVENTS.len(), length).filter(few).collect::<Vec<_>>().chunks(64) {
            work.push((restart, orders.to_vec()));
        }
    }
    let (next, all) = (AtomicU64::new(0), Mutex::new(judge::Found::default()));
    std::thread::scope(|s| {
        for _ in 0..std::thread::available_parallelism().map_or(4, |n| n.get()) {
            s.spawn(|| {
                while let Some((n, (restart, orders))) = Some(next.fetch_add(1, Ordering::Relaxed) as usize).and_then(|n| Some((n, work.get(n)?))) {
                    let mut found = judge::Found::default();
                    let mut batch = Batch::new(orders, &format!("read-{n}"));
                    batch.look(&mut found);
                    for at in 0..length {
                        batch.step(at, &mut found);
                        if at + 1 == *restart && *restart < length {
                            batch.cases.iter_mut().for_each(|c| c.person.step("the adapter restarts"));
                            batch.start();
                            batch.look(&mut found);
                        }
                    }
                    found.orders += batch.cases.iter().filter(|c| !c.skipped).count() as u64;
                    let _ = std::fs::remove_dir_all(&batch.dir);
                    all.lock().unwrap().add(found);
                }
            });
        }
    });
    all.into_inner().unwrap().report("logos");
}
