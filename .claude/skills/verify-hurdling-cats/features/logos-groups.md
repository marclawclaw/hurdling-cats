# Logos Chat groups

A person makes a group in Hurdling Cats and invites somebody by address, in one dialog. The group is in the list with the other chats. Logos Chat takes about two minutes to let somebody in, and the app says so.

## Sub-features

- `make` makes a group with a name, and opens it.
- `invite` invites the addresses typed with it, and shows them as joining until they are in.
- `talk` sends to the group and shows what others write, with the sender.

## How to get to it (user POV)

- Press `+` or Ctrl+N, then "Make a group instead".
- Invite people later with "Invite people…" in the group's details.

## Driving it with app

Preconditions:

- A run with Logos Chat whose peer runs our chat module: `build logos`, then `PEER=phi` before `start logos`. Logos' released module, 0.4.1, speaks an older group protocol: its people join a group, but neither side gets the other's messages. This needs the internet, as in [logos-chat](logos-chat.md).
- The peer is online: `app peer lacks "Hello group"`.

- **Start the video.** `app film logos-groups`
- **Start an account.** `app click sidebar.app.hurdling_cats_ui`, `app click firstAccount`, `app click text=hurdling_cats_logos_ui`. Start it: `app wait start "Start account"`, `app shot not-started`, `app click start`. The question comes by itself, before the network is there: `app wait confirmText "read and send in all Logos Chat chats" 120`, `app click confirmYes`, `app wait chatsTab`. Wait for the network: `app click sidebar.app.hurdling_cats_logos_ui`, `app wait connection Connected 120`, `app shot settings`, `app click sidebar.app.hurdling_cats_ui`.
- **Make a group with the peer.** `app key ctrl+n`, `app click makeGroup`, `app click groupName`, `app type groupName "Cat herders"`, `app click groupPeople`, `app type groupPeople {peer}`, `app shot new-group`, `app click groupButton`. The dialog closes and the group is open: `app gone groupButton 60`, `app wait chatTitle "Cat herders"`.
- **See them join.** Open the details: `app key ctrl+i`, `app wait "has=joining, takes about two minutes" "" 60`, `app shot joining`. They join by themselves, which takes about two minutes: `app peer joined "Cat herders"`, `app gone "has=joining, takes about two minutes" 120`, `app shot joined`, `app key ctrl+i`.
- **Talk.** `app click messageField`, `app type messageField "Hello group"`, `app key Return`, `app peer heard "Hello group"`, `app peer say "Hello from the other member"`, `app wait "text=Hello from the other member" "" 60`, `app shot talked`.
- **Proof.** End the video: `app cut`.

## Gotchas

- Inviting somebody later, from the details, isn't driven here: this run has only one peer. [matrix-groups](matrix-groups.md) covers it, and an invite that fails.
- Before the network is there, "Create group" refuses and says that Logos Chat is still connecting. Hence the wait for "Connected".
- A new member doesn't see what was written before they joined, so write after `peer joined`.
