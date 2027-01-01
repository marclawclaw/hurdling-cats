# Logos Chat groups

A person makes a group in Hurdling Cats and invites somebody by address, in one dialog. The group is in the list with the other chats. Logos Chat takes about two minutes to let somebody in, as for every change to a group, and the app says so. The group goes on after a restart. Whoever made it can rename it, choose who may invite, make others admins, remove them, and leave.

## Sub-features

- `make` makes a group with a name, and opens it.
- `invite` invites the addresses typed with it, and shows them as joining until they are in.
- `talk` sends to the group and shows what others write, with the sender.
- `lasting` has the group back after a restart, with what was written meanwhile.
- `rename`, `inviters`, `admin` and `remove` say "Changing…" or the like until the change is there.
- `leave` leaves for good, says so while it takes its time, and keeps what was said.

## How to get to it (user POV)

- Press `+` or Ctrl+N, then "Make a group instead".
- Invite people later with "Invite people…" in the group's details.

## Driving it with app

Preconditions:

- A run with Logos Chat whose peer runs our chat module: `build logos`, then `PEER=phi` before `start logos`. Logos' released module, 0.4.1, speaks an older group protocol: its people join a group, but neither side gets the other's messages. This needs the internet, as in [logos-chat](logos-chat.md).
- The peer is online: `app peer lacks "Hello group"`.

- **Start the video.** `app film logos-groups`
- **Start an account.** `app click sidebar.app.hurdling_cats_ui`, `app wait firstAccount "" 40`, `app click firstAccount`, `app click text=hurdling_cats_logos_ui`. Start it: `app wait start "Start account"`, `app shot not-started`, `app click start`. The question comes by itself, before the network is there: `app wait confirmText "read and send in all Logos Chat chats" 120`, `app click confirmYes`, `app wait chatsTab`. Wait for the network: `app click sidebar.app.hurdling_cats_logos_ui`, `app wait connection Connected 120`, `app shot settings`, `app click sidebar.app.hurdling_cats_ui`.
- **Make a group with the peer.** `app key ctrl+n`, `app click makeGroup`, `app click groupName`, `app type groupName "Cat herders"`, `app click groupPeople`, `app type groupPeople {peer}`, `app shot new-group`, `app click groupButton`. The dialog closes and the group is open: `app gone groupButton 60`, `app wait chatTitle "Cat herders"`.
- **See them join.** Open the details: `app key ctrl+i`, `app wait "has=joining, takes about two minutes" "" 60`, `app shot joining`. They join by themselves, which takes about two minutes: `app peer joined "Cat herders"`, `app gone "has=joining, takes about two minutes" 120`, `app shot joined`, `app key ctrl+i`.
- **Talk.** `app click messageField`, `app type messageField "Hello group"`, `app key Return`, `app peer heard "Hello group"`, `app peer say "Hello from the other member"`, `app wait "text=Hello from the other member" "" 60`, `app shot talked`.
- **Restart, while they write.** `app quit`, `app peer say "You missed this"`, `app pause 3`, `app open`, `app click sidebar.app.hurdling_cats_ui`, `app wait "rowLine=You missed this" "" 120`, `app click "row=Cat herders"`, `app wait "text=Hello group"`, `app click messageField`, `app type messageField "Not any more"`, `app key Return`, `app peer heard "Not any more"`, `app shot restarted`.
- **Rename it.** `app key ctrl+i`, `app click groupRename`, `app wait groupNameField "Cat herders"`, `app key ctrl+a`, `app type groupNameField "Cat people"`, `app key Return`, `app wait groupRenaming "Renaming to"`, `app shot renaming`. The old name stays until the group has the new one: `app wait detailsName "Cat people" 300`, `app peer joined "Cat people"`, `app shot renamed`.
- **Let only admins invite.** `app click inviters`, `app click "text=Only admins"`, `app wait "has=Changing…"`, `app shot inviting`, `app gone "has=Changing…" 300`, `app shot only-admins`.
- **Make the peer an admin.** `app click memberMore@1`, `app wait roleItem "Make admin…"`, `app click roleItem`, `app click askYes`, `app wait memberChanging`, `app shot making-admin`, `app wait memberRole@2 Admin 300`, `app shot two-admins`.
- **Remove the peer.** `app click memberMore@1`, `app click removeItem`, `app click askYes`. They stay in the list until they are out: `app wait memberChanging "Removing…"`, `app wait "has=Members (2)"`, `app shot removing`, `app peer out "Cat people"`, `app wait "has=Members (1)" "" 300`, `app shot removed`.
- **Leave.** `app click detailsLeave`, `app click askYes`, `app wait "text=You left this group." "" 300`, `app wait "has=Who was here"`, `app gone messageField`, `app wait "text=Hello group"`, `app shot left`.
- **Proof.** End the video: `app cut`.

## Gotchas

- It takes about a quarter of an hour: each of the five changes waits two minutes. The leave at the end is at once, as nobody else is in the group by then; with others in it, one of them has to take us out.
- Where `logos.dev` can't be reached, such as in a cloud session, add `LOCAL=1`, and say so with the proof.
- Not driven: a change that loses to another one and doesn't happen, which is said in the chat after five minutes. A unit test covers it: `a_change_that_never_comes_is_said_to_have_failed`.
- Inviting somebody later, from the details, isn't driven here: this run has only one peer. [matrix-groups](matrix-groups.md) covers it, and an invite that fails.
- Before the network is there, "Create group" refuses and says that Logos Chat is still connecting. Hence the wait for "Connected".
- A new member doesn't see what was written before they joined, so write after `peer joined`.
