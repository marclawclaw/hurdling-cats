# Signal for Hurdling Cats

An adapter that links to the Signal account on a phone, as Signal Desktop does, and its settings app.

**It has never talked to the real Signal.** The whole app has linked, received and sent with
[Signal's own mock server](https://github.com/signalapp/Mock-Signal-Server), the one Signal Desktop is tested with.
That server lacks a few calls that presage makes, so `test-server/phone.mjs` answers those itself. What only the first
real link can show is whether Signal's servers and a real phone agree, and what their errors look like.

## Notice: licence

Everything in `protocols/signal/` is under the [AGPL-3.0 only](LICENSE), because it is built on
[presage](https://github.com/whisperfish/presage), libsignal-service-rs and
[libsignal](https://github.com/signalapp/libsignal), which are AGPL-3.0. The rest of the repository is MIT or
Apache-2.0 and uses none of this code: the hub reaches the adapter only through Logos's calls between modules.
Whoever passes on the packages must offer their source too. This is not made, supported or endorsed by Signal.

## First try

Best with an account that you can afford to have trouble with. Signal doesn't support other clients.

1. `nix build ./protocols/signal/adapter#lgx -o signal-adapter` and
   `nix build ./protocols/signal/settings#lgx -o signal-settings`, then install both files in a Basecamp that has
   Hurdling Cats, such as the one of `./dogfood.sh`.
2. Open "φ Signal Settings", name the device and press "Show QR code".
3. On the phone: Signal > Settings > Linked devices, link a new device, scan the code. If the phone offers to
   transfer the message history, choose to, and keep Signal open on it until it is done. This is the only chance:
   getting it later takes unlinking and linking again.
4. When the settings app shows your number, press "Add to Hurdling Cats". Under "Older messages" it says what became of
   the history. The app works meanwhile.
5. Try "Note to Self" first, then one person who knows about it.
6. To stop: "Unlink", then check that the phone's list no longer has the device.

## How it works

- presage is pinned to a commit of 2026-12-31, not to its latest release: 0.7.0, of May 2025, doesn't encrypt
  its store and lacks Signal's post-quantum protocol.
- `signal.db` is presage's store: keys, contacts, groups. Messages move from there to our `chats.db`, which also
  knows what is unread, unsent and about to disappear. Both are SQLCipher files. Their key is in the system
  keyring, or in a file beside them if there is none, which the settings app says. Once there is one, the key moves there.
- A picture is downloaded when it is first shown, and kept in `chats.db` with the chat, as Signal's servers forget it
  after some weeks. It goes when its message does.
- The code to scan says that we can take the phone's chats, as Signal Desktop's does. If the person agrees, the phone
  sends a key with the account, and later an archive, which the adapter waits up to an hour for. Signal's own library
  checks and decrypts it. The archive is only ever in memory; its key waits in `chats.db`, which is encrypted, and is
  deleted once the archive is read or there is none. An import that is interrupted goes on where it stopped.
- What the phone hasn't read comes marked as unread, without a number, so that nobody is notified of old messages.
  Importing tells nobody that anything was read.
- A conversation's id is the person's service id, or `group-` and the group's public identifier.

## What is missing

- History for those who linked before the adapter could take it, or whose phone didn't send it: they have to unlink and
  link again, which the settings app says. Videos, voice messages and other files are names only.
- Pictures from before linking that are older than some weeks can't be loaded: the archive only says where they were on
  Signal's servers. Calls, and notes such as who joined a group, aren't taken over.
- A chat with more than 200 messages from before linking that the phone hasn't read opens at its newest message, not at
  the first of them, and they all count as read then.
- An archive of more than 512 MB isn't read.
- A picture that takes more than 65 seconds to upload fails: libsignal-service-rs waits no longer.
- Bold, spoilers and other formatting are lost. Stories and calls don't show; stickers, polls and messages to
  view once show only as a line that says so.
- Disappearing messages are deleted on time, or at the next start if the adapter wasn't running.
- Linking without the history doesn't bring the timers of chats with one person. The adapter asks the phone for its contacts, which have
  them, and refuses to write to a person until the phone or a message from that chat has told. Someone the phone doesn't
  list counts as having no timer; the phone's own default timer for new chats is not known here.
- Safety numbers, and a warning when one changes. A new key is trusted, as in Signal's own apps, but silently.
- Message requests aren't marked as such. Starting a chat needs the number of a known contact or a username: other
  numbers can't be looked up. Not by name either, as presage doesn't tell names saved on the phone from those that
  strangers gave themselves.
- Groups can't be made, joined, changed or left here, and nobody can be invited: presage has no call for it. That only admins may write in a group isn't known until
  sending fails.
- An edit, deletion or reaction that fails for part of a group stays as you made it, with a line in the chat that says so:
  presage doesn't tell who got it. A failed message is sent again to all, and shows once to those who had it.
- A message from someone who isn't in the group, as far as is known here, comes after a line that says so. They may have
  just left or joined, or have left long ago and kept the group's key.
- "Read by the other person" shows as "delivered": the contract has nothing between.
- With link previews on in the phone's settings, sending a link makes this computer fetch it.

## Tests

- `cargo test` in `adapter/rust-lib/core`: a stand-in for the servers, real stores and Signal's own message format.
  Needs `protoc` with its include files, and `cmake`.
- `unshare -rn cargo test -- --ignored` there: the real network code, with no network, fails politely.
- `adapter/try-in-logos.sh`: the packages in a Logos daemon, with no network.
- The app against Signal's mock server, as a person uses it:
  [the recipe](../../.claude/skills/verify-hurdling-cats/features/signal.md), and
  [the one for older messages](../../.claude/skills/verify-hurdling-cats/features/signal-history.md), whose archive
  `phone.mjs` makes in Signal's format, as no phone is there. It needs an adapter built for that server
  (`nix build ./protocols/signal/adapter#test-server-lgx`), which can't reach Signal, as the usual one can't reach the mock.
- `settings/tests/run.sh`: the settings app, and a decoder reads the QR code it draws.
