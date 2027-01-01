# Running a group

The details of a group show who is in it and who is an admin. An admin renames it, chooses who can invite, makes others admins and removes people. Anybody can leave it. A group that somebody left, or was removed from, can still be read.

## Sub-features

- `roles` marks the admins among the members.
- `rename` changes the group's name for everybody, where it stands.
- `inviters` chooses who can invite people.
- `admin` makes somebody an admin.
- `remove` puts somebody out of the group.
- `last-admin` asks the only admin to choose another before leaving.
- `leave` leaves for good, and keeps what was said.
- `removed` says so when somebody removes us, and keeps what was said.
- `not-offered` shows a member who isn't an admin none of this.

## How to get to it (user POV)

- Open a group's details with Ctrl+I, by clicking its title or with the info button. The menu of a member is behind `⋯`, or a right click.
- "Leave group…" is also in the menu of the group's row and of its header.

## Driving it with app

Preconditions:

- Mock is connected. We are the only admin of its group "Cat herders", with Alice and Bob in it. Bob is the admin of "Street party": `app connect mock`.

- **Start the video.** `app film manage-group`
- **See who runs it.** `app click "row=Cat herders"`, `app key ctrl+i`, `app wait memberRole Admin`, `app wait "has=Members (3)"`, `app shot details`.
- **Rename it.** `app click groupRename`, `app wait groupNameField "Cat herders"`, `app key ctrl+a`, `app type groupNameField "Cat people"`, `app shot renaming`, `app key Return`, `app wait detailsName "Cat people"`, `app wait "row=Cat people"`, `app gone groupNameField`, `app shot renamed`.
- **Let only admins invite.** `app click inviters`, `app click "text=Only admins"`, `app wait "has=You let only admins invite people"`, `app shot inviters`.
- **Try to leave as the only admin.** `app click detailsLeave`, `app wait "text=Choose another admin first"`, `app shot last-admin`, `app click askYes`, `app gone askYes`. The group is still open, with its members: `app wait memberRole Admin`.
- **Make Bob an admin.** `app click memberMore@2`, `app wait roleItem "Make admin…"`, `app shot member-menu`, `app click roleItem`, `app wait "text=Make Bob an admin?"`, `app shot make-admin`, `app click askYes`, `app wait memberRole@2 Admin`, `app wait "has=You made Bob an admin"`, `app shot two-admins`.
- **Remove Alice.** `app click memberMore@1`, `app click removeItem`, `app wait "text=Remove Alice from Cat people?"`, `app shot remove`, `app click askYes`, `app wait "has=Members (2)"`, `app wait "has=You removed Alice"`, `app shot removed-alice`.
- **Leave.** `app click detailsLeave`, `app wait "text=Leave Cat people?"`, `app shot leave`, `app click askYes`, `app wait "text=You left this group."`, `app gone messageField`, `app wait detailsLeave "Delete chat…"`, `app shot left`. It is no longer among the chats, but under "Earlier chats".
- **Be a member who runs nothing.** `app click "row=Street party"`, `app key ctrl+i`, `app wait invitersFact`, `app gone invitersRow`, `app gone groupRename`, `app click memberMore@1`, `app wait "text=Copy address"`, `app gone removeItem`, `app gone roleItem`, `app shot not-offered`, `app key Escape`.
- **Be removed.** `app expel street`, `app wait "text=You were removed from this group."`, `app gone messageField`, `app shot removed`. What was said is still there: `app wait "text=Who else is coming?"`.
- **Proof.** End the video: `app cut`. The screenshots `left` and `removed` show the messages, and the reason in place of the field.

## Gotchas

- The mock has no network behind it. That the others see a change is for the adapter of a protocol to prove: `experiments/matrix/live.sh` does for Matrix, with `a_group_is_run_by_its_admins`.
- Not driven: a change that fails or takes long, an admin who becomes a member again, and deleting the group once it was left. Tests of the UI cover the first two: `test_a_group_is_renamed_in_place`, `test_who_can_invite_is_chosen_and_goes_back_after_a_failure` and `test_an_admin_makes_another_one_and_removes_them`.
