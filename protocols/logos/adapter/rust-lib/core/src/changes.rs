//! Changes to groups that were asked for and haven't shown yet. Logos Chat takes minutes to make one, and drops it if somebody
//! else's came first.

use crate::chat;
use hurdling_cats_interface::contract::{Change, Role};
use std::time::Instant;

#[derive(Clone, Debug, PartialEq)]
pub enum What {
    Change(Change),
    Leave,
}

pub struct Pending {
    /// chat_module's id of the group.
    pub session: String,
    pub what: What,
    pub asked: Instant,
}

/// Whether the group is as the change wants it.
pub fn shows(what: &What, group: &chat::Conversation, members: &[chat::Member]) -> bool {
    let member = |address: &str| members.iter().find(|m| m.address == address);
    match what {
        What::Leave => group.out.is_some(),
        What::Change(Change::Rename { name }) => group.name.as_deref().unwrap_or_default() == name,
        What::Change(Change::SetInviters { who }) => group.inviters == Some(*who),
        What::Change(Change::SetRole { address, role }) => member(address).is_some_and(|m| m.admin == (*role == Role::Admin)),
        What::Change(Change::Remove { address }) => member(address).is_none(),
        What::Change(Change::SetDisappearing { after_s }) => group.disappear_after_s == *after_s,
    }
}

/// What to say when it never showed.
pub fn failed(what: &What, called: impl Fn(&str) -> String) -> String {
    let done = match what {
        What::Leave => return "You're still in this group: leaving it didn't work. Try again.".into(),
        What::Change(Change::Rename { name }) => format!("This group wasn't renamed to {name}"),
        What::Change(Change::SetInviters { .. }) => "Who can invite people wasn't changed".into(),
        What::Change(Change::SetRole { address, role: Role::Admin }) => format!("{} wasn't made an admin", called(address)),
        What::Change(Change::SetRole { address, .. }) => format!("{} is still an admin", called(address)),
        What::Change(Change::Remove { address }) => format!("{} wasn't removed and is still in this group", called(address)),
        What::Change(Change::SetDisappearing { .. }) => "How long messages stay wasn't changed".into(),
    };
    format!("{done}. Another change may have come first. Try again.")
}

/// Whether chat_module calls this change `change`, and it is about `address` if it is about somebody.
pub fn is(what: &What, change: &str, about: &str) -> bool {
    match what {
        What::Change(Change::Rename { .. }) => change == "metadata",
        What::Change(Change::SetInviters { .. }) => change == "invite_policy",
        What::Change(Change::SetRole { address, .. }) => change == "role" && address == about,
        _ => false,
    }
}

/// What to say when chat_module reports that it gave a change up. `who` is whom it is about.
pub fn given_up(change: &str, who: &str, why: &str) -> String {
    let done = match change {
        "metadata" => "This group wasn't renamed".into(),
        "invite_policy" => "Who can invite people wasn't changed".into(),
        "role" => format!("Whether {who} is an admin wasn't changed"),
        "invite" => format!("{who} wasn't added"),
        _ => "A change to this group wasn't made".into(),
    };
    format!("{done}: {why}.")
}
