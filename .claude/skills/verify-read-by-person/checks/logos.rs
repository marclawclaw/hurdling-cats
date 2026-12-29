
// ---- .claude/skills/verify-read-by-person/checks/logos.rs, which check.sh adds to a copy of the adapter's tests ----
//! The Logos adapter over its stand-in for chat_module, through every order of events up to a length.
//! Each order has a chat of its own, and all chats of a batch take their next step together.

#[path = "judge.rs"]
mod judge;
use hurdling_cats_interface::Body;

const EVENTS: [&str; 8] = [
    "a message arrives",
    "a message arrives in the same millisecond as the last one",
    "a message arrives after the computer's clock was set back",
    "you read up to the newest message shown",
    "you read up to the first new message only",
    "a message arrives just before the adapter hears that you read what was shown",
    "you send a message",
    "a message arrives while yours is on its way, just before the adapter hears that you read what was shown",
];

struct Case {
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

impl Batch {
    fn new(orders: &[Vec<usize>], name: &str) -> Batch {
        let fake = Arc::new(Fake::default());
        fake.held.lock().unwrap().running = true;
        let case = |(i, order): (usize, &Vec<usize>)| {
            fake.add(&format!("c{i}"), Convo { peer: Some(BOB.into()), ..Default::default() });
            Case { id: format!("c{i}"), order: order.clone(), person: Default::default(), texts: 0, skipped: false }
        };
        let cases = orders.iter().enumerate().map(case).collect();
        let mut batch = Batch { fake, dir: dir(name), adapter: None, cases };
        batch.start();
        batch
    }

    fn start(&mut self) {
        self.adapter = None;
        self.adapter = Some(Adapter::open(&self.dir, self.fake.clone(), Arc::new(Heard::default()), SHORT));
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
                let held = self.fake.held.lock().unwrap();
                let there = held.convs.iter().find(|(v, _)| v.id == c.id).unwrap().1.iter().map(|m| (m.content.clone(), m.timestamp_ms));
                let there: Vec<(String, u64)> = there.collect();
                drop(held);
                let shown = a.window(ME, &c.id, None, 200).unwrap().messages.into_iter().map(|m| match m.body {
                    Body::Text { plain, .. } if m.sent != Some(Sent::Queued) => (plain, m.timestamp_ms),
                    other => (format!("{other:?}"), 0),
                });
                shown.eq(there)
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
        let mut late = Vec::new();
        for c in self.cases.iter_mut().filter(|c| !c.skipped) {
            let event = c.order[at];
            let arrives = |c: &mut Case, when: u64| {
                c.texts += 1;
                let text = format!("m{}", c.texts);
                c.person.news(&text);
                self.fake.receive(&c.id, &text, when);
            };
            let last = || self.fake.held.lock().unwrap().convs.iter().find(|(v, _)| v.id == c.id).unwrap().1.last().map(|m| m.timestamp_ms);
            let last = last();
            let key = match event {
                4 => c.person.first_new(),
                _ => c.person.newest(false),
            };
            c.person.step(EVENTS[event]);
            match (event, last, key) {
                (0, ..) => arrives(c, self.fake.now()),
                (1, Some(last), _) => arrives(c, last),
                (2, Some(last), _) => arrives(c, last - 2),
                (3 | 4, _, Some(key)) => {
                    c.person.read(&key, false, found);
                    a.act(ME, &c.id, Action::MarkRead { key }).unwrap();
                }
                (5, _, Some(key)) => {
                    c.person.read(&key, false, found);
                    arrives(c, self.fake.now());
                    late.push((c.id.clone(), key));
                }
                (6 | 7, ..) => {
                    c.texts += 1;
                    let text = format!("m{}", c.texts);
                    let key = a.act(ME, &c.id, say(&text, &format!("{}-{}", c.id, c.texts))).unwrap().unwrap();
                    if event == 7 {
                        // The person sees it at once, below what was there.
                        c.person.look(&a.window(ME, &c.id, None, 200).unwrap());
                        c.person.read(&key, false, found);
                        std::thread::sleep(Duration::from_millis(2));
                        arrives(c, self.fake.now());
                        late.push((c.id.clone(), key));
                    }
                }
                _ => c.skipped = true,
            }
        }
        std::thread::sleep(Duration::from_millis(3));
        self.fake.hang.store(false, Ordering::Relaxed);
        self.adapter = Some(a);
        self.settle();
        for (id, key) in late {
            self.adapter.as_ref().unwrap().act(ME, &id, Action::MarkRead { key }).unwrap();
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
        for orders in judge::orders(EVENTS.len(), length).collect::<Vec<_>>().chunks(64) {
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
