use hurdling_cats_interface::{check, text_ui, *};
use try_logos::Message as Raw;

#[test]
fn chat_module_messages_translate() {
    let got = |text: &str| Raw {
        from_self: false,
        content: text.into(),
        timestamp_ms: 5,
        sender: Some("addr-bob".into()),
        message_id: None,
        delivered: false,
    };
    let mine = |id: &str, delivered| Raw {
        from_self: true,
        content: "hey".into(),
        timestamp_ms: 6,
        sender: None,
        message_id: Some(id.into()),
        delivered,
    };
    let raw = [got("ok"), got("ok"), mine("m1", true), mine("m2", false)];
    let w = try_logos::window(&raw, 4, "addr-me");
    check::window(&w).unwrap();
    println!("{}", text_ui::render(&w));
    // Two equal messages stay two rows, and keep their keys when more arrive.
    let mut more = raw.to_vec();
    more.push(got("ok"));
    let later = try_logos::window(&more, 5, "addr-me");
    check::window(&later).unwrap();
    assert_eq!(w.messages[..], later.messages[..4]);
    assert_eq!(w.messages[2].sent, Some(Sent::Delivered));
    assert_eq!(w.messages[3].sent, Some(Sent::HandedOff));
    assert_eq!(try_logos::window(&raw, 900, "addr-me").older, Older::Gone);
}
