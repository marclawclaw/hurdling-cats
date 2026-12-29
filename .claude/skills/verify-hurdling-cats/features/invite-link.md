# Invitation links

Some protocols don't invite people by address. There a person gets a link to a group, and gives it to whomever they want in it. The app says what giving it away means, and keeps the link only while the dialog is open.

## Sub-features

- `get` makes a link as the dialog opens, and shows it in full with what it means.
- `copy` copies the whole link.
- `another` makes a new link in place of the first.
- `forgotten` keeps nothing of a link after the dialog is closed.
- `paste` takes a long invitation in "New chat", and says why it is refused without repeating it.

## How to get to it (user POV)

- Open a group's details with Ctrl+I or by clicking its title, then "Invite people…".
- Paste an invitation from somebody else in "New chat": `+` or Ctrl+N.

## Driving it with app

Preconditions:

- Mock is connected, with its group "Street party", which invites with links: `app connect mock`.

- **Start the video.** `app film invite-link`
- **Open the details.** `app click "row=Street party"`, `app wait "text=Who else is coming?"`, `app key ctrl+i`, `app wait detailsInvite`, `app shot details`.
- **Get a link.** `app click detailsInvite`, `app wait linkNote "It lets one person in"`, `app wait inviteLink "https://mock.invalid/#invitation="`, `app shot link`. There is no field for addresses: `app gone groupPeople`.
- **Get another.** `app click linkAgain`, `app wait inviteLink "https://mock.invalid/#invitation="`, `app shot another`. A stray key makes no third one: `app key space`, `app key Return`, `app pause 1`, `app shot still`.
- **Copy it.** `app click copyLink`, `app shot copied`, `app click linkClose`, `app gone inviteLink`.
- **Paste it in "New chat".** `app key ctrl+n`, `app click addressField`, `app key ctrl+v`, `app wait addressField "https://mock.invalid/#invitation="`, `app shot pasted`. The mock takes no invitations, and says so without repeating it: `app click startButton`, `app wait openError "an address is @name or #room"`, `app wait openError "!invitation="`, `app shot refused`.
- **It is forgotten.** `app key Escape`, `app gone addressField`, `app key ctrl+n`, `app wait addressField "!invitation="`, `app shot forgotten`, `app key Escape`.
- **Proof.** End the video: `app cut`. The screenshots `link` and `another` show two different links, and `still` the same one as `another`.

## Gotchas

- The mock's links lead nowhere. That a link lets somebody in is for the adapter of a protocol that has them to prove.
- Not driven: a link that can't be made, or that takes long. Tests of the UI cover both: `test_a_link_that_failed_can_be_asked_for_again` and `test_a_link_to_invite_with_is_shown_and_copied`.
- Not driven: making a group on an account whose groups use links, where "People" is left out. This run's mock makes groups that invite by address. A test of the UI covers it: `test_a_group_whose_people_come_with_a_link_asks_for_nobody`.
