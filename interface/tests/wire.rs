//! The JSON as QML sees it. A change here is a change to the contract.
use hurdling_cats_interface::{contract::*, *};
use serde_json::{Value, json, to_value};

#[test]
fn shapes() {
    let v = |x: Value, want: Value| assert_eq!(x, want);
    v(to_value(Body::text("hi")).unwrap(), json!({"type": "text", "value": {"plain": "hi", "html": null}}));
    let image = Some(Size { width: 4, height: 3 });
    v(
        to_value(Body::Media { kind: "image".into(), name: "cat.png".into(), caption: None, image }).unwrap(),
        json!({"type": "media", "value": {"kind": "image", "name": "cat.png", "caption": null, "image": {"width": 4, "height": 3}}}),
    );
    v(to_value(Body::Deleted).unwrap(), json!({"type": "deleted"}));
    v(to_value(Body::Notice("x joined".into())).unwrap(), json!({"type": "notice", "value": "x joined"}));
    v(to_value(Sent::HandedOff).unwrap(), json!({"type": "handed_off"}));
    v(to_value(Sent::Failed { retry: true }).unwrap(), json!({"type": "failed", "value": {"retry": true}}));
    v(to_value(Older::Gone).unwrap(), json!("gone"));
    v(to_value(AccountState::Attention("Verify".into())).unwrap(), json!({"type": "attention", "value": "Verify"}));
    v(to_value(Kind::Channel).unwrap(), json!("channel"));
    v(to_value(ConversationState::Joinable).unwrap(), json!({"type": "joinable"}));
    v(to_value(Invites::Addresses).unwrap(), json!("addresses"));
    v(to_value(Action::MarkUnread { on: true }).unwrap(), json!({"type": "mark_unread", "on": true}));
    v(to_value(Action::Delete { key: "k".into() }).unwrap(), json!({"type": "delete", "key": "k"}));
}

#[test]
fn replies_survive_the_wire() {
    assert_eq!(write(Ok(3)), r#"{"ok":3}"#);
    assert_eq!(read::<u32>(r#"{"ok":3}"#), Ok(3));
    assert_eq!(read::<()>(&write(Ok(()))), Ok(()));
    assert_eq!(read::<Option<String>>(&write(Ok(None::<String>))), Ok(None));
    let e = Error::new(Code::NotFound, "no such chat");
    assert_eq!(read::<u32>(&write(Err::<u32, _>(e.clone()))), Err(e));
    assert_eq!(read::<u32>("nonsense").unwrap_err().code, Code::Failed);
    assert_eq!(argument::<Action>("{}").unwrap_err().code, Code::Invalid);
    // A reply left out is allowed, so a hand-written request can be short.
    assert!(argument::<Action>(r#"{"type":"send","text":"hi","request":"1","run":"r"}"#).is_ok());
    // What it is meant for is not.
    assert!(argument::<Action>(r#"{"type":"send","text":"hi","request":"1"}"#).is_err());
    // Bodies that an adapter kept before messages had pictures.
    let old = r#"{"type":"media","value":{"kind":"image","name":"cat.png","media":""}}"#;
    assert!(matches!(serde_json::from_str(old), Ok(Body::Media { image: None, .. })));
}

#[test]
fn versions() {
    assert!(compatible("0.6.9"));
    for v in ["0.3.0", "0.5.0", "1.6.0", "1", ""] {
        assert!(!compatible(v), "{v}");
    }
}
