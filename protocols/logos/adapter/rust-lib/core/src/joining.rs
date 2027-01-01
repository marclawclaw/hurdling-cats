//! Links that let somebody into a group. Logos Chat has none: only a member can add people, by address. So a link has the address
//! of whoever made it and a code, the app of who opens it sends them that code, and theirs adds the first who does.

use serde::{Deserialize, Serialize};
use sha3::{Digest, Keccak256};
use std::io::Read;

/// The content type of a message that asks to be let in. Its payload is the code.
pub const TYPE: &str = "application/x-hurdling-cats-join";
pub const LASTS_MS: u64 = 7 * 24 * 3600 * 1000;
pub const NOTE: &str = "It lets one person in: whoever uses it first, within 7 days. That happens while your app is running. \
                        Whoever sees the link can read your address and the group's name in it.";
pub const ASKED: &str = "You asked to join their group. Their app lets you in when it is running, and that takes about two minutes. \
                         A link works once, within 7 days.";
pub const UNSENT: &str = "Your request to join their group wasn't sent. Open the link again.";
/// Of a link that we don't know, for somebody with several computers: only the one that made a link knows it.
pub const UNKNOWN_HERE: &str =
    "They asked to join a group with a link. If you made it on another computer of yours, that one lets them in. \
                                Otherwise it doesn't work, or no longer.";

/// 16 random bytes in hex, which whoever has them can use.
#[derive(Clone, PartialEq)]
pub struct Code(String);

impl Code {
    pub fn new() -> std::io::Result<Code> {
        let mut bytes = [0; 16];
        std::fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
        Ok(Code(hex(&bytes)))
    }

    pub fn read(text: &[u8]) -> Option<Code> {
        let hex = |b: &u8| matches!(b, b'0'..=b'9' | b'a'..=b'f');
        (text.len() == 32 && text.iter().all(hex)).then(|| Code(String::from_utf8_lossy(text).into()))
    }

    pub fn payload(&self) -> &[u8] {
        self.0.as_bytes()
    }

    /// Names it where the code itself isn't to be seen: on disk, and in the keys of messages.
    pub fn name(&self) -> String {
        hex(&Keccak256::digest(self.payload()))
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// What a link says: whom to ask, and the code.
pub fn link(inviter: &str, code: &Code) -> String {
    format!("{inviter}/{}", code.0)
}

/// The address is still to be checked.
pub fn read(link: &str) -> Option<(&str, Code)> {
    let (inviter, code) = link.trim().split_once('/')?;
    Some((inviter, Code::read(code.as_bytes())?))
}

/// A link that we made, kept by the name of its code.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Invitation {
    pub account: String,
    /// chat_module's id of the group.
    pub group: String,
    pub made_ms: u64,
    /// Who used it first. Nobody else is let in, and it is kept to know them by.
    pub used_by: Option<String>,
    /// They were added, so if they are missing later, they left or were removed.
    pub done: bool,
}

impl Invitation {
    pub fn works(&self, now_ms: u64) -> bool {
        self.used_by.is_some() || now_ms < self.made_ms.saturating_add(LASTS_MS)
    }
}

/// What the group's side says of somebody who asked. `group` is its name, and `open` whether we can still invite people there.
pub fn said(who: &str, invitation: Option<&Invitation>, group: &str, open: bool) -> String {
    let group = if group.is_empty() { "your group" } else { group };
    match invitation {
        None => "They asked to join a group with a link that doesn't work, or no longer.".into(),
        Some(i) if i.used_by.as_deref().is_some_and(|by| by != who) => {
            format!("They asked to join {group} with a link that somebody else has used. You can invite them by address.")
        }
        Some(i) if i.done => format!("They used your link to {group}, and your app let them in."),
        Some(_) if !open => format!("They used your link to {group}, but you can't invite people there any more."),
        Some(_) => format!("They used your link to {group}. Your app is letting them in."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_ends_unless_it_was_used() {
        let mut i = Invitation { account: "a".into(), group: "g".into(), made_ms: 1000, used_by: None, done: false };
        assert!(i.works(1000 + LASTS_MS - 1) && !i.works(1000 + LASTS_MS));
        i.used_by = Some("b".into());
        assert!(i.works(u64::MAX));
    }

    #[test]
    fn a_link_reads_back_and_no_two_are_the_same() {
        let (one, two) = (Code::new().unwrap(), Code::new().unwrap());
        assert!(one != two && one.name() != two.name());
        assert!(read(&link("them", &one)).is_some_and(|(to, code)| to == "them" && code == one));
        assert!(read("them").is_none() && read("them/").is_none() && read(&"x/é".repeat(20)).is_none());
    }
}
