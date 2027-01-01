# Pictures

A person sees the pictures that a friend sends, opens one over the whole app, and sends some of their own, with words or without. This recipe is for Matrix; [Pictures in Signal](./signal-pictures.md) is for Signal.

## Sub-features

- `receive` shows a picture in the chat, upright and with its caption, without a click.
- `large` shows it over the whole app, and goes back.
- `pick` takes a file from Qt's dialog, shows what will be sent, and lets go of it again.
- `send` sends it alone or with words. The friend gets it upright, and without the place and the phone that the file named.
- `again` has all of them back after a restart.
- `refuse` says why a file that isn't a picture can't be sent.

## How to get to it (user POV)

- Open a chat that has a picture. Click the picture, or go to the message with the keyboard and press Enter.
- Press the picture button left of the field.

## Driving it with app

Preconditions:

- Matrix is connected: `app connect matrix`.
- There are two pictures: `app photo "cat at dusk.jpg" 1200 1600`, as a phone writes it, on its side and with a place in it, and `app photo "wide cat.png" 900 600`.

- **Start the video.** `app film pictures`
- **Receive.** Bob makes a room and sends the photo: `app room bob "Cat photos"`, `app click "row=Cat photos"`, `app click accept`, `app wait messageField`, `app picture bob "cat at dusk.jpg" "On the roof again"`, `app wait "text=On the roof again"`, `app wait pictureImage`, `app pause 1`, `app shot received`. The cat's ears are up.
- **Enlarge.** `app click picture`, `app wait viewedName "cat at dusk.jpg"`, `app pause 1`, `app shot large`, `app key Escape`, `app gone viewedName`.
- **Pick, and think again.** `app click attachButton`, `app pause 1`, `app shot dialog`, `app pick "wide cat.png"`, `app wait attachedName "wide cat.png"`, `app click detach`, `app gone attachedName`.
- **Send one alone.** `app click attachButton`, `app pick "wide cat.png"`, `app wait attachedName "wide cat.png"`, `app click sendButton`, `app gone attachedName`, `app wait sentState Sent`, `app pictured bob`, `app shot sent-alone`.
- **Send one with words.** `app click attachButton`, `app pick "cat at dusk.jpg"`, `app wait attachedName "cat at dusk.jpg"`, `app click messageField`, `app type messageField "Mine does that too"`, `app shot picked`, `app key Return`, `app wait "text=Mine does that too"`, `app wait sentState Sent`, `app pictured bob "Mine does that too"`, `app shot sent`.
- **Not a picture.** `app photo "broken.png" 0 0`, `app click attachButton`, `app pick "broken.png"`, `app wait "has=Couldn't attach it"`, `app shot refused`.
- **Restart.** `app restart`, `app click sidebar.app.hurdling_cats_ui`, `app click "row=Cat photos"`, `app wait "text=Mine does that too"`, `app wait pictureImage@1`, `app pause 2`, `app shot again`.
- **Proof.** End the video: `app cut`. The files that Bob got are with the evidence: look at them too.

## Gotchas

- The dialog is a window of its own, which the inspector doesn't see. `app pick` types the path into it, with Ctrl+L. On a person's desktop it is the desktop's own dialog.
- `app pictured` fails if the file still has what the phone wrote into it. What the picture looks like, only you can see.
- Bob's room isn't encrypted, as he is no app and couldn't read it. Encrypted pictures both ways are in `./check.sh rust matrix`.
- Not driven: a picture that can't be loaded and "Try again", pictures in threads, GIF and WebP, and very large ones. Tests of the UI and the hub cover them.
