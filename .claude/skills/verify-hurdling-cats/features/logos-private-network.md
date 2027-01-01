# Logos Chat on a private network

A family runs its own network and gives its members an invitation file. A person joins with it in Logos Chat Settings, chats with somebody there, and goes back to Logos' public network. Each network has its own address and chats, which are there again on return.

## Sub-features

- `preview` says what an invitation is for, whose computers it uses and what whoever runs them can see, before anything changes.
- `not-yet` says that the change comes with the next restart.
- `there` is on the family's network after the restart, with a new address, and says so.
- `talk` has a chat with a member, both ways.
- `lasting` has the chat back after a restart.
- `pass-on` copies the invitation, which works for the next person.
- `wrong` refuses a text that isn't an invitation, and says why.
- `back` goes to Logos' network, where the old address is and nothing of the family's network shows.
- `return` goes to the family's network again without the invitation, with its chat.

## How to get to it (user POV)

- "Join a private network…" under Network in Logos Chat Settings. The invitation is opened as a file or pasted.

## Driving it with app

Preconditions:

- A run with a family's network, and a peer on it with our chat module: `build logos`, then `COMMUNITY=1 PEER=phi` before `start logos`. Logos' public network is a stand-in of the run's own then, as with `LOCAL=1`.
- Logos Chat is connected there: `app connect logos`, `app click sidebar.app.hurdling_cats_logos_ui`, `app wait connection Connected 120`.

- **Start the video.** `app film logos-private-network`
- **Open the invitation.** `app shot public`, `app scroll joinNetwork`, `app click joinNetwork`, `app wait joiningTitle "Join a private network"`, `app click invitation`, `app type invitation "Come and join us"`, `app click readInvitation`, `app wait joiningError "That isn't an invitation to a private network"`, `app shot wrong`, `app click openInvitation`, `app pick invitation.json`, `app wait joiningTitle "Join Royer family?"`, `app wait hosts 127.0.0.1`, `app shot preview`.
- **Join.** `app scroll join`, `app click join`, `app scroll afterRestart`, `app wait afterRestart "Restart Basecamp to go to Royer family"`, `app shot not-yet`.
- **Restart.** `app restart`, `app click sidebar.app.hurdling_cats_logos_ui`, `app wait connection Connected 120`, `app wait "text=Royer family (private)"`, `app gone afterRestart`, `app shot there`.
- **Talk.** `app click sidebar.app.hurdling_cats_ui`, `app wait chatsTab "" 40`, `app key ctrl+n`, `app click addressField`, `app type addressField {peer}`, `app click startButton`, `app wait messageField "" 60`, `app click messageField`, `app type messageField "Dinner on Sunday?"`, `app key Return`, `app peer heard "Dinner on Sunday?"`, `app peer say "Yes, at ours"`, `app wait "text=Yes, at ours" "" 60`, `app pause 2`, `app shot talking`.
- **Restart, while they write.** `app quit`, `app peer say "Bring the cat"`, `app pause 3`, `app open`, `app click sidebar.app.hurdling_cats_ui`, `app wait "rowLine=Bring the cat" "" 120`, `app shot lasting`.
- **Pass the invitation on.** Copy it, and paste it as the next person would: `app click sidebar.app.hurdling_cats_logos_ui`, `app scroll copyInvitation`, `app click copyInvitation`, `app wait copyInvitation Copied`, `app click joinNetwork`, `app click invitation`, `app key ctrl+v`, `app click readInvitation`, `app wait joiningTitle "Join Royer family?"`, `app wait joiningText "You joined this network before"`, `app shot pass-on`, `app scroll cancelJoining`, `app click cancelJoining`.
- **Go back to Logos' network.** `app scroll useNetwork`, `app click useNetwork`, `app scroll afterRestart`, `app wait afterRestart "Restart Basecamp to go to Logos' public network"`, `app restart`, `app click sidebar.app.hurdling_cats_ui`, `app wait chatsTab "" 40`, `app pause 5`, `app gone "rowLine=Bring the cat"`, `app shot back`, `app click sidebar.app.hurdling_cats_logos_ui`, `app wait connection Connected 120`, `app gone "text=Royer family (private)"`.
- **Return.** `app scroll useNetwork`, `app wait useNetwork "Go to Royer family"`, `app click useNetwork`, `app restart`, `app click sidebar.app.hurdling_cats_ui`, `app wait "rowLine=Bring the cat" "" 120`, `app click "rowLine=Bring the cat"`, `app click messageField`, `app type messageField "The cat is coming"`, `app key Return`, `app peer heard "The cat is coming"`, `app pause 2`, `app shot returned`.
- **Proof.** End the video: `app cut`.

## Gotchas

- Everything runs on this computer, so the invitation says 127.0.0.1. Reaching a server over the internet, its firewall and its router are not covered.
- That nothing of one network shows on the other's nodes isn't to be seen here. `tests/community/run.py` of the chat module looks at the private node's log for it.
- The server's own output is in `community.log`.

