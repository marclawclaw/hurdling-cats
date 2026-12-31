# Freenet for Hurdling Cats

An adapter for [River](https://github.com/freenet/river), the group chat on Freenet, and its settings app. It reads and
writes River rooms through a Freenet node on this computer, which
[freenet_node_module](https://github.com/marclawclaw/freenet-logos-module) runs. That is a module of its own, which has to be
installed too.

**It has never been on the real Freenet.** Its tests use real nodes in local mode, which have no network, and River's own
`riverctl` as the other person. What only a first real try can show: how long making and joining a room takes, what is
lost when two people write at once, and how a node behaves that has just started. That is why there is a `NO_RELEASE` here.

## Notice: licence

Our code is under MIT or Apache-2.0, as in the rest of the repository. The adapter's package also contains River's and
Freenet's libraries and River's room contract, under the LGPL-3.0 only and the LGPL-2.1 only: see [LICENSE](LICENSE). So
whoever passes the package on must pass on that file, and the complete source to build the adapter with other versions of
those libraries. `ci/release.sh legal` packs both. freenet_node_module contains Freenet's own program, under the AGPL-3.0:
its package has the licence, and its README says where the source is. The hub and the chat app contain none of these libraries. This is not
made, supported or endorsed by the Freenet project.

## First try

1. Start `./dogfood.sh`, which has all that is needed. For another Basecamp that has Hurdling Cats, build
   `freenet_node_module-lgx` and `lgx` of `./protocols/freenet/adapter` and `lgx` of `./protocols/freenet/settings` with
   `nix build`, and install the three files in this order.
2. Open "φ Freenet Settings", choose your name in rooms and press "Add to Hurdling Cats". The node starts then. "State" says
   "Connected to Freenet" once it has found others.
3. Make a room under "New chat" with "Make a group instead", and give one person an invitation from the room's details.
   They can open it in River. Or paste an invitation that you got under "New chat".
4. Use a room that doesn't matter first.

## How it works

- A room's id here is its owner's key. The address of its contract changes when River changes the code of rooms.
- The adapter keeps one connection to the node for each room. It merges what it gets with River's own code, signs what
  you write, and keeps everything it has seen in `rooms.db`, a SQLCipher file. The key is in the system keyring, or in a
  file beside it if there is none, which the settings app says.
- The node runs from when Hurdling Cats first shows the rooms, and from the start once there is a room. It ends with the
  adapter. Before it has found others, the adapter doesn't use it: a message would count as sent and be nowhere. If the
  person gives the address of another node, that one is used, and ours ends.
- A node answers "OK" even to a message that the room's contract drops. So a message counts as sent only when it is in
  the room as the node then has it, and as failed when it isn't. "Sent" doesn't mean that another person's node has it.
- River forgets members who have nothing left among a room's newest messages, mostly in public rooms. The adapter joins
  them again with the invitation it kept, when they next write.
- In a private room that you own, the adapter makes a new key when somebody joins or is removed, as River does.
- River's author signs which room contract is the newest. If that is newer than ours, rooms turn read-only until an
  update, so that nobody writes where nobody reads. [How to update it](adapter/rust-lib/core/river/README.md).

## What is missing

- River's direct messages between two members of a room. They don't show.
- Making public rooms, and joining the ones that let people in without an invitation. Changing a room's name or
  rules, removing people, and naming deputies: use River for these. Being removed shows.
- Pictures and files.
- What was written while this computer was off, beyond the room's newest 100 messages. The chat says that some are gone.
- An invitation works only while the one who made it is a member. If somebody else joins a private room first, the room's
  key changes, and whoever comes later can't write until the owner's app has been online.
- Moving to another device. You are somebody else in every room, with a key that is only here. The same goes for River:
  a room you have there doesn't show here without an invitation.
- With another node of your own, "Connected" only means that it answers, not that it has found others.

## Tests

- `cargo test` in `adapter/rust-lib/core`: a made-up node that runs River's own rules, and the conformance suite.
- `experiments/freenet/live.sh`: a real node and `riverctl`, where nothing but this computer can be reached. It needs both
  programs, and says that it is skipped without them:

  ```sh
  build() { nix build --impure --no-link --print-out-paths --file experiments/freenet/programs.nix \
    --argstr nixpkgs "$(repo=$PWD bash -c 'source ci/lib.sh; echo "$nixpkgs"')" "$1"; }
  HC_FREENET_NODE=$(nix build --no-link --print-out-paths ./protocols/freenet/adapter#freenet)/bin/freenet HC_RIVERCTL=$(build riverctl)/bin/riverctl ./check.sh rust freenet
  ```

- `adapter/try-in-logos.sh`: the packages in a Logos daemon, with two nodes that find each other.
- `settings/tests/run.sh`: the settings app.
