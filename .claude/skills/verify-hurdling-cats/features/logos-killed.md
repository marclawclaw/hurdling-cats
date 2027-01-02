# Logos Chat: ended at once, and hanging

Basecamp, or the whole computer, can end at any moment. The next start brings the account, the chats and what was on its way back. If our chat module hangs all the same, the app says that the account is still there, and not "Start account" or "No chats yet", which would look as if all were lost.

## Sub-features

- `killed` goes on after Basecamp and its modules ended at once, in the middle of writing.
- `they-killed` is the same on the other side.
- `hangs` says what is going on while the chat module doesn't answer, and goes on when it does.

## How to get to it (user POV)

- Nothing to do for the first two: start Basecamp again.
- "φ Logos Chat Settings" in the sidebar, or the line at the foot of the chat list, while it hangs.

## Driving it with app

Preconditions:

- A run with a network of its own, and a peer with our chat module: `build logos`, then `LOCAL=1 PEER=phi` before `start logos`.
- Logos Chat is connected, and its network is there: `app connect logos`, `app click sidebar.app.hurdling_cats_logos_ui`, `app wait connection Connected 120`, `app click sidebar.app.hurdling_cats_ui`.

Steps:

- **Start the video.** `app film logos-killed`
- **Write to each other.** `app key ctrl+n`, `app click addressField`, `app type addressField {peer}`, `app click nameField`, `app type nameField Robin`, `app click startButton`, `app wait messageField "" 60`, `app click messageField`, `app type messageField "Is anybody there"`, `app key Return`, `app peer heard "Is anybody there"`, `app peer say "Always"`, `app wait text=Always "" 60`.
- **End at once, while writing.** `app type messageField "Just before the power went"`, `app key Return`, `app kill`. They write meanwhile: `app peer say "While you were gone"`.
- **Come back.** `app open`, `app click sidebar.app.hurdling_cats_ui`, `app wait row=Robin "" 60`, `app click row=Robin`, `app wait "text=While you were gone" "" 60`. What was being written is there or went out, once: `app peer heard "Just before the power went"`, `app wait "text=Just before the power went"`, `app shot back`.
- **They end at once.** `app peer kill`, `app type messageField "While they were gone"`, `app key Return`, `app peer load`, `app peer heard "While they were gone"`, `app wait "has=Delivered" "" 90`, `app shot they-are-back`.
- **Start, and the chat module hangs.** `app kill`, `app open phi_chat_module`, `app click sidebar.app.hurdling_cats_ui`, `app wait emptyList "Loading chats…" 20`, `app click sidebar.app.hurdling_cats_logos_ui`, `app wait waiting "is starting" 20`, `app shot starting`. After a minute it says that it isn't working. The account is there, and nothing offers to start one: `app wait waiting "isn't working now" 90`, `app wait start "Try again"`, `app gone error`, `app shot not-working`. So says the chat list: `app click sidebar.app.hurdling_cats_ui`, `app wait emptyList "can't be shown now"`, `app shot not-shown`.
- **It answers again.** `app thaw phi_chat_module`, `app wait row=Robin "" 60`, `app click row=Robin`, `app wait "text=While they were gone"`, `app click messageField`, `app type messageField "All there again"`, `app key Return`, `app peer heard "All there again"`, `app shot again`.
- **Proof.** End the video: `app cut`.

## Gotchas

- Until the chat module 0.6.1, one start in a few hung like this by itself, when messages were waiting: two of its threads waited for each other. The chats were not gone.
- `kill` ends Basecamp as `kill -9` does. What was typed and not yet taken by the app is a draft, and comes back as one.
- In a group of three, with each ended 7 times while the others wrote, all 112 messages and 12 reactions were on every side once and in the same order, and every one got to "Delivered" (2027-01-02). The module's own test, `tests/interop/run.py killed` in logos-chat-module, does it 50 times.
