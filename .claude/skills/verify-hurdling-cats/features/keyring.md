# The key moves to the system keyring

What an account and the hub keep on disk is encrypted, and the key belongs in the system keyring. Someone who added an account without a keyring sees a warning. Once they have one, the key moves there when Basecamp opens, the warning goes, and all is still there.

## Sub-features

- `warned` says that the key lies in a file, and what to do.
- `moved` has the key in the keyring and no longer in a file, and the warning is gone.
- `unnamed` does so too where no keyring is the default one.
- `same` has the same account, chats and drafts as before.

## How to get to it (user POV)

- Matrix Settings, Signal Settings or Freenet Settings, under the account.
- Settings > Chats in Hurdling Cats, for drafts.

## Driving it with app

Preconditions:

- Matrix is connected: `app connect matrix`.
- Alice, our account, is in a room with Bob: `app room bob "Book swap"`, `app click "row=Book swap"`, `app click accept`, `app wait messageField`.

- **Start the video.** `app film keyring`
- **Leave a draft.** `app click messageField`, `app type messageField "Has anyone read the one about owls"`, `app pause 1`.
- **Be warned.** `app click sidebar.app.hurdling_cats_matrix_ui`, `app wait keyInFile`, `app shot warned`. The keys are files: `app keys 2`.
- **Get a keyring.** None of it is the default one, which is harder: `app keyring unnamed`, `app restart`.
- **The warning is gone.** `app click sidebar.app.hurdling_cats_matrix_ui`, `app wait keyInKeyring "" 40`, `app gone keyInFile`, `app shot moved`. That key is no longer in a file, and the one of the drafts moves once Hurdling Cats opens: `app keys 1`.
- **All is still there.** `app click sidebar.app.hurdling_cats_ui`, `app wait "row=Book swap" "Draft: Has anyone read the one about owls" 30`, `app keys 0`, `app click "row=Book swap"`, `app wait messageField "Has anyone read the one about owls"`, `app click messageField`, `app key Return`, `app heard bob "Has anyone read the one about owls"`, `app shot same`.
- **Drafts say so too.** `app key ctrl+comma`, `app click "text=Chats"`, `app wait "text=Kept on this computer when you quit, encrypted"`, `app shot settings`, `app key Escape`.
- **It stays there.** `app restart`, `app click sidebar.app.hurdling_cats_matrix_ui`, `app wait state Connected 40`, `app wait keyInKeyring`, `app gone keyInFile`.
- **Proof.** `app shot all-done`. End the video: `app cut`. The video shows the warning, and its absence after Basecamp opened again.

## Gotchas

- `app keyring` can't show KWallet itself. `unnamed` copies the one thing in which it differed in the tests: no default.
- A locked keyring, whose password Basecamp waits for, isn't driven. `interface/tests/keys.rs` runs without any keyring, with one, and with an unnamed one.
