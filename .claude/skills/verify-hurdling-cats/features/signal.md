# Signal

A person links the app to the Signal account on their phone by its QR code. They read and answer one friend and a group, see what they write on the phone, find it all again after a restart, and unlink.

## Sub-features

- `link` shows a QR code, which the phone scans, and then the account.
- `read` shows a message that came in as unread. Its writer learns that it was read only once they have been answered.
- `send` sends an answer, which the friend gets once, and says when it has reached them.
- `group` shows a group once somebody writes in it, and an answer reaches both others.
- `phone` shows what the person wrote on their phone.
- `again` has the chats back after a restart, with what came in meanwhile.
- `unlink` removes the account here and on the server.

## How to get to it (user POV)

- Press "Add account" and choose Signal, or open Signal Settings from Basecamp's bar.
- Unlink: "Unlink…" at the end of Signal Settings.

## Driving it with app

Preconditions:

- A run with Signal: `build signal`, then `start signal`. It needs no network: Signal's servers are its own mock server, and alice's phone, Bob Tabby and Carol Manx are people on that.
- No account is connected.

- **Start the video.** `app film signal`
- **Ask for a code.** Press "Add account" and choose Signal: `app click sidebar.app.hurdling_cats_ui`, `app click firstAccount`, `app click text=hurdling_cats_signal_ui`, `app wait device "Hurdling Cats"`, `app shot settings`, `app click link`, `app wait qr`, `app shot code`.
- **Link.** The phone's camera reads the code from the display: `app phone scan`, `app wait confirmText "read and send in all Signal chats"`, `app shot question`, `app click confirmYes`, `app wait chatsTab`, `app phone linked 1`.
- **Read.** Bob writes, and nobody has opened it: `app say bob "Shall we hike on Sunday?"`, `app wait "row=Bob Tabby" "(unread)"`, `app untold bob "Shall we hike on Sunday?"`, `app shot unread`. Open it: `app click "row=Bob Tabby"`, `app wait "text=Shall we hike on Sunday?"`, `app wait security "End-to-end encrypted"`. Bob isn't told, as nobody has answered him yet: `app pause 2`, `app untold bob "Shall we hike on Sunday?"`.
- **Send.** `app click messageField`, `app type messageField "Yes, let's go"`, `app key Return`, `app wait sentState Sent`, `app heard bob "Yes, let's go"`, `app shot sent`. Bob opens it: `app reads bob "Yes, let's go"`, `app wait sentState Delivered`, `app shot delivered`. From now on he is told what is read: `app say bob "What time?"`, `app wait "text=What time?"`, `app told bob "What time?"`.
- **A group.** `app phone group "Weekend hike"`, `app say carol "Boots on!" "Weekend hike"`, `app click "row=Weekend hike"`, `app wait "text=Boots on!"`, `app click messageField`, `app type messageField "See you there"`, `app key Return`, `app wait sentState Sent`, `app heard bob "See you there"`, `app heard carol "See you there"`, `app shot group`.
- **On the phone.** `app phone write bob "Written on my phone"`, `app click "row=Bob Tabby"`, `app wait "text=Written on my phone"`, `app shot phone`.
- **Restart.** `app restart`, `app click sidebar.app.hurdling_cats_ui`, `app wait "row=Bob Tabby"`, `app click "row=Bob Tabby"`, `app wait "text=Written on my phone"`, `app say bob "Still there?"`, `app wait "text=Still there?"`, `app click messageField`, `app type messageField "Still here"`, `app key Return`, `app heard bob "Still here"`, `app shot again`.
- **Unlink.** `app click sidebar.app.hurdling_cats_signal_ui`, `app click state hover`, `app scroll unlink`, `app click unlink`, `app scroll confirmUnlink`, `app shot unlink`, `app click confirmUnlink`, `app wait link`. The server forgot the device, and the chats are gone from the list here: `app phone linked 0`, `app shot unlinked`, `app click sidebar.app.hurdling_cats_ui`, `app gone "row=Bob Tabby"`, `app shot empty`.
- **Proof.** End the video: `app cut`.

## Gotchas

- The server is `@signalapp/mock-server`, which Signal Desktop's own tests use. It checks the encryption, the keys and the group credentials for real. It isn't Signal's server: rate limits, captchas, refusals of other clients and changes on the real side don't show here.
- After `app restart` the settings app has to be opened from the bar again.
- Known fault, seen 2026-12-30: a chat that was open while unlinking stays on screen with its messages, under "Couldn't read the messages. no such account".
- "Delivered" is also what the app says when Bob has read it: the contract has nothing between.
- Not driven: replies, edits, reactions, deletions, disappearing messages, starting a chat, a second device, a code that ran out, and an unlinking from the phone.
- The adapter is a test build, which differs in the addresses, certificate and public keys of the servers. See `protocols/signal/test-server/`.
