# Logos Chat identities

A person has several Logos Chat identities side by side, each with its own name, address and chats. One can be a throwaway: it is never saved, and is gone once Basecamp is closed.

## Sub-features

- `throwaway` makes an identity that is erased when Basecamp is closed.
- `keep` makes one that stays.
- `from` chooses which one starts a chat.
- `whose` says which identity a chat belongs to, in the list, above the field and in the details.
- `nothing-left` finds nothing of the throwaway on the disk after a restart.
- `remove` erases one for good, and says first what is lost.

## How to get to it (user POV)

- "New identity…" and "Remove…" in Logos Chat Settings.
- "From" in New chat and New group, once there are several.

## Driving it with app

Preconditions:

- A run with a peer, who can use our chat module or Logos' own: `build logos`, then `PEER=phi` before `start logos`, with `LOCAL=1` where the public network can't be reached.
- Logos Chat is connected, and its network is there: `app connect logos`, `app click sidebar.app.hurdling_cats_logos_ui`, `app wait connection Connected 120`.

- **Start the video.** `app film logos-identities`
- **Make a throwaway.** `app shot one`, `app click newIdentity`, `app click newName`, `app type newName "Night cat"`, `app click throwaway`, `app shot making`, `app click makeIdentity`, `app wait identityName@2 "Night cat" 60`, `app wait identityNote "Throwaway: it and its chats are erased when you close Basecamp"`, `app shot two`.
- **Write as it.** `app click sidebar.app.hurdling_cats_ui`, `app key ctrl+n`, `app click accountPicker`, `app pause 1`, `app key Down`, `app key Return`, `app shot from`, `app click addressField`, `app type addressField {peer}`, `app click startButton`, `app wait messageField "" 60`, `app click messageField`, `app type messageField "A word from the night cat"`, `app key Return`, `app peer heard "A word from the night cat"`, `app peer say "Good evening"`, `app wait "text=Good evening" "" 60`. The chat says whose it is: `app wait rowLine "Logos Chat (Night cat)"`, `app key ctrl+i`, `app wait "has=throwaway"`, `app shot whose`, `app key ctrl+i`.
- **Make one to keep.** `app click sidebar.app.hurdling_cats_logos_ui`, `app scroll newIdentity`, `app click newIdentity`, `app click newName`, `app type newName "Day cat"`, `app scroll makeIdentity`, `app click makeIdentity`, `app wait "text=Day cat" "" 60`.
- **Close Basecamp, and come back.** `app restart`, `app click sidebar.app.hurdling_cats_logos_ui`, `app wait identityName@2 "Day cat" 60`, `app gone "text=Night cat"`, `app shot after-restart`. Its chat is gone too, and nothing on the disk has its name or a word of it: `app click sidebar.app.hurdling_cats_ui`, `app wait chatsTab "" 40`, `app pause 3`, `app gone "has=Good evening"`, `app unreadable "Night cat"`, `app unreadable "A word from the night cat"`, `app shot chats`.
- **Remove the other.** `app click sidebar.app.hurdling_cats_logos_ui`, `app click remove`, `app wait "has=Its key and its chats are erased from this computer, for good"`, `app shot removing`, `app click removeForGood`, `app gone "text=Day cat" 60`, `app shot removed`.
- **Proof.** End the video: `app cut`.

## Gotchas

- What stays by design: a name that the person gives to somebody from a throwaway's chat, and the throwaway's own name and address in Logos' directory. The settings app says so.
- `unreadable` looks for plain text. That chat_module keeps nothing of a throwaway is for its own tests to show.
- The first identity has no "Remove…". It can't be removed.
