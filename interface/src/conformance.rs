//! What every adapter must do, whatever data it holds. `reading` changes nothing; `sending` writes
//! into the one conversation the caller names, and makes a group that it leaves again. The conversations should be quiet while it runs.

use crate::contract::*;
use crate::{Body, Can, File, Message, Older, Sent, Window, check};
use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub type Check = std::result::Result<(), String>;

/// How long a change that the protocol took may need to show.
const PATIENCE: Duration = Duration::from_secs(5);
/// Stops a walk through history that never reaches its end.
const MAX_PAGES: usize = 10_000;
const SMALL_PAGE: u32 = 7;
const UNKNOWN: &str = "conformance-no-such-id";

/// Every check that only reads. Answers all that failed.
pub fn reading(p: &dyn Provider) -> std::result::Result<(), Vec<String>> {
    collect([
        info(p),
        ids(p),
        paging(p),
        limits(p),
        not_found(p),
        closed_offer_nothing(p),
        spaces(p),
        names(p),
        threads(p),
        refused_groups(p),
        managing(p),
        images(p),
    ])
}

/// Every check that sends. The conversation must be joined.
pub fn sending(p: &dyn Provider, account: &str, conversation: &str) -> std::result::Result<(), Vec<String>> {
    collect([
        send_once(p, account, conversation),
        send_to_another_run(p, account, conversation),
        can_matches_act(p, account, conversation),
        thread(p, account, conversation),
        image(p, account, conversation),
        file(p, account, conversation),
        group(p, account),
    ])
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
    ensure!(i.icon.len() <= MAX_ICON, "info: an icon of {} bytes", i.icon.len());
    ensure!(i.icon.is_empty() || i.icon.starts_with("iVBORw0KGgo"), "info: an icon that is no PNG in base64");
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

/// Spaces name conversations that are listed.
pub fn spaces(p: &dyn Provider) -> Check {
    for a in p.accounts().context("accounts")? {
        let a = a.id.as_str();
        let listed: HashSet<String> = p.conversations(a).context("conversations")?.into_iter().map(|c| c.id).collect();
        let mut seen = HashSet::new();
        for s in p.spaces(a).context(format_args!("spaces({a})"))? {
            ensure!(!s.id.is_empty() && seen.insert(s.id.clone()), "spaces({a}): id {:?} is empty or used twice", s.id);
            for id in s.sections.iter().flat_map(|s| &s.conversations) {
                ensure!(listed.contains(id), "spaces({a}): {} has {id:?}, which is not listed", s.id);
            }
        }
    }
    Ok(())
}

/// Names are not addresses, and only direct chats have a peer.
pub fn names(p: &dyn Provider) -> Check {
    for (a, c) in everything(p)? {
        let at = format!("{a}/{}", c.id);
        ensure!(c.peer.is_none() || c.kind == Kind::Direct, "{at}: a peer outside a direct chat");
        ensure!(c.peer.as_ref() != Some(&c.name), "{at}: its name is the peer's address");
        for m in p.members(&a, &c.id).context(format_args!("members {at}"))? {
            ensure!(m.name.as_ref() != Some(&m.address), "{at}: {}'s name is the address", m.address);
        }
    }
    Ok(())
}

/// Threads can be read, are listed by `threads`, and are left out of `conversations`.
pub fn threads(p: &dyn Provider) -> Check {
    let all = everything(p)?;
    for (a, c) in &all {
        let listed = p.threads(a, &c.id).context(format_args!("threads {a}/{}", c.id))?;
        ensure!(listed.len() <= MAX_THREADS, "{a}/{}: {} threads, more than {MAX_THREADS}", c.id, listed.len());
        let activity: Option<Vec<u64>> = listed.iter().map(|m| m.thread.as_ref().map(|t| t.activity_ms)).collect();
        let activity = activity.ok_or(format!("{a}/{}: threads lists a message without one", c.id))?;
        ensure!(activity.is_sorted_by(|x, y| x >= y), "{a}/{}: threads are not latest first", c.id);
        for m in newest(p, a, &c.id)?.messages {
            let Some(t) = m.thread else { continue };
            let at = format!("{a}/{}: the thread on {}", c.id, m.key);
            ensure!(t.count > 0, "{at} has no replies");
            ensure!(listed.len() == MAX_THREADS || listed.iter().any(|l| l.key == m.key), "{at} is not among its threads");
            ensure!(!all.iter().any(|(b, c)| (a, &t.conversation) == (b, &c.id)), "{at} is listed as a conversation");
            let w = newest(p, a, &t.conversation).map_err(|e| format!("{at}: {e}"))?;
            ensure!(w.messages.iter().all(|r| r.key != m.key), "{at} repeats the message it hangs from");
        }
    }
    Ok(())
}

/// The newest messages have a file where they say so, and nowhere else.
pub fn images(p: &dyn Provider) -> Check {
    for (a, c) in everything(p)? {
        for m in newest(p, &a, &c.id)?.messages {
            let at = format!("{a}/{}: image of {}", c.id, m.key);
            if matches!(m.body, Body::Media { image: Some(_), .. } | Body::Media { file: Some(_), .. }) {
                ensure!(!p.image(&a, &c.id, &m.key).context(&at)?.is_empty(), "{at}: an empty file");
            } else {
                expect_code(p.image(&a, &c.id, &m.key), Code::NotPossible, &format!("{at}, which it doesn't have"))?;
            }
        }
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
    expect_code(p.spaces(UNKNOWN), nf, "spaces of an unknown account")?;
    expect_code(p.open_chat(UNKNOWN, UNKNOWN), nf, "open_chat on an unknown account")?;
    expect_code(p.create_group(UNKNOWN, "conformance"), nf, "create_group on an unknown account")?;
    expect_code(p.invite(UNKNOWN, UNKNOWN, &[UNKNOWN.into()]), nf, "invite on an unknown account")?;
    expect_code(p.invite_link(UNKNOWN, UNKNOWN), nf, "invite_link on an unknown account")?;
    let rename = || Change::Rename { name: "conformance".into() };
    expect_code(p.manage(UNKNOWN, UNKNOWN, rename()), nf, "manage on an unknown account")?;
    for a in p.accounts().context("accounts")? {
        let a = a.id.as_str();
        expect_code(p.members(a, UNKNOWN), nf, "members of an unknown conversation")?;
        expect_code(p.threads(a, UNKNOWN), nf, "threads of an unknown conversation")?;
        expect_code(p.window(a, UNKNOWN, None, 1), nf, "window of an unknown conversation")?;
        expect_code(p.act(a, UNKNOWN, mark()), nf, "act in an unknown conversation")?;
        expect_code(p.invite(a, UNKNOWN, &[UNKNOWN.into()]), nf, "invite to an unknown conversation")?;
        expect_code(p.invite_link(a, UNKNOWN), nf, "invite_link to an unknown conversation")?;
        expect_code(p.accept_invite(a, UNKNOWN), nf, "accept_invite of an unknown conversation")?;
        expect_code(p.leave(a, UNKNOWN), nf, "leave of an unknown conversation")?;
        expect_code(p.manage(a, UNKNOWN, rename()), nf, "manage of an unknown conversation")?;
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

/// Groups are made and people invited only where that is offered, and not with a blank name or a bad address.
pub fn refused_groups(p: &dyn Provider) -> Check {
    for a in p.accounts().context("accounts")? {
        if a.new_groups != Invites::None {
            expect_code(p.create_group(&a.id, " "), Code::Invalid, "create_group with a blank name")?;
        } else {
            expect_code(p.create_group(&a.id, "conformance"), Code::NotPossible, "create_group, which the account doesn't offer")?;
        }
    }
    let all = everything(p)?;
    for (a, c) in &all {
        let what = format!("{a}/{}: invite", c.id);
        if !c.invites.by_link() {
            expect_code(p.invite_link(a, &c.id), Code::NotPossible, &format!("{what}_link, which it doesn't offer"))?;
        }
        if !c.invites.by_address() {
            expect_code(p.invite(a, &c.id, &[UNKNOWN.into()]), Code::NotPossible, &format!("{what}, which it doesn't offer"))?;
            continue;
        }
        // Somebody who could be invited, before the one who can't.
        let people = || p.members(a, &c.id).map(|all| all.into_iter().map(|m| m.address).collect::<HashSet<_>>());
        let before = people().context(&what)?;
        let good = all.iter().filter(|(b, _)| a == b).find_map(|(_, c)| c.peer.clone().filter(|p| !before.contains(p)));
        let addresses: Vec<String> = good.into_iter().chain([UNKNOWN.into()]).collect();
        match p.invite(a, &c.id, &addresses) {
            Err(e) if e.code == Code::Invalid => ensure!(e.message.contains(UNKNOWN), "{what}: doesn't say which address is bad: {e}"),
            other => expect_code(other, Code::Invalid, &format!("{what} of a bad address"))?,
        }
        ensure!(people().context(&what)? == before, "{what}: a bad address, yet somebody was invited");
    }
    Ok(())
}

/// Only a group we are in can be managed, and only as far as it is offered. Leaving is refused where that is said.
pub fn managing(p: &dyn Provider) -> Check {
    for (a, c) in everything(p)? {
        let (a, at) = (a.as_str(), format!("{a}/{}", c.id));
        let open = c.state == ConversationState::Joined && c.kind != Kind::Direct;
        ensure!(open || c.can.is_empty(), "{at}: not a group we are in, yet it offers {:?}", c.can);
        let members = p.members(a, &c.id).context(format_args!("members {at}"))?;
        if let Some(m) = members.iter().find(|m| !m.can.is_empty() && (!open || m.me)) {
            return Err(format!("{at}: offers {:?} with {}, which is ourselves or in no group we are in", m.can, m.address));
        }
        let refuse =
            |change: Change| expect_code(p.manage(a, &c.id, change.clone()), Code::NotPossible, &format!("{at}: {change:?}, not offered"));
        if c.can.contains(&GroupCan::Rename) {
            expect_code(p.manage(a, &c.id, Change::Rename { name: " ".into() }), Code::Invalid, &format!("{at}: a blank name"))?;
        } else {
            refuse(Change::Rename { name: "conformance".into() })?;
        }
        if !c.can.contains(&GroupCan::SetInviters) {
            refuse(Change::SetInviters { who: Inviters::Admins })?;
        }
        if !c.disappearing.is_some_and(|d| d.can_set) {
            refuse(Change::SetDisappearing { after_s: 60 })?;
        }
        // A large group says no more than a few of its members do.
        for m in members.iter().take(5) {
            if !m.can.contains(&MemberCan::SetRole) {
                refuse(Change::SetRole { address: m.address.clone(), role: other(m.role) })?;
            }
            if !m.can.contains(&MemberCan::Remove) {
                refuse(Change::Remove { address: m.address.clone() })?;
            }
        }
        if members.iter().any(|m| m.can.contains(&MemberCan::Remove)) {
            let change = Change::Remove { address: UNKNOWN.into() };
            expect_code(p.manage(a, &c.id, change), Code::NotFound, &format!("{at}: removing who isn't there"))?;
        }
        if c.leaving == Leaving::None && matches!(c.state, ConversationState::Joined | ConversationState::ReadOnly(_)) {
            expect_code(p.leave(a, &c.id), Code::NotPossible, &format!("{at}: leave, which it doesn't offer"))?;
        }
    }
    Ok(())
}

fn other(role: Role) -> Role {
    if role == Role::Admin { Role::Member } else { Role::Admin }
}

/// Waits for what the protocol took to show.
fn shows(what: &str, test: impl Fn() -> std::result::Result<bool, String>) -> Check {
    let start = Instant::now();
    while !test()? {
        ensure!(start.elapsed() < PATIENCE, "{what}: it succeeded, and never showed");
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}

fn listed(p: &dyn Provider, account: &str, conversation: &str) -> std::result::Result<Option<Conversation>, String> {
    Ok(p.conversations(account).context("conversations")?.into_iter().find(|c| c.id == conversation))
}

fn unique() -> String {
    static N: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    format!("conformance-{nanos}-{}", N.fetch_add(1, Ordering::Relaxed))
}

/// The account's run, for a `Send` that is to be taken. Empty for an account that isn't there.
pub fn run_of(p: &dyn Provider, account: &str) -> String {
    p.accounts().unwrap_or_default().into_iter().find(|a| a.id == account).map(|a| a.run).unwrap_or_default()
}

fn say(p: &dyn Provider, account: &str, text: &str, reply_to: Option<&str>) -> Action {
    let run = run_of(p, account);
    Action::Send { text: text.into(), reply_to: reply_to.map(Into::into), request: unique(), run, image: None }
}

/// The newest messages, checked.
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

/// Our message once it has gone out and what it offers stays the same, as both it and its edits take a moment to go out.
fn settled(p: &dyn Provider, account: &str, conversation: &str, key: &str) -> std::result::Result<Message, String> {
    let read = || find(p, account, conversation, key)?.ok_or(format!("{key} is gone"));
    let start = Instant::now();
    let (mut m, mut since) = (read()?, start);
    while (m.sent == Some(Sent::Queued) || since.elapsed() < Duration::from_millis(200)) && start.elapsed() < PATIENCE {
        std::thread::sleep(Duration::from_millis(10));
        let now = read()?;
        if now.can != m.can {
            since = Instant::now();
        }
        m = now;
    }
    Ok(m)
}

pub fn send_once(p: &dyn Provider, account: &str, conversation: &str) -> Check {
    let text = unique();
    let action = say(p, account, &text, None);
    let first = send_and_read(p, account, conversation, action.clone())?;
    ensure!(first.sender.me && first.sent.is_some(), "send: {} is not marked as ours with a send state", first.key);
    let again = p.act(account, conversation, action).context("send again")?;
    ensure!(again.as_ref() == Some(&first.key), "send: the same request answered {again:?}, not {:?}", first.key);
    let copies =
        newest(p, account, conversation)?.messages.iter().filter(|m| matches!(&m.body, Body::Text { plain, .. } if *plain == text)).count();
    ensure!(copies == 1, "send: one request made {copies} messages");
    Ok(())
}

/// What is meant for another run may have been sent in that one.
pub fn send_to_another_run(p: &dyn Provider, account: &str, conversation: &str) -> Check {
    ensure!(!run_of(p, account).is_empty(), "run: {account} can send, and has none");
    for other in [String::new(), new_run()] {
        let text = unique();
        let action = Action::Send { text: text.clone(), reply_to: None, request: unique(), run: other, image: None };
        expect_code(p.act(account, conversation, action), Code::Unavailable, "a send that is meant for another run")?;
        let shown =
            newest(p, account, conversation)?.messages.iter().any(|m| matches!(&m.body, Body::Text { plain, .. } if *plain == text));
        ensure!(!shown, "a send that is meant for another run was shown");
    }
    Ok(())
}

/// One black pixel, as a PNG in base64.
const PIXEL: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAAAAAA6fptVAAAACklEQVR42mNgAAAAAgAB5Sfe/AAAAABJRU5ErkJggg==";

/// Where the account sends images, one comes back as it was, with what was written with it or as a message of its own.
pub fn image(p: &dyn Provider, account: &str, conversation: &str) -> Check {
    let (a, c) = (account, conversation);
    let sends = p.accounts().context("accounts")?.iter().any(|x| x.id == a && x.sends_images);
    let image = NewImage { name: "pixel.png".into(), mime: "image/png".into(), width: 1, height: 1, data: PIXEL.into() };
    let send =
        |text: &str| Action::Send { text: text.into(), reply_to: None, request: unique(), run: run_of(p, a), image: Some(image.clone()) };
    if !sends {
        return expect_code(p.act(a, c, send("conformance: image")), Code::NotPossible, "an image, which the account doesn't send");
    }
    let text = unique();
    for text in ["", &text] {
        send_and_read(p, a, c, send(text))?;
        let all = newest(p, a, c)?.messages;
        let shown = all.iter().rev().find(|m| matches!(m.body, Body::Media { image: Some(_), .. })).ok_or("image: not shown")?;
        ensure!(shown.sender.me, "image: the newest is not ours");
        ensure!(p.image(a, c, &shown.key).context("image, just sent")? == PIXEL, "image: another file came back");
        let said = all.iter().any(|m| match &m.body {
            Body::Text { plain, .. } => plain == text,
            Body::Media { caption, .. } => caption.as_deref() == Some(text),
            _ => false,
        });
        ensure!(text.is_empty() || said, "image: what was written with it is lost");
    }
    Ok(())
}

/// A file and a voice message come back as they were, with what was written with them, up to the largest that the account
/// sends.
pub fn file(p: &dyn Provider, account: &str, conversation: &str) -> Check {
    let (a, c) = (account, conversation);
    let most = p.accounts().context("accounts")?.iter().find(|x| x.id == a).map_or(0, |x| x.max_file);
    // Three bytes are four letters in base64.
    let send = |text: &str, threes: u32, duration_ms| {
        let data = "AAAA".repeat(threes as usize);
        let file = NewFile { name: "cats.bin".into(), mime: "application/octet-stream".into(), duration_ms, data };
        Action::SendFile { text: text.into(), reply_to: None, request: unique(), run: run_of(p, a), file }
    };
    if most == 0 {
        return expect_code(p.act(a, c, send("conformance: file", 1, None)), Code::NotPossible, "a file, which the account doesn't send");
    }
    expect_code(p.act(a, c, send("", most / 3 + 1, None)), Code::NotPossible, "a file that is too large")?;
    for (text, threes, duration_ms) in [(String::new(), 1, None), (unique(), most / 3, Some(1500))] {
        let action = send(&text, threes, duration_ms);
        let Action::SendFile { file: NewFile { data, .. }, .. } = action.clone() else { unreachable!() };
        send_and_read(p, a, c, action)?;
        let shown = newest(p, a, c)?.messages.pop().ok_or("file: not shown")?;
        let Body::Media { name, caption, file, .. } = shown.body else { return Err(format!("file: shown as {:?}", shown.body)) };
        let wanted = (Some("cats.bin"), Some(text).filter(|t| !t.is_empty()), Some(File { bytes: threes * 3, duration_ms }));
        ensure!((Some(name.as_str()), caption, file) == wanted, "file: something else is shown, {name}, {file:?}");
        ensure!(p.image(a, c, &shown.key).context("file, just sent")? == data, "file: another file came back");
    }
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
            send_and_read(p, a, c, say(p, a, "conformance: reply", Some(&m.key)))?;
        }
        if m.can.contains(&Can::React) {
            react(p, a, c, &m.key)?;
        }
    }

    let key = send_and_read(p, a, c, say(p, a, "conformance: can", None))?.key;
    let mine = settled(p, a, c, &key)?;
    refused(p, a, c, &mine)?;
    if mine.sent != Some(Sent::Failed { retry: true }) {
        expect_code(p.act(a, c, Action::Retry { key: key.clone() }), Code::NotPossible, "retry of a message that didn't fail")?;
    }
    if mine.can.contains(&Can::Reply) {
        send_and_read(p, a, c, say(p, a, "conformance: reply", Some(&key)))?;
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
        ensure!(settled(p, a, c, &key)?.can.contains(&Can::Delete), "delete: no longer offered after an edit");
        p.act(a, c, Action::Delete { key: key.clone() }).context("delete, which can offers")?;
        if let Some(m) = find(p, a, c, &key)? {
            ensure!(m.body == Body::Deleted, "delete: {key} still reads {:?}", m.body);
        }
    }
    Ok(())
}

fn refused(p: &dyn Provider, account: &str, conversation: &str, m: &Message) -> Check {
    for can in [Can::Reply, Can::Edit, Can::Delete, Can::React, Can::Thread] {
        if m.can.contains(&can) {
            continue;
        }
        let key = m.key.clone();
        let action = match can {
            Can::Reply => say(p, account, "conformance: reply", Some(&key)),
            Can::Edit => Action::Edit { key, text: "conformance: edit".into() },
            Can::Delete => Action::Delete { key },
            Can::React => Action::React { key, emoji: "👍".into(), on: true },
            Can::Thread => Action::Thread { key },
        };
        let what = format!("{} doesn't offer {can:?}", m.key);
        expect_code(p.act(account, conversation, action), Code::NotPossible, &what)?;
    }
    Ok(())
}

/// Where a thread is offered, a reply in it stays out of the conversation and shows on its message.
pub fn thread(p: &dyn Provider, account: &str, conversation: &str) -> Check {
    let (a, c) = (account, conversation);
    let root = send_and_read(p, a, c, say(p, a, "conformance: thread", None))?;
    if !root.can.contains(&Can::Thread) {
        return Ok(());
    }
    let open = Action::Thread { key: root.key.clone() };
    let id = p.act(a, c, open.clone()).context("thread, which can offers")?.ok_or("thread: answered no id")?;
    ensure!(p.act(a, c, open).context("thread again")?.as_ref() == Some(&id), "thread: asking twice answers two ids");
    ensure!(newest(p, a, &id)?.messages.is_empty(), "thread: a new one is not empty");
    let reply = send_and_read(p, a, &id, say(p, a, "conformance: in a thread", None))?;
    ensure!(!reply.can.contains(&Can::Thread), "thread: offers a thread in a thread");
    ensure!(find(p, a, c, &reply.key)?.is_none(), "thread: its reply is in the conversation too");
    let t = find(p, a, c, &root.key)?.ok_or("thread: its message is gone")?.thread.ok_or("thread: not shown on its message")?;
    ensure!((&t.conversation, t.count) == (&id, 1), "thread: its message shows {t:?}, wanted {id:?} with 1 reply");
    Ok(())
}

/// Where it is offered, a new group is ours alone, and people can be invited to it.
pub fn group(p: &dyn Provider, account: &str) -> Check {
    let accounts = p.accounts().context("accounts")?;
    let Some(a) = accounts.iter().find(|a| a.id == account && a.new_groups != Invites::None) else { return Ok(()) };
    let id = p.create_group(account, "conformance").context("create_group, which the account offers")?;
    let c = listed(p, account, &id)?.ok_or("create_group: the group is not listed")?;
    ensure!(c.kind == Kind::Group && c.state == ConversationState::Joined, "create_group: made {:?}, {:?}", c.kind, c.state);
    ensure!(c.invites == a.new_groups, "create_group: the account says {:?}, the group {:?}", a.new_groups, c.invites);
    let members = p.members(account, &id).context("members of a new group")?;
    ensure!(members.iter().all(|m| m.me), "create_group: others are in it already");
    refused_groups(p)?;
    if c.invites.by_link() {
        let link = || p.invite_link(account, &id).context("invite_link, which the group offers");
        let (one, two) = (link()?, link()?);
        ensure!(!one.link.is_empty() && !one.note.is_empty(), "invite_link: no link, or no note");
        ensure!(one.link != two.link, "invite_link: the same link twice");
    }
    if c.can.contains(&GroupCan::Rename) {
        // Twice, as after no answer.
        for _ in 0..2 {
            p.manage(account, &id, Change::Rename { name: "conformance, renamed".into() }).context("rename, which the group offers")?;
        }
        shows("rename", || Ok(listed(p, account, &id)?.is_some_and(|c| c.name == "conformance, renamed")))?;
    }
    if c.can.contains(&GroupCan::SetInviters) {
        for who in [Inviters::Admins, Inviters::Everyone] {
            p.manage(account, &id, Change::SetInviters { who }).context("set who may invite, which the group offers")?;
            shows("who may invite", || Ok(listed(p, account, &id)?.is_some_and(|c| c.inviters == Some(who))))?;
        }
    }
    if c.disappearing.is_some_and(|d| d.can_set) {
        for after_s in [3_600, 0] {
            p.manage(account, &id, Change::SetDisappearing { after_s }).context("set how long messages stay, which the group offers")?;
            let set = || Ok(listed(p, account, &id)?.and_then(|c| c.disappearing).is_some_and(|d| d.after_s == after_s));
            shows("how long messages stay", set)?;
        }
    }
    leave(p, account, &id)
}

/// Leaves a group as it says it would be left, and nothing stays of it here.
fn leave(p: &dyn Provider, account: &str, id: &str) -> Check {
    let leaving = listed(p, account, id)?.ok_or("leave: the group is gone already")?.leaving;
    p.leave(account, id).context("leave the new group")?;
    if leaving == Leaving::Kept {
        let ended = || Ok(listed(p, account, id)?.is_some_and(|c| matches!(c.state, ConversationState::Ended(_))));
        shows("leave, which keeps the group to be read", ended)?;
        newest(p, account, id)?;
        expect_code(p.act(account, id, say(p, account, "conformance: left", None)), Code::NotPossible, "send to a group that we left")?;
        p.leave(account, id).context("delete the group that we left")?;
    }
    shows("leave", || Ok(listed(p, account, id)?.is_none()))
}

/// In a new group, gives somebody the admin role, takes it away and puts them out, as far as it is offered. They are invited, so
/// it isn't part of `sending`. `person` is an address that `invite` takes.
pub fn members_managed(p: &dyn Provider, account: &str, person: &str) -> Check {
    let id = p.create_group(account, "conformance").context("create_group")?;
    p.invite(account, &id, &[person.into()]).context("invite")?;
    let them = || p.members(account, &id).context("members").map(|all| all.into_iter().find(|m| m.address == person));
    shows("invite", || Ok(them()?.is_some()))?;
    for role in [Role::Admin, Role::Member] {
        if them()?.is_some_and(|m| m.role != role && m.can.contains(&MemberCan::SetRole)) {
            let change = Change::SetRole { address: person.into(), role };
            p.manage(account, &id, change).context("set a role, which the member offers")?;
            shows("a role", || Ok(them()?.is_some_and(|m| m.role == role)))?;
        }
    }
    if them()?.is_some_and(|m| m.can.contains(&MemberCan::Remove)) {
        p.manage(account, &id, Change::Remove { address: person.into() }).context("remove, which the member offers")?;
        shows("remove", || Ok(them()?.is_none()))?;
    }
    leave(p, account, &id)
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
