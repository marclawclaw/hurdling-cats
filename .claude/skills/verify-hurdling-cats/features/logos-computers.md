# One Logos Chat identity on several computers

A person saves a backup of their identity on one computer, and uses it on another. Both then have the same address and chats. They can take a computer off the identity, and bring it back.

## Sub-features

- `backup` saves the identity to a file, under a passphrase.
- `restore` starts it on another computer, which shows what was said before and is let into the chat by itself.
- `both` shows on each computer what was written on the other.
- `computers` lists the computers, and takes one off.
- `removed` says so on that one, which can't write then.
- `rejoin` brings it back.

## How to get to it (user POV)

- "Save a backup…", "Use a backup…" and "Computers" in Logos Chat Settings. "Computers" is there once there are two.

## Driving it with app

Preconditions:

- Two computers and a peer on a network of their own: `build logos`, then `LOCAL=1 PEER=phi RUN=desktop` before `start logos`, and `WITH=desktop` before `start logos`. This run is the laptop. Follow with the run of the laptop.
- Logos Chat is connected on both, and nobody has written on the laptop: `app in desktop connect logos`, `app connect logos`.
- The desktop has a name and a chat: `app in desktop click sidebar.app.hurdling_cats_logos_ui`, `app in desktop wait connection Connected 120`, `app in desktop click ownName`, `app in desktop type ownName Fry`, `app in desktop click setName`, `app in desktop click sidebar.app.hurdling_cats_ui`, `app in desktop key ctrl+n`, `app in desktop click addressField`, `app in desktop type addressField {peer}`, `app in desktop click startButton`, `app in desktop wait messageField "" 60`, `app in desktop click messageField`, `app in desktop type messageField "See you at the cat show"`, `app in desktop key Return`, `app in desktop peer heard "See you at the cat show"`, `app in desktop peer say "Bring the blue basket"`, `app in desktop wait "text=Bring the blue basket" "" 60`.
- It has a group with the peer too: `app in desktop key ctrl+n`, `app in desktop click makeGroup`, `app in desktop click groupName`, `app in desktop type groupName "Cat herders"`, `app in desktop click groupPeople`, `app in desktop type groupPeople {peer}`, `app in desktop click groupButton`, `app in desktop gone groupButton 60`, `app in desktop peer joined "Cat herders"`, `app in desktop click messageField`, `app in desktop type messageField "Herding starts at nine"`, `app in desktop key Return`, `app in desktop peer heard "Herding starts at nine"`.

- **Start the videos.** `app film logos-computers`, `app in desktop film logos-computers-desktop`
- **Save a backup.** `app in desktop click sidebar.app.hurdling_cats_logos_ui`, `app in desktop scroll backUp`, `app in desktop click backUp`, `app in desktop scroll passphraseAgain`, `app in desktop click passphrase`, `app in desktop type passphrase "seven cats on a warm roof"`, `app in desktop click passphraseAgain`, `app in desktop type passphraseAgain "seven cats on a warm roof"`, `app in desktop scroll saveBackup`, `app in desktop shot passphrase`, `app in desktop click saveBackup`, `app in desktop pause 1`, `app in desktop shot where`, `app in desktop backup save Fry.hcbackup`, `app in desktop wait backupSaved "Fry.hcbackup" 30`, `app in desktop shot saved`. The passphrase and the messages are in no file as they are: `app in desktop unreadable "seven cats on a warm roof"`, `app in desktop unreadable "Bring the blue basket"`.
- **Use it on the laptop.** `app backup carry Fry.hcbackup desktop`, `app click sidebar.app.hurdling_cats_logos_ui`, `app wait connection Connected 120`, `app scroll useBackup`, `app click useBackup`, `app scroll chooseBackup`, `app click chooseBackup`, `app backup choose Fry.hcbackup`, `app wait backupFile Fry.hcbackup`, `app scroll backupPassphrase`, `app click backupPassphrase`, `app type backupPassphrase "seven cats on a warm roof"`, `app scroll restore`, `app shot restore`, `app click restore`, `app gone restore 90`.
- **It has the chat.** `app click sidebar.app.hurdling_cats_ui`, `app wait "rowLine=Bring the blue basket" "" 60`, `app click "rowLine=Bring the blue basket"`, `app wait "text=See you at the cat show"`, `app shot history`.
- **The chat goes on at once, and both have what either writes.** `app click messageField`, `app type messageField "I'm writing from the train"`, `app key Return`, `app in desktop peer heard "I'm writing from the train"`, `app in desktop click sidebar.app.hurdling_cats_ui`, `app in desktop wait "rowLine=I'm writing from the train" "" 60`, `app in desktop click "rowLine=I'm writing from the train"`, `app in desktop shot both`, `app in desktop peer say "Save me a seat"`, `app wait "text=Save me a seat" "" 60`, `app in desktop wait "text=Save me a seat" "" 60`, `app shot both`.
- **The group lets it in by itself.** `app click "row=Cat herders"`, `app wait "text=Herding starts at nine"`, `app wait insteadText "only its history is here"`, `app shot waiting`, `app wait messageField "" 600`, `app click messageField`, `app type messageField "Herding from the train"`, `app key Return`, `app in desktop peer heard "Herding from the train"`, `app in desktop click "row=Cat herders"`, `app in desktop wait "text=Herding from the train" "" 60`, `app shot group`, `app in desktop shot group`.
- **Take the laptop off.** `app in desktop click sidebar.app.hurdling_cats_logos_ui`, `app in desktop scroll removeComputer`, `app in desktop shot computers`, `app in desktop click removeComputer`, `app in desktop scroll removeComputerForGood`, `app in desktop shot removing`, `app in desktop click removeComputerForGood`, `app in desktop gone removeComputer 60`.
- **The laptop says so.** `app wait "has=This computer was removed from this identity" "" 120`, `app shot removed`, `app click sidebar.app.hurdling_cats_logos_ui`, `app scroll rejoin`, `app shot rejoin`.
- **Bring it back.** `app click rejoin`, `app gone rejoin 90`, `app click sidebar.app.hurdling_cats_ui`, `app click "rowLine=Save me a seat"`, `app click messageField`, `app type messageField "Found my laptop again"`, `app key Return`, `app in desktop peer heard "Found my laptop again"`, `app shot back`.
- **Proof.** End both videos: `app cut`, `app in desktop cut`.

## Gotchas

- A group lets a computer in after about three minutes while another one of the person's runs, and five after it was taken off. Otherwise a member does it, after about a quarter of an hour. That way isn't in the recipe.
- A chat with one person goes on as soon as either side writes, because the app starts it again.
- After a computer was taken off, a message of the others can fail for a few minutes, until the chat is rid of it. "Send again" works then.
- The peer belongs to the desktop's run, which also has the network. Stop this run first: `app stop`, `app in desktop stop`.
- Not driven: a wrong passphrase, a backup from another network or a newer version, and a second identity beside one that is in use. Tests of the chat module cover them.
