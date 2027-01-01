//! What chat_module says went wrong, in words for a person.

/// What its text holds, in lower case, and what to say instead. The first that fits counts, so the particular ones come first.
/// Said after what failed and before a full stop, as in "Your 👍 wasn't sent: …."
const SAID: &[(&[&str], &str)] = &[
    // Somebody's address.
    (&["no account was found for address"], "nobody has this address"),
    (&["zero endorsed keys", "no key package", "no keypackage"], "they have no chat app that takes invites yet"),
    (&["direct conversation with yourself"], "that is your own address"),
    (&["not a valid account address"], "that isn't a Logos Chat address"),
    // A name.
    (&["display name needs at least one visible"], "a name needs at least one visible character"),
    (&["display name cannot hold"], "a name can't hold line breaks or invisible marks that turn text around"),
    (&["display name is limited"], "this name is too long. Without accents and emojis there is room for 64 letters"),
    // A chat or a message that is not there, or not any more.
    (&["no such account"], "this identity isn't running. Start it again in Logos Chat Settings"),
    (&["conversation not found", "convo with id"], "this chat isn't there any more"),
    (&["kept for its history only"], "only the history of this chat is left"),
    (&["no such message", "no message sent here"], "this message isn't there any more"),
    (&["still being sent"], "it is still being sent"),
    (&["several messages with the same text"], "you sent the same text more than once, and these can't be told apart"),
    (&["can't be sent again as it was"], "the others could no longer read it, as too much was written since or the group changed"),
    // A group.
    (&["needs to be repaired first"], "this group is catching up. Try again in a few minutes"),
    (&["group needs another admin first"], "this group needs another admin first"),
    (&["whose app doesn't support roles"], "only an admin can invite somebody who uses another chat app"),
    // Hiding where one writes from.
    (&["too large to send with anonymity"], "it is too long to send while you hide where you write from"),
    (&["anonymity is required", "anonymity required"], "where you write from can't be hidden right now, so nothing is sent"),
    // What is around it.
    (&["on another network", "for another network", "on the private network"], "Logos Chat is still on another network. Restart Basecamp"),
    (
        &["read account log", "publishing the account's log", "error sending request", "http: ", "server returned status"],
        "the directory of contacts can't be reached. Check your internet connection and try again",
    ),
    (&["persistence path"], "Basecamp gave it no folder to keep its files in"),
    (
        &["chat.db", "identity.db", "database", "storage error", "cannot create", "erasing the account's files"],
        "its files on this computer can't be read or written. Check that the disk isn't full",
    ),
    (&["module not initialised"], "Logos Chat is stopped. Start it again in Logos Chat Settings"),
    (
        &["subscribe(", "delivery_module", "delivery: "],
        "the network part of Logos Chat didn't take it. Try again, and restart Basecamp if that doesn't help",
    ),
    (
        &["poisoned", "panicked", "mls ", "mls:", "tlscodec", "codec error"],
        "something went wrong inside Logos Chat. Restart Basecamp and try again",
    ),
];

/// Its text in plain words where we have them, and as it is otherwise.
pub fn plain(text: &str) -> String {
    let lower = text.to_lowercase();
    let said = SAID.iter().find(|(parts, _)| parts.iter().any(|p| lower.contains(p)));
    said.map_or_else(|| text.trim().trim_end_matches('.').into(), |(_, said)| (*said).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As chat_module and the chat library under it write them.
    #[test]
    fn a_person_reads_plain_words() {
        for (text, said) in [
            ("participant resolution failed: No account was found for address 12ab", "nobody has this address"),
            (
                "participant resolution failed: http: error sending request for url (https://x)",
                "the directory of contacts can't be reached",
            ),
            ("the message cannot be sent again: message 9f can't be sent again as it was", "the others could no longer read it"),
            ("the message cannot be sent again: it is still being sent", "it is still being sent"),
            ("a display name is limited to 64 bytes of UTF-8, and this one is 70", "this name is too long"),
            ("the message is too large to send with anonymity required: it has 20000 bytes, the limit is 16384", "it is too long"),
            (
                "anonymity is required, but the delivery node's anonymity is unknown, so nothing is sent",
                "where you write from can't be hidden",
            ),
            ("the account did not start: read account from chat.db failed: disk I/O error", "its files on this computer"),
            ("the account did not start: read account log failed: server returned status 502: bad", "the directory of contacts"),
            ("mls error: GroupStateError(UseAfterEviction)", "something went wrong inside Logos Chat"),
        ] {
            assert!(plain(text).starts_with(said), "{text}: {}", plain(text));
        }
    }

    #[test]
    fn what_is_plain_already_stays() {
        for text in ["you left this group", "another change to this group is under way; try again in about two minutes"] {
            assert_eq!(plain(&format!("{text}.")), text);
        }
    }
}
