# After a restart

A person quits Basecamp and opens it again. Their accounts are still signed in, their chats and messages come back without a new question, and an account that isn't running can be brought back with one press.

## Sub-features

- `returns` shows the Matrix chats again without signing in.
- `history` shows the messages from before.
- `works` still sends after the restart.
- `missed` shows what arrived while it was closed.
- `stopped` says when an account isn't running, and brings it back.

## How to get to it (user POV)

- Quit Basecamp with Ctrl+Q, open it again, and press Hurdling Cats in the bar.
- Press the line under the list that says that something isn't running.

## Driving it with app

Preconditions:

- Mock and Matrix are connected: `app connect mock`, `app connect matrix`.
- Alice, our account, is in a room with Bob that has a message: `app room bob "Weekend hike"`, `app click "row=Weekend hike"`, `app click accept`, `app wait messageField`, `app say bob "Bring water"`, `app wait "text=Bring water"`.

- **Start the video.** `app film restart`
- **Before.** `app shot before`
- **Quit and open again.** `app restart`, `app click sidebar.app.hurdling_cats_ui`. The chat is back, with no question: `app wait "row=Weekend hike" "" 30`, `app shot returned`.
- **Read the old messages.** `app click "row=Weekend hike"`, `app wait "text=Bring water"`.
- **Send.** `app click messageField`, `app type messageField "I am back"`, `app key Return`, `app wait "text=I am back"`, `app heard bob "I am back"`, `app shot sent`.
- **Bring back what isn't running.** The line under the list says it: `app wait troubleText "Mock isn't running"`, `app shot stopped`. Press it: `app click trouble`, `app wait "row=Cat herders" "" 30`, `app gone trouble`.
- **Proof.** `app shot after`. End the video: `app cut`. The video shows Basecamp closing and opening; `steps.log` has the event that Bob got after the restart.

## Gotchas

- Not driven yet: `missed`.
- The mock isn't started with Hurdling Cats, as any adapter that isn't ours, so "isn't running" is right after a restart. It forgets its messages, because it keeps them in memory.
- For Matrix, the same line would be a bug.
- Logos Chat ends all groups at a restart, and chats with one person go on in a way of their own. [logos-chat](logos-chat.md) covers that.
- Quitting is a real Ctrl+Q. If it takes over 20 seconds, `app restart` fails, and that is a finding.
