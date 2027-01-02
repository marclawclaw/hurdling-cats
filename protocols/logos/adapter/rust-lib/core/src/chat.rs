//! What the adapter asks of chat_module, as the .lidl of our fork, phi_chat_module, declares it.

use crate::community::Invitation;
use hurdling_cats_interface::contract::{Change, Inviters};
use hurdling_cats_interface::Disappears;

/// Why a call to chat_module failed.
#[derive(Clone, Debug)]
pub enum Fail {
    /// It answered no, and why.
    Refused(String),
    /// Nothing was sent, and nothing will be in this conversation: an installation that its account
    /// revoked is still in it, and could read along.
    Revoked,
    /// No answer: what was asked may or may not have happened.
    Unreachable,
}

pub type Result<T> = std::result::Result<T, Fail>;

#[derive(Clone, Debug, Default)]
pub struct Status {
    /// "initialising", "online", "offline", "error" or "stopped".
    pub delivery_state: String,
    pub detail: String,
    /// What the network node does with what we send: "off", "preferred", "required", or "unknown". Only "required" means that
    /// nothing goes out but through the mix network.
    pub anonymity: String,
    /// The id of the private network it runs on, empty on one of Logos'.
    pub private_network: String,
    /// Where the key is that encrypts chats on this computer: "keyring", "file", or empty while that isn't known.
    pub key_in: String,
}

/// Where chats take place. Each has identities and chats of its own.
#[derive(Clone)]
pub enum Network {
    /// One of Logos' own, by its name.
    Logos(String),
    Private(Invitation),
}

/// One of the identities here.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Account {
    pub address: String,
    pub name: Option<String>,
    /// The one that is always there.
    pub primary: bool,
    /// Ends with chat_module, for good.
    pub temporary: bool,
    /// Another computer took this one off the identity: what is here can be read, and nothing sent.
    pub removed: bool,
    /// Why it isn't running.
    pub error: Option<String>,
}

/// A computer that runs one of the identities here.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Device {
    pub id: String,
    /// This computer.
    pub own: bool,
}

/// How we got out of a group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Out {
    Left,
    Removed,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Conversation {
    /// Different for two identities here in the same group.
    pub id: String,
    /// The address of the identity here that is in it.
    pub account: String,
    pub nickname: Option<String>,
    pub message_count: u64,
    pub last_activity_ms: u64,
    pub group: bool,
    pub peer: Option<String>,
    pub name: Option<String>,
    pub history_only: bool,
    /// The other side's app may show anything but plain text as garbled characters.
    pub text_only: bool,
    /// Whether we are one of the group's admins.
    pub admin: bool,
    /// Who may invite people to the group.
    pub inviters: Option<Inviters>,
    /// Set once we are no longer in the group.
    pub out: Option<Out>,
    /// For messages sent from now on, in seconds. 0 if they stay for good.
    pub disappear_after_s: u32,
}

/// How far a message of ours went.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Progress {
    Sending,
    /// The network has it, and says no more.
    #[default]
    Sent,
    Delivered,
    Failed,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Reaction {
    pub emoji: String,
    pub from_self: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Message {
    /// Grows with each that chat_module records for an identity, and is not that of a `Typed`.
    pub seq: i64,
    pub from_self: bool,
    pub content: String,
    pub timestamp_ms: u64,
    pub sender: Option<String>,
    /// The same for everybody in the conversation.
    pub message_id: Option<String>,
    pub progress: Progress,
    /// The `message_id` that it answers.
    pub reply_to: Option<String>,
    pub reactions: Vec<Reaction>,
    pub edited: bool,
    /// Its author deleted it, so nothing else is left of it. If that is us, `progress` is that of the deletion, as it is that
    /// of our edit for an edited one.
    pub deleted: bool,
    pub disappears: Option<Disappears>,
}

/// A message that isn't text. chat_module keeps them apart from `Message`s and from a conversation's counts.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Typed {
    /// Grows with each that chat_module records for an identity.
    pub seq: i64,
    pub from_self: bool,
    pub content_type: String,
    pub payload_base64: String,
    pub timestamp_ms: u64,
    pub sender: Option<String>,
    pub message_id: Option<String>,
    pub progress: Progress,
    pub reply_to: Option<String>,
    pub reactions: Vec<Reaction>,
    pub deleted: bool,
    pub disappears: Option<Disappears>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Member {
    pub address: String,
    pub pending: bool,
    pub admin: bool,
}

/// Every call blocks until chat_module answers or a time limit passes.
pub trait Chat: Send + Sync + 'static {
    /// `hide` sends through the mix network or not at all. The network node keeps what it was made with.
    fn init(&self, network: &Network, hide: bool) -> Result<()>;
    fn status(&self) -> Result<Status>;
    /// The primary one first. Empty before `init`.
    fn accounts(&self) -> Result<Vec<Account>>;
    fn create_account(&self, name: &str, temporary: bool) -> Result<()>;
    fn remove_account(&self, address: &str) -> Result<()>;
    /// The computers that run this account, this one too. Answered from memory.
    fn devices(&self, account: &str) -> Result<Vec<Device>>;
    fn remove_device(&self, account: &str, device: &str) -> Result<()>;
    /// Undoes what `Account::removed` says.
    fn rejoin(&self, account: &str) -> Result<()>;
    /// Writes the account and its chats to a new file, encrypted under the passphrase.
    fn save_backup(&self, account: &str, path: &str, passphrase: &str) -> Result<()>;
    /// Runs the account in a backup here too: in place of the primary one if that was never used.
    fn restore_backup(&self, path: &str, passphrase: &str) -> Result<()>;
    /// Empty when the account has set none, or it isn't known yet.
    fn display_name(&self, address: &str) -> Result<String>;
    /// Public, and can be replaced but not removed.
    fn set_display_name(&self, account: &str, name: &str) -> Result<()>;
    fn conversations(&self) -> Result<Vec<Conversation>>;
    fn messages(&self, conversation: &str) -> Result<Vec<Message>>;
    fn members(&self, conversation: &str) -> Result<Vec<Member>>;
    fn create_direct(&self, account: &str, address: &str) -> Result<String>;
    fn create_group(&self, account: &str, name: &str) -> Result<String>;
    fn add_members(&self, conversation: &str, addresses: &[String]) -> Result<()>;
    /// `reply_to` is the id of the message that it answers.
    fn send(&self, conversation: &str, text: &str, reply_to: Option<&str>) -> Result<()>;
    fn send_typed(&self, conversation: &str, content_type: &str, payload_base64: &str, reply_to: Option<&str>) -> Result<()>;
    /// Some of those after `after`, oldest first. None if there are no more.
    fn typed(&self, conversation: &str, after: i64) -> Result<Vec<Typed>>;
    fn edit(&self, conversation: &str, message: &str, text: &str) -> Result<()>;
    /// Deletes messages of ours for everybody. The first stays, as deleted, and the others are gone.
    fn delete_messages(&self, conversation: &str, messages: &[String]) -> Result<()>;
    /// The person has read these, so the time of those that disappear begins.
    fn mark_read(&self, conversation: &str, messages: &[String]) -> Result<()>;
    /// Sends a message that failed once more, under the id it has.
    fn resend(&self, conversation: &str, message: &str) -> Result<()>;
    fn react(&self, conversation: &str, message: &str, emoji: &str, on: bool) -> Result<()>;
    /// Success means that the change is on its way. It can still lose to another.
    fn manage(&self, conversation: &str, change: &Change) -> Result<()>;
    /// As `manage`, for getting ourselves out.
    fn leave(&self, conversation: &str) -> Result<()>;
    fn delete(&self, conversation: &str) -> Result<()>;
}
