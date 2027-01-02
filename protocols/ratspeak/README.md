# Ratspeak for Hurdling Cats

An adapter for [Ratspeak](https://ratspeak.org), private messages over [Reticulum](https://reticulum.network), and its
settings app. It chats with people on Ratspeak, and should with other apps for LXMF messages, such as Sideband. A Ratspeak node
on this computer does the work, which [ratspeak_node_module](https://github.com/marclawclaw/ratspeak-logos-module) runs.
That is a module of its own, which has to be installed too.

**It has never been on a real Reticulum network.** Its tests use real nodes on one computer, with Ratspeak's own
`ratspeakctl` as the other person. What only a first real try can show: how long messages take through servers and over
several hops, what happens when the other person is offline for long, the local network, and other LXMF apps. That is why
there is a `NO_RELEASE` here.

## Notice: licence

Our code is under MIT or Apache-2.0, as in the rest of the repository. The adapter contains none of Ratspeak's code: it speaks
to the node over a socket. ratspeak_node_module contains Ratspeak's own program. **Its package is for non-commercial use only**,
and its README says why. This is not made, supported or endorsed by the Ratspeak project.

## First try

1. Build `ratspeak_node_module-lgx` and `lgx` of `./protocols/ratspeak/adapter` and `lgx` of `./protocols/ratspeak/settings`
   with `nix build`, and install the three files in this order in a Basecamp that has Hurdling Cats.
2. Open "φ Ratspeak Settings", choose your name and save. The node starts then and makes your address, in a few seconds.
3. Connect to a server: choose one from the list, or type the `host:port` of another Reticulum server for TCP. Whoever runs it
   sees your IP address, so nothing connects before you choose. The other person can be on another server, as long as the two
   are connected to each other. Or turn on the local network, if you share one.
4. Press "Add to Hurdling Cats". Paste somebody's address under "New chat", or give them yours.

## What works

- Chats with one person: sending, replies, reactions, and how far a message went. Strangers who write show up too.
- Unread counts that only reading takes away.
- Your name and address, connections to servers, and the local network, in the settings app.
- Public servers to choose from: Ratspeak's own, and those of the community that its app offers too. Our copy of that list is
  [servers.rs](adapter/rust-lib/core/src/servers.rs), which says how to keep it up to date.
- Finding more servers, which those who run them announce in the network. It is off until asked for, and so is connecting to
  a few of them automatically. Reticulum announces a server every 6 hours unless told otherwise, so finding them takes time.

## How it works

- The adapter speaks Ratspeak's [host protocol](https://github.com/ratspeak/ratspeak-core/blob/v1.0.3/docs/host-protocol.md)
  ([wire.rs](adapter/rust-lib/core/src/wire.rs)). It says that it is Ratspeak's own messenger, and for changing connections
  its network app: the protocol has no kind for other apps yet, and the node is ours alone.
- The node keeps the messages, encrypted. The adapter keeps a copy in memory only, and reads it again when the node says
  that something changed or was missed, and when it connects anew. On disk it has only a note that there is an address, so that
  the node runs from the start and messages can arrive.
- The node remembers our id of each message we send, and sends nothing for one that it has. The id is made from the
  request, so asking again is safe, even after a restart.
- The node can only mark a whole chat read. The adapter remembers which messages are unread, and tells the node once none
  is. After a restart, some that you had read can be unread again, never the other way around. One gap is left: a message that
  comes in the moment between the last look and marking the chat read counts as read after the next restart. Until then
  it shows as unread.
- "Sent" means that the message left. "Accepted" means that a propagation node keeps it for the other person.
- A reply shows what it answers only if that message is here. What others claim that you wrote isn't shown.

## What is missing

- Channels, voice and games. A move in a game shows as such.
- Pictures, files and voice messages: only their names show.
- Choosing a propagation node, which keeps messages while the other person is offline.
- Messages before a chat's newest 100. The chat says that some are gone, though the node has them.
- Ratspeak's threads within a chat: their messages show in the chat, and a reply goes to the right thread.
- A backup of your address, or moving it to another device. If you lose the profile, you lose it.
- Radios on USB or Bluetooth.
- Letting others connect to this computer. That would help two people who share a VPN, or one whose computer can be reached.
- Blocking somebody. "Leave" deletes a chat here, and it comes back when they write again.

## Tests

- `cargo test` in `adapter/rust-lib/core`: a made-up node that speaks the protocol, and the conformance suite.
- `experiments/ratspeak/live.sh`: two real nodes, where nothing but this computer can be reached. It needs the node's programs,
  and says that it is skipped without them:

  ```sh
  programs=$(nix build --no-link --print-out-paths ./protocols/ratspeak/adapter#ratspeak)/bin
  HC_RATSPEAKD=$programs/ratspeakd HC_RATSPEAKCTL=$programs/ratspeakctl ./check.sh rust ratspeak
  ```

- `adapter/try-in-logos.sh`: the packages in a Logos daemon, chatting with another node through the hub.
- `settings/tests/run.sh`: the settings app.

The local network was tried only where there is none, which the settings app then says.

## Before the first release

- Ask the Ratspeak project whether other apps may send people to its servers.
- Try it on the real network: two people, on different internet connections and servers, starting from nothing.
