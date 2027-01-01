# Links that add people

A person gives somebody a link, by mail or wherever they already talk. Who clicks on it sees Hurdling Cats, and is asked whether to start a chat with them, or to join their group. Without an account there yet, they are led to add one first. A link to a group lets one person in.

## Sub-features

- `give` copies a link to yourself, beside your QR code.
- `no-account` says which account a link needs, and goes on with the link once it is there.
- `contact` asks before it starts the chat, and shows whose address it is.
- `known` opens the chat at once if there is one with them.
- `paste` takes a link in "New chat" too.
- `group` makes a link to a group, which its maker's app answers by letting the first person in.

## How to get to it (user POV)

- Your own link: "QR code or link" beside your address, then "Copy link".
- A group's link: its details, "Invite people…", "Invite with a link instead".
- A link from somebody else: click on it anywhere, or paste it in "New chat".

## Driving it with app

Preconditions:

- Two people who both use the app, on a network of their own: `build logos`, then `LOCAL=1 RUN=bob` before `start logos`, and `WITH=bob` before `start logos`. This run is alice. Follow with the run of hers.
- Bob has an account: `app in bob connect logos`, `app in bob click sidebar.app.hurdling_cats_logos_ui`, `app in bob wait connection Connected 120`, `app in bob click ownName`, `app in bob type ownName Bob`, `app in bob click setName`, `app in bob click sidebar.app.hurdling_cats_ui`.

- **Start the videos.** `app film links`, `app in bob film links-bob`
- **Bob copies his link.** `app in bob click emptyCode`, `app in bob wait codeLink "Copy link"`, `app in bob shot code`, `app in bob click codeLink`, `app in bob wait codeLink "Link copied"`, `app in bob click codeClose`. He can read it anywhere he pastes it: `app in bob key ctrl+f`, `app in bob key ctrl+v`, `app in bob wait search "basecamp://intent/chat.contact.add?p="`.
- **Alice clicks on it, without an account.** `app visit search bob`. Basecamp asks first: `app wait text=Open`, `app shot chooser`, `app click text=Open`. Hurdling Cats opens, and says what is missing: `app wait askYes "Add account" 60`, `app shot needs-account`, `app click askYes`, `app click text=hurdling_cats_logos_ui`, `app wait start "" 40`, `app click start`, `app wait confirmYes "" 60`, `app click confirmYes`.
- **It goes on by itself.** `app wait linkSays "somebody who calls themselves Bob on Logos Chat" 30`, `app wait linkAddress`, `app shot says`, `app click startButton`, `app gone startButton 40`.
- **They talk.** `app click messageField`, `app type messageField "Hi Bob, your link worked"`, `app key Return`. Bob has it: `app in bob key Escape`, `app in bob wait "rowLine=Hi Bob, your link worked" "" 90`, `app in bob click "rowLine=Hi Bob, your link worked"`, `app in bob click messageField`, `app in bob type messageField "Good to see you here"`, `app in bob key Return`, `app wait "text=Good to see you here" "" 60`, `app shot talking`.
- **Bob makes a group, and a link to it.** `app in bob key ctrl+n`, `app in bob click makeGroup`, `app in bob click groupName`, `app in bob type groupName "Cat herders"`, `app in bob click groupButton`, `app in bob gone groupButton 60`, `app in bob key ctrl+i`, `app in bob click detailsInvite`, `app in bob click groupByLink`, `app in bob wait linkNote "It lets one person in"`, `app in bob shot group-link`.
- **Alice clicks on it.** `app visit inviteLink bob`, `app wait text=Open`, `app click text=Open`, `app wait linkSays "join a group called Cat herders"`, `app shot join`, `app click startButton`, `app gone startButton 60`, `app wait "has=You asked to join their group"`, `app shot asked`.
- **Bob's app lets her in.** `app in bob click linkClose`, `app in bob click "rowLine=Good to see you here"`, `app in bob wait "has=They used your link to Cat herders, and your app let them in."`, `app in bob shot let-in`, `app wait "row=Cat herders" "" 300`.
- **They talk there.** `app click "row=Cat herders"`, `app click messageField`, `app type messageField "Came in through your link"`, `app key Return`, `app in bob wait "rowLine=Came in through your link" "" 60`, `app key ctrl+i`, `app wait "text=Members (2)"`, `app shot members`.
- **Bob's own link again.** He copies it again: `app in bob key ctrl+n`, `app in bob click newChatCode`, `app in bob click codeLink`, `app in bob click codeClose`, `app in bob key Escape`, `app in bob key ctrl+f`, `app in bob key ctrl+v`. Alice's chat with him opens without a question: `app visit search bob`, `app click text=Open`, `app wait chatTitle Bob`, `app shot known`.
- **Proof.** End both videos: `app cut`, `app in bob cut`. In `says` Alice had no account when she clicked, `let-in` has the line in Bob's chat with her, and `members` counts two.

## Gotchas

- Basecamp calls a clicked link `logos_link`, and shows the bare name of what it asks for. Both are its own words.
- A search hides the rows that don't match, so press Escape in Bob's run before looking for a row there.
- Getting into a group takes up to about three minutes, which is how long the group's members vote on a change.
- Stop this run before Bob's, which has the network: `app stop`, `app in bob stop`.
- Not driven: a link that was used before, one that is older than 7 days, and one whose maker is away. Tests of the Logos adapter cover them: `cargo test -p hurdling-cats-logos link`.
- Not driven: a link that starts Basecamp, and the system's own list of which program opens `basecamp://`, which a run leaves alone. `app visit` starts Basecamp with the link, as the system would.
