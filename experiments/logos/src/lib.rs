//! chat_module 0.4.1's messages to the common model.

use hurdling_cats_interface as hc;
use std::collections::HashMap;

/// `Message` as chat_module.lidl 0.4.1 declares it, copied by hand: the real one is generated.
#[derive(Clone)]
pub struct Message {
    pub from_self: bool,
    pub content: String,
    pub timestamp_ms: i64,
    pub sender: Option<String>,
    pub message_id: Option<String>,
    pub delivered: bool,
}

/// `held` is `Conversation.message_count`, which also counts messages get_messages leaves out.
pub fn window(messages: &[Message], held: usize, my_address: &str) -> hc::Window {
    // A received message comes without an id. Its sender, time and text name it, with a count to
    // tell apart two that agree on all three.
    let mut seen: HashMap<(String, i64, String), u32> = HashMap::new();
    let messages: Vec<_> = messages
        .iter()
        .map(|m| {
            let address = if m.from_self { my_address.to_string() } else { m.sender.clone().unwrap_or_else(|| "unknown".into()) };
            let nth = seen.entry((address.clone(), m.timestamp_ms, m.content.clone())).or_default();
            *nth += 1;
            let key = m.message_id.clone().unwrap_or_else(|| format!("{address}/{}/{nth}/{}", m.timestamp_ms, m.content));
            hc::Message {
                key,
                sender: hc::Sender { address, name: None, me: m.from_self },
                timestamp_ms: m.timestamp_ms as u64,
                body: hc::Body::text(&m.content),
                reply_to: None,
                edited: false,
                reactions: vec![],
                sent: m.from_self.then_some(if m.delivered { hc::Sent::Delivered } else { hc::Sent::HandedOff }),
                thread: None,
                can: vec![],
                disappears: None,
            }
        })
        .collect();
    let older = if held > messages.len() { hc::Older::Gone } else { hc::Older::Start };
    hc::Window { messages, older, read_to: None }
}
