# Logos Chat: edit and delete for everyone

Somebody corrects a message that they sent, or deletes it, and it changes for the other person too. It is marked "Edited", or says "Message deleted". Nobody can change what others wrote.

## Sub-features

- `edit` changes a message of yours on both sides, and marks it.
- `delete` leaves "Message deleted" on both sides, after a question.
- `picture` deletes a picture of yours, all of it.
- `theirs` shows what the other person edits and deletes, and offers neither for their messages.
- `away` has them after a restart, also those made meanwhile.

## How to get to it (user POV)

- Point at a message and press `⋯`, or right click it: "Edit" and "Delete…".
- The Up key in the empty message field edits your last message.

## Driving it with app

Preconditions:

- A run with a network of its own and a peer with our chat module: `build logos`, then `LOCAL=1 PEER=phi` before `start logos`.
- Logos Chat is connected, and its network is there: `app connect logos`, `app click sidebar.app.hurdling_cats_logos_ui`, `app wait connection Connected 120`, `app click sidebar.app.hurdling_cats_ui`.

- **Start the video.** `app film logos-edit-delete`
- **Write.** `app key ctrl+n`, `app click addressField`, `app type addressField {peer}`, `app click startButton`, `app wait messageField "" 60`, `app click messageField`, `app type messageField "Dinner at eigt"`, `app key Return`, `app peer heard "Dinner at eigt"`, `app type messageField "My key is under the mat"`, `app key Return`, `app peer heard "My key is under the mat"`, `app peer say "See you there, Bob"`, `app wait "text=See you there, Bob" "" 60`, `app shot written`.
- **Edit it.** `app click "text=Dinner at eigt" right`, `app wait menuEdit`, `app shot menu`, `app click menuEdit`, `app wait composerContext`, `app key ctrl+a`, `app type messageField "Dinner at eight"`, `app key Return`, `app wait "text=Dinner at eight"`, `app wait text=Edited`, `app peer heard "Dinner at eight"`, `app peer lacks "Dinner at eigt"`, `app shot edited`.
- **Delete it.** `app click "text=My key is under the mat" right`, `app wait menuDelete`, `app click menuDelete`, `app shot question`, `app click askYes`, `app wait "text=Message deleted"`, `app gone "text=My key is under the mat"`, `app peer gone "My key is under the mat"`, `app shot deleted`.
- **Delete a picture.** `app photo "wide cat.jpg" 800 400`, `app click attachButton`, `app pick "wide cat.jpg"`, `app wait attachedName "wide cat.jpg"`, `app click sendButton`, `app gone attachedName`, `app pictured peer`, `app wait pictureImage`, `app pause 5`, `app shot picture`, `app click pictureImage right`, `app wait menuDelete`, `app click menuDelete`, `app click askYes`, `app gone pictureImage`, `app shot picture-deleted`.
- **They edit and delete.** `app peer edit "See you there, Bob" "See you there, Alice"`, `app wait "text=See you there, Alice" "" 60`, `app click "text=See you there, Alice@2" right`, `app wait menuReply`, `app gone menuEdit`, `app gone menuDelete`, `app shot theirs-edited`, `app key Escape`.
- **Restart, while they delete.** `app quit`, `app peer delete "See you there, Alice"`, `app pause 3`, `app open`, `app click sidebar.app.hurdling_cats_ui`, `app wait "rowLine=Dinner at eight" "" 120`, `app click "rowLine=Dinner at eight"`, `app wait "text=Dinner at eight@2"`, `app gone "text=See you there, Alice" 60`, `app shot restarted`.
- **Proof.** End the video: `app cut`.

## Gotchas

- The peer's text is on screen twice, in the chat's row and in the chat. Hence `@2`.
- An edit that wasn't sent says "Not sent" under the message, with "Send again". That isn't driven here; unit tests of the adapter cover it.
- Logos' released module shows an edit as garbled text. So neither is offered in a chat with somebody who uses it.
