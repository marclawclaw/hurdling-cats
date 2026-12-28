//! A real client and timeline from the Matrix SDK, against its own mock homeserver.

#![recursion_limit = "256"]

use eyeball_im::{Vector, VectorDiff};
use futures_util::{Stream, StreamExt as _};
use hurdling_cats_interface::{check, text_ui, *};
use hurdling_cats_matrix::translate::{self, Keys, Rights};
use matrix_sdk::ruma::UserId;
use matrix_sdk::ruma::{event_id, events::room::message::RoomMessageEventContent, room_id, user_id};
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_test::{JoinedRoomBuilder, event_factory::EventFactory};
use matrix_sdk_ui::timeline::{RoomExt as _, TimelineItem};
use std::{sync::Arc, time::Duration};

const RIGHTS: Rights = Rights { write: true, delete_others: false, threads: true };

/// The timeline as the adapter follows it: every change seen, none skipped.
struct Followed<S> {
    items: Vector<Arc<TimelineItem>>,
    changes: S,
    keys: Keys,
}

impl<S: Stream<Item = Vec<VectorDiff<Arc<TimelineItem>>>> + Unpin> Followed<S> {
    async fn until(&mut self, me: &UserId, ok: impl Fn(&Window) -> bool) -> Window {
        loop {
            self.items.iter().for_each(|i| self.keys.learn(i));
            let messages = translate::messages(self.items.iter(), 0..self.items.len(), &self.keys, me, RIGHTS, false, &|_| None);
            let w = Window { messages, older: Older::More, read_to: None };
            check::window(&w).unwrap();
            if ok(&w) {
                return w;
            }
            match tokio::time::timeout(Duration::from_secs(5), self.changes.next()).await {
                Ok(Some(diffs)) => {
                    for diff in diffs {
                        diff.apply(&mut self.items);
                        self.items.iter().for_each(|i| self.keys.learn(i));
                    }
                }
                _ => panic!("never got there:\n{}", text_ui::render(&w)),
            }
        }
    }
}

#[tokio::test]
async fn a_matrix_timeline_translates() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let me = client.user_id().unwrap().to_owned();
    let (room_id, bob) = (room_id!("!r0"), user_id!("@bob:localhost"));
    let room = server.sync_joined_room(&client, room_id).await;
    server.mock_room_state_encryption().plain().mount().await;
    let sender = room.timeline().await.unwrap();
    let (items, changes) = sender.subscribe().await;
    let mut timeline = Followed { items, changes: Box::pin(changes), keys: Keys::default() };

    let f = EventFactory::new().room(room_id).sender(bob);
    server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(room_id)
                .add_timeline_event(f.text_msg("helo").event_id(event_id!("$1")))
                .add_timeline_event(f.text_msg("a reply").reply_to(event_id!("$1")).event_id(event_id!("$2")))
                .add_timeline_event(f.text_msg("wrong room").event_id(event_id!("$3")))
                .add_timeline_event(
                    f.text_msg("* hello")
                        .edit(event_id!("$1"), RoomMessageEventContent::text_plain("hello").into())
                        .event_id(event_id!("$4")),
                )
                .add_timeline_event(f.reaction(event_id!("$1"), "👍").event_id(event_id!("$5")))
                .add_timeline_event(f.redaction(event_id!("$3")).event_id(event_id!("$6"))),
        )
        .await;
    let w = timeline.until(&me, |w| w.messages.len() == 3 && w.messages[2].body == Body::Deleted).await;
    assert_eq!(w.messages[0].body, Body::text("hello"));
    assert!(w.messages[0].edited);
    assert_eq!(w.messages[0].reactions, [Reaction { emoji: "👍".into(), count: 1, mine: false }]);
    assert_eq!(w.messages[1].reply_to.as_ref().unwrap().key.as_ref(), Some(&w.messages[0].key));

    // Our own message keeps its row while its Matrix id changes from local to the server's.
    server.mock_room_send().with_delay(Duration::from_millis(400)).ok(event_id!("$7")).mount().await;
    sender.send(RoomMessageEventContent::text_plain("from us").into()).await.unwrap();
    let queued = timeline.until(&me, |w| w.messages.len() == 4).await;
    assert_eq!(queued.messages[3].sent, Some(Sent::Queued));
    let sent = timeline.until(&me, |w| w.messages[3].sent == Some(Sent::Accepted)).await;
    println!("{}", text_ui::render(&sent));
    assert_eq!(queued.messages[3].key, sent.messages[3].key);

    // And once the server's copy comes back through sync.
    let echo = EventFactory::new().room(room_id).sender(&me);
    server.sync_room(&client, JoinedRoomBuilder::new(room_id).add_timeline_event(echo.text_msg("from us").event_id(event_id!("$7")))).await;
    let synced = loop {
        let w = timeline.until(&me, |w| w.messages.len() == 4).await;
        if timeline.items.iter().filter_map(|i| i.as_event()).all(|e| !e.is_local_echo()) {
            break w;
        }
        let diffs = tokio::time::timeout(Duration::from_secs(5), timeline.changes.next()).await.unwrap().unwrap();
        diffs.into_iter().for_each(|d| d.apply(&mut timeline.items));
    };
    assert_eq!(queued.messages[3].key, synced.messages[3].key, "the row's key changed when sync returned it");
}
