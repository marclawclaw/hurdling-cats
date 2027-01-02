//! phi_chat_module, our fork of Logos' chat_module, through the client generated from its contract. Called
//! chat_module everywhere else here.
//!
//! Never the client's blocking calls: those wait on this process's main thread, which then takes no
//! other call until chat_module has answered. Its `shutdown` is never called, because another
//! app may share it.

use crate::modules;
use hurdling_cats_interface::contract::{Change, Inviters, Role};
use hurdling_cats_interface::Disappears;
use hurdling_cats_logos::chat::{self, Chat, Fail, Out, Progress, Result};
use hurdling_cats_logos::{plain, Adapter};
use logos_rust_sdk::{EventData, EventSubscription, LogosError, SubStatus};
use serde_json::Value;
use std::sync::mpsc::sync_channel;
use std::sync::{OnceLock, Weak};
use std::time::Duration;

type Client = crate::phi_chat_module::PhiChatModuleClient;
type Callback<T> = Box<dyn FnOnce(std::result::Result<T, LogosError>) + Send>;

/// For what chat_module answers from memory.
const QUICK: Duration = Duration::from_secs(10);
/// For what waits for its registry or its network. Less than the hub's minute.
const NETWORK: Duration = Duration::from_secs(50);
/// For a backup, which takes the longer the more there is in it.
const BACKUP: Duration = Duration::from_secs(600);

fn ask<T: Send + 'static>(timeout: Duration, call: impl FnOnce(&Client, Callback<T>)) -> Result<T> {
    let (tell, answer) = sync_channel(1);
    call(&modules().phi_chat_module, Box::new(move |reply| drop(tell.try_send(reply))));
    match answer.recv_timeout(timeout) {
        Ok(Ok(reply)) => Ok(reply),
        _ => Err(Fail::Unreachable),
    }
}

/// The generated client's `Ok` says only that the call arrived; the verdict is the envelope it carries.
fn verdict(mut envelope: Value) -> Result<Value> {
    match envelope["success"].as_bool() {
        Some(true) => Ok(envelope["value"].take()),
        _ => match envelope["error"].as_str() {
            Some(why) if why.contains("was revoked by its account") => Err(Fail::Revoked),
            why => Err(Fail::Refused(plain(why.unwrap_or("Logos Chat gave no reason")))),
        },
    }
}

fn id(value: Value) -> Result<String> {
    value.as_str().filter(|s| !s.is_empty()).map(String::from).ok_or_else(|| Fail::Refused("Logos Chat gave no reason".into()))
}

fn non_empty(s: Option<String>) -> Option<String> {
    s.filter(|s| !s.is_empty())
}

fn progress(status: &str) -> Progress {
    match status {
        "sending" => Progress::Sending,
        "delivered" => Progress::Delivered,
        "failed" => Progress::Failed,
        _ => Progress::Sent,
    }
}

fn reactions(all: Vec<crate::phi_chat_module::Reaction>) -> Vec<chat::Reaction> {
    all.into_iter().map(|r| chat::Reaction { emoji: r.emoji, from_self: r.from_self }).collect()
}

fn disappears(after_s: i64, at_ms: Option<i64>) -> Option<Disappears> {
    let after_s = u32::try_from(after_s).ok().filter(|s| *s > 0)?;
    Some(Disappears { after_s, at_ms: at_ms.map(|at| at.max(0) as u64) })
}

/// A conversation that is over without having been left is one that somebody removed us from.
fn out(c: &crate::phi_chat_module::Conversation) -> Option<Out> {
    if c.left {
        return Some(Out::Left);
    }
    let asks = c.kind == "group" && !c.history_only;
    let over = asks && ask(QUICK, |m, f| m.get_conversation_status_async_with_timeout(&c.convo_id, QUICK, f)).is_ok_and(|s| s == "closed");
    over.then_some(Out::Removed)
}

pub struct Module;

impl Chat for Module {
    fn init(&self, network: &chat::Network, hide: bool) -> Result<()> {
        // Without a wish it is the network's own default, which tries the mix network first where there is one.
        let anonymity = hide.then(|| "required".into());
        let (delivery_preset, private_network) = match network {
            chat::Network::Logos(preset) => (Some(preset.clone()), None),
            chat::Network::Private(n) => {
                let network = crate::phi_chat_module::PrivateNetwork {
                    id: n.id.clone(),
                    cluster_id: n.cluster_id.into(),
                    shards: n.shards.into(),
                    entry_nodes: n.entry_nodes.clone(),
                    store_node: n.store_node.clone(),
                    directory: n.directory.clone(),
                };
                (None, Some(network))
            }
        };
        let config = crate::phi_chat_module::ChatConfig { delivery_preset, private_network, log_level: None, anonymity };
        verdict(ask(NETWORK, |c, f| c.init_async_with_timeout(&config, NETWORK, f))?).map(drop)
    }

    fn status(&self) -> Result<chat::Status> {
        let s = ask(QUICK, |c, f| c.status_async_with_timeout(QUICK, f))?;
        Ok(chat::Status { delivery_state: s.delivery_state, detail: plain(&s.detail), anonymity: s.anonymity, private_network: s.private_network, key_in: s.key_in })
    }

    fn accounts(&self) -> Result<Vec<chat::Account>> {
        let all = ask(QUICK, |c, f| c.list_accounts_async_with_timeout(QUICK, f))?;
        Ok(all
            .into_iter()
            .map(|a| chat::Account {
                address: a.address,
                name: Some(a.display_name).filter(|n| !n.is_empty()),
                primary: a.primary,
                temporary: a.temporary,
                removed: a.device_removed,
                error: non_empty(a.error).map(|e| plain(&e)),
            })
            .collect())
    }

    fn create_account(&self, name: &str, temporary: bool) -> Result<()> {
        verdict(ask(NETWORK, |c, f| c.create_account_async_with_timeout(name, temporary, NETWORK, f))?).map(drop)
    }

    fn remove_account(&self, address: &str) -> Result<()> {
        verdict(ask(NETWORK, |c, f| c.remove_account_async_with_timeout(address, NETWORK, f))?).map(drop)
    }

    fn devices(&self, account: &str) -> Result<Vec<chat::Device>> {
        let all = ask(QUICK, |c, f| c.list_devices_async_with_timeout(account, QUICK, f))?;
        Ok(all.into_iter().map(|d| chat::Device { id: d.id, own: d.own }).collect())
    }

    fn remove_device(&self, account: &str, device: &str) -> Result<()> {
        verdict(ask(NETWORK, |c, f| c.remove_device_async_with_timeout(account, device, NETWORK, f))?).map(drop)
    }

    fn rejoin(&self, account: &str) -> Result<()> {
        verdict(ask(BACKUP, |c, f| c.rejoin_account_async_with_timeout(account, BACKUP, f))?).map(drop)
    }

    fn save_backup(&self, account: &str, path: &str, passphrase: &str) -> Result<()> {
        verdict(ask(BACKUP, |c, f| c.save_backup_async_with_timeout(account, path, passphrase, BACKUP, f))?).map(drop)
    }

    fn restore_backup(&self, path: &str, passphrase: &str) -> Result<()> {
        verdict(ask(BACKUP, |c, f| c.restore_backup_async_with_timeout(path, passphrase, BACKUP, f))?).map(drop)
    }

    fn display_name(&self, address: &str) -> Result<String> {
        ask(QUICK, |c, f| c.get_display_name_async_with_timeout(address, QUICK, f))
    }

    fn conversations(&self) -> Result<Vec<chat::Conversation>> {
        let all = ask(QUICK, |c, f| c.list_conversations_async_with_timeout(QUICK, f))?;
        Ok(all
            .into_iter()
            .map(|c| chat::Conversation {
                out: out(&c),
                id: c.convo_id,
                account: c.account,
                nickname: non_empty(c.nickname),
                message_count: c.message_count.max(0) as u64,
                last_activity_ms: c.last_activity_ms.max(0) as u64,
                // As others read it: of the direct ones only DirectV2, which is a GroupV3 to the one invited.
                text_only: c.kind != "group" && !matches!(c.protocol.as_deref(), Some("DirectV2" | "GroupV3")),
                group: c.kind == "group",
                peer: non_empty(c.peer),
                name: non_empty(c.name),
                history_only: c.history_only,
                admin: c.own_role == "admin",
                disappear_after_s: u32::try_from(c.disappear_after_s).unwrap_or_default(),
                inviters: match c.invite_policy.as_str() {
                    "everyone" => Some(Inviters::Everyone),
                    "admins" => Some(Inviters::Admins),
                    _ => None,
                },
            })
            .collect())
    }

    fn messages(&self, conversation: &str) -> Result<Vec<chat::Message>> {
        let all = ask(QUICK, |c, f| c.get_messages_async_with_timeout(conversation, QUICK, f))?;
        Ok(all
            .into_iter()
            .map(|m| chat::Message {
                seq: m.seq,
                edited: m.edited,
                deleted: m.deleted,
                disappears: disappears(m.disappear_after_s, m.disappears_at_ms),
                from_self: m.from_self,
                content: m.content,
                timestamp_ms: m.timestamp_ms.max(0) as u64,
                sender: non_empty(m.sender),
                message_id: non_empty(m.message_id),
                progress: progress(&m.status),
                reply_to: non_empty(m.in_reply_to),
                reactions: reactions(m.reactions),
            })
            .collect())
    }

    fn members(&self, conversation: &str) -> Result<Vec<chat::Member>> {
        let all = ask(QUICK, |c, f| c.list_group_members_async_with_timeout(conversation, QUICK, f))?;
        Ok(all.into_iter().map(|m| chat::Member { address: m.address, pending: m.pending, admin: m.role == "admin" }).collect())
    }

    fn set_display_name(&self, account: &str, name: &str) -> Result<()> {
        verdict(ask(NETWORK, |c, f| c.set_display_name_as_async_with_timeout(account, name, NETWORK, f))?).map(drop)
    }

    fn create_direct(&self, account: &str, address: &str) -> Result<String> {
        id(verdict(ask(NETWORK, |c, f| c.create_conversation_as_async_with_timeout(account, address, NETWORK, f))?)?)
    }

    fn create_group(&self, account: &str, name: &str) -> Result<String> {
        id(verdict(ask(NETWORK, |c, f| c.create_group_conversation_as_async_with_timeout(account, name, "", NETWORK, f))?)?)
    }

    fn add_members(&self, conversation: &str, addresses: &[String]) -> Result<()> {
        verdict(ask(NETWORK, |c, f| c.add_group_members_async_with_timeout(conversation, addresses, NETWORK, f))?).map(drop)
    }

    fn send(&self, conversation: &str, text: &str, reply_to: Option<&str>) -> Result<()> {
        verdict(match reply_to {
            None => ask(NETWORK, |c, f| c.send_message_async_with_timeout(conversation, text, NETWORK, f))?,
            Some(to) => ask(NETWORK, |c, f| c.send_reply_async_with_timeout(conversation, text, to, NETWORK, f))?,
        })
        .map(drop)
    }

    fn resend(&self, conversation: &str, message: &str) -> Result<()> {
        verdict(ask(NETWORK, |c, f| c.resend_message_async_with_timeout(conversation, message, NETWORK, f))?).map(drop)
    }

    fn react(&self, conversation: &str, message: &str, emoji: &str, on: bool) -> Result<()> {
        verdict(ask(NETWORK, |c, f| c.set_reaction_async_with_timeout(conversation, message, emoji, on, NETWORK, f))?).map(drop)
    }

    fn edit(&self, conversation: &str, message: &str, text: &str) -> Result<()> {
        verdict(ask(NETWORK, |c, f| c.edit_message_async_with_timeout(conversation, message, text, NETWORK, f))?).map(drop)
    }

    fn delete_messages(&self, conversation: &str, messages: &[String]) -> Result<()> {
        verdict(ask(NETWORK, |c, f| c.delete_messages_async_with_timeout(conversation, messages, NETWORK, f))?).map(drop)
    }

    fn mark_read(&self, conversation: &str, messages: &[String]) -> Result<()> {
        verdict(ask(QUICK, |c, f| c.mark_read_async_with_timeout(conversation, messages, QUICK, f))?).map(drop)
    }

    fn manage(&self, conversation: &str, change: &Change) -> Result<()> {
        verdict(match change {
            Change::Rename { name } => {
                // Set together, and another app may have given it a description.
                let all = ask(QUICK, |c, f| c.list_conversations_async_with_timeout(QUICK, f))?;
                let about = all.into_iter().find(|c| c.convo_id == conversation).and_then(|c| c.description).unwrap_or_default();
                ask(NETWORK, |c, f| c.set_group_metadata_async_with_timeout(conversation, name, &about, NETWORK, f))?
            }
            Change::SetInviters { who } => {
                let policy = if *who == Inviters::Admins { "admins" } else { "everyone" };
                ask(NETWORK, |c, f| c.set_invite_policy_async_with_timeout(conversation, policy, NETWORK, f))?
            }
            Change::SetRole { address, role } => {
                let role = if *role == Role::Admin { "admin" } else { "member" };
                ask(NETWORK, |c, f| c.set_member_role_async_with_timeout(conversation, address, role, NETWORK, f))?
            }
            Change::Remove { address } => {
                let them = std::slice::from_ref(address);
                ask(NETWORK, |c, f| c.remove_group_members_async_with_timeout(conversation, them, NETWORK, f))?
            }
            Change::SetDisappearing { after_s } => {
                ask(NETWORK, |c, f| c.set_disappearing_async_with_timeout(conversation, i64::from(*after_s), NETWORK, f))?
            }
        })
        .map(drop)
    }

    fn leave(&self, conversation: &str) -> Result<()> {
        verdict(ask(NETWORK, |c, f| c.leave_group_async_with_timeout(conversation, NETWORK, f))?).map(drop)
    }

    fn send_typed(&self, conversation: &str, content_type: &str, payload_base64: &str, reply_to: Option<&str>) -> Result<()> {
        let content = crate::phi_chat_module::TypedContent {
            content_type: content_type.into(),
            payload_base64: payload_base64.into(),
            fallback: None,
            in_reply_to: reply_to.map(Into::into),
        };
        verdict(ask(NETWORK, |c, f| c.send_typed_message_async_with_timeout(conversation, &content, NETWORK, f))?).map(drop)
    }

    fn typed(&self, conversation: &str, after: i64) -> Result<Vec<chat::Typed>> {
        let all = ask(QUICK, |c, f| c.get_typed_messages_async_with_timeout(conversation, after, QUICK, f))?;
        Ok(all
            .into_iter()
            .map(|m| chat::Typed {
                seq: m.seq,
                deleted: m.deleted,
                disappears: disappears(m.disappear_after_s, m.disappears_at_ms),
                from_self: m.from_self,
                content_type: m.content_type,
                payload_base64: m.payload_base64,
                timestamp_ms: m.timestamp_ms.max(0) as u64,
                sender: non_empty(m.sender),
                message_id: non_empty(m.message_id),
                progress: progress(&m.status),
                reply_to: non_empty(m.in_reply_to),
                reactions: reactions(m.reactions),
            })
            .collect())
    }

    fn delete(&self, conversation: &str) -> Result<()> {
        verdict(ask(QUICK, |c, f| c.delete_conversation_async_with_timeout(conversation, QUICK, f))?).map(drop)
    }
}

type Tell = fn(&Adapter, &EventData);

fn listen(events: std::result::Result<EventSubscription, LogosError>, adapter: Weak<OnceLock<Adapter>>, tell: Tell) {
    let Ok(events) = events else {
        return eprintln!("hurdling_cats_logos: cannot follow an event of chat_module");
    };
    std::thread::spawn(move || {
        for event in events {
            let Some(cell) = adapter.upgrade() else { return };
            if let Some(a) = cell.get() {
                tell(a, &event);
            }
        }
    });
}

/// What chat_module reports only says what to read again. It is read on a timer too.
pub fn follow(adapter: Weak<OnceLock<Adapter>>) {
    let mut chat = modules().phi_chat_module;
    let one: Tell = |a, e| a.changed(e.get_str(0));
    let message: Tell = |a, e| {
        if let (Some(conversation), Some(id)) = (e.get_str(0), e.get_str(1)) {
            a.message_changed(conversation, id);
        }
    };
    let disappeared: Tell = |a, e| a.disappeared(e.get_str(0).unwrap_or_default());
    let all: Tell = |a, _| a.changed(None);
    let named: Tell = |a, e| {
        if let (Some(address), Some(name)) = (e.get_str(0), e.get_str(1)) {
            a.renamed(address, name);
        }
    };
    let unchanged: Tell = |a, e| {
        if let (Some(conversation), Some(change), Some(address)) = (e.get_str(0), e.get_str(1), e.get_str(2)) {
            a.change_failed(conversation, change, address, &plain(e.get_str(3).unwrap_or_default()));
        }
    };
    for (events, tell) in [
        (chat.on_message_received(), one),
        (chat.on_typed_message_received(), one),
        (chat.on_message_status_changed(), message),
        (chat.on_reactions_changed(), message),
        (chat.on_message_changed(), message),
        (chat.on_messages_disappeared(), disappeared),
        (chat.on_members_changed(), one),
        (chat.on_group_change_failed(), unchanged),
        (chat.on_conversation_updated(), one),
        (chat.on_conversation_created(), all),
        (chat.on_conversation_deleted(), all),
        (chat.on_delivery_state_changed(), all),
        (chat.on_accounts_changed(), all),
        (chat.on_devices_changed(), all),
        (chat.on_display_name_changed(), named),
    ] {
        listen(events, adapter.clone(), tell);
    }
    let again = adapter.clone();
    let status = chat.on_subscription_status(move |status, _| {
        if status == SubStatus::Armed {
            if let Some(a) = again.upgrade().as_ref().and_then(|c| c.get()) {
                a.changed(None);
            }
        }
    });
    if status.is_err() {
        eprintln!("hurdling_cats_logos: cannot follow chat_module");
    }
}
