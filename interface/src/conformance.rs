//! What every adapter must do, whatever data it holds. `reading` changes nothing; `sending` writes
//! into the one conversation the caller names. The conversations should be quiet while it runs.

use crate::contract::*;
use crate::{Body, Can, Message, Older, Sent, Window, check};
use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

pub type Check = std::result::Result<(), String>;

/// Stops a walk through history that never reaches its end.
const MAX_PAGES: usize = 10_000;
const SMALL_PAGE: u32 = 7;
const UNKNOWN: &str = "conformance-no-such-id";

/// Every check that only reads. Answers all that failed.
pub fn reading(p: &dyn Provider) -> std::result::Result<(), Vec<String>> {
    collect([info(p), ids(p), paging(p), limits(p), not_found(p), closed_offer_nothing(p)])
}

/// Every check that sends. The conversation must be joined.
pub fn sending(p: &dyn Provider, account: &str, conversation: &str) -> std::result::Result<(), Vec<String>> {
    collect([send_once(p, account, conversation), can_matches_act(p, account, conversation)])
}

fn collect<const N: usize>(checks: [Check; N]) -> std::result::Result<(), Vec<String>> {
    let failed: Vec<String> = checks.into_iter().filter_map(|c| c.err()).collect();
    if failed.is_empty() { Ok(()) } else { Err(failed) }
}

trait Context<T> {
    fn context(self, what: impl std::fmt::Display) -> std::result::Result<T, String>;
}

impl<T> Context<T> for Result<T> {
    fn context(self, what: impl std::fmt::Display) -> std::result::Result<T, String> {
        self.map_err(|e| format!("{what}: {:?}: {e}", e.code))
    }
}

macro_rules! ensure {
    ($cond:expr, $($msg:tt)+) => {
        if !$cond {
            return Err(format!($($msg)+));
        }
    };
}

pub fn info(p: &dyn Provider) -> Check {
    let i = p.info().context("info")?;
    ensure!(compatible(&i.contract), "info: contract {:?} is not compatible with {VERSION}", i.contract);
    ensure!(!i.protocol.is_empty(), "info: no protocol name");
    ensure!(!i.settings_app.is_empty(), "info: no settings app");
    Ok(())
}

/// Every conversation of every account.
fn everything(p: &dyn Provider) -> std::result::Result<Vec<(String, Conversation)>, String> {
    let mut all = Vec::new();
    for a in p.accounts().context("accounts")? {
        let list = p.conversations(&a.id).context(format_args!("conversations({})", a.id))?;
        all.extend(list.into_iter().map(|c| (a.id.clone(), c)));
    }
    Ok(all)
}

pub fn ids(p: &dyn Provider) -> Check {
    let mut accounts = HashSet::new();
    for a in p.accounts().context("accounts")? {
        ensure!(!a.id.is_empty() && accounts.insert(a.id.clone()), "accounts: id {:?} is empty or used twice", a.id);
    }
    let mut seen = HashSet::new();
    for (a, c) in everything(p)? {
        ensure!(!c.id.is_empty() && seen.insert((a.clone(), c.id.clone())), "conversations({a}): id {:?} is empty or used twice", c.id);
    }
    Ok(())
}

/// All of a conversation, oldest first, read `limit` at a time.
fn history(p: &dyn Provider, account: &str, conversation: &str, limit: u32) -> std::result::Result<Vec<Message>, String> {
    let at = format!("{account}/{conversation}, pages of {limit}");
    let mut pages: Vec<Vec<Message>> = Vec::new();
    let mut before: Option<String> = None;
    let mut keys = HashSet::new();
    loop {
        let w = p.window(account, conversation, before.as_deref(), limit).context(format_args!("window {at}"))?;
        check::window(&w).map_err(|e| format!("{at}: {e}"))?;
        for m in &w.messages {
            ensure!(keys.insert(m.key.clone()), "{at}: {} is on two pages", m.key);
        }
        before = w.messages.first().map(|m| m.key.clone());
        pages.push(w.messages);
        if w.older != Older::More {
            break;
        }
        ensure!(!pages.last().is_some_and(Vec::is_empty), "{at}: says there is more but answers nothing");
        ensure!(pages.len() < MAX_PAGES, "{at}: no end after {MAX_PAGES} pages");
    }
    Ok(pages.into_iter().rev().flatten().collect())
}

/// Small pages and large ones must tell the same history.
pub fn paging(p: &dyn Provider) -> Check {
    for (a, c) in everything(p)? {
        let large = history(p, &a, &c.id, MAX_WINDOW)?;
        let small = history(p, &a, &c.id, SMALL_PAGE)?;
        let large: Vec<&str> = large.iter().map(|m| m.key.as_str()).collect();
        let mut small: Vec<&str> = small.iter().map(|m| m.key.as_str()).collect();
        // Anything newer arrived between the two readings.
        if let Some(i) = large.last().and_then(|last| small.iter().position(|k| k == last)) {
            small.truncate(i + 1);
        }
        let differ = large.iter().zip(&small).position(|(l, s)| l != s);
        ensure!(
            large.len() == small.len() && differ.is_none(),
            "{a}/{}: paging loses or reorders messages: {} in pages of {MAX_WINDOW}, {} in pages of {SMALL_PAGE}, first difference at {:?}",
            c.id,
            large.len(),
            small.len(),
            differ
        );
    }
    Ok(())
}

pub fn limits(p: &dyn Provider) -> Check {
    for (a, c) in everything(p)? {
        for limit in [1, 3, MAX_WINDOW, MAX_WINDOW + 1, u32::MAX] {
            let w = p.window(&a, &c.id, None, limit).context(format_args!("window {a}/{}", c.id))?;
            let most = limit.min(MAX_WINDOW) as usize;
            ensure!(w.messages.len() <= most, "{a}/{}: limit {limit} answered {} messages, more than {most}", c.id, w.messages.len());
        }
    }
    Ok(())
}

fn expect_code<T>(result: Result<T>, code: Code, what: &str) -> Check {
    match result {
        Err(e) if e.code == code => Ok(()),
        Err(e) => Err(format!("{what}: wanted {code:?}, got {:?}: {e}", e.code)),
        Ok(_) => Err(format!("{what}: wanted {code:?}, but it succeeded")),
    }
}

pub fn not_found(p: &dyn Provider) -> Check {
    let nf = Code::NotFound;
    let mark = || Action::MarkRead { key: UNKNOWN.into() };
    expect_code(p.conversations(UNKNOWN), nf, "conversations of an unknown account")?;
    expect_code(p.open_chat(UNKNOWN, UNKNOWN), nf, "open_chat on an unknown account")?;
    for a in p.accounts().context("accounts")? {
        let a = a.id.as_str();
        expect_code(p.members(a, UNKNOWN), nf, "members of an unknown conversation")?;
        expect_code(p.window(a, UNKNOWN, None, 1), nf, "window of an unknown conversation")?;
        expect_code(p.act(a, UNKNOWN, mark()), nf, "act in an unknown conversation")?;
        expect_code(p.accept_invite(a, UNKNOWN), nf, "accept_invite of an unknown conversation")?;
        expect_code(p.leave(a, UNKNOWN), nf, "leave of an unknown conversation")?;
    }
    for (a, c) in everything(p)? {
        let at = format!("{a}/{}", c.id);
        expect_code(p.window(&a, &c.id, Some(UNKNOWN), 1), nf, &format!("{at}: window before an unknown key"))?;
        expect_code(p.act(&a, &c.id, mark()), nf, &format!("{at}: act on an unknown key"))?;
    }
    Ok(())
}

/// Nothing can be done to a message where the conversation isn't joined.
pub fn closed_offer_nothing(p: &dyn Provider) -> Check {
    for (a, c) in everything(p)? {
        if c.state == ConversationState::Joined {
            continue;
        }
        let w = p.window(&a, &c.id, None, MAX_WINDOW).context(format_args!("window {a}/{}", c.id))?;
        if let Some(m) = w.messages.iter().find(|m| !m.can.is_empty()) {
            return Err(format!("{a}/{}: not joined, yet {} offers {:?}", c.id, m.key, m.can));
        }
    }
    Ok(())
}

fn unique() -> String {
    static N: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    format!("conformance-{nanos}-{}", N.fetch_add(1, Ordering::Relaxed))
}

fn say(text: &str, reply_to: Option<&str>) -> Action {
    Action::Send { text: text.into(), reply_to: reply_to.map(Into::into), request: unique() }
}

fn newest(p: &dyn Provider, account: &str, conversation: &str) -> std::result::Result<Window, String> {
    let w = p.window(account, conversation, None, MAX_WINDOW).context("window")?;
    check::window(&w)?;
    Ok(w)
}

fn find(p: &dyn Provider, account: &str, conversation: &str, key: &str) -> std::result::Result<Option<Message>, String> {
    Ok(newest(p, account, conversation)?.messages.into_iter().find(|m| m.key == key))
}

/// Sends a message and reads it back.
fn send_and_read(p: &dyn Provider, account: &str, conversation: &str, action: Action) -> std::result::Result<Message, String> {
    let key = p.act(account, conversation, action).context("send")?.ok_or("send: answered no key")?;
    find(p, account, conversation, &key)?.ok_or(format!("send: {key} is not in the next window"))
}

pub fn send_once(p: &dyn Provider, account: &str, conversation: &str) -> Check {
    let text = unique();
    let action = say(&text, None);
    let first = send_and_read(p, account, conversation, action.clone())?;
    ensure!(first.sender.me && first.sent.is_some(), "send: {} is not marked as ours with a send state", first.key);
    let again = p.act(account, conversation, action).context("send again")?;
    ensure!(again.as_ref() == Some(&first.key), "send: the same request answered {again:?}, not {:?}", first.key);
    let copies = newest(p, account, conversation)?
        .messages
        .iter()
        .filter(|m| matches!(&m.body, Body::Text { plain, .. } if *plain == text))
        .count();
    ensure!(copies == 1, "send: one request made {copies} messages");
    Ok(())
}

/// What a message doesn't offer must be refused, and what our own message offers must work.
pub fn can_matches_act(p: &dyn Provider, account: &str, conversation: &str) -> Check {
    let (a, c) = (account, conversation);
    // Someone else's newest message, to try what it doesn't offer. Never edited or deleted here.
    let theirs = newest(p, a, c)?.messages.into_iter().rev().find(|m| !m.sender.me);
    if let Some(m) = &theirs {
        refused(p, a, c, m)?;
        if m.can.contains(&Can::Reply) {
            send_and_read(p, a, c, say("conformance: reply", Some(&m.key)))?;
        }
        if m.can.contains(&Can::React) {
            react(p, a, c, &m.key)?;
        }
    }

    let mine = send_and_read(p, a, c, say("conformance: can", None))?;
    let key = mine.key.clone();
    refused(p, a, c, &mine)?;
    if mine.sent != Some(Sent::Failed { retry: true }) {
        expect_code(p.act(a, c, Action::Retry { key: key.clone() }), Code::NotPossible, "retry of a message that didn't fail")?;
    }
    if mine.can.contains(&Can::Reply) {
        send_and_read(p, a, c, say("conformance: reply", Some(&key)))?;
    }
    if mine.can.contains(&Can::React) {
        react(p, a, c, &key)?;
    }
    if mine.can.contains(&Can::Edit) {
        let text = unique();
        p.act(a, c, Action::Edit { key: key.clone(), text: text.clone() }).context("edit, which can offers")?;
        let m = find(p, a, c, &key)?.ok_or("edit: the message is gone")?;
        ensure!(matches!(&m.body, Body::Text { plain, .. } if *plain == text), "edit: {key} still reads {:?}", m.body);
    }
    if mine.can.contains(&Can::Delete) {
        p.act(a, c, Action::Delete { key: key.clone() }).context("delete, which can offers")?;
        if let Some(m) = find(p, a, c, &key)? {
            ensure!(m.body == Body::Deleted, "delete: {key} still reads {:?}", m.body);
        }
    }
    Ok(())
}

fn refused(p: &dyn Provider, account: &str, conversation: &str, m: &Message) -> Check {
    for can in [Can::Reply, Can::Edit, Can::Delete, Can::React] {
        if m.can.contains(&can) {
            continue;
        }
        let key = m.key.clone();
        let action = match can {
            Can::Reply => say("conformance: reply", Some(&key)),
            Can::Edit => Action::Edit { key, text: "conformance: edit".into() },
            Can::Delete => Action::Delete { key },
            Can::React => Action::React { key, emoji: "👍".into(), on: true },
        };
        let what = format!("{} doesn't offer {can:?}", m.key);
        expect_code(p.act(account, conversation, action), Code::NotPossible, &what)?;
    }
    Ok(())
}

/// Adds our reaction and takes it away again.
fn react(p: &dyn Provider, account: &str, conversation: &str, key: &str) -> Check {
    let emoji = "👍";
    for on in [true, false] {
        let action = Action::React { key: key.into(), emoji: emoji.into(), on };
        p.act(account, conversation, action).context("react, which can offers")?;
        let m = find(p, account, conversation, key)?.ok_or("react: the message is gone")?;
        let mine = m.reactions.iter().any(|r| r.emoji == emoji && r.mine);
        ensure!(mine == on, "react: {key} shows our reaction: {mine}, wanted {on}");
    }
    Ok(())
}
