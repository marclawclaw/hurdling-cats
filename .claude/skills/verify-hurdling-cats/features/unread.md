# Unread chats

Chats with something new have a mark in the list. It goes when the person has had the messages in front of them for a second, not before, and they can put it back.

## Sub-features

- `arrives` marks a chat that gets a message while another is open.
- `reads` clears the mark once the person has the chat open.
- `away` keeps the mark while Hurdling Cats is behind another app, even if that chat is open in it.
- `by-hand` marks a chat as unread, and as read again.
- `only-unread` shows only chats with the mark.
- `told` tells the other person in Matrix that a message was read, and not before.

## How to get to it (user POV)

- Get a message in a chat that isn't open.
- Open the chat to read it.
- Use "Mark as unread" or "Mark as read" in the `⋯` menu of the chat, or by right-clicking its row, or Ctrl+Shift+R.
- Choose "Unread only" in the `⋯` menu above the list.

## Driving it with app

Preconditions:

- Mock and Matrix are connected: `app connect mock`, `app connect matrix`.
- Our account is in a room with Bob that has a message: `app room bob "Weekend hike"`, `app click "row=Weekend hike"`, `app click accept`, `app wait messageField`, `app say bob Welcome`, `app wait text=Welcome`.
- "Cat herders" is open, and Alice's chat isn't: `app click "row=Cat herders"`, `app wait chatTitle "Cat herders"`.

- **Start the video.** `app film unread`
- **A message arrives.** Alice writes in her chat: `app receive direct "Are you there?"`. Her row gets the mark, and stays marked: `app wait row=Alice "(unread)"`, `app wait row=Alice "Are you there?"`, `app shot arrived`.
- **Read it.** Open the chat: `app click row=Alice`, `app wait "text=Are you there?"`. The mark goes by itself: `app wait row=Alice "!(unread)" 5`, `app shot read`.
- **Be away.** Open Bob's chat, then go to another app: `app click "row=Weekend hike"`, `app wait "text=Welcome"`, `app told bob Welcome`, `app click sidebar.app.hurdling_cats_mock_ui`, `app wait register`. Bob writes in the chat that is still open behind it, and time passes: `app say bob "Are you coming?"`, `app pause 5`, `app shot away`. Bob isn't told that it was read: `app untold bob "Are you coming?"`.
- **Come back.** `app click sidebar.app.hurdling_cats_ui`, `app wait "text=Are you coming?"`, `app shot back`. Now it is read, and Bob is told: `app wait "row=Weekend hike" "!(unread)" 5`, `app told bob "Are you coming?"`. Go on to Alice's chat: `app click row=Alice`.
- **Mark by hand.** Open the chat's menu and mark it unread: `app click moreButton`, `app click unreadItem`, `app wait row=Alice "(unread)"`, `app shot marked`. It stays marked although the chat is open: `app pause 3`, `app wait row=Alice "(unread)" 1`. Right-click the row and mark it read: `app click row=Alice right`, `app shot menu`, `app click unreadItem`, `app wait row=Alice "!(unread)"`.
- **Proof.** End the video: `app cut`. The screenshots `arrived` and `read` show the row with and without its mark, and `steps.log` shows that Bob was told of the reading only after the person came back.

## Gotchas

- Not driven yet: `only-unread`.
- The line "New" in an open chat stays where it was when the chat was opened. It doesn't show what came later, so it proves nothing about being away.
- `app receive` stands in for the network: the mock has no other side. It needs Mock Settings to have been opened in this run, which `app connect mock` does.
- Don't try to show with this harness that a chat stays unread for the first second. A command takes a third of a second, so that check would sometimes be wrong. The skill `verify-read-by-person` checks when a message counts as read, in every order of events.
- That skill lists known findings about reading. A break here that is in its `findings.tsv` isn't new.
- The number in `Chats 2` counts chats with a mark, not messages.
