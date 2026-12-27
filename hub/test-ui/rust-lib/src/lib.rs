//! Test only. The hub answers nobody but its UI, and the host names callers after their module, so a
//! test that wants to call it has to be a module with the UI's name. This one passes calls on from
//! `logosctl`. It ships nowhere: installing it would open the hub to every module.

use std::sync::Arc;

pub trait HurdlingCatsUiBackendModule: Send + Sync + 'static {
    /// Calls the hub's `method` with a JSON array of arguments.
    fn hub(&self, method: String, args: String) -> String;
    /// The hub's events since the last time, one per line.
    fn heard(&self) -> String;
    fn on_context_ready(&self, _ctx: &RustModuleContext) {}
}

include!(concat!(env!("CARGO_MANIFEST_DIR"), "/generated/provider_gen.rs"));

#[derive(Default)]
struct Ui {
    heard: Arc<Mutex<Vec<String>>>,
}

impl HurdlingCatsUiBackendModule for Ui {
    fn hub(&self, method: String, args: String) -> String {
        let args = serde_json::from_str(&args).unwrap_or_default();
        let hub = logos_rust_sdk::LogosModuleSDK::new().plugin("hurdling_cats_module");
        match hub.call_json(&method, &args) {
            Ok(reply) => reply.as_str().unwrap_or_default().into(),
            Err(e) => format!("no reply: {e}"),
        }
    }

    fn heard(&self) -> String {
        std::mem::take(&mut *self.heard.lock().unwrap()).join("\n")
    }

    fn on_context_ready(&self, _ctx: &RustModuleContext) {
        let heard = self.heard.clone();
        std::thread::spawn(move || {
            let mut hub = modules();
            let hub = &mut hub.hurdling_cats_module;
            for events in [hub.on_adapters_changed(), hub.on_conversations_changed(), hub.on_changed()].into_iter().flatten() {
                let heard = heard.clone();
                std::thread::spawn(move || {
                    for e in events {
                        heard.lock().unwrap().push(format!("{} {}", e.event, e.data));
                    }
                });
            }
        });
    }
}

#[no_mangle]
pub extern "Rust" fn logos_module_install() {
    install::<Ui>();
}
