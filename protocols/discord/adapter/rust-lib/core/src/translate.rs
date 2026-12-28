//! What Discord's messages say, in the common model.

use crate::wire::{Attachment, Embed, Id, Message};
use hurdling_cats_interface::Body;

/// Finds the names behind the ids in a text.
pub trait Names {
    fn user(&self, id: Id) -> Option<String>;
    fn channel(&self, id: Id) -> Option<String>;
    fn role(&self, id: Id) -> Option<String>;
}

/// The text with `<@1>` and its like replaced by what a person would see.
pub fn plain(text: &str, names: &dyn Names) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let named = rest.find('>').and_then(|end| Some((mention(&rest[1..end], names)?, end + 1)));
        match named {
            Some((name, end)) => {
                out.push_str(&name);
                rest = &rest[end..];
            }
            None => {
                out.push('<');
                rest = &rest[1..];
            }
        }
    }
    out + rest
}

fn mention(inside: &str, names: &dyn Names) -> Option<String> {
    if let Some(role) = inside.strip_prefix("@&") {
        return Some(format!("@{}", names.role(Id::parse(role)?).unwrap_or("unknown role".into())));
    }
    if let Some(user) = inside.strip_prefix('@') {
        let id = Id::parse(user.trim_start_matches('!'))?;
        return Some(format!("@{}", names.user(id).unwrap_or("unknown user".into())));
    }
    if let Some(channel) = inside.strip_prefix('#') {
        return Some(format!("#{}", names.channel(Id::parse(channel)?).unwrap_or("unknown channel".into())));
    }
    // <:name:id>, <a:name:id> and </command:id>
    let (name, id) = inside.rsplit_once(':')?;
    Id::parse(id)?;
    match name.strip_prefix('/') {
        Some(command) => Some(format!("/{command}")),
        None => {
            let name = name.strip_prefix("a:").or(name.strip_prefix(':'))?;
            Some(format!(":{name}:"))
        }
    }
}

pub fn body(m: &Message, names: &dyn Names) -> Body {
    if m.deleted {
        return Body::Deleted;
    }
    let who = names.user(m.author.id).unwrap_or_else(|| m.author.handle());
    let whom = m.mentions.first().map_or("someone".into(), |u| names.user(u.id).unwrap_or_else(|| u.handle()));
    let text = plain(&m.content, names);
    let notice = match m.kind {
        // Written by someone, by a command, or as a reply.
        0 | 19 | 20 | 23 => return written(m, text, names),
        1 => format!("{who} added {whom}"),
        2 => format!("{who} removed {whom}"),
        3 => format!("{who} started a call"),
        4 => format!("{who} changed the name to {text}"),
        5 => format!("{who} changed the picture"),
        6 => format!("{who} pinned a message"),
        7 => format!("{who} joined the server"),
        8..=11 => format!("{who} boosted the server"),
        12 => format!("{who} added {text} to this channel"),
        18 => format!("{who} started a thread: {text}"),
        24 => return Body::Unsupported("an AutoMod alert".into()),
        46 => return Body::Unsupported("the result of a poll".into()),
        n => return Body::Unsupported(format!("a Discord system message of type {n}")),
    };
    Body::Notice(notice)
}

fn written(m: &Message, text: String, names: &dyn Names) -> Body {
    if let ([file], "", true) = (&m.attachments[..], text.as_str(), only_files(m)) {
        let kind = file.content_type.clone().unwrap_or("application/octet-stream".into());
        return Body::Media { kind, name: file.filename.clone(), media: file.id.to_string() };
    }
    let mut extra: Vec<String> = Vec::new();
    for f in &m.message_snapshots {
        let mut said = vec![plain(&f.message.content, names)];
        said.extend(f.message.attachments.iter().map(attached));
        said.extend(f.message.embeds.iter().map(|e| embedded(e, names)));
        said.retain(|s| !s.is_empty());
        extra.push(format!("a forwarded message: {}", said.join("\n")));
    }
    extra.extend(m.attachments.iter().map(attached));
    // Previews of links in the text repeat what is there.
    extra.extend(m.embeds.iter().filter(|e| text.is_empty() || e.kind.as_deref() == Some("rich")).map(|e| embedded(e, names)));
    extra.extend(m.sticker_items.iter().map(|s| format!("a sticker: {}", s.name)));
    extra.extend(m.poll.iter().map(|p| format!("a poll: {}", p.question.text.as_deref().unwrap_or("?"))));
    if !m.components.is_empty() {
        extra.push("buttons or other parts that only Discord shows".into());
    }
    match (text.is_empty(), extra.is_empty()) {
        (false, true) => Body::text(text),
        (false, false) => Body::text(extra.into_iter().fold(text, |all, e| format!("{all}\n[{e}]"))),
        (true, false) => Body::Unsupported(extra.join("\n")),
        (true, true) => Body::Unsupported("a message without text".into()),
    }
}

fn only_files(m: &Message) -> bool {
    m.embeds.is_empty() && m.sticker_items.is_empty() && m.components.is_empty() && m.message_snapshots.is_empty() && m.poll.is_none()
}

fn attached(a: &Attachment) -> String {
    format!("a file: {}", a.filename)
}

fn embedded(e: &Embed, names: &dyn Names) -> String {
    let fields = e.fields.iter().map(|f| format!("{}: {}", f.name, f.value));
    let said: Vec<String> = e.title.iter().chain(&e.description).cloned().chain(fields).map(|t| plain(&t, names)).collect();
    if said.is_empty() { "an embed".into() } else { format!("an embed: {}", said.join("\n")) }
}

/// One line of it, for lists and quotes.
pub fn preview(body: &Body) -> String {
    let text = match body {
        Body::Text { plain, .. } => plain,
        Body::Media { name, .. } => name,
        Body::Notice(text) | Body::Unsupported(text) => text,
        Body::Deleted => "Deleted message",
        Body::Locked => "Encrypted message",
    };
    first_line(text, 160)
}

pub fn first_line(text: &str, most: usize) -> String {
    text.trim().lines().next().unwrap_or_default().chars().take(most).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    struct Some3;
    impl Names for Some3 {
        fn user(&self, id: Id) -> Option<String> {
            (id == Id(1)).then(|| "Ann".into())
        }
        fn channel(&self, id: Id) -> Option<String> {
            (id == Id(2)).then(|| "general".into())
        }
        fn role(&self, id: Id) -> Option<String> {
            (id == Id(3)).then(|| "mods".into())
        }
    }

    fn of(kind: u8, more: Value) -> Body {
        let mut m = json!({ "id": "9", "channel_id": "2", "author": { "id": "1", "username": "ann" }, "type": kind });
        m.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        body(&serde_json::from_value(m).unwrap(), &Some3)
    }

    #[test]
    fn mentions_read_as_names() {
        let text = "<@1> <@!1> in <#2>, <@&3>: a < b <:cat:55> <a:dog:56> </ping:57> <@99> <@x> é<";
        assert_eq!(plain(text, &Some3), "@Ann @Ann in #general, @mods: a < b :cat: :dog: /ping @unknown user <@x> é<");
    }

    #[test]
    fn nothing_is_dropped_silently() {
        let file = |name: &str| json!({ "id": "5", "filename": name, "content_type": "image/png" });
        assert_eq!(
            of(0, json!({ "content": "", "attachments": [file("a.png")] })),
            Body::Media { kind: "image/png".into(), name: "a.png".into(), media: "5".into() }
        );
        assert_eq!(
            of(0, json!({ "content": "look", "attachments": [file("a.png"), file("b.png")] })),
            Body::text("look\n[a file: a.png]\n[a file: b.png]")
        );
        assert_eq!(of(0, json!({ "sticker_items": [{ "name": "Wave" }] })), Body::Unsupported("a sticker: Wave".into()));
        assert_eq!(
            of(0, json!({ "embeds": [{ "type": "rich", "title": "Build", "description": "failed for <@1>" }] })),
            Body::Unsupported("an embed: Build\nfailed for @Ann".into())
        );
        assert_eq!(of(0, json!({ "content": "https://x.org", "embeds": [{ "type": "link", "title": "X" }] })), Body::text("https://x.org"));
        assert_eq!(of(0, json!({ "poll": { "question": { "text": "Tea?" } } })), Body::Unsupported("a poll: Tea?".into()));
        assert_eq!(
            of(0, json!({ "message_snapshots": [{ "message": { "content": "hi" } }] })),
            Body::Unsupported("a forwarded message: hi".into())
        );
        assert_eq!(of(7, json!({})), Body::Notice("Ann joined the server".into()));
        assert_eq!(of(200, json!({})), Body::Unsupported("a Discord system message of type 200".into()));
        assert_eq!(of(0, json!({})), Body::Unsupported("a message without text".into()));
    }
}
