//! Adapters in other processes, through the client generated from `chat_provider.lidl`.

use crate::chat_provider::ChatProviderClient;
use hurdling_cats_hub::{AdapterEvent, Connector};
use hurdling_cats_interface::contract::*;
use hurdling_cats_interface::{Message, Window};
use logos_rust_sdk::{EventData, EventSubscription, LogosError, SubStatus};
use serde::de::DeserializeOwned;
use std::any::Any;
use std::sync::mpsc::{sync_channel, RecvTimeoutError};
use std::sync::{Arc, Weak};
use std::time::Duration;

/// For what an adapter answers from memory.
const QUICK: Duration = Duration::from_secs(5);
/// For what waits for its network.
const NETWORK: Duration = Duration::from_secs(60);
/// More than the largest image in base64, and far more than a full window of long messages.
const MAX_REPLY: usize = 16 << 20;
/// How long a listener may outlive its subscription.
const LISTEN: Duration = Duration::from_millis(500);

pub struct Modules;

struct Ipc(String);

type Reply = std::result::Result<String, LogosError>;
type Callback = Box<dyn FnOnce(Reply) + Send>;

impl Ipc {
    /// Never the client's blocking calls: those wait on this process's main thread, which then takes no
    /// other call and hears no other adapter until this one has answered.
    fn ask<T: DeserializeOwned>(&self, timeout: Duration, call: impl FnOnce(&ChatProviderClient, Callback)) -> Result<T> {
        let (tell, answer) = sync_channel(1);
        call(&ChatProviderClient::bind(&self.0), Box::new(move |reply| drop(tell.try_send(reply))));
        let unavailable = |why: &str| Error::new(Code::Unavailable, format!("{} {why}", self.0));
        match answer.recv_timeout(timeout) {
            Ok(Ok(reply)) if reply.len() > MAX_REPLY => Err(Error::new(Code::Failed, format!("{} answered too much", self.0))),
            Ok(Ok(reply)) => read(&reply),
            Ok(Err(_)) => Err(unavailable("could not be reached")),
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => Err(unavailable("did not answer")),
        }
    }
}

impl Provider for Ipc {
    fn info(&self) -> Result<Info> {
        self.ask(QUICK, |c, f| c.provider_info_async_with_timeout(QUICK, f))
    }

    fn accounts(&self) -> Result<Vec<Account>> {
        self.ask(QUICK, |c, f| c.accounts_async_with_timeout(QUICK, f))
    }

    fn conversations(&self, account: &str) -> Result<Vec<Conversation>> {
        self.ask(QUICK, |c, f| c.conversations_async_with_timeout(account, QUICK, f))
    }

    fn spaces(&self, account: &str) -> Result<Vec<Space>> {
        self.ask(QUICK, |c, f| c.spaces_async_with_timeout(account, QUICK, f))
    }

    fn threads(&self, account: &str, conversation: &str) -> Result<Vec<Message>> {
        self.ask(QUICK, |c, f| c.threads_async_with_timeout(account, conversation, QUICK, f))
    }

    fn members(&self, account: &str, conversation: &str) -> Result<Vec<Member>> {
        self.ask(QUICK, |c, f| c.members_async_with_timeout(account, conversation, QUICK, f))
    }

    fn window(&self, account: &str, conversation: &str, before: Option<&str>, limit: u32) -> Result<Window> {
        let before = before.unwrap_or_default();
        self.ask(QUICK, |c, f| c.window_async_with_timeout(account, conversation, before, limit.into(), QUICK, f))
    }

    fn image(&self, account: &str, conversation: &str, key: &str) -> Result<String> {
        self.ask(NETWORK, |c, f| c.image_async_with_timeout(account, conversation, key, NETWORK, f))
    }

    fn act(&self, account: &str, conversation: &str, action: Action) -> Result<Option<String>> {
        let action = serde_json::json!(action).to_string();
        self.ask(QUICK, |c, f| c.act_async_with_timeout(account, conversation, &action, QUICK, f))
    }

    fn open_chat(&self, account: &str, address: &str) -> Result<String> {
        self.ask(NETWORK, |c, f| c.open_chat_async_with_timeout(account, address, NETWORK, f))
    }

    fn create_group(&self, account: &str, name: &str) -> Result<String> {
        self.ask(NETWORK, |c, f| c.create_group_async_with_timeout(account, name, NETWORK, f))
    }

    fn invite(&self, account: &str, conversation: &str, addresses: &[String]) -> Result<()> {
        let addresses = serde_json::json!(addresses).to_string();
        self.ask(NETWORK, |c, f| c.invite_async_with_timeout(account, conversation, &addresses, NETWORK, f))
    }

    fn invite_link(&self, account: &str, conversation: &str) -> Result<InviteLink> {
        self.ask(NETWORK, |c, f| c.invite_link_async_with_timeout(account, conversation, NETWORK, f))
    }

    fn accept_invite(&self, account: &str, conversation: &str) -> Result<()> {
        self.ask(NETWORK, |c, f| c.accept_invite_async_with_timeout(account, conversation, NETWORK, f))
    }

    fn leave(&self, account: &str, conversation: &str) -> Result<()> {
        self.ask(NETWORK, |c, f| c.leave_async_with_timeout(account, conversation, NETWORK, f))
    }

    fn manage(&self, account: &str, conversation: &str, change: Change) -> Result<()> {
        let change = serde_json::json!(change).to_string();
        self.ask(NETWORK, |c, f| c.manage_async_with_timeout(account, conversation, &change, NETWORK, f))
    }
}

type Tell = Arc<dyn Fn(AdapterEvent) + Send + Sync>;

/// Passes on one kind of event until `alive` is dropped.
fn listen(events: std::result::Result<EventSubscription, LogosError>, alive: Weak<()>, tell: Tell, read: fn(&EventData) -> Option<AdapterEvent>) {
    let Ok(events) = events else { return };
    std::thread::spawn(move || {
        while alive.strong_count() > 0 {
            match events.receiver().recv_timeout(LISTEN) {
                Ok(event) => read(&event).into_iter().for_each(|e| tell(e)),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    });
}

impl Connector for Modules {
    fn provider(&self, module: &str) -> Arc<dyn Provider> {
        Arc::new(Ipc(module.into()))
    }

    /// The SDK subscribes again by itself when a stopped module returns, and says so with `Armed`.
    fn subscribe(&self, module: &str, tell: Tell) -> Box<dyn Any + Send> {
        let mut client = ChatProviderClient::bind(module);
        let alive = Arc::new(());
        let on = |events, read| listen(events, Arc::downgrade(&alive), tell.clone(), read);
        on(client.on_accounts_changed(), |_| Some(AdapterEvent::AccountsChanged));
        on(client.on_conversations_changed(), |e| {
            Some(AdapterEvent::ConversationsChanged { account: e.get_str(0)?.into() })
        });
        on(client.on_changed(), |e| {
            Some(AdapterEvent::Changed { account: e.get_str(0)?.into(), conversation: e.get_str(1)?.into() })
        });
        // On the main thread, so `tell` must only take note.
        let status = client.on_subscription_status(move |status, _| {
            tell(if status == SubStatus::Armed { AdapterEvent::Up } else { AdapterEvent::Down })
        });
        if status.is_err() {
            eprintln!("hurdling_cats: cannot follow {module}");
        }
        Box::new(alive)
    }
}
