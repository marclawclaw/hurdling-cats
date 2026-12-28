//! What the hub answers its UI. Replies are written like the adapters': `contract::write`.
//!
//! Methods of `hurdling_cats_module`, all answering JSON:
//! - `adapters()`: `Vec<Adapter>`
//! - `inspect_adapter(module)`: `contract::Info`, for the confirmation; connects nothing
//! - `connect_adapter(module)`, `disconnect_adapter(module)`: `null`
//! - `conversations()`: `Vec<Listed>`, pinned first, then newest first
//! - `spaces()`: `Vec<ListedSpace>`, by adapter and account, each in its protocol's order
//! - `members(place)`, `window(place, before, limit)`, `act(place, action)`, `accept_invite(place)`,
//!   `leave(place)`: as in the contract, with a `Place` as JSON for the account and conversation. `MarkUnread`
//!   always works: what the protocol can't keep, the hub does
//! - `open_chat(module, account, address)`: `Place`
//! - `set_mark(place, mark)`: `null`
//!
//! Events: `adapters_changed()`, `conversations_changed()` (spaces too), `changed(place)`.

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
}

/// What the person set on a conversation, kept by the hub and told to nobody.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mark {
    pub pinned: bool,
    pub muted: bool,
    /// Shown in place of the conversation's own name.
    pub name: Option<String>,
}
