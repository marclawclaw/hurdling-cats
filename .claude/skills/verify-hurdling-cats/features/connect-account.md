# Connect an account

A person adds a chat account to Hurdling Cats. They sign in in that protocol's own settings app, and Hurdling Cats asks before it takes the account in. Its chats then join the one list.

## Sub-features

- `first-run` says what to do when no account is connected.
- `add` goes from "Add account" through the settings app and the question to the list.
- `refuse` leaves Hurdling Cats empty when the person says no to the question.
- `sign-in` logs in to Matrix with a password.
- `from-settings` starts in the settings app instead, with "Add to Hurdling Cats".
- `stray-key` keeps the question open when Space or Enter is pressed.
- `merge` shows the chats of two protocols in one list, and names the protocol of each.

## How to get to it (user POV)

- Press "Add account" on the first page.
- Open a protocol's settings app from Basecamp's bar and press "Add to Hurdling Cats".
- Choose Settings in the `⋯` menu above the list, or press Ctrl+comma, then "Add account".

## Driving it with app

Preconditions:

- A run that was just started, with no account connected.
- `app doctor` finds nothing wrong.

- **Start the video.** `app film connect-account`
- **Open the app.** Press Hurdling Cats in the bar: `app click sidebar.app.hurdling_cats_ui`. The first page says what to do: `app wait firstRun "Add an account to begin."`, then `app shot first-run`.
- **Add an account.** Press "Add account" and choose Mock: `app click firstAccount`, `app wait text=hurdling_cats_mock_ui`, `app shot chooser`, `app click text=hurdling_cats_mock_ui`. The settings app opens: `app click useAccount`.
- **Refuse.** The question names the protocol and the module: `app wait confirmText "read and send in all Mock chats"`, `app wait confirmModule hurdling_cats_mock_module`, `app shot question`. Press Cancel: `app click confirmNo`. Nothing was connected: `app wait firstAccount`, `app shot refused`.
- **Add it after all.** `app click firstAccount`, `app click text=hurdling_cats_mock_ui`, `app click useAccount`, `app click confirmYes`. The chats are there: `app wait "row=Cat herders"`, `app shot mock-connected`.
- **Sign in to Matrix.** Open Matrix Settings from the bar: `app click sidebar.app.hurdling_cats_matrix_ui`. Give the server: `app click address`, `app type address {server}`, `app click discover`. Give the account: `app click user`, `app type user alice`, `app click password`, `app type password pw`, `app click login`. The state becomes Connected: `app wait state Connected`, `app wait id @alice:localhost`, `app shot matrix-signed-in`.
- **Connect from the settings app.** Press "Add to Hurdling Cats": `app click register`. Basecamp asks first: `app click text=Open@1`. Then Hurdling Cats does: `app wait confirmText "read and send in all Matrix chats"`, `app wait confirmModule "Asked by: hurdling_cats_matrix_ui"`, `app shot matrix-question`. Nothing is preselected, so stray keys do nothing: `app key space`, `app key Return`, `app pause 1`, `app wait confirmModule hurdling_cats_matrix_module 1`. Press Connect: `app click confirmYes`.
- **Proof.** Both protocols are in one list: `app wait "row=localhost Admin Room" Matrix`, `app wait "row=Cat herders" Mock`, `app shot merged`. In the screenshot, each picture has its protocol's icon at the corner. End the video: `app cut`. The video shows both questions being answered; the last screenshot shows both protocols.

## Gotchas

- Basecamp's own windows ("Choose an app", "Use this app?") come before our question. With one app that fits, Basecamp shows "Use this app?" with "Open".
- A row names its protocol only once two protocols are connected.
- "This account is barely protected" in Matrix Settings is right here: the run hides the person's keyring from the app. Whether the keyring is used is therefore not covered.
- "localhost Admin Room" comes from the test homeserver, because alice is its first user.
- The way through Settings > "Add account" is not driven here. `app connect` takes it for a second account.
- Signing in through a browser (OAuth) isn't covered: this homeserver has only passwords.
