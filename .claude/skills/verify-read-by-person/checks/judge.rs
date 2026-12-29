//! Says when a message became read without the person having read it. Shared by the checks of all adapters.
//!
//! A chat's messages are texts like "m3". What the person has read is only what `read` was told: everything in the
//! list they were shown, up to the message that the UI names. Whatever else an adapter takes for read is a break.

use hurdling_cats_interface::{Body, Message, Older, Window};
use std::collections::BTreeMap;

#[derive(Default)]
pub struct Found {
    /// By what happened when a message became read: the orders of events that do it, and what was seen. Only those
    /// that hold no shorter one, so that a new way isn't taken for a known one that ends the same.
    breaks: BTreeMap<String, Vec<(Vec<&'static str>, String)>>,
    pub orders: u64,
    /// How often the person read something new. Were this 0, the rule would hold for lack of anything to read.
    reads: u64,
    news: u64,
}

impl Found {
    pub fn add(&mut self, other: Found) {
        for (cause, ways) in other.breaks {
            ways.into_iter().for_each(|(steps, seen)| self.note(&cause, steps, seen));
        }
        self.orders += other.orders;
        self.reads += other.reads;
        self.news += other.news;
    }

    fn note(&mut self, cause: &str, steps: Vec<&'static str>, seen: String) {
        let ways = self.breaks.entry(cause.into()).or_default();
        if !ways.iter().any(|(old, _)| within(old, &steps)) {
            ways.retain(|(old, _)| !within(&steps, old));
            ways.push((steps, seen));
        }
    }

    /// For check.sh: one line a way, and one for how much was tried.
    pub fn report(&self, adapter: &str) {
        for (steps, seen) in self.breaks.values().flatten() {
            println!("\nBREAK\t{adapter}: {}\t{seen}", steps.join("|"));
        }
        println!("\nTRIED\t{adapter}\t{}\t{}\t{}", self.orders, self.news, self.reads);
    }
}

/// Whether all of `few` happen in `many`, in that order.
fn within(few: &[&str], many: &[&str]) -> bool {
    let mut many = many.iter();
    few.iter().all(|f| many.any(|m| m == f))
}

fn text(m: &Message) -> Option<String> {
    match &m.body {
        Body::Text { plain, .. } => plain.split_whitespace().next().map(Into::into),
        _ => None,
    }
}

type View = Vec<(String, Option<String>)>;

/// One chat, as the person knows it.
#[derive(Default)]
pub struct Person {
    /// What others wrote that is still there, oldest first, and whether the person read it.
    news: Vec<(String, bool)>,
    /// What the UI showed now, and before the last event.
    now: View,
    before: View,
    steps: Vec<&'static str>,
}

impl Person {
    pub fn step(&mut self, what: &'static str) {
        self.steps.push(what);
    }

    /// Someone else wrote.
    pub fn news(&mut self, text: &str) {
        self.news.push((text.into(), false));
    }

    #[allow(dead_code)]
    pub fn gone(&mut self, text: &str) {
        self.news.retain(|(t, _)| t != text);
    }

    /// The last thing someone else wrote that is still there.
    #[allow(dead_code)]
    pub fn last_news(&self) -> Option<String> {
        self.news.last().map(|n| n.0.clone())
    }

    /// The newest message on show, or with `stale` the one from before the last event.
    pub fn newest(&self, stale: bool) -> Option<String> {
        if stale { &self.before } else { &self.now }.last().map(|m| m.0.clone())
    }

    /// The first message on show that the person has yet to read.
    pub fn first_new(&self) -> Option<String> {
        let new = |t: &Option<String>| t.as_ref().is_some_and(|t| self.news.iter().any(|(n, read)| n == t && !read));
        self.now.iter().find(|(_, t)| new(t)).map(|m| m.0.clone())
    }

    /// The person looked at the chat long enough: the UI is about to say `MarkRead` with this key.
    pub fn read(&mut self, key: &str, stale: bool, found: &mut Found) {
        let view = if stale { &self.before } else { &self.now };
        let upto = view.iter().position(|(k, _)| k == key).expect("it was on show");
        for (_, text) in &view[..=upto] {
            if let Some(n) = self.news.iter_mut().find(|(t, read)| Some(t) == text.as_ref() && !read) {
                n.1 = true;
                found.reads += 1;
            }
        }
    }

    /// The UI shows this, whatever the adapter counts by now.
    #[allow(dead_code)]
    pub fn look(&mut self, w: &Window) {
        self.before = std::mem::replace(&mut self.now, w.messages.iter().map(|m| (m.key.clone(), text(m))).collect());
    }

    /// `window` and `unread` are what the adapter says after the last event.
    pub fn judge(&mut self, window: Option<&Window>, unread: u32, found: &mut Found) {
        found.news += self.news.iter().filter(|n| !n.1).count() as u64;
        let mut wrong = Vec::new();
        let mut seen = String::new();
        if let Some(w) = window {
            let read_to = w.read_to.as_ref().and_then(|k| w.messages.iter().position(|m| m.key == *k));
            for m in w.messages.iter().take(read_to.map_or(0, |i| i + 1)) {
                let Some(t) = text(m) else { continue };
                if self.news.iter().any(|(n, read)| *n == t && !read) {
                    wrong.push(t);
                    seen = "the adapter says that the chat is read up to there".into();
                }
            }
            self.look(w);
        }
        let still = |wrong: &[String]| self.news.iter().filter(|(t, read)| !read && !wrong.contains(t)).count() as u32;
        let left = still(&wrong);
        // While older messages are still to be fetched, an adapter may only know that there is something new.
        let whole = window.is_some_and(|w| w.older != Older::More);
        if unread == 0 && left > 0 || whole && unread < left {
            let count = if whole { left - unread } else { left } as usize;
            let silent: Vec<_> = self.news.iter().filter(|(t, read)| !read && !wrong.contains(t)).take(count).map(|n| n.0.clone()).collect();
            seen = format!("the adapter counts {unread} unread, and there are {left}");
            wrong.extend(silent);
        }
        if !wrong.is_empty() {
            let last = self.steps.last().expect("something happened");
            found.note(last, self.steps.clone(), format!("{} not read by the person, but {seen}", wrong.join(", ")));
            // Told once. What follows is judged as if the person had read them.
            self.news.iter_mut().filter(|(t, _)| wrong.contains(t)).for_each(|n| n.1 = true);
        }
    }
}

/// Every order of `events` events, `length` long, as numbers.
#[allow(dead_code)]
pub fn orders(events: usize, length: usize) -> impl Iterator<Item = Vec<usize>> {
    (0..events.pow(length as u32)).map(move |n| (0..length).map(|at| n / events.pow(at as u32) % events).collect())
}
