//! The mock adapter as a Logos module: `chat_provider`, plus controls for tests. Anyone may call
//! either, so never load it beside anything real.

use hurdling_cats_interface::contract::{self, Action, Change, Invites, Provider, Result};
use hurdling_cats_interface::mock::{Config, Event, Mock};
use serde_json::Value;
use std::time::Duration;

include!(concat!(env!("CARGO_MANIFEST_DIR"), "/generated/provider_gen.rs"));

struct Module(Mock);

impl Default for Module {
    fn default() -> Self {
        let mut config = Config::default();
        // The second build of this source, told apart by its name.
        if LOGOS_MODULE_NAME.contains("mock2") {
            config = Config {
                protocol: "Mock 2".into(),
                address: "@me:mock2".into(),
                settings_app: "hurdling_cats_mock2_ui".into(),
                marks_unread: false,
                invites: Invites::Link,
                address_is_key: false,
                icon: String::new(),
                temporary: false,
            };
        }
        let mock = Mock::new(config);
        mock.on_event(|event| match event {
            Event::AccountsChanged => emit_accounts_changed(),
            Event::ConversationsChanged { account } => emit_conversations_changed(account),
            Event::Changed { account, conversation } => emit_changed(account, conversation),
        });
        Module(mock)
    }
}

fn done() -> String {
    contract::write(Ok(()))
}

fn natural(n: i64) -> u64 {
    n.max(0) as u64
}

impl HurdlingCatsMockModule for Module {
    fn provider_info(&mut self) -> String {
        contract::write(self.0.info())
    }

    fn accounts(&mut self) -> String {
        contract::write(self.0.accounts())
    }

    fn conversations(&mut self, account: String) -> String {
        contract::write(self.0.conversations(&account))
    }

    fn spaces(&mut self, account: String) -> String {
        contract::write(self.0.spaces(&account))
    }

    fn threads(&mut self, account: String, conversation: String) -> String {
        contract::write(self.0.threads(&account, &conversation))
    }

    fn members(&mut self, account: String, conversation: String) -> String {
        contract::write(self.0.members(&account, &conversation))
    }

    fn window(&mut self, account: String, conversation: String, before: String, limit: i64) -> String {
        let before = Some(before.as_str()).filter(|b| !b.is_empty());
        let limit = u32::try_from(natural(limit)).unwrap_or(u32::MAX);
        contract::write(self.0.window(&account, &conversation, before, limit))
    }

    fn image(&mut self, account: String, conversation: String, key: String) -> String {
        contract::write(self.0.image(&account, &conversation, &key))
    }

    fn act(&mut self, account: String, conversation: String, action_json: String) -> String {
        let act = || -> Result<Option<String>> {
            self.0.act(&account, &conversation, contract::argument::<Action>(&action_json)?)
        };
        contract::write(act())
    }

    fn open_chat(&mut self, account: String, address: String) -> String {
        contract::write(self.0.open_chat(&account, &address))
    }

    fn create_group(&mut self, account: String, name: String) -> String {
        contract::write(self.0.create_group(&account, &name))
    }

    fn invite(&mut self, account: String, conversation: String, addresses_json: String) -> String {
        contract::write(contract::argument(&addresses_json).and_then(|all: Vec<String>| self.0.invite(&account, &conversation, &all)))
    }

    fn invite_link(&mut self, account: String, conversation: String) -> String {
        contract::write(self.0.invite_link(&account, &conversation))
    }

    fn accept_invite(&mut self, account: String, conversation: String) -> String {
        contract::write(self.0.accept_invite(&account, &conversation))
    }

    fn leave(&mut self, account: String, conversation: String) -> String {
        contract::write(self.0.leave(&account, &conversation))
    }

    fn manage(&mut self, account: String, conversation: String, change_json: String) -> String {
        contract::write(contract::argument(&change_json).and_then(|change: Change| self.0.manage(&account, &conversation, change)))
    }

    fn receive(&mut self, account: String, conversation: String, from: String, text: String) -> String {
        contract::write(self.0.receive(&account, &conversation, &from, &text).map(Value::from))
    }

    fn expel(&mut self, account: String, conversation: String) -> String {
        contract::write(self.0.expel(&account, &conversation))
    }

    fn fail_next_send(&mut self, retry: bool) -> String {
        self.0.fail_next_send(retry);
        done()
    }

    fn delay(&mut self, ms: i64) -> String {
        self.0.delay(Duration::from_millis(natural(ms)));
        done()
    }

    fn reorder(&mut self, count: i64) -> String {
        self.0.reorder(natural(count) as usize);
        done()
    }

    fn configure(&mut self, protocol: String, address: String, settings_app: String) -> String {
        self.0.configure(Config { protocol, address, settings_app, ..Config::default() });
        done()
    }

    fn crash(&mut self) -> String {
        std::process::abort()
    }
}

#[no_mangle]
pub extern "Rust" fn logos_module_install() {
    install::<Module>();
}
