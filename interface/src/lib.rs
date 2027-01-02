//! The common chat model. An adapter holds its protocol's timeline and answers with windows of it;
//! the hub and the UI only ever see these types.
//!
//! What a person can do is data (`Message::can`), never something the UI infers from the protocol.

pub mod check;
#[cfg(feature = "conformance")]
pub mod conformance;
pub mod contract;
pub mod hub;
#[cfg(feature = "keys")]
pub mod keys;
#[cfg(feature = "mock")]
pub mod mock;
pub mod text_ui;

use serde::{Deserialize, Serialize};

/// A slice of one conversation, oldest first. The UI asks again when told the conversation changed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Window {
    pub messages: Vec<Message>,
    pub older: Older,
    /// The newest message already read, if it is in this window.
    pub read_to: Option<String>,
}

/// What lies before the first message of a window.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Older {
    /// More can be loaded.
    More,
    /// This is where the conversation starts.
    Start,
    /// There may have been more, but this protocol no longer has it.
    Gone,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Message {
    /// Names this row for as long as the adapter runs, including while a sent message goes from
    /// queued to confirmed. Every action on the message takes it.
    pub key: String,
    pub sender: Sender,
    pub timestamp_ms: u64,
    pub body: Body,
    pub reply_to: Option<Quote>,
    pub edited: bool,
    pub reactions: Vec<Reaction>,
    /// How far a message of ours is known to have gone. `None` on other people's.
    pub sent: Option<Sent>,
    /// The thread hanging from this message, once it has replies.
    pub thread: Option<Thread>,
    /// What this account can do to this message now.
    pub can: Vec<Can>,
    /// Set if it goes by itself. The adapter then takes it out of the conversation. Came after 0.7.0.
    #[serde(default)]
    pub disappears: Option<Disappears>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Disappears {
    /// In seconds, from when it was read, or sent if it is ours.
    pub after_s: u32,
    /// `None` until that time has started.
    pub at_ms: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sender {
    /// The protocol's own address: what a name is shown beside, since people pick their names.
    pub address: String,
    /// The name they chose. `None` when they have none, never the address again.
    pub name: Option<String>,
    pub me: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum Body {
    Text {
        plain: String,
        html: Option<String>,
    },
    Media {
        /// `image`, `video`, `audio`, `file` or `sticker`.
        kind: String,
        name: String,
        /// What was written with it.
        caption: Option<String>,
        /// Set where `contract::Provider::image` answers this message's picture.
        image: Option<Size>,
        /// Set where `contract::Provider::image` answers this message's file, to be saved or played.
        #[serde(default)]
        file: Option<File>,
    },
    /// Something that happened, such as a join.
    Notice(String),
    Deleted,
    /// Encrypted, and this device cannot read it.
    Locked,
    /// Not in this model. The text says what it is, so nothing goes missing silently.
    Unsupported(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct File {
    pub bytes: u32,
    /// Set for a voice message, as its sender says. It is Opus in Ogg.
    pub duration_ms: Option<u32>,
}

/// In pixels, as the sender says. 0 where they don't.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Size {
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Quote {
    /// The row replied to, when the adapter holds it.
    pub key: Option<String>,
    pub sender: Option<String>,
    pub preview: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Reaction {
    pub emoji: String,
    pub count: u32,
    pub mine: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum Sent {
    Queued,
    /// Given to the network, which reports nothing further.
    HandedOff,
    /// The network confirmed it holds the message.
    Accepted,
    /// Someone else's client has it.
    Delivered,
    Failed {
        retry: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Thread {
    /// Its id as a conversation. See `contract`.
    pub conversation: String,
    /// Replies, without the message it hangs from.
    pub count: u32,
    pub unread: u32,
    pub activity_ms: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Can {
    Reply,
    Edit,
    Delete,
    React,
    /// Be answered in a thread, whether or not there is one yet.
    Thread,
}

impl Body {
    pub fn text(plain: impl Into<String>) -> Self {
        Body::Text { plain: plain.into(), html: None }
    }
}
