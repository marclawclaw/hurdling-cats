//! Test only. Stands in for the settings app, which is the only one the adapter answers about its settings:
//! the host names callers after their module. It passes calls on from `logosctl`. It ships nowhere.

pub trait HurdlingCatsRatspeakUiBackendModule: Send + Sync + 'static {
    /// Calls the adapter's `method` with a JSON array of arguments.
    fn adapter(&self, method: String, args: String) -> String;
    fn on_context_ready(&self, _ctx: &RustModuleContext) {}
}

include!(concat!(env!("CARGO_MANIFEST_DIR"), "/generated/provider_gen.rs"));

#[derive(Default)]
struct Ui;

impl HurdlingCatsRatspeakUiBackendModule for Ui {
    fn adapter(&self, method: String, args: String) -> String {
        let args = serde_json::from_str(&args).unwrap_or_default();
        match logos_rust_sdk::LogosModuleSDK::new().plugin("hurdling_cats_ratspeak_module").call_json(&method, &args) {
            Ok(reply) => reply.as_str().unwrap_or_default().into(),
            Err(e) => format!("no reply: {e}"),
        }
    }
}

#[no_mangle]
pub extern "Rust" fn logos_module_install() {
    install::<Ui>();
}
