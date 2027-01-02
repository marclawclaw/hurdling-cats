//! `chat_provider`: what an adapter answers and the hub asks. `chat_provider.lidl` is the same thing
//! as Logos modules see it, with these types as JSON.
//!
//! Events say what to read again and carry no content, because anyone can listen to them.
//! `changed` also means the conversation's row in the list may have changed. Events sent while the
//! listener or the adapter is down are lost, so read everything again when either comes back.
//!
//! In the LIDL, an empty `before` asks for the newest messages.
//!
//! A thread is a conversation of its own that `conversations` leaves out. Its id is in the `Message::thread`
//! of the message it hangs from, and works wherever a conversation's does: `window`, `act`, `members` and
//! the `changed` event. Its window leaves out the message it hangs from, and the parent's leaves out the
//! thread's. A thread's `changed` goes with one for its parent, whose summary of it is now old.

use crate::{Message, Sender, Window};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::hash::{BuildHasher, Hasher, RandomState};
use std::time::{SystemTime, UNIX_EPOCH};

/// The contract's version. While it is 0.x, hub and adapter must agree on the first two numbers.
pub const VERSION: &str = "0.8.3";

/// The most messages one window holds. A larger `limit` is treated as this.
pub const MAX_WINDOW: u32 = 200;

pub const MAX_THREADS: usize = 50;

/// The longest `Info::icon`.
pub const MAX_ICON: usize = 16 << 10;

/// The largest file, in bytes, that `image` answers and `Send` and `SendFile` take.
pub const MAX_IMAGE: usize = 10 << 20;

/// One protocol. Implemented by adapters, by the mock, and by the hub's calls to another module.
///
/// Calls answer from what the adapter holds and do not wait for the network, `image`, `open_chat`, `create_group`,
/// `invite`, `invite_link`, `accept_invite` and `leave` excepted: give those a minute. Ids are the adapter's own and mean
/// nothing to the hub.
pub trait Provider: Send + Sync {
    fn info(&self) -> Result<Info>;
    fn accounts(&self) -> Result<Vec<Account>>;
    fn conversations(&self, account: &str) -> Result<Vec<Conversation>>;
    /// The spaces the account is in, in the order the protocol shows them. Empty where it has none.
    fn spaces(&self, account: &str) -> Result<Vec<Space>>;
    /// The conversation's messages that have threads, the latest active first, at most `MAX_THREADS`.
    fn threads(&self, account: &str, conversation: &str) -> Result<Vec<Message>>;
    fn members(&self, account: &str, conversation: &str) -> Result<Vec<Member>>;
    /// The newest `limit` messages, or the newest that come before the message `before`.
    fn window(&self, account: &str, conversation: &str, before: Option<&str>, limit: u32) -> Result<Window>;
    /// A message's file in base64, as it was sent. `NotPossible` unless the message is `Body::Media` with an `image` or a
    /// `file`, and where it is larger than `MAX_IMAGE`.
    fn image(&self, _account: &str, _conversation: &str, _key: &str) -> Result<String> {
        Err(Error::new(Code::NotPossible, "no pictures here"))
    }
    /// `Send` answers with the new message's key, which is in the next window, and `Thread` with the
    /// thread's conversation id. The rest answer `None`.
    fn act(&self, account: &str, conversation: &str, action: Action) -> Result<Option<String>>;
    /// Starts or finds the direct chat with an address, or joins the room it names. Answers its id. Where
    /// `Info::address_hint` says so, or groups are `Invites::Either`, it also takes an invitation, which is a secret: never logged
    /// or put in an error. If a member has to let us in first, the answer is the chat with them.
    fn open_chat(&self, account: &str, address: &str) -> Result<String>;
    /// Makes a private group with only us in it, and answers its id. Others come in by invitation only, and it is
    /// end-to-end encrypted where the protocol can. A blank name is `Invalid`. `NotPossible` where
    /// `Account::new_groups` is `None`.
    fn create_group(&self, account: &str, name: &str) -> Result<String>;
    /// Invites people. All addresses are checked first, so `Invalid` means that nobody was invited, and its message names
    /// the bad one. Success means that the invitations were handed over, not that anyone joined. Whoever is in or invited
    /// already is passed over, so asking again after a failure is safe. `NotPossible` unless `Conversation::invites` is
    /// `Addresses` or `Either`.
    fn invite(&self, account: &str, conversation: &str, addresses: &[String]) -> Result<()>;
    /// Makes an invitation that whoever has it can use, a new one with every call. A secret, like those `open_chat` takes.
    /// `NotPossible` unless `Conversation::invites` is `Link` or `Either`.
    fn invite_link(&self, account: &str, conversation: &str) -> Result<InviteLink>;
    /// Also how a `Joinable` conversation is joined.
    fn accept_invite(&self, account: &str, conversation: &str) -> Result<()>;
    /// Also how an invite is declined, and how what is kept of an `Ended` conversation is deleted. What it does to any other
    /// is `Conversation::leaving`.
    fn leave(&self, account: &str, conversation: &str) -> Result<()>;
    /// Changes how a group is run, which may take a minute too. `NotPossible` unless `Conversation::can`, its `disappearing` or
    /// the member's `can` offers it, `NotFound` for somebody who isn't a member, and `Invalid` for a blank name. Success means that the protocol
    /// took it: `changed` follows once it shows. Asking for what is so already succeeds.
    fn manage(&self, account: &str, conversation: &str, _change: Change) -> Result<()> {
        // `NotFound` if there is no such conversation.
        self.members(account, conversation)?;
        Err(Error::new(Code::NotPossible, "not possible here"))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Info {
    /// The contract version the adapter was built for.
    pub contract: String,
    /// The protocol's name, as a person reads it.
    pub protocol: String,
    /// The app that adds accounts and changes their settings.
    pub settings_app: String,
    /// What an address looks like, shown where one is typed: `@user:server`.
    pub address_hint: String,
    /// Whether an address is the person's public key or a hash of it, which no server or directory can give to somebody
    /// else. Only then does comparing addresses prove who it is. Came after 0.4.0, so an adapter that says nothing says no.
    #[serde(default)]
    pub address_is_key: bool,
    /// What tells the protocol's chats apart at a glance: a square PNG in base64, at most `MAX_ICON` long, that is clear at a
    /// seventh of an inch. Empty for the first letter of `protocol`. Came after 0.8.1.
    #[serde(default)]
    pub icon: String,
    /// What in `open_chat` leads to a group and not to a person: a regular expression, as JavaScript takes it, that is found in a
    /// room's address or an invitation and never in a person's address. Empty where all are groups, and `None` where none
    /// is, or the adapter doesn't say. Only for what the UI calls things: `open_chat` has the last word. Came after 0.8.2.
    #[serde(default)]
    pub group_address: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    pub id: String,
    /// Our own address, as other people would type it. Empty where the protocol has none for a person.
    pub address: String,
    pub name: Option<String>,
    pub state: AccountState,
    /// How people are invited to a group made with `create_group`. `None` where the account can't make one.
    pub new_groups: Invites,
    /// Made to be thrown away: it ends with the adapter, for good. So nothing about it may be written to disk, here or in the
    /// hub or the UI.
    pub temporary: bool,
    /// Whether `Send` takes an image. Where it doesn't, one with an image is `NotPossible`.
    pub sends_images: bool,
    /// The largest file that `SendFile` takes, in bytes. 0 where it is `NotPossible`.
    #[serde(default)]
    pub max_file: u32,
    /// Names the time for which the account remembers `Send` requests, for `Send` to be meant for it: made by `new_run` when
    /// the adapter starts or the account is opened, whenever what it remembers begins anew. Empty while nothing can be sent.
    pub run: String,
}

/// How people can be invited to a conversation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Invites {
    /// Not here, or not by us.
    None,
    /// With `invite`.
    Addresses,
    /// With `invite_link`.
    Link,
    /// With both.
    Either,
}

impl Invites {
    pub fn by_address(self) -> bool {
        matches!(self, Invites::Addresses | Invites::Either)
    }

    pub fn by_link(self) -> bool {
        matches!(self, Invites::Link | Invites::Either)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InviteLink {
    /// What `open_chat` takes. Where that is no URL, the UI makes one of it that opens this app.
    pub link: String,
    /// What giving it away means, in the protocol's own words: "It lets one person in."
    pub note: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum AccountState {
    Online,
    Connecting,
    /// Not connected, and why.
    Offline(String),
    /// The person has to do something in the settings app. The text says what.
    Attention(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Conversation {
    pub id: String,
    /// Empty when it has none. Never an address put in a name's place: the UI has its own way to show those.
    pub name: String,
    pub kind: Kind,
    /// The other person's address, in a direct chat where it is known.
    pub peer: Option<String>,
    pub state: ConversationState,
    /// Who can read this chat, in the protocol's own words: "End-to-end encrypted".
    pub security: String,
    /// New messages, without those in threads.
    pub unread: u32,
    /// How many of the new messages are for us in particular, threads included. Every one in a direct chat.
    pub mentions: u32,
    /// How many threads have new messages.
    pub unread_threads: u32,
    /// The person marked it to come back to, here or in another client of the protocol.
    pub marked_unread: bool,
    /// When something last happened. Orders the merged list.
    pub activity_ms: u64,
    /// One line of the newest message.
    pub preview: Option<String>,
    /// How we may invite people here.
    pub invites: Invites,
    // The rest came after 0.4.0: an adapter that leaves them out offers nothing new.
    /// What we may change about this group now. What we may do with each member is in `Member::can`.
    #[serde(default)]
    pub can: Vec<GroupCan>,
    /// Who may invite people. `None` where the protocol has no such rule, or one that is neither of the two.
    #[serde(default)]
    pub inviters: Option<Inviters>,
    #[serde(default)]
    pub leaving: Leaving,
    /// What was asked for with `manage` and hasn't shown yet, where that takes longer than `manage` does. It leaves this list
    /// once it shows. If it never does, it leaves it too, and a notice in the conversation says that it didn't work.
    #[serde(default)]
    pub changing: Vec<Change>,
    /// The app at the other end shows nothing but text, so `Send` takes no image here and `SendFile` is `NotPossible`,
    /// whatever the account says.
    #[serde(default)]
    pub text_only: bool,
    /// `None` where messages here can't be made to disappear. Came after 0.7.0.
    #[serde(default)]
    pub disappearing: Option<Disappearing>,
}

/// How long messages in a conversation stay.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Disappearing {
    /// In seconds, counted for everybody from when they read a message, and for one of ours from when it was sent. 0 if they
    /// stay for good. Says nothing of messages that are there already: each has its own `Message::disappears`.
    pub after_s: u32,
    /// Whether we may choose another with `Change::SetDisappearing`, also in a direct chat. Any time will do.
    pub can_set: bool,
}

/// What `leave` does to a conversation that isn't an invitation and hasn't ended.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Leaving {
    /// Nothing: it is `NotPossible`.
    None,
    /// We are out of it, and it is gone from here.
    #[default]
    Gone,
    /// We are out of it, and it stays as `Ended`, to be read until `leave` is called again.
    Kept,
    /// Only what is kept here is deleted. Nobody is told.
    Forgotten,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupCan {
    Rename,
    /// Choose between `Inviters`.
    SetInviters,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Inviters {
    Everyone,
    Admins,
}

/// Somebody in a conversation. Reads as a `Sender` too, which is what adapters answered at 0.4.0.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Member {
    /// As in `Sender`, like the next two.
    pub address: String,
    pub name: Option<String>,
    pub me: bool,
    #[serde(default)]
    pub role: Role,
    /// What we may do with them now. Nothing with ourselves: that is `leave`.
    #[serde(default)]
    pub can: Vec<MemberCan>,
}

/// Where the protocol has no roles, and where its rules fit neither, everybody is a `Member`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    #[default]
    Member,
    /// May change who is an admin, and whatever else the protocol lets admins do.
    Admin,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemberCan {
    /// Be given the role that they don't have.
    SetRole,
    /// Be put out of the group.
    Remove,
}

impl From<Sender> for Member {
    /// One without a role, with whom nothing can be done.
    fn from(s: Sender) -> Self {
        Member { address: s.address, name: s.name, me: s.me, role: Role::Member, can: Vec::new() }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// With one person.
    Direct,
    /// Among people who were each let in.
    Group,
    /// In a space, or open to anyone.
    Channel,
}

/// A named collection of channels, such as a Matrix space.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Space {
    pub id: String,
    pub name: String,
    pub sections: Vec<Section>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Section {
    /// `None` for the channels directly in the space.
    pub name: Option<String>,
    /// Ids from `conversations`, in order. One may be in several spaces.
    pub conversations: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum ConversationState {
    /// Can be read and written.
    Joined,
    /// Someone invited us. There may be nothing to read before accepting.
    Invited,
    /// In one of our spaces, and open to us, but not joined.
    Joinable,
    /// We can't write here, and why. Others may.
    ReadOnly(String),
    /// Nothing new will ever arrive, and why. `leave` deletes what is kept of it.
    Ended(String),
}

/// Something done to a conversation. The `key` is a message's.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Action {
    Send {
        /// Empty only with an image.
        text: String,
        reply_to: Option<String>,
        /// Chosen by the asker. A second `Send` to the conversation with the same id sends nothing and answers the first
        /// one's key, so asking again after no answer is safe: an adapter that has forgotten the request has another `run`.
        request: String,
        /// The `Account::run` this is meant for. In any other nothing is sent, and the answer is `Unavailable`.
        run: String,
        image: Option<NewImage>,
    },
    /// Sends a file or a recording, as `Send` does a picture. What they have in common means the same.
    SendFile {
        /// Written with it, or empty.
        text: String,
        reply_to: Option<String>,
        request: String,
        run: String,
        file: NewFile,
    },
    /// Sends again a message whose state is `Failed { retry: true }`.
    Retry {
        key: String,
    },
    Edit {
        key: String,
        text: String,
    },
    Delete {
        key: String,
    },
    /// Adds our reaction, or takes it away.
    React {
        key: String,
        emoji: String,
        on: bool,
    },
    /// Everything up to this message has been seen. Takes away `marked_unread`.
    MarkRead {
        key: String,
    },
    /// Sets `marked_unread`, for the person's other clients to see. `NotPossible` where the protocol has no
    /// such thing; the hub then remembers it itself.
    MarkUnread {
        on: bool,
    },
    /// Finds the thread on this message, or names the one its first `Send` will start. Tells nobody.
    Thread {
        key: String,
    },
}

/// What `manage` changes, for everybody in the conversation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Change {
    Rename {
        name: String,
    },
    SetInviters {
        who: Inviters,
    },
    SetRole {
        address: String,
        role: Role,
    },
    Remove {
        address: String,
    },
    /// `Disappearing::after_s`, for messages sent from now on.
    SetDisappearing {
        after_s: u32,
    },
}

/// A picture to send. The hub made it: upright, without what the file said of the place and the camera.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewImage {
    pub name: String,
    /// `image/jpeg` or `image/png`.
    pub mime: String,
    pub width: u32,
    pub height: u32,
    /// The file, in base64.
    pub data: String,
}

/// Any file to send, as it is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewFile {
    pub name: String,
    pub mime: String,
    /// Set for a voice message, which is Opus in Ogg.
    pub duration_ms: Option<u32>,
    /// The file, in base64.
    pub data: String,
}

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Error {
    pub code: Code,
    /// For a person to read.
    pub message: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Code {
    /// No such account, conversation or message.
    NotFound,
    /// Not possible here: `Message::can` or the conversation's state says so too.
    NotPossible,
    /// The request makes no sense, such as an address that isn't one.
    Invalid,
    /// The caller may not ask this.
    NotAllowed,
    /// The adapter isn't running or didn't answer. What was asked may still have happened: read again
    /// before repeating anything but a `Send` with the same `request` and `run`.
    Unavailable,
    /// The protocol tried and failed.
    Failed,
}

impl Error {
    pub fn new(code: Code, message: impl Into<String>) -> Self {
        Error { code, message: message.into() }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Error {}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Reply<T> {
    Ok(T),
    Error(Error),
}

/// An `Account::run` that was never there before.
pub fn new_run() -> String {
    // Seeded by the system.
    let mut hasher = RandomState::new().build_hasher();
    hasher.write_u128(SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos()));
    format!("{:016x}", hasher.finish())
}

impl Action {
    /// Refuses a `Send` or `SendFile` that is meant for another run. To be asked before anything else of the action can fail: only
    /// `Unavailable` leaves open whether that other run has sent it.
    pub fn meant_for(&self, here: &str) -> Result<()> {
        match self {
            Action::Send { run, .. } | Action::SendFile { run, .. } if run != here => {
                Err(Error::new(Code::Unavailable, "The protocol has restarted since."))
            }
            _ => Ok(()),
        }
    }
}

/// Writes a reply for the wire.
pub fn write<T: Serialize>(result: Result<T>) -> String {
    let reply = match result {
        Ok(v) => Reply::Ok(v),
        Err(e) => Reply::Error(e),
    };
    serde_json::to_string(&reply).expect("these types have string keys only")
}

/// Reads a reply from the wire.
pub fn read<T: DeserializeOwned>(reply: &str) -> Result<T> {
    match serde_json::from_str(reply) {
        Ok(Reply::Ok(v)) => Ok(v),
        Ok(Reply::Error(e)) => Err(e),
        Err(e) => Err(Error::new(Code::Failed, format!("unreadable reply: {e}"))),
    }
}

/// Reads an argument that is JSON, such as an `Action`.
pub fn argument<T: DeserializeOwned>(json: &str) -> Result<T> {
    serde_json::from_str(json).map_err(|e| Error::new(Code::Invalid, format!("unreadable argument: {e}")))
}

/// Whether a hub built with this crate can talk to an adapter built for `theirs`.
pub fn compatible(theirs: &str) -> bool {
    let minor = |v: &str| v.rsplit_once('.').map(|(m, _)| m.to_owned());
    minor(theirs).is_some() && minor(theirs) == minor(VERSION)
}
