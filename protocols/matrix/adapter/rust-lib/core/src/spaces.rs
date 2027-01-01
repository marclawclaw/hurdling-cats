//! The account's spaces: from the state of those joined, and from what the server says about rooms in them
//! that aren't.

use crate::{
    interface::contract::{Conversation, ConversationState, Invites, Kind, Leaving, Section, Space},
    session::{ENCRYPTED, UNKNOWN},
};
use matrix_sdk::{
    Client, HttpError, RoomState,
    deserialized_responses::RawSyncOrStrippedState,
    ruma::{
        OwnedRoomId, OwnedServerName, RoomId,
        api::client::space::{SpaceHierarchyRoomsChunk, get_hierarchy},
        events::space::child::{HierarchySpaceChildEvent, SpaceChildEventContent},
        events::space_order::SpaceOrderEventContent,
        room::{JoinRuleSummary, RoomType},
        serde::Raw,
    },
};
use std::collections::{HashMap, HashSet};

/// How many rooms of one joined space the server is asked about. Those after them are shown only once joined.
const MOST: u32 = 100;
/// The rooms in a space, and those in its subspaces, which we may not have joined.
const DEPTH: u32 = 2;

#[derive(Default)]
pub struct Spaces {
    /// Those joined, in the order the person gave them.
    joined: Vec<(OwnedRoomId, Node)>,
    /// What the server said, by the joined space it was asked about.
    found: HashMap<OwnedRoomId, Vec<SpaceHierarchyRoomsChunk>>,
    /// Made from the above.
    pub outline: Outline,
}

#[derive(Clone, Default, PartialEq)]
pub struct Outline {
    pub spaces: Vec<Space>,
    /// Every room in them, joined or not.
    pub rooms: HashSet<String>,
    pub joinable: HashMap<OwnedRoomId, Joinable>,
}

/// A room that is open to us.
#[derive(Clone, PartialEq)]
pub struct Joinable {
    pub conversation: Conversation,
    /// Servers to join it through.
    pub via: Vec<OwnedServerName>,
}

#[derive(Clone, PartialEq)]
pub struct Node {
    name: String,
    children: Vec<HierarchySpaceChildEvent>,
}

impl Node {
    /// Children that name no servers don't count, and neither do those that can't be read.
    fn new(name: String, children: impl IntoIterator<Item = Raw<HierarchySpaceChildEvent>>) -> Self {
        let mut children: Vec<_> =
            children.into_iter().filter_map(|c| c.deserialize().ok()).filter(|c| !c.content.via.is_empty()).collect();
        // Its own order is the specification's.
        children.sort();
        Node { name, children }
    }
}

fn name(chunk: &SpaceHierarchyRoomsChunk) -> Option<String> {
    let s = &chunk.summary;
    s.name.clone().filter(|n| !n.trim().is_empty()).or(s.canonical_alias.as_ref().map(|a| a.alias().to_owned()))
}

/// Reads the joined spaces from what is held of them, in the order the person gave them.
pub async fn read(client: &Client) -> Vec<(OwnedRoomId, Node)> {
    let mut spaces = Vec::new();
    for room in client.joined_space_rooms() {
        let children = room.get_state_events_static::<SpaceChildEventContent>().await.unwrap_or_default();
        let children = children.into_iter().filter_map(|c| match c {
            RawSyncOrStrippedState::Sync(raw) => Some(raw.cast_unchecked()),
            RawSyncOrStrippedState::Stripped(_) => None,
        });
        let name = room.display_name().await.map(|n| n.to_string()).unwrap_or_default();
        let order = room
            .account_data_static::<SpaceOrderEventContent>()
            .await
            .ok()
            .flatten()
            .and_then(|o| o.deserialize().ok())
            .map(|o| o.content.order);
        spaces.push(((order.is_none(), order, room.room_id().to_owned()), Node::new(name, children)));
    }
    // Those without an order come last.
    spaces.sort_by(|(a, _), (b, _)| a.cmp(b));
    spaces.into_iter().map(|((_, _, id), node)| (id, node)).collect()
}

/// Asks the server what is in a joined space. Rooms it doesn't let us see are missing.
pub async fn ask(client: &Client, space: &RoomId) -> Result<Vec<SpaceHierarchyRoomsChunk>, HttpError> {
    let mut request = get_hierarchy::v1::Request::new(space.to_owned());
    request.limit = Some(MOST.into());
    request.max_depth = Some(DEPTH.into());
    let mut rooms = client.send(request).await?.rooms;
    rooms.truncate(MOST as usize);
    Ok(rooms)
}

impl Spaces {
    /// Answers the spaces that are new or have other rooms than before.
    pub fn set_joined(&mut self, client: &Client, joined: Vec<(OwnedRoomId, Node)>) -> Vec<OwnedRoomId> {
        let changed = joined.iter().filter(|s| !self.joined.contains(s)).map(|(id, _)| id.clone()).collect();
        self.found.retain(|id, _| joined.iter().any(|(j, _)| j == id));
        self.joined = joined;
        self.arrange(client);
        changed
    }

    pub fn set_found(&mut self, client: &Client, space: OwnedRoomId, rooms: Vec<SpaceHierarchyRoomsChunk>) {
        self.found.insert(space, rooms);
        self.arrange(client);
    }

    pub fn joined(&self) -> Vec<OwnedRoomId> {
        self.joined.iter().map(|(id, _)| id.clone()).collect()
    }

    fn arrange(&mut self, client: &Client) {
        let state = |id: &RoomId| client.get_room(id).map(|r| r.state());
        let open = |chunk: &SpaceHierarchyRoomsChunk| match &chunk.summary.join_rule {
            JoinRuleSummary::Public => true,
            JoinRuleSummary::Restricted(r) | JoinRuleSummary::KnockRestricted(r) => {
                r.allowed_room_ids.iter().any(|id| state(id) == Some(RoomState::Joined))
            }
            _ => false,
        };
        // What we have joined is known better from its own state.
        let mut nodes: HashMap<OwnedRoomId, Node> = HashMap::new();
        let mut rooms = HashMap::new();
        for chunk in self.found.values().flatten() {
            let id = chunk.summary.room_id.clone();
            if chunk.summary.room_type == Some(RoomType::Space) {
                // Asked about from further up, a space may come without its rooms.
                let node = Node::new(name(chunk).unwrap_or_default(), chunk.children_state.iter().cloned());
                if nodes.get(&id).is_none_or(|known| known.children.len() < node.children.len()) {
                    nodes.insert(id, node);
                }
            } else {
                rooms.insert(id, chunk);
            }
        }
        nodes.extend(self.joined.iter().cloned());

        let inner: HashSet<&RoomId> =
            self.joined.iter().flat_map(|(id, node)| node.children.iter().map(|c| &*c.state_key).filter(move |c| c != id)).collect();
        let (top, below): (Vec<&OwnedRoomId>, Vec<_>) = self.joined.iter().map(|(id, _)| id).partition(|id| !inner.contains(&***id));
        let mut outline = Outline::default();
        let mut shown = HashSet::new();
        for id in top.into_iter().chain(below) {
            // Only spaces that contain each other in a circle are left when their turn comes.
            if inner.contains(&**id) && shown.contains(id) {
                continue;
            }
            let (mut sections, mut seen) = (Vec::new(), HashSet::new());
            section(&nodes, id, None, &mut seen, &mut sections);
            shown.extend(seen);
            outline.spaces.push(Space { id: id.to_string(), name: nodes[id].name.clone(), sections });
        }
        for child in shown.iter().filter_map(|id| nodes.get(id)).flat_map(|n| &n.children) {
            let id = &child.state_key;
            outline.rooms.insert(id.to_string());
            let Some(chunk) = rooms.get(id).filter(|c| open(c) && state(id) != Some(RoomState::Banned)) else { continue };
            let joinable =
                outline.joinable.entry(id.clone()).or_insert_with(|| Joinable { conversation: conversation(chunk), via: Vec::new() });
            for server in &child.content.via {
                if joinable.via.len() < 5 && !joinable.via.contains(server) {
                    joinable.via.push(server.clone());
                }
            }
        }
        self.outline = outline;
    }
}

/// Adds the rooms directly in a space, then each space in it.
fn section(
    nodes: &HashMap<OwnedRoomId, Node>,
    id: &RoomId,
    name: Option<String>,
    seen: &mut HashSet<OwnedRoomId>,
    sections: &mut Vec<Section>,
) {
    let Some(node) = nodes.get(id) else { return };
    seen.insert(id.to_owned());
    let (spaces, rooms): (Vec<_>, Vec<_>) = node.children.iter().map(|c| &c.state_key).partition(|c| nodes.contains_key(*c));
    sections.push(Section { name: name.clone(), conversations: rooms.into_iter().map(|r| r.to_string()).collect() });
    for space in spaces {
        if !seen.contains(space) {
            let below = &nodes[space].name;
            section(nodes, space, Some(name.as_ref().map_or(below.clone(), |n| format!("{n} / {below}"))), seen, sections);
        }
    }
}

fn conversation(chunk: &SpaceHierarchyRoomsChunk) -> Conversation {
    Conversation {
        id: chunk.summary.room_id.to_string(),
        name: name(chunk).unwrap_or_default(),
        kind: Kind::Channel,
        peer: None,
        state: ConversationState::Joinable,
        // Few servers tell, and leaving it out doesn't mean "no".
        security: if chunk.summary.encryption.is_some() { ENCRYPTED } else { UNKNOWN }.into(),
        unread: 0,
        mentions: 0,
        unread_threads: 0,
        marked_unread: false,
        activity_ms: 0,
        preview: None,
        invites: Invites::None,
        can: vec![],
        inviters: None,
        leaving: Leaving::None,
        changing: vec![],
        text_only: false,
        disappearing: None,
    }
}
