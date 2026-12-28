# Hurdling Cats

One chat app for many protocols, on Logos Basecamp. A proof of concept: Matrix and Logos Chat work.

- **Try it:** `./dogfood.sh` builds everything with Nix and starts it in a Basecamp of its own. Open
  Hurdling Cats, press "Add account" and choose the Matrix or Logos Chat settings app.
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
- Have your recovery key at hand. Emoji verification isn't supported yet, and without the key old
  encrypted messages stay unreadable.
- Reading a chat sends read receipts.
- Images and files show as their name only. One account at a time.
- To leave, use "Log out" in Matrix Settings. "Remove anyway" can leave the session open on the server.
- Module names aren't signed in Basecamp, so any module you install could pose as Hurdling Cats.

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

Licensed under MIT or Apache-2.0, at your option.
