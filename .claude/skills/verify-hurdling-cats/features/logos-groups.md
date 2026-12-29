# Logos Chat groups

A person makes a group in Logos Chat Settings, invites somebody by address, and the group's chat is in Hurdling Cats with the others.

## Sub-features

- `make` makes a group with a name.
- `invite` invites an address, and shows them as joining until they are in.
- `talk` sends to the group and shows what others write, with the sender.

## How to get to it (user POV)

- Open Logos Chat Settings from Basecamp's bar, or from the New chat dialog.

## Driving it with app

Preconditions:

- A run with Logos Chat: `build logos`, then `start logos`. This needs the internet, as in [logos-chat](logos-chat.md).
- The peer is online: `app peer lacks "Hello group"`.

- **Start the video.** `app film logos-groups`
- **Start an account.** `app click sidebar.app.hurdling_cats_ui`, `app click firstAccount`, `app click text=hurdling_cats_logos_ui`. Start it: `app wait start "Start account"`, `app shot not-started`, `app click start`. The question comes by itself, before the network is there: `app wait confirmText "read and send in all Logos Chat chats" 120`, `app click confirmYes`, `app wait chatsTab`. Wait for the network: `app click sidebar.app.hurdling_cats_logos_ui`, `app wait connection Connected 120`, `app shot settings`, `app click sidebar.app.hurdling_cats_ui`.
- **Make a group.** `app click sidebar.app.hurdling_cats_logos_ui`, `app click groupName`, `app type groupName "Cat herders"`, `app click createGroup`, `app pause 3`, `app shot made`.
- **Invite the peer.** `app click invitee`, `app type invitee {peer}`, `app click invite`, `app pause 2`, `app shot invited`. They join by themselves, which takes about two minutes: `app peer joined "Cat herders"`.
- **Talk.** `app click sidebar.app.hurdling_cats_ui`, `app click "rowTitle=Cat herders"`, `app click messageField`, `app type messageField "Hello group"`, `app key Return`, `app peer heard "Hello group"`, `app peer say "Hello from the other member"`, `app wait "text=Hello from the other member" "" 60`, `app shot talked`.
- **Proof.** End the video: `app cut`.

## Gotchas

- The harness can't read what is chosen in the Group list. Look at the `made` screenshot. "Invite" can only be pressed once a group is chosen.
- A new member doesn't see what was written before they joined, so write after `peer joined`.
