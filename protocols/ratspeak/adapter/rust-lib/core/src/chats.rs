//! What we remember of the node's chats, and which messages the person hasn't read.

use crate::{
    interface::{contract::*, *},
    node::{Letter, PAGE},
};
use std::collections::HashSet;

/// The chat with one person.
#[derive(Clone, Debug, Default)]
pub struct Chat {
    /// What they call themselves.
    pub name: Option<String>,
    /// When they were added. Orders a chat without messages.
    pub since_ms: u64,
    /// Whether `letters` was read from the node since we started.
    loaded: bool,
    /// Oldest first.
    letters: Vec<Letter>,
    /// The ids of their messages that the person hasn't read. The node can only forget all at once.
    unread: HashSet<String>,
    /// There may be older messages than we have.
    cut: bool,
}

impl Chat {
    pub fn loaded(&self) -> bool {
        self.loaded
    }

    pub fn unread(&self) -> u32 {
        self.unread.len() as u32
    }

    pub fn has(&self, id: &str) -> bool {
        self.letters.iter().any(|l| l.id == id)
    }

    pub fn find(&self, key: &str) -> Option<&Letter> {
        self.at(key).map(|at| &self.letters[at])
    }

    fn at(&self, key: &str) -> Option<usize> {
        self.letters.iter().position(|l| l.key == key)
    }

    /// Takes in the node's newest messages, and whether that changed anything. The node says which are unread the first
    /// time only: after that we know better, and whatever we didn't have is unread, wherever it is put.
    pub fn take(&mut self, mut newest: Vec<Letter>) -> bool {
        let known: HashSet<&str> = self.letters.iter().map(|l| l.id.as_str()).collect();
        let new = |l: &&Letter| if self.loaded { !l.mine && !known.contains(l.id.as_str()) } else { l.new };
        let news: Vec<String> = newest.iter().filter(new).map(|l| l.id.clone()).collect();
        newest.iter_mut().for_each(|l| l.new = false);
        // The node has no more than a page for us, so what we have from before is kept, unless there is a gap.
        let mut letters = vec![];
        self.cut &= newest.len() >= PAGE;
        if newest.len() >= PAGE {
            match self.letters.iter().position(|l| l.id == newest[0].id) {
                Some(at) => letters.extend_from_slice(&self.letters[..at]),
                None => self.cut = true,
            }
        }
        letters.extend(newest);
        let changed = !self.loaded || letters != self.letters;
        self.unread.extend(news);
        self.unread.retain(|id| letters.iter().any(|l| l.id == *id));
        (self.letters, self.loaded) = (letters, true);
        changed
    }

    /// The person has read this message and those above it. `None` if there is no such message, else whether any was new.
    pub fn read_up_to(&mut self, key: &str) -> Option<bool> {
        let at = self.at(key)?;
        let before = self.unread.len();
        for letter in &self.letters[..=at] {
            self.unread.remove(&letter.id);
        }
        Some(self.unread.len() != before)
    }

    pub fn conversation(&self, id: &str, now_ms: u64) -> Conversation {
        let newest = self.letters.last();
        Conversation {
            id: id.into(),
            name: self.name.clone().unwrap_or_default(),
            kind: Kind::Direct,
            peer: Some(id.into()),
            state: ConversationState::Joined,
            security: "End-to-end encrypted".into(),
            unread: self.unread(),
            mentions: self.unread(),
            unread_threads: 0,
            marked_unread: false,
            // A clock that runs ahead must not keep a chat on top.
            activity_ms: newest.map_or(self.since_ms, |l| l.at_ms).min(now_ms),
            preview: newest.and_then(|l| preview(&l.body)),
            invites: Invites::None,
            can: vec![],
            inviters: None,
            leaving: Leaving::Forgotten,
            changing: vec![],
            text_only: false,
            disappearing: None,
        }
    }

    /// `None` if there is no message `before`.
    pub fn window(&self, them: &str, me: &Sender, before: Option<&str>, limit: u32) -> Option<Window> {
        let end = before.map_or(Some(self.letters.len()), |key| self.at(key))?;
        let start = end.saturating_sub(limit.min(MAX_WINDOW) as usize);
        let first_unread = self.letters.iter().position(|l| self.unread.contains(&l.id)).unwrap_or(self.letters.len());
        let shown = &self.letters[start..end];
        Some(Window {
            messages: shown.iter().map(|l| self.message(l, them, me)).collect(),
            older: match start {
                0 if self.cut => Older::Gone,
                0 => Older::Start,
                _ => Older::More,
            },
            read_to: first_unread.checked_sub(1).filter(|at| (start..end).contains(at)).map(|at| self.letters[at].key.clone()),
        })
    }

    pub fn them(&self, address: &str) -> Sender {
        Sender { address: address.into(), name: self.name.clone(), me: false }
    }

    fn message(&self, letter: &Letter, them: &str, me: &Sender) -> Message {
        let sender = |mine| if mine { me.clone() } else { self.them(them) };
        // What a reply says of the message it answers is unproven, so it is not shown for one we don't have.
        let quoted = |id: &String| {
            let to = self.letters.iter().find(|l| l.id == *id);
            Quote {
                key: to.map(|l| l.key.clone()),
                sender: to.and_then(|l| sender(l.mine).name),
                preview: to.and_then(|l| preview(&l.body)),
            }
        };
        let mut reactions: Vec<Reaction> = vec![];
        for (emoji, who) in &letter.reactions {
            let mine = *who == me.address;
            match reactions.iter_mut().find(|r| r.emoji == *emoji) {
                Some(r) => (r.count, r.mine) = (r.count + 1, r.mine || mine),
                None => reactions.push(Reaction { emoji: emoji.clone(), count: 1, mine }),
            }
        }
        Message {
            key: letter.key.clone(),
            sender: sender(letter.mine),
            timestamp_ms: letter.at_ms,
            body: letter.body.clone(),
            reply_to: letter.reply_to.as_ref().map(quoted),
            edited: false,
            reactions,
            sent: letter.sent.clone(),
            thread: None,
            can: can(letter),
            disappears: None,
        }
    }
}

/// A message that never left is unknown to the other side, so nothing can refer to it.
pub fn can(letter: &Letter) -> Vec<Can> {
    if matches!(letter.sent, Some(Sent::Failed { .. })) { vec![] } else { vec![Can::Reply, Can::React] }
}

pub fn preview(body: &Body) -> Option<String> {
    let text = match body {
        Body::Text { plain, .. } => plain,
        Body::Media { kind, name, .. } => return Some(format!("{kind}: {name}")),
        Body::Notice(what) | Body::Unsupported(what) => what,
        Body::Deleted | Body::Locked => return None,
    };
    Some(text.lines().next().unwrap_or_default().chars().take(160).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn letters(ids: std::ops::Range<usize>) -> Vec<Letter> {
        let letter = |n: usize| Letter {
            id: n.to_string(),
            key: n.to_string(),
            thread: String::new(),
            mine: false,
            at_ms: n as u64,
            body: Body::text(n.to_string()),
            reply_to: None,
            reactions: vec![],
            sent: None,
            new: true,
        };
        ids.map(letter).collect()
    }

    fn all(chat: &Chat) -> (Vec<String>, Older) {
        let me = Sender { address: "me".into(), name: None, me: true };
        let window = chat.window("them", &me, None, MAX_WINDOW).unwrap();
        (window.messages.into_iter().map(|m| m.key).collect(), window.older)
    }

    #[test]
    fn a_message_that_arrives_late_is_unread_even_above_what_was_read() {
        let mut chat = Chat::default();
        let [one, two, three] = <[Letter; 3]>::try_from(letters(1..4)).unwrap();
        chat.take(vec![one.clone(), three.clone()]);
        assert_eq!(chat.read_up_to("3"), Some(true));
        assert!(chat.take(vec![one, two, three]));
        assert_eq!(chat.unread(), 1);
        let me = Sender { address: "me".into(), name: None, me: true };
        assert_eq!(chat.window("them", &me, None, 9).unwrap().read_to.as_deref(), Some("1"));
    }

    #[test]
    fn keeps_what_the_node_no_longer_answers_with() {
        let mut chat = Chat::default();
        chat.take(letters(0..50));
        assert_eq!(all(&chat).1, Older::Start);
        chat.take(letters(20..120));
        assert_eq!((all(&chat).0.len(), all(&chat).1), (120, Older::Start));
        assert_eq!(chat.unread(), 120);
        // More than a page came while we were away. What is missing in between must not look like nothing.
        chat.take(letters(300..400));
        let (keys, older) = all(&chat);
        assert_eq!((keys.first().unwrap().as_str(), keys.len(), older), ("300", 100, Older::Gone));
        assert_eq!(chat.unread(), 100);
    }
}
