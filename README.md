# Hurdling Cats

One chat app for privacy-focused and peer-to-peer messengers, on Logos Basecamp. Direct chats and private groups of
every protocol are in one list; Matrix spaces are in another. New groups can be made in Matrix, Logos Chat and Freenet.

> [!WARNING]
> **Use at your own risk.** This is an early experiment that nobody has audited. It can lose messages, and it holds
> the keys to your accounts. This is an independent project, not made or endorsed by Logos: see the
> [disclaimer](#disclaimer).

| Protocol | State |
|---|---|
| Matrix | Works, on local test servers. Not tried yet with a real account |
| Logos Chat | Works on `logos.dev`, and on a network that you run yourself |
| Signal | Works with Signal's own mock server. Not tried yet with a real account. See [its README](protocols/signal/README.md) first; AGPL-3.0 |
| Freenet (River) | Works with nodes that only find each other. Not tried yet on the real Freenet. See [its README](protocols/freenet/README.md) first |
| Ratspeak | Works between nodes on one computer. Not tried yet on a real Reticulum network. See [its README](protocols/ratspeak/README.md) first; its node is for non-commercial use only |

- **Try it:** `./dogfood.sh --nightly` downloads the newest nightly build and starts it in a Basecamp of its own.
  `./dogfood.sh` builds this checkout instead. Open φ Hurdling Cats, press "Add account" and choose a protocol's
  settings app.
- **How it works and what is planned:** [PLAN.md](PLAN.md)

| | |
|---|---|
| `interface/` | The common chat model, the contract adapters implement, a mock and the conformance suite |
| `hub/` | The core module that merges the adapters' chats |
| `ui/` | The chat app |
| `protocols/<name>/` | An adapter module and its settings app |
| `experiments/` | Test harnesses that run without Logos |

## Notifications

- While you do something else, your desktop tells you of new messages. They name the chat, not what was written, unless you
  choose so in Settings > Chats, and never in a chat with disappearing messages. Muted chats stay silent.
- **Basecamp has to run, with Hurdling Cats open in it.** Closing its window is fine, as it goes on in the tray. After
  quitting Basecamp, or closing Hurdling Cats in it, nothing arrives.
- A click opens the chat. Some desktops, such as GNOME on Wayland, may only say that Basecamp is ready instead of showing it.
- The number of chats with something new is on Basecamp's icon in KDE Plasma and Ubuntu's dock. GNOME as Fedora has it
  shows no numbers. The desktop also has to know Basecamp as an app, which `dogfood.sh` leaves out.

## Keyring

The keys that encrypt your logins and messages on disk belong in the system keyring: GNOME Keyring, KWallet, or any other
that has the Secret Service. Fedora's GNOME and KDE desktops have one. If it is there, it is used. A key that lies in a file,
because there was no keyring, moves when Basecamp opens and finds one. `dogfood.sh` says as it starts whether there is one.

**A container has no way to it unless you give it one.** With podman, on the host, give it the keyring and nothing else of
your desktop (`sudo dnf install xdg-dbus-proxy`):

```sh
xdg-dbus-proxy "$DBUS_SESSION_BUS_ADDRESS" "$XDG_RUNTIME_DIR/keyring-bus" --filter --talk=org.freedesktop.secrets &
podman run --userns=keep-id --security-opt label=disable \
  -v "$XDG_RUNTIME_DIR/keyring-bus:/tmp/keyring-bus" -e DBUS_SESSION_BUS_ADDRESS=unix:path=/tmp/keyring-bus ...
```

- `--userns=keep-id` is needed, because the bus refuses anyone who says that they are another user than they are.
- `label=disable` lets the container open the socket under SELinux.
- Add `--talk=org.freedesktop.Notifications` to get notifications too.
- Everything in the container can then read what is in your keyring. Don't give it the whole session bus: over that, it
  could start programs on the host.

Without a container, [KeePassXC](https://keepassxc.org) or `gnome-keyring` gives a plain window manager a keyring.

## Before you use a real Matrix account

- Your login and messages are encrypted on disk. The key goes in the [system keyring](#keyring); without
  one it lies in a file next to them, which protects little, and the settings app says so.
- Verify it with your recovery key, or by comparing emoji with another of your devices. Until then, old
  encrypted messages stay unreadable. Emoji verification hasn't been tried with Element yet.
- In a group, "Admin" is whoever may change what others may do. Matrix knows levels between that and nothing, such as
  moderators: they count as members here. In many groups nobody can remove another admin or take that role back.
- Reading a chat sends read receipts, unless you make them private in Matrix Settings.
- Pictures show and can be sent, made smaller and without the place and camera in their files. Videos and other files
  show as their name only. One account at a time.
- What you have written and not sent is kept on this computer too, encrypted in the same way. Settings > Chats says where its key is.
- To leave, use "Log out" in Matrix Settings. "Remove anyway" can leave the session open on the server.
- Module names aren't signed in Basecamp, so any module you install could pose as Hurdling Cats.

## Before you use Logos Chat

- **Chats and groups go on after a restart**, with what was written meanwhile, as long as the network still has it:
  its nodes keep messages for a limited time.
- **If somebody restarts Logos' own Chat app, what you send is lost without a warning** until they write again.
- **Groups only work with people who use Hurdling Cats.** Logos changed the group protocol after the release that its
  own Chat app uses. Somebody there joins your group, but neither side gets the other's messages. Chats with one
  person work with everybody, as plain text: their app can't show replies and reactions, so you aren't offered them.
- **A link to your group lets in one person**, whoever uses it first, within 7 days. Your app lets them in while it is
  running. Whoever sees the link can read your address and the group's name in it, so send it to one person, privately.
- Changes to a group take about two minutes. The app shows them as pending until they are there, and says so if one didn't
  happen.
- "Sent, arrival not confirmed" means that the network has it. "Delivered" comes when the other person's app confirms it: by itself
  if they use Hurdling Cats, else once they write back. In a group it means that one member has it, not all.
- "Send again" sends the same message, so nobody gets it twice, unless the app warns you that they may.
- **You can have several identities**, each with its own address and chats. They share one connection to the network, so
  whoever runs the computers you connect to can tell that they belong together.
- **You can use an identity on several computers, and get it back after losing one.** "Save a backup…" in Logos Chat Settings
  writes its key and its messages to a file, locked with a passphrase that you choose. "Use a backup…" on the other computer
  starts it there. Whoever has the file and the passphrase is you, and nobody can open it without the passphrase.
- **A computer that starts from a backup has to be let back into your chats**, which happens by itself: a group does it
  about three minutes after it starts if another of your computers is on, and else within a quarter of an hour, while another
  member is online. What they write before that doesn't reach it. A chat with one person goes on as soon as either of you writes. In a group with somebody on an older Hurdling Cats, an admin's app has to let it in, and a chat
  with somebody on Logos' own Chat app has to be started again.
- A backup of an identity on a private network only opens on that network, so use the network's invitation on the other computer first.
- Your computers don't share what you read, your drafts and the names you give people. "Delivered" only shows where you
  wrote, and a link to your group only works while the computer that made it is on. Anybody can see how many you use.
- **You can take a computer off an identity**, for example one that you gave away. It can't read or write from then on, but it
  still has the key. If somebody stole it and can read its files, start a new identity. For a few minutes after, messages may
  not go out, and the app says so.
- **A throwaway identity is never saved**, and is erased when you close Basecamp. Nobody is told. Its address and name stay in
  Logos' public directory, and the names you gave people stay on this computer.
- **"Hide where you write from" hides your IP address when you send, and nothing else.** It uses Logos' mix network. Without a
  free route, nothing is sent. Receiving, and looking people up, still show your IP address to others. You can't
  start a chat with people on other apps while it is on, and it starts and stops when you restart Basecamp.
- Your identities, chats and messages are encrypted on disk. The key goes in the [system keyring](#keyring); without one it
  lies in a file next to them, which protects little, and the settings app says so. Chats from older versions, which had no
  real encryption, are encrypted anew at the first start.
- **A family or community can run its own network**, with [one program on one Linux computer](https://github.com/marclawclaw/logos-chat-module/blob/master/community/README.md).
  It writes an invitation, which members open in Logos Chat Settings. They reach only each other there. Each network has
  its own address and chats, and you are on one at a time: changing it takes a restart of Basecamp. Whoever runs the network sees
  members' IP addresses, whom they look up and when they write, but not what. Whoever has the invitation can join, and nobody
  can be put out again. It works well with up to about 14 people online at once. With more, messages may come late.
  "Hide where you write from" isn't available there.
- **Pictures, files and voice messages only work with people who use Hurdling Cats**, in this version or a later one. At most
  40 KB fits through Logos' mixnet, so pictures arrive small, and a voice message has up to 50 seconds. Logos' own Chat app
  can't show them, so none are sent to it. An older Hurdling Cats shows nothing of a file or a voice message.
- **Files are sent as they are**, with all that is in them, such as the author of a document. Only pictures are made anew,
  without the place and the camera.
- Recording and playing need PipeWire or PulseAudio, which Fedora and most other desktops have.
- **Editing, deleting and disappearing messages only work with people who use Hurdling Cats**, and are a request, not a
  guarantee. Everybody's app is asked to follow. Someone may have seen or copied the message before, and somebody whose app is
  off keeps it until they are back. You can edit and delete your own messages only. Whoever gets an edit or a deletion can
  tell that there was one.
- **Messages that disappear** go from each person's computer the chosen time after that person read them, and from yours that
  time after you sent them. Anybody in the chat can change the time, for new messages.
- Both people must be on the same network. This app starts on `logos.dev`; the stock Chat app defaults to
  `logos.test`.
- Hurdling Cats uses [φ Chat Module](https://github.com/marclawclaw/logos-chat-module), our fork of Logos' own, with an
  account of its own. It shares nothing with the stock Chat app, and both can be installed.
- **If you used Logos Chat in Hurdling Cats before the fork, you start again** with a new address and no chats. Send
  people your new address. The old account stays with Logos' `chat_module`, which the stock Chat app uses.

## Before you use Freenet

- Hurdling Cats runs a Freenet node of its own, in [freenet_node_module](https://github.com/marclawclaw/freenet-logos-module),
  while it shows River's rooms. It is part of the network then: it passes on and keeps other people's data, in up to 5 GB,
  and the computers it connects to see your IP address. You can use another node on this computer instead.
- An invitation lets in whoever uses it first, and whoever sees it can read the room with it. Send it to one person,
  privately. It can't be taken back.
- Rooms you make are private: only members can read them. Freenet still shows anyone how many members a room has and when
  they write. Public rooms can be read by anyone.
- River keeps a room's newest 100 messages. Hurdling Cats keeps all it has seen, encrypted on this computer.
- You are somebody else in every room, with a key that is only here. After losing this profile, or leaving a room, you
  need a new invitation. If you made the room, nobody can manage it after that.

## Before you use Ratspeak

- Hurdling Cats runs a Ratspeak node of its own, in [ratspeak_node_module](https://github.com/marclawclaw/ratspeak-logos-module).
  **That package is for non-commercial use only**, because of the licence of code in it.
- You need a Reticulum server that the other person can reach too, or a shared local network. Whoever runs the server sees
  your IP address, and when messages pass and to which address.
- Whoever knows your address can write to you. Names are self-chosen, so compare addresses: "Verify this person…" in a
  chat's details helps with that.
- Your address belongs to a key that is only here, and there is no backup. After losing this profile, it is gone, and so
  are the chats.

## Development

- **Checks:** `./check.sh` runs what CI runs, and `./check.sh quick`, `rust` or `nix` a part of it. It needs Nix,
  Cargo, jq and shellcheck.
- **Changes:** go to `main` by pull request only, once CI's `passed` check is green.
- **Modules:** [`scaffold.toml`](scaffold.toml) is the one list of them. For a new adapter, add its module and its
  settings app there; `dogfood.sh`, `lgs`, CI and releases follow. The mocks are for tests and stay out.
- **Two throwaway profiles:** `lgs basecamp setup` once, then `lgs basecamp install` and
  `lgs basecamp launch alice` (or `bob`). **Each launch erases the profile**, logins too; to keep them, use
  `./dogfood.sh`. On Wayland, launch with `WAYLAND_DISPLAY="$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY"` in front.
  lgs 0.5.0 officially supports Basecamp 0.3.0 only; we pin 0.4.2.

## Nightly builds

Each night, if `main` has changed and its CI passed, the Nightly workflow publishes a pre-release. To try a branch
before it is merged, start that workflow by hand on the branch. The last seven of each kind are kept.

- `./dogfood.sh --list` shows them, `--nightly` takes the newest and `--build <tag>` a certain one. x86-64 Linux only.
- They also have the adapters that `NO_RELEASE` keeps out of releases, so that they can be tried.
- They bring everything but Basecamp, which is downloaded from Logos' release and checked against `ci/basecamp.sha256`.
  A new Basecamp means changing that file together with the pins in `scaffold.toml`.
- When the build changes, your data is first copied to `<profile>.backup`. Going back to old data can break
  encrypted chats, because the other side has moved on. Use the copy only if the profile is lost otherwise.

## Releasing

1. Set the same `version` in every `metadata.json`, and merge that to `main`.
2. When CI is green, tag that commit `v<version>` and push the tag. To only build the packages, start the Release
   workflow by hand.
3. Look at the draft release that the workflow makes, then publish it.

Releases also have what the licences ask for (`ci/release.sh legal <dir>` makes it): the notices of all code by
others, the complete source of the Signal packages, which are under the AGPL-3.0, and that of the Freenet adapter,
which contains libraries under the LGPL. Publish these files with the packages, always.

Releases have x86-64 Linux packages for a released Basecamp. An adapter with a file `NO_RELEASE` in its
directory is left out, and test modules are refused. Packages aren't signed: no key exists. Once one does, keep it
as the secret `LOGOS_SIGNING_KEY` of a protected environment, and run `lgx sign` in `ci/release.sh` where it says so.

## Disclaimer

This is an independent community project intended to demonstrate some of the capabilities and potential uses of the
Logos technology stack. It has been developed independently by its contributor(s) and is not built for, on behalf of,
or as part of the work of Logos or the Institute of Free Technology. It has not been reviewed, audited, approved, or
endorsed by Logos or the Institute of Free Technology. The project, including its code, documentation, views, and
functionality, is the sole responsibility of its contributor(s) and should not be attributed to Logos or the Institute
of Free Technology.

Nor is it made, reviewed or endorsed by Signal, the Matrix.org Foundation, Freenet, Ratspeak, or anyone else whose network
it connects to. Their names only say what it works with.

You use it at your own risk. It comes without any warranty, as the licences say. What happens to your accounts,
messages and keys is your responsibility, and so is keeping to the rules of the services you connect to.

## Licence

[MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE-v2), at your option.

The exception is `protocols/signal/`, which is [AGPL-3.0](protocols/signal/LICENSE) only, because it is built on
Signal's own library. Code by others keeps its own licence, such as the copy of `matrix-sdk` (Apache-2.0).
The Freenet adapter contains libraries under the LGPL: see [its licence notice](protocols/freenet/LICENSE).
The Ratspeak adapter has none of Ratspeak's code, but needs `ratspeak_node_module`, whose package is for non-commercial use only.
