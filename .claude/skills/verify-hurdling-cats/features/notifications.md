# Notifications

While the person does something else, the desktop tells them of new messages, and shows on Basecamp's icon how many chats have some. It names the chat, and doesn't show the text unless they choose that. A click brings Basecamp to the front with the chat open.

## Sub-features

- `arrives` shows a notification while Hurdling Cats isn't in front, and a later one for the same chat in its place.
- `watched` shows none while the person has Hurdling Cats in front of them.
- `click` opens the chat, and brings back a window that was closed.
- `read` takes the notification away once the chat is read.
- `count` is the number of chats with something new, on Basecamp's icon.
- `details` is the setting for what they show: nothing, no details, who wrote, or also what.

## How to get to it (user POV)

- Get a message while another app, or none, is in front.
- Click the notification.
- Settings > Chats > Notifications.

## Driving it with app

Preconditions:

- The run was started with a desktop that shows notifications: `NOTIFY=1 app start`.
- Mock is connected: `app connect mock`. Its chat with Alice has an unread message. "Cat herders" is open: `app click "row=Cat herders"`, `app wait chatTitle "Cat herders"`.

- **Start the video.** `app film notifications`
- **Look at the app.** Alice writes, and only the list says so: `app receive direct "Are you there?"`, `app wait row=Alice "Are you there?"`, `app pause 2`, `app popup "!Alice"`, `app icon 3`, which also counts the invitation to "Book club" and a mention in a channel, `app shot watched`.
- **Do something else.** Close the window: `app hide`, `app pause 1`. Alice writes again: `app receive direct "The blue door, at nine"`, `app popup "Alice | 3 new messages"`, `app popup "!blue door"`, `app shot arrived`.
- **Another chat.** `app receive group "Who has the key?"`, `app popup "Cat herders | "`, `app popup "Alice | 3 new messages"`, `app shot two`.
- **Click it.** The newest is on top. Basecamp comes back, with that chat: `app popup click`, `app wait chatTitle "Cat herders"`, `app wait "text=Who has the key?"`, `app shot clicked`. It is read now, and its notification gone: `app popup "!Cat herders"`. Alice's is still there: `app popup "Alice | 3 new messages"`.
- **Read the other.** `app click row=Alice`, `app wait "text=The blue door, at nine"`, `app popup "!Alice"`, `app icon 2`, `app shot read`.
- **Choose to see the text.** `app key ctrl+comma`, `app click "text=Chats"`, `app wait alertsRow`, `app shot setting`, `app click alerts`, `app click "text=Who and what"`, `app shot chosen`, `app hide`, `app pause 1`, `app receive direct "The red door, at ten"`, `app popup "Alice | The red door, at ten"`, `app shot text`.
- **Quit.** `app popup click`, `app wait chatTitle Alice`, `app click sidebar.app.hurdling_cats_mock_ui`, `app pause 2`, `app receive direct "The green door, at noon"`, `app popup "Alice | "`, `app quit`, `app popup "!Alice"`, `app shot quit`.
- **Proof.** End the video: `app cut`. `arrived` shows the notification without the text, `clicked` the chat it opened.

## Gotchas

- The program that shows notifications is mako, and the number on the icon is only read from the bus: no desktop draws it here. Say so. KDE Plasma and Ubuntu's dock draw it; plain GNOME, as on Fedora, doesn't.
- There is no tray in a run, so `app hide` stands in for closing the window into the tray.
- The notification that is clicked is found by its place at the top right, as no inspector sees it.
- Not driven: closing only the tab of Hurdling Cats, which takes its notifications away too. Nothing here can click on a tab's cross.
- Not driven: GNOME's and KDE's own ways of showing them, throwaway identities, muted chats, a desktop without notifications. The tests in `ui/tests/tst_alerts.qml` have the last three.
