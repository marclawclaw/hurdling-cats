//! Rules every window obeys whatever the protocol. The start of the conformance suite.

use crate::{Body, Can, Window};
use std::collections::HashSet;

pub fn window(w: &Window) -> Result<(), String> {
    let mut keys = HashSet::new();
    for m in &w.messages {
        if m.key.is_empty() || !keys.insert(&m.key) {
            return Err(format!("key {:?} is empty or used twice", m.key));
        }
        if m.sender.address.is_empty() {
            return Err(format!("{}: no sender address", m.key));
        }
        if m.sent.is_some() != m.sender.me {
            return Err(format!("{}: a send state belongs on our own messages only", m.key));
        }
        if matches!(m.body, Body::Deleted) && m.can.contains(&Can::Edit) {
            return Err(format!("{}: a deleted message offers an edit", m.key));
        }
        if let Body::Unsupported(what) = &m.body {
            if what.is_empty() {
                return Err(format!("{}: unsupported without saying what", m.key));
            }
        }
    }
    if let Some(key) = w.read_to.as_ref().filter(|k| !keys.contains(k)) {
        return Err(format!("read_to {key:?} is not in the window"));
    }
    Ok(())
}
