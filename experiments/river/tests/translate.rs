use ed25519_dalek::SigningKey;
use hurdling_cats_interface::{check, text_ui, *};
use river_core::room_state::member::MemberId;
use river_core::room_state::message::*;
use river_core::signed_time::SignedTime;
use std::collections::HashMap;

#[test]
fn signed_river_messages_translate() {
    let (alice, bob) = (SigningKey::from_bytes(&[1; 32]), SigningKey::from_bytes(&[2; 32]));
    let id = |k: &SigningKey| MemberId::from(&k.verifying_key());
    let mut at = 1_000;
    let mut say = |k: &SigningKey, content| {
        at += 1;
        AuthorizedMessageV1::new(
            MessageV1 { room_owner: id(&alice), author: id(k), time: SignedTime::new(at, 0).unwrap(), content }, k)
    };
    let join = say(&bob, RoomMessageBody::join_event());
    let hi = say(&alice, RoomMessageBody::public("helo".into()));
    let reply = say(&bob, RoomMessageBody::reply("hi!".into(), hi.id(), "Alice".into(), "helo".into()));
    let oops = say(&bob, RoomMessageBody::public("wrong room".into()));
    let secret = say(&bob, RoomMessageBody::private_text(vec![9; 20], [0; 12], 1));
    let future = say(&bob, RoomMessageBody::public_raw(6, 1, vec![]));
    let edit = say(&alice, RoomMessageBody::edit(hi.id(), "hello".into()));
    let react = say(&bob, RoomMessageBody::reaction(hi.id(), "👍".into()));
    let delete = say(&bob, RoomMessageBody::delete(oops.id()));
    let mut room = MessagesV1 { messages: vec![join, hi, reply, oops, secret, future, edit, react, delete], ..Default::default() };
    room.rebuild_actions_state();

    let names = HashMap::from([(id(&alice), "Alice".to_string()), (id(&bob), "Bob".to_string())]);
    let w = try_river::window(&room, id(&alice), &names, 100);
    check::window(&w).unwrap();
    println!("{}", text_ui::render(&w));
    assert_eq!(w.messages.len(), 6);
    assert!(matches!(w.messages[0].body, Body::Notice(_)));
    assert_eq!(w.messages[1].body, Body::text("hello"));
    assert!(w.messages[1].edited);
    assert_eq!(w.messages[1].reactions, [Reaction { emoji: "👍".into(), count: 1, mine: false }]);
    assert_eq!(w.messages[2].reply_to.as_ref().unwrap().key.as_ref(), Some(&w.messages[1].key));
    assert_eq!(w.messages[3].body, Body::Deleted);
    assert_eq!(w.messages[4].body, Body::Locked);
    assert!(matches!(w.messages[5].body, Body::Unsupported(_)));
    assert_eq!(try_river::window(&room, id(&alice), &names, 9).older, Older::Gone);
}
