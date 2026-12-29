# Hurdling Cats

One chat app for many protocols, on Logos Basecamp. Direct chats and private groups of every protocol are in
one list; Matrix spaces and Discord servers are in another. New groups can be made in Matrix and Logos Chat.

| Protocol | State |
|---|---|
| Matrix | Works, on local test servers. Not tried yet with a real account |
| Logos Chat | Works on `logos.dev` |
| Discord | Written, tested only against a stand-in. As a bot, or **as yourself, which is against Discord's rules** and may cost you the account |
| Signal | Written, tested only against a stand-in. See [its README](protocols/signal/README.md) first; AGPL-3.0 |

- **Try it:** `./dogfood.sh` builds everything with Nix and starts it in a Basecamp of its own. Open
  Hurdling Cats, press "Add account" and choose a protocol's settings app.
- **How it works and what is planned:** [PLAN.md](PLAN.md)

| | |
|---|---|
| `interface/` | The common chat model, the contract adapters implement, a mock and the conformance suite |
| `hub/` | The core module that merges the adapters' chats |
| `ui/` | The chat app |
| `protocols/<name>/` | An adapter module and its settings app |
| `experiments/` | Test harnesses that run without Logos |

## Before you use a real Matrix account

- Your login and messages are encrypted on disk. The key goes in the system keyring; without one it lies in
  a file next to them, which protects little, and the settings app says so.
- Verify it with your recovery key, or by comparing emoji with another of your devices. Until then, old
  encrypted messages stay unreadable. Emoji verification hasn't been tried with Element yet.
- Reading a chat sends read receipts, unless you make them private in Matrix Settings.
- Images and files show as their name only. One account at a time.
- To leave, use "Log out" in Matrix Settings. "Remove anyway" can leave the session open on the server.
- Module names aren't signed in Basecamp, so any module you install could pose as Hurdling Cats.

## Before you use Discord

Discord Settings offers two ways to sign in:

- **As yourself:** your servers, friends and messages. Discord's rules forbid this in any app but its own, and it may
  lock or close your account. Try it with an account that you can afford to lose. The app shows how to copy the token
  from your browser. It says honestly what it is, does nothing by itself, fetches only what you open, and starts new
  chats only with friends.
- **As a bot:** only the servers it is invited to. Make an application with a bot at https://discord.com/developers,
  turn on its Message Content Intent, and paste the bot's token. The invite link in Discord Settings adds the bot to a
  server that you manage.

Whoever has the token has the account. "Disconnect" deletes it here. To make it useless elsewhere, press "Reset Token"
on Discord's page for a bot; for your own account, end the session under Settings > Devices, or change your password.

## Before you use Logos Chat

- **Every restart ends your chats.** After you or the other person restarts, start a new chat. Yours turn
  read-only when you restart. If only the other person did, yours still looks open, but what you send in it
  is lost without a warning.
- "Handed to the network" doesn't mean it arrived. Logos Chat doesn't report failed sends either.
- Message history is stored by Logos Chat itself, under a key derived from the file's path. Treat it as
  unencrypted.
- Both people must be on the same network. This app starts on `logos.dev`; the stock Chat app defaults to
  `logos.test`.
- In a profile shared with the stock Chat app, both use one account: whichever starts first picks the
  network, and "Leave" deletes the chat there too. `./dogfood.sh` uses its own profile.

## Development

- **Checks:** `./check.sh` runs what CI runs, and `./check.sh quick`, `rust` or `nix` a part of it. It needs Nix,
  Cargo, jq and shellcheck.
- **Modules:** [`scaffold.toml`](scaffold.toml) is the one list of them. For a new adapter, add its module and its
  settings app there; `dogfood.sh`, `lgs`, CI and releases follow. The mocks are for tests and stay out.
- **Two throwaway profiles:** `lgs basecamp setup` once, then `lgs basecamp install` and
  `lgs basecamp launch alice` (or `bob`). **Each launch erases the profile**, logins too; to keep them, use
  `./dogfood.sh`. On Wayland, launch with `WAYLAND_DISPLAY="$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY"` in front.
  lgs 0.5.0 officially supports Basecamp 0.3.0 only; we pin 0.4.2.

## Releasing

1. Set the same `version` in every `metadata.json`, and merge that to `main`.
2. When CI is green, tag that commit `v<version>` and push the tag. To only build the packages, start the Release
   workflow by hand.
3. Look at the draft release that the workflow makes, then publish it.

Releases also have what the licences ask for (`ci/release.sh legal <dir>` makes it): the notices of all code by
others, and the complete source of the Signal packages, which are under the AGPL-3.0. Publish these files with
the packages, always.

Releases have x86-64 Linux packages for a released Basecamp. An adapter with a file `NO_RELEASE` in its
directory is left out, and test modules are refused. Packages aren't signed: no key exists. Once one does, keep it
as the secret `LOGOS_SIGNING_KEY` of a protected environment, and run `lgx sign` in `ci/release.sh` where it says so.

Licensed under MIT or Apache-2.0, at your option, except `protocols/signal/`, which is AGPL-3.0 only.
