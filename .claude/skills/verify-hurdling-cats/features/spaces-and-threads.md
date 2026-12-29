# Spaces and threads

Matrix spaces and Discord servers have a tab of their own, with their channels in sections. A thread opens beside the channel it belongs to, and answers go into the thread.

## Sub-features

- `tab` shows spaces apart from chats.
- `sections` lists channels in their sections, and folds them.
- `mention` marks a channel where somebody named the person.
- `join` offers to join a channel that the person isn't in.
- `thread-open` opens a thread beside its channel.
- `thread-reply` sends into the thread, and not into the channel.

## How to get to it (user POV)

- Press "Spaces" above the list, or Ctrl+2.
- Click a space to unfold it, and a channel to open it.
- Press the line under a message that says how many replies it has.

## Driving it with app

Preconditions:

- Mock is connected, with its space "Mock cat club": `app connect mock`.

- **Start the video.** `app film spaces-and-threads`
- **Open Spaces.** `app click spacesTab`. The space and the channel with a mention are there: `app wait "row=Mock cat club"`, `app wait row=general "@"`, `app shot spaces`.
- **Open a channel.** `app click row=general`, `app wait "text=Who feeds the cats this week?"`, `app wait threadLine "2 replies"`, `app shot channel`.
- **Open the thread.** Press that line: `app click threadLine`, `app wait threadParent`, `app wait "text=I can do Monday"`, `app shot thread`.
- **Answer in the thread.** The thread's field is the second one: `app click messageField@2`, `app type messageField@2 "I take Friday"`, `app key Return`. The answer appears once, so only in the thread, and is counted: `app wait "text=I take Friday@1"`, `app gone "text=I take Friday@2"`, `app wait threadLine "3 replies"`, `app shot answered`.
- **Back to chats.** `app key ctrl+1`, `app wait "row=Cat herders"`. The channel isn't among them: `app gone row=general`.
- **Proof.** End the video: `app cut`. The screenshot `answered` shows the answer in the thread, "3 replies" in the channel, and no answer in the channel itself.

## Gotchas

- Not driven yet: folding sections, and `join`.
- The spaces are the mock's. That Matrix spaces and Discord servers arrive in this shape is what each adapter's own tests check.
- In a narrow window the thread covers the channel. The run's display is wide enough for both.
- With a thread open there are two of `messageField` and `sendButton`. `@1` and `@2` count from the top, then from the left, so check with `app see` when the layout changes.
