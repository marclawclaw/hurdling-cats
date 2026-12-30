//! Has freenet_node_module run a node while the adapter needs one, and tells the adapter how it is.
//!
//! Never the generated client's blocking calls: those wait on this process's main thread, which then takes no other
//! call until the module has answered.

use crate::modules;
use hurdling_cats_freenet::adapter::{Adapter, OwnNode};
use hurdling_cats_freenet::node::Live;
use logos_rust_sdk::{unload_finished, LogosError, Shutdown};
use std::sync::mpsc::{channel, sync_channel, RecvTimeoutError, Sender};
use std::sync::{Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};

type Client = crate::freenet_node_module::FreenetNodeModuleClient;
type Callback = Box<dyn FnOnce(Result<String, LogosError>) + Send>;
pub type Cell = OnceLock<Result<Adapter<Live>, String>>;

/// The module answers from memory.
const QUICK: Duration = Duration::from_secs(10);
/// How often to look whether a node is needed, and how it is until it runs.
const LOOK: Duration = Duration::from_secs(2);
/// How often to look at one that runs. Its events can be lost.
const CALM: Duration = Duration::from_secs(30);
/// The host gives a module 3 seconds to end.
const FAREWELL: Duration = Duration::from_secs(1);

/// Held while the module is asked for a node, so that none is asked for after we left.
static LEAVING: Mutex<bool> = Mutex::new(false);

/// What the module answers in `ok`, or why it didn't.
fn ask(timeout: Duration, call: impl FnOnce(&Client, Callback)) -> Result<serde_json::Value, String> {
    let (tell, answer) = sync_channel(1);
    call(&modules().freenet_node_module, Box::new(move |reply| drop(tell.try_send(reply))));
    let Ok(Ok(reply)) = answer.recv_timeout(timeout) else {
        return Err("Hurdling Cats' module for it, freenet_node_module, doesn't answer.".into());
    };
    let mut reply: serde_json::Value = serde_json::from_str(&reply).map_err(|e| e.to_string())?;
    match reply["error"]["message"].as_str() {
        Some(why) => Err(why.into()),
        None => Ok(reply["ok"].take()),
    }
}

/// For as long as the adapter is there.
pub fn look_after(cell: Weak<Cell>) {
    std::thread::spawn(move || {
        let (tell, news) = channel();
        listen(tell);
        let (mut asked, mut calm, mut changed) = (false, None::<Instant>, true);
        loop {
            let leaving = LEAVING.lock().unwrap();
            let Some(cell) = cell.upgrade().filter(|_| !*leaving) else { return };
            if let Some(Ok(adapter)) = cell.get() {
                let needed = adapter.needs_own_node();
                if changed || needed != asked || calm.is_none_or(|since| since.elapsed() > CALM) {
                    let now = if needed || asked { tend(needed) } else { stopped(None) };
                    calm = (now.state == "running" || !needed).then(Instant::now);
                    asked = needed;
                    adapter.own_node(now);
                }
            }
            drop((cell, leaving));
            changed = match news.recv_timeout(LOOK) {
                Err(RecvTimeoutError::Disconnected) => {
                    std::thread::sleep(LOOK);
                    false
                }
                news => news.is_ok(),
            };
        }
    });
}

fn stopped(problem: Option<String>) -> OwnNode {
    OwnNode { state: "stopped".into(), problem, ..Default::default() }
}

/// Tells the module whether we need its node, and answers how that is.
fn tend(needed: bool) -> OwnNode {
    let status = || {
        let status = ask(QUICK, |c, f| c.status_async_with_timeout(QUICK, f))?;
        // It forgets who needs it when it is loaded anew.
        let knows = status["users"].as_array().is_some_and(|u| u.iter().any(|u| u == "hurdling_cats_freenet_module"));
        if needed && !knows {
            ask(QUICK, |c, f| c.start_async_with_timeout(QUICK, f))?;
        } else if !needed && knows {
            ask(QUICK, |c, f| c.stop_async_with_timeout(QUICK, f))?;
        }
        serde_json::from_value(status).map_err(|e| e.to_string())
    };
    status().unwrap_or_else(|why| stopped(Some(why)))
}

fn listen(tell: Sender<()>) {
    let Ok(events) = modules().freenet_node_module.on_status_changed() else {
        return eprintln!("hurdling_cats_freenet: cannot follow freenet_node_module");
    };
    std::thread::spawn(move || {
        for _ in events {
            if tell.send(()).is_err() {
                return;
            }
        }
    });
}

/// The node goes on for other modules only. In the background, because no answer comes while the host waits for this.
pub fn let_go() -> Shutdown {
    std::thread::spawn(|| {
        *LEAVING.lock().unwrap() = true;
        let _ = ask(FAREWELL, |c, f| c.stop_async_with_timeout(FAREWELL, f));
        unload_finished();
    });
    Shutdown::Asynchronous
}
