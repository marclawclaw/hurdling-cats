//! A UI in plain text. It stands in for the QML one: if it can show every protocol without naming
//! one, so can that.

use crate::{Body, Can, Older, Sent, Window};

pub fn render(w: &Window) -> String {
    let mut out = String::from(match w.older {
        Older::More => "[load older]\n",
        Older::Start => "[start of conversation]\n",
        Older::Gone => "[older messages are no longer available]\n",
    });
    for m in &w.messages {
        let who = m.sender.name.as_deref().unwrap_or(&m.sender.address);
        if let Some(q) = &m.reply_to {
            let from = q.sender.as_deref().unwrap_or("someone");
            out += &format!("  > {from}: {}\n", q.preview.as_deref().unwrap_or("(not loaded)"));
        }
        let body = match &m.body {
            Body::Text { plain, .. } => plain.clone(),
            Body::Media { kind, name, .. } => format!("<{kind}: {name}>"),
            Body::Notice(t) => format!("* {t}"),
            Body::Deleted => "(deleted)".into(),
            Body::Locked => "(cannot decrypt)".into(),
            Body::Unsupported(t) => format!("(unsupported: {t})"),
        };
        out += &format!("{who}: {body}");
        if m.edited {
            out += " (edited)";
        }
        for r in &m.reactions {
            out += &format!(" [{} {}{}]", r.emoji, r.count, if r.mine { "*" } else { "" });
        }
        if let Some(t) = &m.thread {
            out += &format!(" [thread: {}, {} new]", t.count, t.unread);
        }
        match &m.sent {
            Some(Sent::Queued) => out += " ...",
            Some(Sent::HandedOff) => out += " ?",
            Some(Sent::Accepted) => out += " ✓",
            Some(Sent::Delivered) => out += " ✓✓",
            Some(Sent::Failed { retry }) => out += if *retry { " ! retry" } else { " !" },
            None => {}
        }
        let can: Vec<_> = m
            .can
            .iter()
            .map(|c| match c {
                Can::Reply => "reply",
                Can::Edit => "edit",
                Can::Delete => "delete",
                Can::React => "react",
                Can::Thread => "thread",
            })
            .collect();
        if !can.is_empty() {
            out += &format!("   ({})", can.join(", "));
        }
        out.push('\n');
    }
    out
}
