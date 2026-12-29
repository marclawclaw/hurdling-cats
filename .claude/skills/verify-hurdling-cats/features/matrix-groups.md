# Matrix groups

A person makes an encrypted group in Hurdling Cats and invites people by address. If an invite fails, the group is there all the same, and only the invite is tried again. More people can be invited later.

## Sub-features

- `offered` offers "Make a group instead" only if some account can make groups, and only those accounts in "From".
- `make` makes a group with a name, by invitation only and encrypted, and opens it.
- `invite-fails` says that the group is made, names the bad address, and keeps what was typed.
- `invite-again` invites without making a second group.
- `invite-later` invites somebody from the group's details.
- `talk` sends to the group and shows what others write.

## How to get to it (user POV)

- Press `+` or Ctrl+N, then "Make a group instead".
- Open a group's details with Ctrl+I or by clicking its title, then "Invite people…".

## Driving it with app

Preconditions:

- Matrix is connected: `app connect matrix`.

- **Start the video.** `app film matrix-groups`
- **Open the dialog.** `app key ctrl+n`, `app wait makeGroup`, `app shot new-chat`, `app click makeGroup`, `app wait groupButton "Create group"`.
- **Make a group with a bad address.** `app click groupName`, `app type groupName "Vet visits"`, `app click groupPeople`, `app type groupPeople "@bob:localhost, carol"`, `app shot new-group`, `app click groupButton`. The group is made, nobody was invited, and it says which address is wrong: `app wait groupError "The group is made, but inviting didn't work. carol"`, `app wait groupButton Invite`, `app shot refused`. A stray key does nothing: `app key Return`, `app key space`, `app pause 1`, `app wait groupError "carol" 1`.
- **Invite again.** `app click groupPeople`, `app key ctrl+a`, `app type groupPeople "@bob:localhost"`, `app click groupButton`, `app gone groupButton`. The group is open, encrypted, and there once: `app wait chatTitle "Vet visits"`, `app wait security "End-to-end encrypted"`, `app wait "rowTitle=Vet visits@1"`, `app gone "rowTitle=Vet visits@2"`, `app shot made`. Bob was invited, and joins: `app join bob "Vet visits"`.
- **Invite somebody later.** Open the details: `app key ctrl+i`, `app wait "has=@bob:localhost"`, `app click detailsInvite`, `app wait groupButton Invite`, `app click groupPeople`, `app type groupPeople "@carol:localhost"`, `app shot invite-later`, `app click groupButton`, `app gone groupButton`, `app wait "has=@carol:localhost"`, `app shot invited`. Carol joins: `app join carol "Vet visits"`, `app key ctrl+i`.
- **Talk.** `app click messageField`, `app type messageField "Tuesday at nine"`, `app key Return`, `app wait "text=Tuesday at nine"`, `app wait sentState Sent`, `app say bob "I will be there"`, `app wait "text=I will be there"`, `app shot talked`.
- **Proof.** End the video: `app cut`. `steps.log` shows that the homeserver had an invitation for Bob and for Carol, under the group's name.

## Gotchas

- Bob and Carol are plain accounts, not apps: they can't read encrypted messages, and Bob's own message isn't encrypted. That members can read what is written is what `./check.sh rust matrix` tests, with two adapters.
- `app join` fails if there are two invitations to groups of that name, so it also shows that none was made twice.
- Not driven: `offered`, as an account that can't make groups needs Discord or Signal, which aren't in any run. A test of the UI covers it: `test_a_group_is_made_with_the_people_typed`.
- Whether somebody may be invited depends on the group's rules. In a group where only moderators may, "Invite people…" isn't there for others.
