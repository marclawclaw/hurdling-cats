# Freenet

A person with a Freenet node adds it, makes a River room, and invites somebody with a link. They talk both ways, take an invitation to somebody else's room, and all of it is there after a restart.

## Sub-features

- `no-node` says that no node answers, and where to get one.
- `add` connects to the node and adds the account.
- `make` makes a private room.
- `invite` shows an invitation, which somebody joins with in River's own client.
- `talk` sends a message, which they get once, and shows theirs.
- `take` joins somebody's private room with their invitation.
- `again` has the rooms back after a restart, and goes on in them.

## How to get to it (user POV)

- Press "Add account" and choose Freenet, or open Freenet Settings from Basecamp's bar.
- Make a room: `+` or Ctrl+N, then "Make a group instead".
- Invite: open the room's details with Ctrl+I or by clicking its title, then "Invite people…".
- Join a room: paste the invitation under "New chat", with `+` or Ctrl+N.

## Driving it with app

Preconditions:

- A run with Freenet: `build freenet`, then `start freenet`. It needs no network: the run has a node of its own that knows no other, and the peer, Pia, uses River's own `riverctl` on the same node.
- No account is connected.

- **Start the video.** `app film freenet`
- **Add the account.** Press "Add account" and choose Freenet: `app click sidebar.app.hurdling_cats_ui`, `app click firstAccount`, `app click text=hurdling_cats_freenet_ui`, `app wait adding`, `app wait node`, `app shot settings`.
- **No node.** Give an address where none answers: `app click node`, `app key ctrl+a`, `app type node 127.0.0.1:9`, `app click save`, `app wait noNode "No Freenet node answers at 127.0.0.1:9"`, `app shot no-node`.
- **Connect to the node.** Give a name and the address of this run's node: `app click nickname`, `app key ctrl+a`, `app type nickname Alice`, `app click node`, `app key ctrl+a`, `app type node {node}`, `app click save`, `app wait state "Connected to your node"`, `app gone noNode`, `app shot connected`. Show the rooms: `app click allow`, `app wait confirmText "read and send in all Freenet chats"`, `app click confirmYes`, `app wait chatsTab`.
- **Make a room.** `app key ctrl+n`, `app click makeGroup`, `app click groupName`, `app type groupName "Seed swap"`. People can't be named here: `app gone groupPeople`, `app shot new-room`, `app click groupButton`, `app gone groupButton 60`, `app wait chatTitle "Seed swap"`, `app wait security "Private room, end-to-end encrypted"`, `app shot made`.
- **Invite.** `app key ctrl+i`, `app click detailsInvite`, `app wait linkNote "It lets one person in"`, `app click copyLink`, `app shot invitation`. Pia takes it: `app peer join`, `app click linkClose`, `app wait "text=Pia joined the room"`, `app shot joined`, `app key ctrl+i`.
- **Talk.** `app click messageField`, `app type messageField "Who has tomato seeds?"`, `app key Return`, `app wait sentState Sent`, `app peer heard "Who has tomato seeds?"`, `app peer say "Me, plenty"`, `app wait "text=Me, plenty"`, `app shot talked`.
- **Take an invitation.** Pia makes a room of her own: `app peer room "Bean club"`. Give her invitation under "New chat": `app key ctrl+n`, `app click addressField`, `app type addressField {invitation}`, `app shot pasted`, `app click startButton`, `app gone startButton 60`, `app wait chatTitle "Bean club"`. Talk there: `app click messageField`, `app type messageField "Hello beans"`, `app key Return`, `app wait sentState Sent`, `app peer heard "Hello beans"`, `app peer say "Welcome"`, `app wait "text=Welcome"`, `app shot taken`.
- **Restart.** `app restart`, `app click sidebar.app.hurdling_cats_ui`, `app wait "row=Bean club"`, `app click "row=Seed swap"`, `app wait "text=Me, plenty"`, `app click "row=Bean club"`, `app wait "text=Welcome"`, `app peer say "Still here?"`, `app wait "text=Still here?"`, `app click messageField`, `app type messageField "Still here"`, `app key Return`, `app peer heard "Still here"`, `app shot again`.
- **Proof.** End the video: `app cut`.

## Gotchas

- The node is a real one, but alone. Nothing here shows how long rooms take on the real Freenet, or whether messages get to another node.
- Until its address is changed, the settings app looks for a node at `127.0.0.1:7509`. If the person has one there, the app shows "Connected" at first, and only asks that node whether it answers and for River's newest version. No room of the run gets there.
- An invitation is a secret, so `steps.log` has none. `app wait inviteLink` would write it there: use `linkNote`. The screenshots `invitation` and `pasted` do show one, for a room that ends with the run.
- The run has no keyring, so "Your rooms are barely protected on this computer" is right here.
- River changes a private room's key when somebody joins. An invitation made before that works, but its taker can't write until the owner's app is online. So each invitation here is used at once.
- `app peer say`, `heard` and `lacks` are about the room that Pia joined or made last.
- Not driven: replies, edits, reactions and deletions, a room with more than 100 messages, the node stopping, and a message that the room refuses. `experiments/freenet/live.sh` tests them with a real node, without the app.
