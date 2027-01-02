# Ratspeak

A person adds Ratspeak, whose node comes with the app, chooses a name and a server, and gives somebody their address. They talk both ways, and all of it is there after a restart.

## Sub-features

- `servers` offers servers to choose from, shows the limits of one that has some before connecting, and says that nobody can be reached until there is a connection.
- `add` makes an address, adds the account, and connects to a server that is typed.
- `unreachable` says in New chat that nobody can be reached while nothing is connected, and leads to the settings and back.
- `find` lists a server that somebody announces, once that is asked for, and connects to it.
- `first` starts a chat with a pasted address, and refuses what is none.
- `talk` sends a message, which the other person gets once, and shows theirs, with a reaction and an answer to a message.
- `offline` sends to somebody who is away. It doesn't say "Delivered" until they have it, and they get it once.
- `unread` marks a chat whose message nobody has looked at, and takes the mark away when it is opened.
- `again` has the address, the chats and the server back after a restart, and goes on in them.

## How to get to it (user POV)

- Press "Add account" and choose Ratspeak, or open Ratspeak Settings from Basecamp's bar.
- Write to somebody: paste their address under "New chat", with `+` or Ctrl+N.
- Be written to: copy "Your address" in Ratspeak Settings, and give it to them.

## Driving it with app

Preconditions:

- A run with Ratspeak: `build ratspeak`, then `start ratspeak`. It needs no network: the app's node has only the server that is typed here, which is the node of the peer, Pia.
- No account is connected.

- **Start the video.** `app film ratspeak`
- **Choose a name.** Press "Add account" and choose Ratspeak: `app click sidebar.app.hurdling_cats_ui`, `app click firstAccount`, `app click text=hurdling_cats_ratspeak_ui`, `app wait adding`, `app wait state "Choose your name to start"`, `app shot settings`, `app click nickname`, `app type nickname Alice`, `app click save`, `app wait address "" 30`, `app wait state "Connect to a server below"`.
- **See what there is to choose from.** `app scroll ratspeaksConnect2`, `app wait sees "your IP address"`, `app wait ratspeaks0 Ruby`, `app shot servers`, `app click ratspeaksConnect2`, `app wait limited "Diamond has limits"`, `app scroll acceptLimits`, `app shot limits`, `app click refuseLimits`, `app gone limited`, `app scroll alone`, `app wait alone "Nobody can be reached yet"`, `app shot alone`. Never press "Connect anyway", or "Connect" beside another: those are other people's servers.
- **Add the account.** `app scroll register`, `app click register`, `app wait confirmText "read and send in all Ratspeak chats"`, `app click confirmYes`, `app wait chatsTab`. Nothing is connected yet.
- **Hear that nobody can be reached.** `app key ctrl+n`, `app wait newChatTrouble "Nobody can be reached yet"`, `app click addressField`, `app type addressField {peer}`, `app shot unreachable`, `app click "text=Open settings"`.
- **Connect to a server.** `app scroll server`, `app click server`, `app type server nonsense`, `app click addConnection`, `app wait error "Give a server as host:port"`, `app scroll server`, `app click server`, `app key ctrl+a`, `app type server {node}`, `app click addConnection`, `app wait connectionState0 Connected 30`, `app shot connected`. `app click sidebar.app.hurdling_cats_ui`, `app gone newChatTrouble`, `app shot reachable`. The dialog is still open, with the address in it.
- **Write first.** `app click addressField`, `app key ctrl+a`, `app type addressField nobody`, `app click startButton`, `app wait openError "Not a valid LXMF address"`, `app shot refused`, `app click addressField`, `app key ctrl+a`, `app type addressField {peer}`, `app click startButton`, `app gone startButton 30`, `app wait security "End-to-end encrypted"`, `app click messageField`, `app type messageField "Hello from Hurdling Cats"`, `app key Return`, `app peer heard "Hello from Hurdling Cats"`, `app wait sentState Delivered 60`, `app wait chatTitle Pia 60`, `app shot delivered`.
- **Be answered.** `app peer say "Hello from Ratspeak"`, `app wait "text=Hello from Ratspeak"`, `app peer react "Hello from Hurdling Cats" 👍`, `app wait has=👍`, `app shot answered`.
- **Write to somebody who is away.** `app peer away`, `app type messageField "Are you there?"`, `app key Return`, `app pause 8`, `app wait sentState !Delivered`, `app shot away`, `app peer back`, `app peer heard "Are you there?"`, `app wait sentState Delivered 90`, `app shot back`.
- **Unread.** `app click sidebar.app.hurdling_cats_ratspeak_ui`, `app wait connected "Hurdling Cats shows your Ratspeak chats"`, `app peer say "Did you see this?"`, `app pause 3`, `app click sidebar.app.hurdling_cats_ui`, `app wait row=Pia "(unread)"`, `app shot unread`, `app wait "text=Did you see this?"`, `app wait row=Pia "!(unread)"`.
- **Find a server.** `app peer announce`, `app click sidebar.app.hurdling_cats_ratspeak_ui`, `app scroll find`, `app click find`, `app wait foundNone "No other servers found so far"`, `app wait found0 "" 120`, `app shot found`, `app click foundConnect0`, `app wait connectionState1 Connected 30`, `app gone found0`, `app shot joined`, `app click removeConnection0`, `app gone connection1`, `app wait connectionState0 Connected`, `app click sidebar.app.hurdling_cats_ui`. What follows goes through the server that was found.
- **Restart.** `app restart`, `app click sidebar.app.hurdling_cats_ui`, `app click row=Pia`, `app wait "text=Hello from Ratspeak"`, `app peer say "Still here?"`, `app wait "text=Still here?" "" 60`, `app click messageField`, `app type messageField "Still here"`, `app key Return`, `app peer heard "Still here"`, `app wait sentState Delivered 60`, `app shot again`.
- **Proof.** End the video: `app cut`.

## Gotchas

- The list shows real servers, and the app doesn't connect to any of them here. `app peer announce` gives Pia's node one more server, at this computer's address in its network.
- Without `discovery_name` in its config, which `ratspeakctl` can't set, a server is announced as "Discovered TCPServerInterface", whatever its name.
- Both nodes are real ones, on one computer, and connected directly. Nothing here shows how messages travel over the real Reticulum.
- `app peer heard` asks Pia's node, not the app.
