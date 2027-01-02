//! What the hub answers its UI. Replies are written like the adapters': `contract::write`.
//!
//! Methods of `hurdling_cats_module`, all answering JSON:
//! - `adapters()`: `Vec<Adapter>`
//! - `inspect_adapter(module)`: `contract::Info`, for the confirmation; connects nothing
//! - `connect_adapter(module)`, `disconnect_adapter(module)`: `null`
//! - `conversations()`: `Vec<Listed>`, pinned first, then newest first
//! - `spaces()`: `Vec<ListedSpace>`, by adapter and account, each in its protocol's order
//! - `members(place)`, `window(place, before, limit)`, `act(place, action)`, `invite_link(place)`,
//!   `accept_invite(place)`, `leave(place)`: as in the contract, with a `Place` as JSON for the account and conversation. `MarkUnread`
//!   always works: what the protocol can't keep, the hub does
//! - `open_chat(module, account, address)`, `create_group(module, account, name)`: `Place`
//! - `manage(place, change)`: as in the contract, with a `Change` as JSON
//! - `invite(place, addresses)`: as in the contract, with a JSON list of at least one address
//! - `threads(place)`: as in the contract
//! - `image(place, key)`: the message's picture as a data URL, in a format and size that Basecamp shows
//! - `open_image(path)`: `contract::NewImage`, made from a file that the person picked, for the `image` of a `Send`
//! - `open_file(path, most)`: `contract::NewFile`, for a `SendFile`, if the file has no more than `most` bytes
//! - `save_file(place, key, path)`: `null`. Writes a message's `file` there, over what is there
//! - `record(most)`: `null`. Starts to record from the microphone what fits in `most` bytes. Stops by itself when `sound` isn't
//!   asked for a few seconds. `recorded(most)`: `contract::NewFile`, the end of it. `discard_recording()`: `null`
//! - `play(place, key)`, `play_file(data)`: `null`. Starts to play a recording, in place of what plays: a message's, or one in
//!   base64. `stop_playing()`: `null`
//! - `sound()`: `Sound`, what the microphone and the speakers do now
//! - `set_mark(place, mark)`: `null`. In a direct chat it marks the person: every chat with them on that
//!   account has the same mark, and the name is also in `people`
//! - `set_space_mark(module, account, space, mark)`: `null`
//! - `people()`: `Vec<Person>`, the ones given a name or verified
//! - `name_person(module, address, name)`: `null`. An empty name takes it away
//! - `verify_person(module, address, on)`: `null`. `on` says that the person using the app compared the address with its
//!   owner, and is `NotPossible` unless the adapter's `Info::address_is_key`
//! - `ui_state()`, `set_ui_state(state)`: a string the UI keeps here, at most `MAX_UI_STATE` bytes. Not
//!   encrypted, so nothing people wrote belongs in it
//! - `kept()`: `Kept`. `set_kept(text)`: `null`. What the UI keeps of what was written but not sent, at most `MAX_KEPT`
//!   bytes, encrypted. One `set_kept` at a time. `Unavailable` while the system keyring hasn't answered, and `Failed`,
//!   with a reason for the person, if nothing can be kept
//! - `notify(place, title, text)`: `null`. Shows a notification of the desktop for a chat, in place of an earlier one for
//!   it. What may be in it is the UI's to decide. `NotPossible`, with a reason for the person, if the desktop shows none
//! - `withdraw(place)`: `null`. Takes the chat's notification away
//! - `set_count(count)`: `null`. The number on Basecamp's icon, where the desktop shows one; 0 is none
//! - `clear_notifications()`: `null`. Takes all away, and the number
//!
//! Events: `adapters_changed()`, `conversations_changed()` (spaces, marks and people too), `changed(place)`,
//! `notification_clicked(place)`: Basecamp's window is being brought to the front, and the chat is for the UI to open.

use crate::contract::{Account, Conversation, Info, Space};
use serde::{Deserialize, Serialize};

/// Names one conversation among all adapters.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Place {
    /// The adapter's module name.
    pub module: String,
    pub account: String,
    pub conversation: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Adapter {
    pub module: String,
    /// As last heard, so a stopped adapter still has a name and a settings app to launch.
    pub info: Info,
    pub state: AdapterState,
    /// Empty unless running.
    pub accounts: Vec<Account>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AdapterState {
    Running,
    NotRunning,
    /// Speaks another version of the contract.
    Incompatible,
}

/// One row of the merged list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Listed {
    pub place: Place,
    pub protocol: String,
    pub conversation: Conversation,
    pub mark: Mark,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListedSpace {
    pub module: String,
    pub account: String,
    pub protocol: String,
    pub space: Space,
    pub mark: Mark,
}

/// What the person using the app, who alone sees it, said of someone.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Person {
    pub module: String,
    pub address: String,
    /// Empty for someone who is only verified.
    pub name: String,
    /// They compared this address with the person themselves.
    pub verified: bool,
}

pub const MAX_UI_STATE: usize = 64 << 10;
pub const MAX_KEPT: usize = 1 << 20;

/// No `Debug`, so that the text can't get into a log.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kept {
    /// What was last given to `set_kept`, or empty.
    pub text: String,
    pub key_in: KeyIn,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sound {
    pub recording: Option<Recording>,
    pub playing: Option<Playing>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recording {
    pub ms: u32,
    /// How long it can get.
    pub most_ms: u32,
    /// How loud it is now, from 0 to 100.
    pub level: u8,
    /// Nothing more is recorded: it has reached its length.
    pub full: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Playing {
    pub ms: u32,
    pub of_ms: u32,
}

/// Where the key is that `Kept`, or an adapter's files, are encrypted with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyIn {
    Keyring,
    /// Beside what it encrypts, readable by this user: it protects little.
    File,
}

/// What the person set on a conversation, another person or a space, kept by the hub and told to nobody.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mark {
    pub pinned: bool,
    pub muted: bool,
    /// Shown in place of the conversation's own name.
    pub name: Option<String>,
}
