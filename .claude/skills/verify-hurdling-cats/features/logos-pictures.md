# Pictures in Logos Chat

A person sends a small picture to somebody in Logos Chat, and sees the ones they get. It goes as many small messages, because only those fit through Logos' mixnet, so a large picture arrives smaller than it was. What is the same in all chats, such as enlarging a picture, is in [Pictures](./pictures.md).

## Sub-features

- `send` sends a photo with words. The other person gets it whole, upright, in at most 40 KB, and without the place and the phone that the file named.
- `alone` sends one without words.
- `receive` shows what they send, although its parts come in any order.
- `again` has all of them back after a restart.

## How to get to it (user POV)

- Open a Logos Chat and press the picture button left of the field.

## Driving it with app

Preconditions:

- `build logos`, then `PEER=phi` before `start logos`, so that the peer runs our fork of Logos' chat module. Logos' own can't show pictures, so the button isn't there in a chat with it. Where `logos.dev` can't be reached, add `LOCAL=1`, and say so with the proof.
- There are two pictures: `app photo "cat at dusk.jpg" 1200 1600`, as a phone writes it, and `app photo "wide cat.jpg" 320 200`.

- **Start the video, and connect.** `app film logos-pictures`, `app connect logos`, `app click sidebar.app.hurdling_cats_logos_ui`, `app wait connection Connected 120`, `app click sidebar.app.hurdling_cats_ui`.
- **Start a chat.** `app key ctrl+n`, `app click addressField`, `app type addressField {peer}`, `app click startButton`, `app wait messageField "" 60`, `app click messageField`, `app type messageField "Look at this"`, `app key Return`, `app peer heard "Look at this"`, `app shot before`.
- **Send.** `app click attachButton`, `app pick "cat at dusk.jpg"`, `app wait attachedName "cat at dusk.jpg"`, `app click messageField`, `app type messageField "On the roof again"`, `app shot picked`, `app key Return`, `app wait "text=On the roof again"`, `app pictured peer "On the roof again"`, `app wait sentState "Sent, arrival not confirmed" 60`, `app pause 2`, `app shot sent`. The cat's ears are up, here and in the file that the peer got.
- **Send one alone.** `app click attachButton`, `app pick "wide cat.jpg"`, `app wait attachedName "wide cat.jpg"`, `app click sendButton`, `app gone attachedName`, `app pictured peer`, `app pause 2`, `app shot sent-alone`.
- **Receive.** `app picture peer "wide cat.jpg" "Mine does that too"`, `app wait "text=Mine does that too" "" 60`, `app wait pictureImage`, `app pause 2`, `app shot received`.
- **Restart.** `app restart`, `app click sidebar.app.hurdling_cats_ui`, `app wait "rowLine=Mine does that too" "" 60`, `app click "rowLine=Mine does that too"`, `app wait "text=Mine does that too"`, `app wait pictureImage`, `app pause 2`, `app shot again`.
- **Proof.** End the video: `app cut`. The files that the peer got are with the evidence: look at them too.

## Gotchas

- The peer's side of the pieces is written from Logos' specification, in `app`, and not from our adapter's code.
- Not driven: groups, a picture with lost pieces, and a second try after a failure. Tests of the adapter cover them.
