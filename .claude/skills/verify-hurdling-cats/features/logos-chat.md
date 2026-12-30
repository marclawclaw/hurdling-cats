# Logos Chat

A person starts a Logos Chat account, gives and gets addresses, and chats with somebody over the public Logos network. The chat goes on after a restart, although Logos Chat itself ends it: the next message starts a new one behind the same row.

## Sub-features

- `start` starts an account on a network, and connects it.
- `write-first` starts a chat with somebody's address. They get the message, once.
- `receive` shows their answer, with the unread mark if the chat isn't open.
- `written-to` shows what somebody writes in another chat that they started, in the one chat with them.
- `lasting` has the chat back after a restart with its messages, and says that the other person can't reach us until we write.
- `go-on` writes in it, which reaches them, once, and lets them answer.
- `they-restart` shows what they write after a restart of theirs in the same chat, and answers where they listen now.
- `too-early` refuses to start a chat before the network is there, says why, and keeps the address.

## How to get to it (user POV)

- Press "Add account" and choose Logos Chat, or open Logos Chat Settings from Basecamp's bar.
- Start a chat with `+` or Ctrl+N and an address.
- Groups are in [logos-groups](logos-groups.md).

## Driving it with app

Preconditions:

- A run with Logos Chat: `build logos`, then `start logos`. This needs the internet: the chat goes over the public network `logos.dev`, between two throwaway accounts.
- Where `logos.dev` can't be reached, such as in a cloud session, `LOCAL=1` before `start logos` makes a network of the run's own: the same Logos modules, with one node to meet at and a stand-in for the contact registry. The settings app says `logos.dev` then too. Say which of the two a proof used.
- The peer is online. They run Logos' own chat module, with nothing of ours: `app peer lacks "Hello from Hurdling Cats"`.

- **Start the video.** `app film logos-chat`
- **Start an account.** Press "Add account" and choose Logos Chat: `app click sidebar.app.hurdling_cats_ui`, `app click firstAccount`, `app click text=hurdling_cats_logos_ui`. Start it: `app wait start "Start account"`, `app shot not-started`, `app click start`. The question comes by itself, before the network is there: `app wait confirmText "read and send in all Logos Chat chats" 120`, `app click confirmYes`, `app wait chatsTab`. Wait for the network: `app click sidebar.app.hurdling_cats_logos_ui`, `app wait connection Connected 120`, `app shot settings`, `app click sidebar.app.hurdling_cats_ui`.
- **Write first.** `app key ctrl+n`, `app click addressField`, `app type addressField {peer}`, `app shot address`, `app click startButton`, `app wait messageField "" 60`, `app click messageField`, `app type messageField "Hello from Hurdling Cats"`, `app key Return`, `app wait "text=Hello from Hurdling Cats"`. The peer has it, once: `app peer heard "Hello from Hurdling Cats"`, `app shot sent`.
- **Get an answer.** `app peer say "Hello from Logos Chat"`, `app wait "text=Hello from Logos Chat" "" 60`, `app shot answered`.
- **Be written to in another chat.** The peer's own app may start another chat with us. Our address is in the settings app: `app click sidebar.app.hurdling_cats_logos_ui`, `app wait address`, `app peer write "A second chat"`. It is in the same chat here, as it is the same person: `app click sidebar.app.hurdling_cats_ui`, `app wait "text=A second chat" "" 60`, `app wait "text=Hello from Logos Chat"`, `app gone "rowLine=Hello from Logos Chat"`, `app shot written-to`.
- **Restart.** `app restart`, `app click sidebar.app.hurdling_cats_ui`. The chat is there, isn't ended, and says what the restart means: `app wait "rowLine=A second chat" "" 60`, `app click "rowLine=A second chat"`, `app wait messageField`, `app wait "text=Hello from Hurdling Cats"`, `app wait "text=Hello from Logos Chat"`, `app wait "has=can't reach you until you send a message"`, `app pause 3`, `app shot restarted`.
- **Go on.** Wait for the network, then write in the same chat: `app click sidebar.app.hurdling_cats_logos_ui`, `app wait connection Connected 120`, `app click sidebar.app.hurdling_cats_ui`, `app click messageField`, `app type messageField "Here again"`, `app key Return`, `app peer heard "Here again"`, `app gone "has=can't reach you until you send a message"`, `app peer say "Welcome back"`, `app wait "text=Welcome back" "" 60`, `app wait "text=Hello from Hurdling Cats"`, `app pause 3`, `app shot gone-on`.
- **They restart.** Only the peer does, which nobody tells us, and writes again: `app click sidebar.app.hurdling_cats_logos_ui`, `app wait address`, `app peer restart`, `app peer write "I restarted too"`. It is in the same chat, and so is our answer, which reaches them where they listen now: `app click sidebar.app.hurdling_cats_ui`, `app wait "text=I restarted too" "" 60`, `app click messageField`, `app type messageField "Same chat, still"`, `app key Return`, `app peer heard "Same chat, still"`, `app gone "rowLine=Welcome back"`, `app pause 3`, `app shot they-restarted`.
- **Proof.** End the video: `app cut`.

## Gotchas

- "Sent, arrival not confirmed" is what the app may say: Logos Chat only knows that the network took the message. The proof is `peer heard`, which reads the peer's own history.
- `too-early` depends on timing, so it isn't in the steps. The network takes from two seconds to over a minute. To see it, leave out the wait for "Connected", and press Start chat at once: the dialog says that Logos Chat is still connecting. A unit test covers it: `nothing_is_started_with_anyone_before_the_network_is_there`.
- Found here on 2026-12-29, and fixed: a chat that was started in that time looked sent and never reached anybody. `chat_module` 0.4.1 logs `delivery_module.send failed` and reports success. Look for that line in `basecamp.log` if the peer hears nothing.
- An "Unnamed chat" that says "nothing arrived yet": somebody started a chat and wrote within about a second. `chat_module` 0.4.1 loses what is sent before the other side listens in the new chat, and can't say when it does (0.9 s on 2026-12-29). So the app holds our first message until five seconds after the chat was started, shown as "Sending…", and `peer write` waits as long. We can't get back what others lose this way.
- "Connecting…" again after "Connected": `chat_module` says it is online when its node has started, and offline until it has found others, for up to a minute and a half. Messages go through in that time, so the app calls it offline only after two minutes.
- What the peer writes between our restart and our next message is lost, and nobody is told. That is why the notice is there. If only the peer restarts (`peer restart`), what we send is lost until they write.
- Groups do end at a restart. A unit test covers it: `nobody_can_be_invited_to_a_group_that_a_restart_ended`.
- `Stream Reset!` errors in the logs are normal on this network.
