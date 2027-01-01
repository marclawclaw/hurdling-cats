# Pictures in Signal

As in [Pictures](./pictures.md), with a friend and a group in Signal.

## Sub-features

- `receive` shows a picture from a friend, with the words that came with it.
- `send` sends one, which the friend gets upright and without the place and the phone that the file named.
- `group` does both in a group.
- `again` has all of them back after a restart.

## How to get to it (user POV)

- As in [Pictures](./pictures.md).

## Driving it with app

Preconditions:

- A run with Signal: `build signal`, then `start signal`, and Signal is connected: `app connect signal`.
- There are two pictures: `app photo "cat at dusk.jpg" 1200 1600`, `app photo "wide cat.png" 900 600`.

- **Start the video.** `app film signal-pictures`
- **Receive.** `app picture bob "cat at dusk.jpg" "On the roof again"`, `app click "row=Bob Tabby"`, `app wait "text=On the roof again"`, `app wait pictureImage`, `app pause 1`, `app shot received`.
- **Send.** `app click attachButton`, `app pick "wide cat.png"`, `app wait attachedName "wide cat.png"`, `app click messageField`, `app type messageField "Mine is wide"`, `app shot picked`, `app key Return`, `app wait "text=Mine is wide"`, `app pictured bob "Mine is wide"`, `app wait sentState Sent`, `app pause 1`, `app shot sent`. Bob opens it: `app reads bob "Mine is wide"`, `app wait sentState Delivered`.
- **A group.** `app phone group "Weekend hike"`, `app picture carol "wide cat.png" "Who is this?" "Weekend hike"`, `app click "row=Weekend hike"`, `app wait "text=Who is this?"`, `app wait pictureImage`, `app click attachButton`, `app pick "cat at dusk.jpg"`, `app wait attachedName "cat at dusk.jpg"`, `app click sendButton`, `app pictured bob`, `app pictured carol`, `app wait sentState Sent`, `app pause 1`, `app shot group`.
- **Restart.** `app restart`, `app click sidebar.app.hurdling_cats_ui`, `app click "row=Bob Tabby"`, `app wait "text=Mine is wide"`, `app wait pictureImage@1`, `app pause 2`, `app shot again`.
- **Proof.** End the video: `app cut`. The files that Bob and Carol got are with the evidence: look at them too.

## Gotchas

- Everything in [Signal](./signal.md)'s Gotchas about the mock server holds here.
- The first message after linking sometimes isn't accepted by the mock server, with a picture or without. The app says so and offers "Send again".
- Not driven: several pictures in one message, and one that Signal's servers have forgotten. The adapter's tests cover them.
