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
    };
    format!("{done}. Another change may have come first. Try again.")
}
