# Logos Chat

A person starts a Logos Chat account, gives and gets addresses, and chats with somebody over the public Logos network. After a restart, Logos Chat ends the chats: they stay readable, and the app says so and offers a new one.

## Sub-features

- `start` starts an account on a network, and connects it.
- `write-first` starts a chat with somebody's address. They get the message, once.
- `receive` shows their answer, with the unread mark if the chat isn't open.
- `written-to` shows a chat that somebody else started.
- `ended` shows chats from before a restart as readable and closed.
- `go-on` starts a new chat with the same person from the closed one.
- `too-early` refuses to start a chat before the network is there, says why, and keeps the address.

## How to get to it (user POV)

- Press "Add account" and choose Logos Chat, or open Logos Chat Settings from Basecamp's bar.
- Start a chat with `+` or Ctrl+N and an address.
- Groups are in [logos-groups](logos-groups.md).

## Driving it with app

Preconditions:

- A run with Logos Chat: `build logos`, then `start logos`. This needs the internet: the chat goes over the public network `logos.dev`, between two throwaway accounts.
- The peer is online. They run Logos' own chat module, with nothing of ours: `app peer lacks "Hello from Hurdling Cats"`.

- **Start the video.** `app film logos-chat`
- **Start an account.** Press "Add account" and choose Logos Chat: `app click sidebar.app.hurdling_cats_ui`, `app click firstAccount`, `app click text=hurdling_cats_logos_ui`. Start it: `app wait start "Start account"`, `app shot not-started`, `app click start`. The question comes by itself, before the network is there: `app wait confirmText "read and send in all Logos Chat chats" 120`, `app click confirmYes`, `app wait chatsTab`. Wait for the network: `app click sidebar.app.hurdling_cats_logos_ui`, `app wait connection Connected 120`, `app shot settings`, `app click sidebar.app.hurdling_cats_ui`.
- **Write first.** `app key ctrl+n`, `app click addressField`, `app type addressField {peer}`, `app shot address`, `app click startButton`, `app wait messageField "" 60`, `app click messageField`, `app type messageField "Hello from Hurdling Cats"`, `app key Return`, `app wait "text=Hello from Hurdling Cats"`. The peer has it, once: `app peer heard "Hello from Hurdling Cats"`, `app shot sent`.
- **Get an answer.** `app peer say "Hello from Logos Chat"`, `app wait "text=Hello from Logos Chat" "" 60`, `app shot answered`.
- **Be written to.** The peer starts another chat with us. Our address is in the settings app: `app click sidebar.app.hurdling_cats_logos_ui`, `app wait address`, `app peer write "A second chat"`. It is in the list, unread: `app click sidebar.app.hurdling_cats_ui`, `app wait "has=A second chat" "" 60`, `app shot written-to`.
- **Restart.** `app restart`, `app click sidebar.app.hurdling_cats_ui`. Logos Chat ended both chats: `app wait "rowLine=Ended@2" "" 60`, `app shot ended`. They can be read, but not written in: `app click "rowLine=Ended@2"`, `app wait continueChat`, `app wait "text=Hello from Hurdling Cats"`, `app wait "text=Hello from Logos Chat"`, `app pause 3`, `app shot closed`.
- **Go on.** Wait for the network, then start a new chat from the closed one: `app click sidebar.app.hurdling_cats_logos_ui`, `app wait connection Connected 120`, `app click sidebar.app.hurdling_cats_ui`, `app click continueChat`, `app wait messageField "" 30`, `app click messageField`, `app type messageField "Here again"`, `app key Return`, `app peer heard "Here again"`, `app peer say "Welcome back"`, `app wait "text=Welcome back" "" 60`, `app pause 3`, `app shot gone-on`.
- **Proof.** End the video: `app cut`.

## Gotchas

- "Sent, arrival not confirmed" is what the app may say: Logos Chat only knows that the network took the message. The proof is `peer heard`, which reads the peer's own history.
- `too-early` depends on timing, so it isn't in the steps. The network takes from two seconds to over a minute. To see it, leave out the wait for "Connected", and press Start chat at once: the dialog says that Logos Chat is still connecting. A unit test covers it: `nothing_is_started_with_anyone_before_the_network_is_there`.
- Found here on 2026-12-29, and fixed: a chat that was started in that time looked sent and never reached anybody. `chat_module` 0.4.1 logs `delivery_module.send failed` and reports success. Look for that line in `basecamp.log` if the peer hears nothing.
- An "Unnamed chat" that says "nothing arrived yet": somebody started a chat and wrote within about a second. `chat_module` 0.4.1 loses what is sent before the other side listens in the new chat, and can't say when it does (0.9 s on 2026-12-29). So the app holds our first message until five seconds after the chat was started, shown as "Sending…", and `peer write` waits as long. We can't get back what others lose this way.
- "Connecting…" again after "Connected": `chat_module` says it is online when its node has started, and offline until it has found others, for up to a minute and a half. Messages go through in that time, so the app calls it offline only after two minutes.
- An ended chat stays in the list while it has unread messages. Once it is read and a newer chat with the same person exists, it moves to "Earlier chats".
- `Stream Reset!` errors in the logs are normal on this network.
