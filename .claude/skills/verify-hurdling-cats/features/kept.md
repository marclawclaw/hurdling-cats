# Drafts and unsent messages

A person writes something, it can't be sent or isn't finished, and they quit Basecamp. When they open it again, all of it is there. Nothing goes out by itself, and what they send again arrives once.

## Sub-features

- `draft` has a draft in the list and in the field after quitting.
- `failed` has a message that got no answer, with its reason, "Send again" and "Discard".
- `under-way` has a message that was on its way when the app closed, and says that it may have been sent.
- `again` sends one again, once.
- `discard` throws one away for good.
- `sent` doesn't offer a message again that was sent before quitting.
- `secret` has none of it readable on disk.
- `settings` says how it is kept.

## How to get to it (user POV)

- Write in a chat and quit Basecamp with Ctrl+Q, or go to another chat first.
- Send while the account's adapter hangs.
- Settings > Chats, for how it is kept.

## Driving it with app

Preconditions:

- Matrix is connected: `app connect matrix`.
- Alice, our account, is in two rooms with Bob: `app room bob "Book swap"`, `app click "row=Book swap"`, `app click accept`, `app wait messageField`, `app room bob "Weekend hike"`, `app click "row=Weekend hike"`, `app click accept`, `app wait messageField`.

- **Start the video.** `app film kept`
- **Send one that arrives.** `app click messageField`, `app type messageField "I know a good trail"`, `app key Return`, `app wait sentState Sent`, `app heard bob "I know a good trail"`.
- **Leave a draft in another chat.** `app click "row=Book swap"`, `app click messageField`, `app type messageField "Has anyone read the one about owls"`, `app click "row=Weekend hike"`, `app wait "row=Book swap" "Draft: Has anyone read the one about owls"`.
- **Send while Matrix hangs.** `app freeze matrix`, `app click messageField`, `app type messageField "Meet at the station"`, `app key Return`. After three tries: `app wait pendingState "No answer. It may or may not have been sent." 40`, `app wait sendAgain`, `app shot not-sent`.
- **Quit while another is on its way.** `app click messageField`, `app type messageField "Bring a map"`, `app key Return`, `app restart`, `app click sidebar.app.hurdling_cats_ui`.
- **All is there.** The list says so: `app wait "row=Weekend hike" "Not sent" 30`, `app wait "row=Book swap" "Draft: Has anyone read the one about owls"`, `app shot list-after`. In the chat: `app click "row=Weekend hike"`, `app wait "text=Meet at the station"`, `app wait "text=Bring a map"`, `app wait pendingState@1 "No answer. It may or may not have been sent. The protocol restarted since, so sending again may repeat it."`, `app wait pendingState@2 "Closed while sending. It may or may not have been sent."`, `app shot chat-after`. The one that arrived isn't offered: `app gone sendAgain@3`.
- **Nobody can read it on disk.** `app unreadable "Meet at the station"`, `app unreadable "Bring a map"`, `app unreadable "Has anyone read the one about owls"`.
- **Send one again.** `app click sendAgain@1`, `app heard bob "Meet at the station"`, `app gone sendAgain@2`, `app shot sent-again`.
- **Discard the other.** `app click discard`, `app gone pending`.
- **Finish the draft.** `app click "row=Book swap"`, `app wait messageField "Has anyone read the one about owls"`, `app shot draft-after`, `app click messageField`, `app key ctrl+a`, `app key Delete`.
- **How it is kept.** `app key ctrl+comma`, `app click "text=Chats"`, `app wait "text=Drafts and unsent messages"`, `app shot settings`, `app key Escape`.
- **Nothing comes back a second time.** `app restart`, `app click sidebar.app.hurdling_cats_ui`, `app wait "row=Weekend hike" "!Not sent" 30`, `app wait "row=Book swap" "!Draft"`, `app click "row=Weekend hike"`, `app wait "text=Meet at the station"`, `app gone pending`, `app heard bob "Meet at the station"`, `app heard bob "I know a good trail"`.
- **Quit right after the last letter.** `app click messageField`, `app type messageField "See you there at nine"`, `app restart`, `app click sidebar.app.hurdling_cats_ui`, `app wait "row=Weekend hike" "Draft: See you there at nine" 30`.
- **Proof.** `app shot all-done`. End the video: `app cut`. The video shows Basecamp closing and opening three times; `steps.log` has what Bob got, and that no file had the texts in it.

## Gotchas

- `app freeze` stops the adapter's process as a computer does that is out of memory. It ends when Basecamp quits, which takes the adapter along. What the adapter hadn't read by then never went out, so Bob gets "Meet at the station" from "Send again" alone.
- A homeserver that can't be reached is another thing: Matrix takes the message and keeps it itself, and the chat app has nothing to keep.
- Drafts are written down every half a second and as Basecamp quits. If it crashes, the last half a second is lost.
- A run has no keyring, so Settings say "without real encryption" and the key lies beside the file. With a keyring is only in the tests of the hub, with one made for them.
- Not driven: replies in threads, a chat that was left, signing out, a locked keyring, a full disk. `ui/tests/tst_store.qml` and `hub/rust-lib/core/tests/kept.rs` have them.
- `app unreadable` doesn't look at the homeserver, which does have what was sent.
