# Search

The field above the list finds chats by their name, and messages by their words. A click on a found message opens its chat there, however far back it is.

## Sub-features

- `old` finds a message from far before what an open chat shows at first.
- `go` opens the chat at that message, and marks it for a moment.
- `more` shows all that was found in one chat.
- `matrix` finds what somebody wrote in a Matrix room that isn't open.
- `unread` leaves an unread message unread when a search finds it, until the person goes to it.
- `none` says that nothing matches, and how far it looked.

## How to get to it (user POV)

- Click the field "Search" above the list, or press Ctrl+F or Ctrl+K.
- Click a result, press Enter for the first one, or Down and Enter for another.

## Driving it with app

Preconditions:

- Mock and Matrix are connected: `app connect mock`, `app connect matrix`.
- Our account is in a room with Bob, which has been read: `app room bob "Weekend hike"`, `app click "row=Weekend hike"`, `app click accept`, `app wait messageField`, `app say bob "Bring the blue THERMOS and some café money"`, `app wait "text=Bring the blue THERMOS and some café money"`, `app told bob "Bring the blue THERMOS and some café money"`.
- Another chat is open, and Bob has written something that wasn't read: `app click row=Alice`, `app wait chatTitle Alice`, `app say bob "The thermos leaks"`, `app wait "row=Weekend hike" "(unread)"`.

- **Start the video.** `app film search`
- **Find an old message.** Press Ctrl+F and type some of its words, in another order: `app key ctrl+f`, `app type search "103 message"`. It is in the chat with 450 messages, and the search ends: `app wait "row=Cat herders" "Message"`, `app wait searchNote "Searched the newest 500 messages"`, `app shot found`.
- **Go to it.** `app click "row=Cat herders"`, `app wait chatTitle "Cat herders"`, `app wait "text=Message 103"`, `app shot marked`. It stays in view, the mark goes, and the search is still there: `app pause 3`, `app wait "text=Message 103" "" 1`, `app wait search 103 1`, `app shot unmarked`.
- **See all of a chat.** Search for something that is in many messages: `app click search`, `app key ctrl+a`, `app type search "message 42"`, `app wait "text=12 more in Cat herders"`, `app shot few`, `app click "text=12 more in Cat herders"`, `app shot all`.
- **Find what Bob wrote.** One word, without its accent, and one in small letters: `app click search`, `app key ctrl+a`, `app type search "cafe thermos"`, `app wait "row=Weekend hike" Bring`, `app wait searchNote "Searched the newest"`, `app shot matrix`.
- **Find what is unread.** `app click search`, `app key ctrl+a`, `app type search leaks`, `app wait "row=Weekend hike" leaks`, `app pause 3`, `app shot unread`. Bob isn't told that it was read: `app untold bob "The thermos leaks"`. Go to it, and he is: `app click "row=Weekend hike"`, `app wait "text=The thermos leaks"`, `app told bob "The thermos leaks"`, `app shot gone-to`.
- **Find nothing.** `app click search`, `app key ctrl+a`, `app type search zebra`, `app wait "text=No match for zebra"`, `app shot none`. Press Esc: the list is back: `app key Escape`, `app wait "row=Cat herders"`, `app wait row=Alice`.
- **Answer an old one, with new ones unread.** Somebody writes in the long chat while another one is open: `app click row=Alice`, `app receive group "News 1"`, `app receive group "News 2"`, `app receive group "News 3"`, `app receive group "News 4"`, `app receive group "News 5"`, `app receive group "News 6"`, `app receive group "News 7"`, `app receive group "News 8"`, `app receive group "News 9"`, `app receive group "News 10"`, `app receive group "News 11"`, `app receive group "News 12"`, `app receive group "News 13"`, `app receive group "News 14"`, `app receive group "News 15"`, `app receive group "News 16"`, `app receive group "News 17"`, `app receive group "News 18"`, `app receive group "News 19"`, `app receive group "News 20"`, `app receive group "News 21"`, `app receive group "News 22"`, `app receive group "News 23"`, `app receive group "News 24"`, `app receive group "News 25"`, `app receive group "News 26"`, `app receive group "News 27"`, `app receive group "News 28"`, `app receive group "News 29"`, `app receive group "News 30"`, `app wait "row=Cat herders" "(unread)"`. Go to an old message and write: `app click search`, `app type search "103 message"`, `app wait searchNote "Searched the newest 500 messages"`, `app click "row=Cat herders"`, `app wait "text=Message 103"`, `app click messageField`, `app type messageField "Found it"`, `app key Return`, `app wait "text=Found it"`, `app pause 4`. More is new than fits on the screen, so it stays unread: `app click search`, `app key Escape`, `app wait "row=Cat herders" "(unread)"`, `app shot passed-over`.
- **Proof.** End the video: `app cut`. The screenshot `marked` shows "Message 103" a quarter down the pane on a light ground, and `steps.log` that Bob was told of his second message only after the click.

## Gotchas

- Not driven yet: the keyboard in the results, a narrow window, a message that is gone, and chats that can't be searched. The UI's tests cover them.
- The mark is there for 2 seconds. A screenshot that comes later shows the message without it; the video has it.
- `row=` finds a chat's own row and the messages found in it by the chat's title. Search for words that aren't in a chat's name.
- A search reads 200 messages of a Matrix room at once from the computer, but older ones come from the homeserver, 50 at a time. That isn't driven here, as the room has only two. To drive it, have Bob write some 300 messages before the invitation is accepted.
- `app told` and `app untold` only look at the first 100 events of a room, so they can't be used in one that long.
