# Older messages in Signal

A person links the app to their Signal account and lets the phone send its chats. They use the app meanwhile, then find their friends, groups and old messages in it, as read or unread as on the phone.

## Sub-features

- `coming` says in the settings app that the phone is sending the chats, while the app is used.
- `chats` shows one-to-one and group chats from before linking, in order, with answers, reactions and pictures.
- `once` shows a message that came both ways only once.
- `quiet` shows what the phone hasn't read as unread, without a notification, and tells nobody that anything was read.
- `timers` keeps the time that messages have left, and nothing of a picture that was to be seen once.
- `again` has all of it after a restart, and nothing of it readable in a file.
- `damaged`, `refused` and `declined` say in the settings app that there are no older messages, and the app works.

## How to get to it (user POV)

- While linking, choose on the phone to transfer the message history.
- What became of it: "Older messages" in Signal Settings.

## Driving it with app

Preconditions:

- A run with Signal, on a desktop that shows notifications: `build signal`, then `NOTIFY=1 app start signal`. No account is connected.
- Before linking, alice has a group, and bob sent her a picture there and one in their own chat: `app phone group "Allotment"`, `app say carol "The beans are up" "Allotment"`, `app photo "cat at dusk.jpg" 1200 1600`, `app picture bob "cat at dusk.jpg" "On the roof again"`. Her phone also has chats of years, which `phone.mjs` lists.

- **Start the video.** `app film signal-history`
- **Ask for a code.** `app click sidebar.app.hurdling_cats_ui`, `app click firstAccount`, `app click text=hurdling_cats_signal_ui`, `app wait device "Hurdling Cats"`, `app click link`, `app wait qr`, `app wait how "transfer your message history"`, `app shot code`.
- **Link, and let the phone send its chats.** `app phone scan history`, `app wait confirmText "read and send in all Signal chats"`, `app click confirmYes`, `app wait chatsTab`, `app phone linked 1`.
- **Use it meanwhile.** Bob writes: `app say bob "While you wait"`, `app click "row=Bob Tabby"`, `app wait "text=While you wait"`, `app wait "row=Bob Tabby" "!(unread)"`, `app click sidebar.app.hurdling_cats_signal_ui`, `app click state hover`, `app scroll history`, `app wait history "Your phone is sending"`, `app shot coming`.
- **They come.** The window is closed, and nothing pops up: `app click sidebar.app.hurdling_cats_ui`, `app hide`, `app pause 1`, `app phone history`, `app pause 8`, `app popup "!Carol"`, `app popup "!Bob"`, `app shot quiet`. A new message does: `app say carol "New today" "Allotment"`, `app popup "Allotment | "`, `app popup click`, `app wait chatTitle "Allotment"`, `app wait "text=The beans are up"`, `app wait "text=New today"`, `app shot group`.
- **All chats.** `app wait "row=Carol Manx" "(unread)"`, `app wait "row=Bob Tabby" "!(unread)"`, `app click "text=Earlier chats (1)"`, `app wait "row=Old flatmates"`, `app shot chats`.
- **A friend.** What came both ways is there once, and the picture too: `app click "row=Bob Tabby"`, `app wait "text=While you wait"`, `app wait "text=On the roof again"`, `app wait pictureImage`, `app wait "text=The gate code is 4711"`, `app gone "has=Only for your eyes"`, `app pause 1`, `app shot friend`. Older ones, found by their words: `app click search`, `app type search "three cubs"`, `app pause 2`, `app shot found`.
- **Unread.** Carol isn't told when her chat is opened, as nobody has answered her: `app key Escape`, `app click "row=Carol Manx"`, `app wait "text=Seedling 40"`, `app wait "row=Carol Manx" "!(unread)"`, `app shot unread`, `app untold carol "Are you coming on Saturday?"`, `app untold bob "Dinner at eight"`.
- **Answer.** `app click "row=Bob Tabby"`, `app click messageField`, `app type messageField "I have our old chats"`, `app key Return`, `app wait sentState Sent`, `app heard bob "I have our old chats"`. In the group: `app click "row=Allotment"`, `app click messageField`, `app type messageField "I water them"`, `app key Return`, `app heard carol "I water them"`, `app shot answered`.
- **Time runs out.** The phone gave the code of the gate 45 more seconds: `app click "row=Bob Tabby"`, `app gone "text=The gate code is 4711" 60`, `app wait "text=Dinner at eight"`, `app shot later`.
- **Restart.** `app restart`, `app click sidebar.app.hurdling_cats_ui`, `app wait "row=Carol Manx"`, `app click "row=Bob Tabby"`, `app wait "text=While you wait"`, `app shot again`, `app unreadable "On the roof again"`, `app unreadable "Dinner at eight"`.
- **The settings say so.** `app click sidebar.app.hurdling_cats_signal_ui`, `app click state hover`, `app scroll history`, `app wait history "were taken from your phone"`, `app shot here`.
- **A damaged archive.** Link again: `app scroll unlink`, `app click unlink`, `app scroll confirmUnlink`, `app click confirmUnlink`, `app wait link`, `app click link`, `app wait qr`, `app phone scan history`, `app wait state Connected 60`, `app phone history damaged`, `app scroll history`, `app wait history "can't be read"`, `app shot damaged`.
- **Proof.** End the video: `app cut`. `quiet` shows no notification, `chats` all the chats, `friend` one message that came both ways.

## Gotchas

- Everything in [Signal](./signal.md)'s Gotchas about the mock server holds here.
- No phone makes the archive: `phone.mjs` does, in Signal's format, and Signal's own library has to find it valid. Whether a real phone offers its chats for our code, and what is in its archive, only a real phone shows.
- A phone that declines sends no key: that is `app phone scan` without `history`, as in [Signal](./signal.md). One that can't is `app phone history refused`.
- **Fails:** Carol's chat has 41 messages that the phone hasn't read. It opens at the newest and not at the first of them, without a "New" line, and all count as read then. The UI looks for the first new message only if it is told how many there are, and with a number it would notify the person of old messages.
- Not driven: a phone that never answers, which takes an hour, one that is offline, an import that is interrupted, and an archive that the server no longer has. The adapter's tests cover them.
