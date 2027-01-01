# Hurdling Cats: plan

A chat app for privacy-focused and peer-to-peer messengers, on Basecamp. Status, 2026-12-30: the hub, the chat app and
five adapters exist, on contract 0.8. Logos Chat works on `logos.dev`, Matrix on local servers, Freenet on nodes that only
find each other, Ratspeak between nodes on one computer, Signal with Signal's own mock server. How the chat app behaves is in [ui/DESIGN.md](ui/DESIGN.md).

## Goal

One Basecamp app that shows conversations from several chat protocols side by side. Matrix and Logos
Chat come first, then Freenet's River, then other decentralised chats. Adding a protocol must not
require changing the chat UI. Each protocol brings its own settings app.

Not goals:

- **Messengers that aren't about privacy.** A protocol belongs here if it encrypts end to end, or if people reach each other
  without one company's servers in between. Discord was here for a while, and was taken out for this reason.
- **Bridging.** Messages are never relayed from one protocol to another.
- **A common encryption layer.** Each protocol keeps its own, and the UI says what it is.
- Calls, and running a Matrix homeserver.

## Architecture

```
 hurdling_cats_ui  ---- "open settings" (Basecamp intent) ---->  one settings app per protocol
      |  merged chats                                             login, devices, keys
 hurdling_cats_module     the hub                                          |
      |  chat_provider: the shared contract                                | the adapter's own API
      +-- hurdling_cats_logos_module    ->  phi_chat_module             <--+
      +-- hurdling_cats_matrix_module   ->  matrix-rust-sdk             <--+
      +-- hurdling_cats_freenet_module  ->  freenet_node_module         <--+
      +-- hurdling_cats_ratspeak_module ->  ratspeak_node_module        <--+
```

The rule that makes this work: **share only what reading and writing chats needs. Everything else
belongs to the protocol's own app.** Each protocol ships an adapter module with two faces, the shared
contract for the hub and its own API for its settings app.

Separate adapter modules because each runs in its own process, so a crash stays contained, their large
crypto dependencies never have to resolve together, and Freenet's LGPL crates stay out of the hub.
`logos-signer-manager-module` binds many signer modules the same way, through `interface_dependencies`.

### Who owns what

| | Owns | Does not own |
|---|---|---|
| Chat UI | Merged list, threads, composer, drafts, making groups and inviting | Any protocol name in an `if` |
| Settings app | Login, device verification, key recovery, network options | Showing chats |
| Hub | Account registry, conversation index, pins, mutes, local names | Message history, protocol keys |
| Adapter | Protocol session, keys, history, read position, unsent messages, translation to the common model | Cross-account state |

The hub does not copy message bodies: another plaintext copy is another thing to leak. Adapters keep
history, since River prunes it (see Evidence).

## Settings through intents

| Need | Intent | Why |
|---|---|---|
| Add an account | `chat.account.add`, provided by every settings app | Basecamp's chooser becomes the "which protocol?" picker, and can offer catalogue apps that aren't installed |
| Connect an adapter | `chat.adapter.register`, provided by `hurdling_cats_ui`, requested by the settings app | The user installs an adapter and its settings app, then confirms the connection in Hurdling Cats. See below |
| Write to somebody, or join their group, from a link | `chat.contact.add` and `chat.group.join`, provided by `hurdling_cats_ui` and open to links | `basecamp://intent/…` works wherever a link does. The person always confirms, as anybody can make one |
| Settings for a known account | `basecamp.apps.launch` with the settings app's name, which the adapter reports | Goes straight there with no chooser, and works for protocols we have never heard of |
| "This chat needs attention" (verify a device, accept a key) | Same launch, from a banner whose text the adapter supplies | The chat UI needs no protocol-specific screens |

Why not an intent per protocol, such as `chat.matrix.settings`: an app must list the intents it `uses`
at build time, so every new protocol would need a hub release. App-to-app requests also always show a
chooser, even with one provider. The cost of `apps.launch` is that it carries only the app name. To open
at the right account or room, the hub tells the adapter first and the settings app reads it from there.

Basecamp's intents doc says module names are not yet signed, so an adapter must not trust an intent to
prove who asked.

### Connecting an adapter

Every adapter connects this way, ours included, so the hub needs no list of known protocols:

1. The user installs the settings app, which depends on its adapter module. Opening it loads both.
2. The user presses "Add to Hurdling Cats". The settings app requests `chat.adapter.register` with the
   adapter's module name. Basecamp shows its chooser, then brings Hurdling Cats forward.
3. Hurdling Cats asks the adapter for `provider_info` and shows a confirmation: protocol, module name,
   the requesting app, and what connecting allows (reading and sending in that protocol's chats). It
   refuses if the contract version is unsupported, or if the settings app named by the adapter is not
   the `requesterName` Basecamp supplied.
4. On yes, the UI tells the hub, which stores the module name and binds to it. The hub accepts
   registration only from `hurdling_cats_ui`, so a module cannot skip the confirmation by calling it.
5. The user can disconnect an adapter in Hurdling Cats. That removes its chats from the merged list and
   leaves the protocol account alone.

When the user starts from Hurdling Cats instead, the settings app returns the module name in its answer
to `chat.account.add`, and step 3 follows without a second chooser. That path has no `requesterName` to
compare, because Basecamp does not tell a requester who answered.

The confirmation covers the adapter, not each account. Accounts added to it later appear by themselves.
Names are unsigned, so the confirmation records the user's choice and does not prove who wrote the
adapter; the dialog must not suggest otherwise.

## The common model

The code is in [`interface/src/lib.rs`](interface/src/lib.rs). The decisions that carry it:

1. **Adapters serve windows, not change logs.** The hub asks for a slice of a conversation, gets
   finished rows, and asks again when told it changed. Edits, reactions and deletions are already
   merged in, as all three protocols' own clients do. No ordering or replay logic crosses processes.
2. **What you can do is listed on each message** (`can: reply, edit, delete, react`). It varies by
   message, not only by protocol.
3. **Nothing is dropped silently.** `Unsupported` says what it was; `Locked` means undecryptable.
4. **Send state is honest.** `HandedOff` means the network will tell us no more.
5. **Missing history has a reason:** more to load, the start, or gone for good.
6. **A row's key is the adapter's,** and stays put while a sent message gets its final id.

## Evidence

[`experiments/`](experiments) translates each protocol into the model. One plain-text UI, with no
protocol names in it, then shows all three. All tests pass.

| | Tested against | Text | Reply | Edit | React | Delete | Unreadable |
|---|---|---|---|---|---|---|---|
| Matrix | Real SDK 0.21 timeline, its mock homeserver; text also on a real one | yes | yes | yes | yes | yes | mapped, untested |
| River | Real `river-core` 0.8 signed messages | yes | yes | yes | yes | yes | yes |
| Logos | Record copied from the 0.4.1 contract | yes | no API | no API | no API | no API | no API |

What it changed:

- **River prunes.** Rooms keep the newest 100 messages by default, so its adapter must archive what it
  sees or history disappears. Whether to keep what the network dropped is a setting.
- **Logos gives received messages no id.** The adapter builds one from sender, time and text. Replies
  and reactions there need upstream work.
- **Login left the contract.** River has no global account: an invitation carries a signing key for
  one room. A shared login flow would have been fiction; settings apps remove the need.

**Verdict:** the abstraction holds for reading and writing chats, and for making groups and inviting to
them, but not for identity and trust. Not yet tried: sending through the contract, the merged conversation
list, and any of it across module boundaries.

## The `chat_provider` contract

| Group | Methods |
|---|---|
| Info | `provider_info`: interface version, protocol name, settings app name |
| Read | `accounts`, `conversations`, `window(conversation, before, limit)`, `members`, `spaces`, `threads`. `image(conversation, key)` fetches a picture or a file |
| Write | `act`: send, with a picture, a file or a voice message or without, retry, edit, delete, react, start a thread, mark read or unread |
| Start | `open_chat(address)`, `accept_invite`, `leave`, `create_group(name)`, `invite(conversation, addresses)`, `invite_link(conversation)`. A conversation says in `invites` which of the two it takes, if any, and an account in `new_groups` what a group it makes will take: addresses in Matrix, a link in Freenet, when it is there, and either in Logos Chat |
| Run a group | `manage(conversation, change)`: rename, who may invite, make or unmake an admin, remove somebody, how long new messages stay (also in a direct chat). What is possible now is in the `can` of the conversation and of each member, and a conversation says in `leaving` what `leave` does to it. So far the mock has all of it and Matrix all but reading a group after leaving it; the others offer none |
| Events | `changed(conversation)`, `conversations_changed(account)`, `accounts_changed`. What needs attention is part of an account's state |

- **Events carry no content.** The signer manager's source notes that the event plane is
  unauthenticated, so an event only says what to re-read.
- **Callers are checked** with the SDK's `current_caller()`: the hub on the shared contract, the
  protocol's own settings app on the rest. An app with a `"backend": "module"` calls as
  `<app>_backend`, one without as `<app>`.
- **A thread is a conversation** with its own id, which the list leaves out. It is read, written to and marked
  like any other. A protocol without threads never offers one.
- **A message goes out once.** Asked again with the same `request`, an adapter answers and sends nothing, until it stops
  and forgets. So each start is a `run` with its own id, a send names the run it is meant for, and no other takes it. After
  that only the person sends it again, and is told that this may repeat it.
- **Marking unread works everywhere.** Where a protocol can't, the hub remembers the mark, in its own file.
- **An invitation link is a secret,** as whoever has it can use it. It is never logged, put in an error or saved by
  the UI. `open_chat` takes one where the protocol has them, and an account may then have no address of its own.
- **A space is a named list of conversations,** in sections. It covers Matrix spaces.
- **Known gaps:** a joined space can't be left; "read by the other person" can't be told; a failed edit or
  deletion can't be shown on its message; threads have no name of their own.
- **Stay at 0.x** until the Logos and Matrix adapters both work in Basecamp.

## Adapters

### Logos Chat

Wraps `phi_chat_module`, [our fork](https://github.com/marclawclaw/logos-chat-module) of Logos' `chat_module`. Its README
lists what differs. It is from upstream's development branch after 0.4.1.
Thin translation, but these behaviours shape it:

- **Chats and groups go on after a restart**, with what was written meanwhile as far as Logos' store nodes still have it.
  Conversations from before the fork kept them, and a one-to-one chat whose other side restarted in Logos' released
  app, can still come as a series of sessions. They are shown as one chat.
- **The account is our own**, in `phi_chat_module`'s folder, and not shared with the stock Chat app. The adapter
  still never calls `shutdown`: another app may use the module.
- **What became of a message is reported:** handed off, sent, delivered or failed. To Logos' released app "delivered"
  comes only once they write back. If that app restarts, what we send is lost silently until they write again
  ([#124](https://github.com/logos-co/logos-chat-module/issues/124)).
- **Groups don't work with Logos' released chat module, 0.4.1.** Our fork follows Logos' development version, whose
  group protocol is newer. `tests/interop/run.py` in the fork checks it.
- **Changes to a group are slow:** about two minutes to apply in GroupV3, and another member's change can win. Show them as
  pending, and say so when one didn't happen.
- **Replies, reactions, pictures, files and voice messages only reach our fork**, and apps that know its message envelope. Logos' released app
  would show garbled text, so they aren't offered in a chat with it (`Conversation::text_only`).
- **Several identities**, also throwaway ones, in one module. They share one network node, so they can be linked.
- **Hiding where one writes from** is one setting for all of them, because there is one node. Nothing is sent while it
  can't be honoured.
- **Edits, deletions and disappearing messages are our own additions**, as typed messages that point at the message they change, and an optional
  timer in the message envelope. Logos has neither. The module keeps only what its author sent about a message, the latest
  edit wins, and a deletion is final. What an edited or deleted message says of its delivery is about the change.
  A message with a timer is erased by the module, not by the adapter, which tells it what was read.
- **Private networks** come from an invitation, which `phi-community-server` in the fork writes. The fork keeps an account and
  chats for each network, so the adapter keeps its own state for each too. There is one network node, started once, so
  another network comes with the next start of Basecamp. A way to take the invitation back doesn't exist yet.
- **Small pictures, files and voice messages only**. A message over about 3 KB doesn't fit Logos' mixnet and goes
  outside it, which shows the other servers more about who sends. So a picture is made to fit 40 KB and sent in up to
  35 pieces of 1,200 bytes, with the piece format of LIP 243 ([nim-segmentation](https://github.com/logos-messaging/nim-segmentation)) in
  our fork's typed messages (`core/src/pieces.rs`). This is our own addition: Logos
  has no message type for any of them. The content types are `application/x-hurdling-cats-image` and
  `application/x-hurdling-cats-file`, and a voice message is a file with a duration. Versions of Hurdling Cats that don't know the second
  show nothing. A picture with a lost piece says how many came. There are no spare pieces yet: add them if
  measurements on the public networks show losses. Anything larger would need Logos Storage, which shows the sender's
  IP address, so they wait.
- **Network.** `delivery_module` 0.4 needs its RLN modules installed on every network, and `logos.test`
  also needs an RLN membership. Develop on `logos.dev`, which runs without RLN.
- **Pin exact commits** of the fork: upstream's API still changes.

### Matrix

Uses `matrix-sdk` and `matrix-sdk-ui` 0.21 (Apache-2.0, needs Rust 1.96). It is the most demanding
adapter and the real test of the model.

`matrix-sdk` is carried in the repository with a fix for
[a bug](https://github.com/matrix-org/matrix-rust-sdk/issues/7661) that stops an account from getting messages.
Its `HURDLING-CATS.md` says when to drop it.

- **Login:** OAuth device code, added in 0.21. The user opens a link and enters a code, so there is no
  callback server. Fall back to password where the homeserver lacks it.
- **Sync:** the UI crate's room list and timeline. It keeps the merged timeline itself, so a window is a
  slice of it.
- **Encryption:** verification by emoji and key-backup recovery belong in the first release, in the
  settings app. Without
  them, encrypted history looks broken on a new login.
- **First version:** direct chats, rooms, text, replies, edits, reactions, deletions, images.
  Videos and other files show as their names.

### Signal

- A linked device, as Signal Desktop is, through presage. No official library exists for this.
- **AGPL-3.0,** so it stays in its own directory. It is released with its licence and complete source, which
  `ci/release.sh` packs.
- Disappearing messages are honoured: a chat stays read-only until its timer is known.

### Freenet (River)

[`protocols/freenet`](protocols/freenet/README.md), on `river-core`. Tested with real nodes in local mode and `riverctl`
as the other person. Next, the real Freenet.

- **Conversation ids** are the room owner's key: contract keys change when River updates its contract. We ship that
  contract, and stop writing when River's author has signed a newer one.
- **A node says yes to messages that the contract drops.** So the adapter calls a message sent only once it is in the room.
- **Needs a running Freenet node.** [`freenet_node_module`](https://github.com/marclawclaw/freenet-logos-module) runs one
  while there are rooms or the hub reads them, and not before. A person can use another one of their own instead.
- **Moving fast.** freenet-core reached 1.0.0 on 25 December, and River desktop is still pre-release. Each new room
  contract needs a release of ours.
- **LGPL libraries.** The package goes out with their licences and its complete source, which `ci/release.sh` packs.

### Ratspeak

[`protocols/ratspeak`](protocols/ratspeak/README.md): private messages (LXMF) over Reticulum. Tested with real nodes on one
computer and `ratspeakctl` as the other person. Next, a real Reticulum network and another LXMF app.

- **The node does the work.** [`ratspeak_node_module`](https://github.com/marclawclaw/ratspeak-logos-module) runs it, and the
  adapter speaks to its socket. None of Ratspeak's code is in the adapter.
- **For non-commercial use only**, because of the licence of two crates in the node. Voice is left out: the licence of its
  library allows no use outside Ratspeak.
- **Sending twice is safe.** The node knows our id of each message, also after a restart.

### Later candidates

Nostr, XMPP, SimpleX, Briar, Tox and Session. Nostr is probably the best fourth: mature Rust
libraries, and its relay model stresses different parts of the contract. None has been assessed yet.

## UI

- Fork the QML components of `logos-chat-ui` (MIT/Apache) and use `logos-design-system`.
- One list with account filters. Every conversation shows its protocol and encryption state, and the
  composer always shows which account is sending.
- Show the native address next to display names. Logos names are self-chosen, so they prove nothing.
- Use `"backend": "module"`. The older `ui-host` backend is deprecated. Basecamp 0.4.2 hands a clicked link only to
  such a backend. The QML of an app with one can't call modules itself, so `ui/src` passes its calls to the hub on.
- **Media:** Basecamp blocks network access and out-of-folder files for QML apps, so pictures come
  through the modules, as data URLs that Basecamp's own `SandboxImages` shows. The hub makes each one anew, in a
  size and format Basecamp takes. It also records and plays voice messages, as Basecamp takes Qt's media player from
  apps; see [ui/DESIGN.md](ui/DESIGN.md).

## Milestones

Each one ends with something you can run.

| | Deliverable | Done when |
|---|---|---|
| **M0** | Spikes below | Each has a written answer, and this plan is updated |
| **M1** | **Done.** Contract as LIDL, mock adapter, hub, conformance suite | The hub merges two mock accounts headlessly; killing one adapter leaves the other working |
| **M2** | **Done.** UI on the mock adapter | List, thread, send and failed send work in Basecamp; the mock settings app connects its adapter through the confirmation; the other intents reach it |
| **M3** | **Done**, with a headless second peer instead of a second Basecamp. Logos adapter and settings app | Two Basecamp profiles chat on `logos.dev`; a restart keeps chats with one person, and shows old groups as read-only |
| **M4** | **Works on a local server; next, a real account.** Matrix adapter (sync, text, encryption) and settings app (login, verification by recovery key) | An encrypted room works both ways with Element, including after a restart |
| **M5** | **Mostly done.** Matrix replies, edits, reactions, threads, spaces, images. Contract 1.0 is left | Every adapter passes conformance |
| **M5b** | **Written,** and tried with Signal's own mock server. Signal adapter and settings app | It holds a conversation with the real service |
| **M6** | **Pipeline done**, nothing released. Packaging and first release | A clean Basecamp installs it from a catalogue |
| **M7** | **Written**, and tried with real nodes that have no network. Freenet adapter and settings app | A River room works with **no chat UI change**. That is the test of the design |
| **M8** | **Written**, and tried with real nodes on one computer. Ratspeak adapter and settings app | A chat works with Ratspeak and Sideband over a real Reticulum network |

M3 and M4 can run in parallel after M1.

### M0 spikes

| | Question | If the answer is no |
|---|---|---|
| **S0** | Can one message model fit all three? **Done: yes, for reading and writing chats.** | |
| **S1** | Does `matrix-sdk` 0.21 build as a module under Nix, and run its async runtime inside one? **Done: yes.** See below. | |
| **S2** | Can the hub start adapters it was not built with? **Answered from the source: no.** See below. | |
| **S3** | Can images get from a module to sandboxed QML at acceptable speed? **Done: yes.** Basecamp 0.4.2 has `SandboxImages` for it. | |
| **S4** | Where does the key protecting the Matrix store live? **Answered: in the system keyring, else in a private file, with a warning.** | |
| **S5** | Is re-reading a window on every change fast enough, and the list with hundreds of rooms? | Batch change events; page the list |

**S1, Matrix as a module.** [`protocols/matrix/adapter`](protocols/matrix/adapter) builds to a 33 MB
`.lgx`. Two `logosctl` daemons running it held an encrypted chat both ways through a local homeserver,
and it carried on after one daemon restarted ([`try-in-logos.sh`](protocols/matrix/adapter/try-in-logos.sh)).
The module process used about 78 MB. Things to know:

- It is a spike: replies are plain text, callers are not checked, and the access token and store are
  unencrypted (S4). Do not log in with a real account.
- Tested with password login against Tuwunel 2.1.1. An older Tuwunel, from nixpkgs of September 2025,
  never sends an invite to a client that is already waiting. OAuth login and other servers are untested.
- `changed` events are emitted, but no other module has subscribed to them yet.
- The builder's generated code needs the crate to be Rust edition 2021.

**S2, starting adapters.** Only the host can load a module, and it loads what a module's metadata
names. `interface_dependencies` never load. I found no call that lets one module load another. So:

- **Connecting** needs no hub release for any adapter: it goes through `chat.adapter.register`, sent by
  the settings app, whose dependency on the adapter has already loaded it.
- **Starting again after a restart:** Hurdling Cats remembers each adapter's settings app and sends
  `basecamp.apps.launch` for any whose adapter is not running. That loads the app and with it the
  adapter, with no chooser. It also brings that app to the front, so once the adapter answers,
  Hurdling Cats launches itself to come back. Several adapters are started one at a time. Whether this
  runs by itself at start or from a "Reconnect" button depends on how the switching looks (try in M2).
- **Our own adapters** avoid the switching by also being in the hub's `optional_dependencies`: Basecamp loads the
  installed ones with the hub and skips the rest. This is only for starting; they connect like any other.
- A way for a module to ask the host to load another would avoid the switching, as would a launch that stays in the
  background. Worth raising upstream.

Tried in Basecamp 0.4.2: with Matrix installed and connected, its chats are back about a second after a
restart. Launching a settings app to reconnect an adapter visibly switches to it and back, so it stays a
button. An adapter keeps running when its settings app is closed, but one that crashed cannot be loaded
again while that app is open.

## Testing

- **Conformance suite** in the contract's crate. Every adapter runs it in CI.
- **Mock adapter** that can delay, reorder, fail sends and crash on request.
- **Matrix** against a throwaway local homeserver, never a public one.
- **Logos** with `logosctl` doc-tests, as chat_module does.
- **UI** with offscreen `qmltestrunner`, then Basecamp's QML inspector for end-to-end checks.

## Repository layout

One repository until contract 1.0, because the contract, hub and adapters will change together:

```
interface/              common model, contract, mock and conformance suite
experiments/            test harnesses that run without Logos
hub/                    hurdling_cats_module
protocols/<name>/       adapter module and settings app
ui/                     hurdling_cats_ui
```

At 1.0, `interface/` moves to its own repository so others can write adapters. Hub and adapters are
Rust, like chat_module. The UI is QML with a C++ backend.

## Main risks

| Risk | Response |
|---|---|
| Logos Chat's restart and lost-message limits make the app look broken | Honest states in the UI; follow the upstream fixes |
| Matrix's feature set bends the model around itself | Capability flags; the Logos adapter is built alongside |
| One app holds several identities, so one compromise exposes all of them | Caller checks, encrypted stores, no message copies in the hub but for drafts and unsent messages, which it encrypts |
| Upstream APIs change often | Exact pins; upstream types never cross the contract |

## Decided

- Hub plus one adapter per protocol, provided the abstraction holds up.
- A separate settings app per protocol, reached through Basecamp intents.
- Users install adapters themselves, and each settings app connects its adapter to Hurdling Cats through
  an intent that the user confirms.
- Name: Hurdling Cats.
- Has a Logos account of its own, which follows from using our fork of `chat_module`.
- Licence: MIT or Apache-2.0, matching the other Logos modules.
