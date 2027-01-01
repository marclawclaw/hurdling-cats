# A quick restart

A messenger's adapter sends a message, and restarts before it has said so. The chat app tries again by itself, as it does whenever it gets no answer. The message must not go out a second time.

## Sub-features

- `once` has the other person get it once.
- `warned` says that it may have been sent, and that sending again may repeat it.
- `goes-on` sends the next message as usual.

## How to get to it (user POV)

- Write to somebody while the adapter crashes, or runs out of memory, and comes back at once.

## Driving it with app

Preconditions:

- Matrix is connected: `app connect matrix`.
- Alice, our account, is in a room with Bob: `app room bob "Weekend hike"`, `app click "row=Weekend hike"`, `app click accept`, `app wait messageField`.
- The Matrix settings app is closed, as opening it is what starts the adapter again: `app restart`, `app click sidebar.app.hurdling_cats_ui`, `app wait "row=Weekend hike" "" 30`, `app click "row=Weekend hike"`, `app wait messageField`.

- **Start the video.** `app film quick-restart`
- **No answer.** `app freeze matrix`, `app click messageField`, `app type messageField "Meet at the station"`, `app key Return`, `app wait pendingState "No answer yet, trying again"`, `app shot trying-again`.
- **It is sent after all, and the adapter restarts.** The hub hangs meanwhile, so that it hears of the stop and the start at once: `app freeze hub`, `app thaw matrix`, `app heard bob "Meet at the station"`, `app crash matrix`. Opening its settings app starts it again: `app click sidebar.app.hurdling_cats_matrix_ui`, `app wait "text=@alice:localhost"`, `app thaw hub`.
- **The person is told.** `app click sidebar.app.hurdling_cats_ui`, `app wait pendingState "No answer. It may or may not have been sent. The protocol restarted since, so sending again may repeat it." 40`, `app shot warned`.
- **Nothing goes out by itself.** `app pause 8`, `app heard bob "Meet at the station"`, which fails if Bob got it twice.
- **Go on.** The chat shows that it was sent, so: `app click discard`, `app gone pending`, `app click messageField`, `app type messageField "Bring a map"`, `app key Return`, `app heard bob "Bring a map"`, `app heard bob "Meet at the station"`.
- **Proof.** `app shot sent-once`. End the video: `app cut`. `steps.log` has what Bob got, each time once.

## Gotchas

- `app thaw hub` has to come within 15 seconds of the second try, or the UI gives that one up as well and the order is another.
- A homeserver of our own stands in for the network, and the crash is a real one of the adapter's process.
- The other adapters refuse in the same way: `conformance::send_to_another_run` in their tests. All orders of events are in the skill `verify-sending-once`.
