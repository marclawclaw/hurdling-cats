# Read and send messages

A person opens a chat, reads what others wrote and answers. The other side gets each message once.

## Sub-features

- `invite` shows an invitation and joins on "Accept".
- `read` shows messages that arrive while the chat is open.
- `send-enter` sends with Enter.
- `send-button` sends with the Send button.
- `reply` sends an answer that quotes a message.
- `new-chat` starts a chat with an address, encrypted.
- `retry` sends a failed message again.

## How to get to it (user POV)

- Click a chat in the list, or go to it with Alt+Down and Alt+Up.
- Search with Ctrl+F and press Enter.
- Start a chat with `+` above the list, or Ctrl+N.
- Point at a message for its buttons, or right-click it for its menu.

## Driving it with app

Preconditions:

- Mock and Matrix are connected: `app connect mock`, `app connect matrix`.
- Bob has invited alice, our account: `app room bob "Weekend hike"`.

- **Start the video.** `app film read-and-send`
- **Accept an invitation.** Click the chat: `app click "row=Weekend hike"`. It says that it is an invitation: `app wait insteadText "You're invited to this chat."`, `app shot invitation`, `app click accept`, `app wait messageField`.
- **Read.** Bob writes while the chat is open: `app say bob "Shall we hike on Sunday?"`. It appears by itself: `app wait "text=Shall we hike on Sunday?"`, `app shot received`.
- **Send with Enter.** Type and press Enter: `app click messageField`, `app type messageField "Yes, let's go"`, `app shot typed`, `app key Return`. It appears and is sent: `app wait "text=Yes, let's go"`, `app wait sentState Sent`. Bob got it once: `app heard bob "Yes, let's go"`.
- **Reply.** Point at Bob's message and press its reply button: `app click "text=Shall we hike on Sunday?" hover`, `app click reply`, `app wait composerContext`, `app type messageField "What time?"`, `app shot replying`. Press Send: `app click sendButton`, `app wait quoteText "Shall we hike on Sunday?"`, `app shot replied`, `app heard bob "What time?"`.
- **Start a chat.** Press Ctrl+N and give an address: `app key ctrl+n`, `app click addressField`, `app type addressField @carol:localhost`, `app shot new-chat`, `app click startButton`. The chat is encrypted: `app wait security "End-to-end encrypted"`. Write: `app click messageField`, `app type messageField "Hi Carol"`, `app key Return`, `app wait "text=Hi Carol"`, `app wait sentState Sent`, `app shot encrypted-chat`.
- **Send a failed message again.** Open the mock's chat with Alice, whose last messages failed: `app click row=Alice`, `app wait "text=Did not go out"`, `app shot failed`, `app click retry`. The button goes: `app gone retry`, `app shot sent-again`.
- **Proof.** End the video: `app cut`. The video shows typing and sending; `steps.log` has Bob's side, with the event of each message that he got.

## Gotchas

- "Sent" in the app says what the app believes. Only `app heard` asks the homeserver. It fails if a message arrived twice.
- Bob and the others are plain accounts, not apps: they can't read encrypted messages. `app heard` works in a room made with `app room`, which isn't encrypted. That Carol can read "Hi Carol" is not covered here.
- The message buttons are there only while the pointer is on the message.
- What a message says and its preview in the list are two things: `text=` finds the message, the list's line starts with the protocol.
