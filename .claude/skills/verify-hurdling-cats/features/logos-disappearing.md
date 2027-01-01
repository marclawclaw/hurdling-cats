# Logos Chat: disappearing messages

Somebody sets how long new messages stay. Each goes from a person's computer that long after they read it, and from the sender's that long after sending. The chat says who chose what, and its header shows how long.

## Sub-features

- `choose` sets the time in the details, and the other side follows.
- `sent` has our message go, here and there.
- `received` has theirs go only after it was read.
- `theirs` shows that the other person changed the time.
- `stays` keeps what was written before.

## How to get to it (user POV)

- The chat's details, "Disappearing messages".
- "Message info" in a message's menu says when it disappears.

## Driving it with app

Preconditions:

- A run with a network of its own and a peer with our chat module: `build logos`, then `LOCAL=1 PEER=phi` before `start logos`.
- Logos Chat is connected, and its network is there: `app connect logos`, `app click sidebar.app.hurdling_cats_logos_ui`, `app wait connection Connected 120`, `app click sidebar.app.hurdling_cats_ui`.

- **Start the video.** `app film logos-disappearing`
- **Write something that stays.** `app key ctrl+n`, `app click addressField`, `app type addressField {peer}`, `app click startButton`, `app wait messageField "" 60`, `app click messageField`, `app type messageField "This one stays"`, `app key Return`, `app peer heard "This one stays"`, `app peer say "So does this"`, `app wait "text=So does this" "" 60`.
- **Choose a time.** `app key ctrl+i`, `app wait disappearing`, `app shot off`, `app click disappearing`, `app shot choices`, `app click "text=30 seconds"`, `app wait headerDisappearing "30 seconds"`, `app wait "has=You set new messages to disappear 30 seconds"`, `app shot chosen`, `app key ctrl+i`.
- **Send one that goes.** `app click messageField`, `app type messageField "The code is 4711"`, `app key Return`, `app peer heard "The code is 4711"`, `app peer read "The code is 4711"`, `app shot sent`, `app gone "text=The code is 4711" 45`, `app peer gone "The code is 4711"`, `app wait "text=This one stays"`, `app shot sent-gone`.
- **Get one while not looking.** `app click sidebar.app.hurdling_cats_logos_ui`, `app peer say "Burn after reading"`, `app pause 40`, `app click sidebar.app.hurdling_cats_ui`, `app wait "text=Burn after reading"`, `app shot unread-waits`, `app click "text=Burn after reading@2" right`, `app click menuInfo`, `app wait infoDisappears Disappears`, `app shot info`, `app click infoClose`, `app gone "text=Burn after reading" 50`, `app shot read-gone`.
- **They change it.** `app peer timer 3600`, `app wait headerDisappearing "1 hour" 60`, `app shot theirs`, `app peer timer 0`, `app gone headerDisappearing 60`. Three in a row are folded: `app click foldLink`, `app wait "has=turned off disappearing messages"`, `app shot turned-off`.
- **Proof.** End the video: `app cut`.

## Gotchas

- Between writing and the time's end there are 30 seconds. On a slow computer the peer may hear of the message late: its own time starts with `peer read`.
- Messages are erased by the module, once a second while it runs, and at its start.
- Not driven: what was read on one of several devices. There is one device for each account yet.
