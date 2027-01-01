//! River's room state to the common model.

use hurdling_cats_interface::*;
use river_core::room_state::content::DecodedContent;
use river_core::room_state::member::MemberId;
use river_core::room_state::message::MessagesV1;
use std::collections::HashMap;

/// `cap` is the room's `max_recent_messages`: at the cap, older messages have been pruned for good.
pub fn window(room: &MessagesV1, me: MemberId, names: &HashMap<MemberId, String>, cap: usize) -> Window {
    let messages = room
        .messages
        .iter()
        .filter(|m| !m.message.content.is_action())
        .map(|m| {
            let id = m.id();
            let author = m.message.author;
            let mine = author == me;
            let deleted = room.is_deleted(&id);
            let content = m.message.content.decode_content();
            let body = match &content {
                _ if deleted => Body::Deleted,
                None => Body::Locked,
                Some(DecodedContent::Text(_) | DecodedContent::Reply(_)) => Body::text(room.effective_text(m).unwrap_or_default()),
                Some(c @ DecodedContent::Event(_)) => Body::Notice(c.to_display_string()),
                Some(c) => Body::Unsupported(c.to_display_string()),
            };
            let reply_to = match content {
                Some(DecodedContent::Reply(r)) if !deleted => Some(Quote {
                    key: room.messages.iter().any(|x| x.id() == r.target_message_id).then(|| r.target_message_id.to_string()),
                    sender: Some(r.target_author_name),
                    preview: Some(r.target_content_preview),
                }),
                _ => None,
            };
            let mut reactions: Vec<_> = room
                .reactions(&id)
                .into_iter()
                .flatten()
                .map(|(emoji, who)| Reaction { emoji: emoji.clone(), count: who.len() as u32, mine: who.contains(&me) })
                .collect();
            reactions.sort_by(|a, b| a.emoji.cmp(&b.emoji));
            let mut can = Vec::new();
            if matches!(body, Body::Text { .. }) {
                can.extend([Can::Reply, Can::React]);
                if mine {
                    can.extend([Can::Edit, Can::Delete]);
                }
            }
            Message {
                key: id.to_string(),
                sender: Sender { address: author.to_string(), name: names.get(&author).cloned(), me: mine },
                timestamp_ms: m.message.time.since_epoch().as_millis() as u64,
                body,
                reply_to,
                edited: !deleted && room.is_edited(&id),
                reactions,
                // It is in the state our node returned. Nothing says who else has it.
                sent: mine.then_some(Sent::Accepted),
                thread: None,
                can,
                disappears: None,
            }
        })
        .collect();
    Window { messages, older: if room.messages.len() >= cap { Older::Gone } else { Older::Start }, read_to: None }
}
