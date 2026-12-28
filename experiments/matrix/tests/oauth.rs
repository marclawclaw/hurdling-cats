//! Logging in with a device code, on a homeserver run with OAUTH=1.
#![recursion_limit = "256"]

mod common;

use common::*;
use hurdling_cats_interface::{Sent, contract::Provider as _};
use hurdling_cats_matrix::adapter::{Login, Method};
use std::{process::Command, time::Duration};

/// The form fields a page asks to send back.
fn hidden(page: &str, name: &str) -> String {
    let field = format!("name=\"{name}\" value=\"");
    let at = page.find(&field).unwrap_or_else(|| panic!("no {name} in {page}")) + field.len();
    page[at..].split('"').next().unwrap().to_owned()
}

fn post(path: &str, fields: &[(&str, &str)]) -> String {
    let mut curl = Command::new("curl");
    curl.args(["-sSL", &format!("{}/_tuwunel/oidc/{path}", server())]);
    for (name, value) in fields {
        curl.args(["--data-urlencode", &format!("{name}={value}")]);
    }
    String::from_utf8(curl.output().unwrap().stdout).unwrap()
}

/// What a person does in the browser.
fn answer(url: &str, action: &str) {
    let code = url.split("user_code=").nth(1).expect("the address holds the code");
    let page = post("native", &[("user_code", code), ("username", "alice"), ("password", "pw")]);
    assert!(page.contains("Hurdling Cats"), "{page}");
    post(
        "device_callback",
        &[("user_code", &hidden(&page, "user_code")), ("loginToken", &hidden(&page, "loginToken")), ("action", action)],
    );
}

#[test]
#[ignore = "needs HOMESERVER with OAUTH=1"]
fn a_device_code_logs_in() {
    let mut d = Device::open("oauth");
    let ask = || {
        d.adapter.login_oauth().unwrap();
        until("the code", || match d.adapter.settings().login {
            Login::Approve { url, code, .. } if !code.is_empty() => Some(url),
            _ => None,
        })
    };
    d.adapter.discover(&server()).unwrap();
    assert!(matches!(d.settled().login, Login::Ready { method: Method::Oauth, .. }), "{:?}", d.adapter.settings());

    ask();
    d.adapter.cancel_login();
    assert_eq!(d.settled().error.as_deref(), Some("Cancelled."));
    answer(&ask(), "deny");
    assert_eq!(d.settled().error.as_deref(), Some("The login was refused on the server's page."));
    assert!(std::fs::read_dir(dir("oauth")).unwrap().next().is_none(), "a failed login left something");

    answer(&ask(), "approve");
    let s = d.settled();
    assert_eq!(s.error, None);
    assert_eq!(s.account.as_ref().unwrap().id, "@alice:localhost");
    assert_eq!(s.account.unwrap().method, Some(Method::Oauth));
    d.me = "@alice:localhost".into();
    d.online();
    // Through several renewals of the tokens, each of which must be saved: the old ones stop working.
    let session = || {
        let account = std::fs::read_dir(dir("oauth")).unwrap().map(|e| e.unwrap().path()).find(|p| p.is_dir()).unwrap();
        std::fs::read(account.join("session")).unwrap()
    };
    let saved = session();
    std::thread::sleep(Duration::from_secs(10));
    let chat = d.adapter.open_chat(&d.me, "@bob:localhost").unwrap();
    assert!(session() != saved, "no renewal was saved");
    drop(d);

    std::thread::sleep(Duration::from_secs(5));
    let mut d = Device::open("oauth");
    d.me = "@alice:localhost".into();
    d.online();
    let key = d.send(&chat, "after the restart");
    d.see(&chat, "the message accepted", |m| m.key == key && m.sent == Some(Sent::Accepted));
    d.adapter.log_out(false).unwrap();
    assert_eq!(d.settled().error, None);
    assert!(d.adapter.accounts().unwrap().is_empty());
}
