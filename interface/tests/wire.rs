//! The JSON as QML sees it. A change here is a change to the contract.
use hurdling_cats_interface::{contract::*, *};
use serde_json::{Value, json, to_value};

#[test]
fn shapes() {
    let v = |x: Value, want: Value| assert_eq!(x, want);
    v(to_value(Body::text("hi")).unwrap(), json!({"type": "text", "value": {"plain": "hi", "html": null}}));
    let image = Some(Size { width: 4, height: 3 });
    v(
        to_value(Body::Media { kind: "image".into(), name: "cat.png".into(), caption: None, image, file: None }).unwrap(),
        json!({"type": "media", "value": {"kind": "image", "name": "cat.png", "caption": null, "image": {"width": 4, "height": 3}, "file": null}}),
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
    let admin = Change::SetRole { address: "@a".into(), role: Role::Admin };
    v(to_value(admin).unwrap(), json!({"type": "set_role", "address": "@a", "role": "admin"}));
    v(to_value(Change::SetInviters { who: Inviters::Everyone }).unwrap(), json!({"type": "set_inviters", "who": "everyone"}));
    v(to_value(Change::SetDisappearing { after_s: 60 }).unwrap(), json!({"type": "set_disappearing", "after_s": 60}));
    v(to_value(MemberCan::SetRole).unwrap(), json!("set_role"));
    v(to_value(Leaving::Kept).unwrap(), json!("kept"));
}

#[test]
fn what_an_adapter_has_nothing_to_say_about_can_be_left_out() {
    let members = read::<Vec<Member>>(r#"{"ok":[{"address":"@a","name":"Ann","me":false}]}"#).unwrap();
    assert_eq!(members, [Sender { address: "@a".into(), name: Some("Ann".into()), me: false }.into()]);
    let c: Conversation = read(
        r#"{"ok":{"id":"g","name":"Cats","kind":"group","peer":null,"state":{"type":"joined"},"security":"","unread":0,"mentions":0,
            "unread_threads":0,"marked_unread":false,"activity_ms":1,"preview":null,"invites":"none"}}"#,
    )
    .unwrap();
    assert_eq!((c.can, c.inviters, c.leaving, c.changing, c.text_only), (vec![], None, Leaving::Gone, vec![], false));
    assert_eq!(c.disappearing, None);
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
    assert!(compatible("0.8.9"));
    for v in ["0.3.0", "0.6.0", "1.7.0", "1", ""] {
        assert!(!compatible(v), "{v}");
    }
}
