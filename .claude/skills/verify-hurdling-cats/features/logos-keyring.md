# Logos Chat's key moves to the system keyring

What [keyring](keyring.md) shows for Matrix, for Logos Chat, whose files are its own module's.

## Sub-features

- `warned` says that the key lies in a file, and what to do.
- `moved` has the key in the keyring and no longer in a file, and says so instead.
- `same` goes on with the same chat.

## How to get to it (user POV)

- Logos Chat Settings. The warning is at the top; "Good to know" says it if all is well.

## Driving it with app

Preconditions:

- A run with Logos Chat on a network of its own: `LOCAL=1` before `start logos`.
- Logos Chat is connected: `app connect logos`.

- **Start the video.** `app film logos-keyring`
- **Write to somebody.** `app click sidebar.app.hurdling_cats_ui`, `app key ctrl+n`, `app click addressField`, `app type addressField {peer}`, `app click startButton`, `app wait messageField "" 60`, `app click messageField`, `app type messageField "Before the keyring"`, `app key Return`, `app peer heard "Before the keyring"`.
- **Be warned.** `app click sidebar.app.hurdling_cats_logos_ui`, `app wait keyInFile`, `app shot warned`. Logos Chat's key and that of the drafts are files: `app keys 2`.
- **Get a keyring.** `app keyring`, `app restart`, `app click sidebar.app.hurdling_cats_ui`, `app wait "rowLine=Before the keyring" "" 60`.
- **The warning is gone.** `app keys 0`, `app click sidebar.app.hurdling_cats_logos_ui`, `app wait connection Connected 120`, `app gone keyInFile`, `app click address hover`, `app scroll keyInKeyring`, `app shot moved`.
- **The chat goes on.** `app click sidebar.app.hurdling_cats_ui`, `app click "rowLine=Before the keyring"`, `app click messageField`, `app type messageField "And after it"`, `app key Return`, `app peer heard "And after it"`, `app peer say "Good"`, `app wait "text=Good" "" 60`, `app shot same`.
- **Proof.** End the video: `app cut`.

## Gotchas

- A profile from before `phi_chat_module` 0.7.0 had a key that anyone could make from its path, and is encrypted anew at the first start. That takes the old module, so it was driven by hand on 2027-01-02: installed with `lgpm` into the run's profile, and replaced between `app quit` and `app open`. The module's own tests cover it.
