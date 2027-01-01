# Your code and verified contacts

A person shows their own address as a QR code, to be written to. And they compare the address of somebody they chat with, in person or on a call, and say "It matches". From then on a green check stands beside that person, and beside nobody else, whatever the others call themselves.

## Sub-features

- `code` shows your address as a QR code, in full and with a copy button, from the empty list, "New chat", Settings and "Verify this person".
- `compare` shows their address and yours in full, each as one string with a copy button.
- `verified` puts the mark in the header, the details, the members, the messages and the list.
- `nobody-else` leaves it out for other people, also for another address with the same name.
- `only-keys` doesn't offer it in Matrix, where the server says whose an address is.
- `kept` still has it after a restart.
- `undo` takes it back.

## How to get to it (user POV)

- "QR code or link" beside your address: in the list while it is empty, in "New chat", and in Settings > Accounts.
- Open a chat's details with Ctrl+I or by clicking its title, then "Verify this person…" under the address.
- In the details of a group, `⋯` beside a member, then "Verify this person…".

## Driving it with app

Preconditions:

- Matrix is connected: `app connect matrix`. The list is empty once the one chat that this homeserver makes is left: `app click "row=localhost Admin Room" right`, `app click leaveItem`, `app click askYes`, `app gone rowTitle`.

- **Start the video.** `app film verified-contacts`
- **Your code, with no chats yet.** `app wait "has=No chats yet"`, `app shot empty`, `app click emptyCode`, `app wait codeOf Matrix`, `app wait codeAddress "@alice:localhost"`, `app wait myCode "@alice:localhost"`, `app shot code-matrix`, `app click codeClose`, `app gone myCode`.
- **Not offered in Matrix.** Start a chat there, and look at its details: `app key ctrl+n`, `app click addressField`, `app type addressField @carol:localhost`, `app click startButton`, `app wait security "End-to-end encrypted"`, `app key ctrl+i`, `app wait detailsAddress "@carol:localhost"`, `app gone detailsVerify`, `app shot not-in-matrix`.
- **Add the mock, whose addresses count as keys.** `app connect mock`, `app wait "row=Cat herders"`.
- **Your code from Settings and from "New chat".** `app key ctrl+comma`, `app click accountCode@2`, `app wait myCode "@me:mock"`, `app shot code-settings`, `app key Escape`, `app gone myCode`, `app click settingsBack`. What is typed in "New chat" stays: `app key ctrl+n`, `app click accountPicker`, `app click "text=Me · Mock"`, `app click addressField`, `app type addressField @a4241024f424ff551d8757e8267681274acf987f82d47d9ddb1a9d829ed844a`, `app click newChatCode`, `app wait myCode "@me:mock"`, `app shot code-new-chat`, `app click codeClose`, `app gone myCode`, `app wait addressField "@a4241024f424ff551d8757e8267681274acf987f82d47d9ddb1a9d829ed844a"`.
- **Somebody else, under the same name.** `app click nameField`, `app type nameField Alice`, `app click startButton`, `app wait chatTitle Alice`, `app wait "row=Alice@2"`, `app shot two-of-a-name`.
- **Compare.** Open the chat with the Alice you know, and her details: `app click "rowExtra=@alice:mock"`, `app key ctrl+i`, `app wait detailsAddress "@alice:mock"`, `app gone headerVerified`, `app click detailsVerify`, `app wait verifyAddress "@alice:mock"`, `app wait verifyOwn "@me:mock"`, `app shot compare`. A stray key is no answer: `app key Return`, `app pause 1`, `app gone headerVerified`. Your own code is a click away: `app click detailsVerify`, `app click verifyOwnCode`, `app wait myCode "@me:mock"`, `app shot code-over-compare`, `app click codeClose`, `app gone myCode`, `app wait verifyYes`.
- **It matches.** `app click verifyYes`, `app gone verifyYes`, `app wait headerVerified Verified`, `app wait detailsVerified Verified`, `app wait memberVerified`, `app wait senderVerified`, `app wait rowVerified`, `app shot verified`. Where there is no word, the pointer brings it up: `app click rowVerified hover`, `app pause 1`, `app shot tooltip`. In the list, only one of the two has it: `app gone rowVerified@2`. The other one has nothing: `app click "rowExtra=@a424102…ed844a"`, `app wait peerAddress "@a424102…ed844a"`, `app gone headerVerified`, `app key ctrl+i`, `app wait detailsVerify "Verify this person"`, `app gone detailsVerified`, `app shot the-other-alice`. Her address is as long as a real one, and fits: `app click detailsVerify`, `app wait verifyAddress "@a4241024f424ff551d8757e8267681274acf987f82d47d9ddb1a9d829ed844a"`, `app shot compare-long`. It is one string, which comes out of the clipboard whole: `app click verifyAddress`, `app key ctrl+a`, `app shot selected`, `app key ctrl+c`, `app click verifyCancel`, `app gone verifyYes`, `app key ctrl+f`, `app key ctrl+v`, `app wait search "@a4241024f424ff551d8757e8267681274acf987f82d47d9ddb1a9d829ed844a"`, `app shot pasted`, `app key Escape`.
- **In a group.** Alice has it, and Bob hasn't: `app click "row=Cat herders"`, `app wait senderVerified`, `app key ctrl+i`, `app wait "memberName=Bob"`, `app wait memberVerified`, `app gone memberVerified@2`, `app shot group`. Bob's menu offers it: `app click memberMore@2`, `app wait verifyMember "Verify this person"`, `app shot member-menu`, `app key Escape`.
- **After a restart.** `app restart`, `app click sidebar.app.hurdling_cats_ui`, `app wait troubleText "Mock isn't running"`, `app click trouble`, `app wait "row=Cat herders" "" 30`, `app gone trouble`, `app click "row=Alice"`, `app wait headerVerified Verified`, `app shot after-restart`.
- **Take it back.** `app key ctrl+i`, `app wait detailsVerify Remove`, `app click detailsVerify`, `app gone headerVerified`, `app gone rowVerified`, `app wait detailsVerify "Verify this person"`, `app shot removed`.
- **Proof.** End the video: `app cut`. Only the screenshot `tooltip` shows that the word comes up. In the screenshots `verified` and `group` only Alice has the mark, and it has a shape and a word or tooltip, not only a colour.

## Gotchas

- The mock's addresses are made up, and only count as keys so that this can be tried. That Logos Chat and Ratspeak addresses are keys, or hashes of them, is in their code, and no run shows it.
- There is no camera in Basecamp, so nothing here scans. To check what the code holds, read a screenshot of it with another program, such as `zbarimg`.
- The mock forgets its chats when it restarts, so the second Alice is gone then. Who is verified is kept by Hurdling Cats.
- Not driven: verifying from a member's menu to the end, which the UI's test `test_a_member_is_verified_from_their_menu` covers, and the light theme.
