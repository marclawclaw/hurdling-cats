# Logos Chat: delivery, replies and reactions

Each message says how far it got: sent, delivered, or not sent, with "Send again". Sent again, it arrives once. People answer a message, and react to it. All of this is between two people who use Hurdling Cats.

## Sub-features

- `delivered` says "Sent, arrival not confirmed", and "Delivered" once the other side's app has confirmed it.
- `answer` shows which message somebody answers, and answers one.
- `react` shows a reaction, sets one and takes it back.
- `not-sent` says so of a message that the network didn't take.
- `again` sends it again. The other side gets it once.
- `lasting` goes on after a restart on either side.

## How to get to it (user POV)

- The line under your newest message, and under each one that wasn't sent.
- Point at a message for React and Reply, or right click it.

## Driving it with app

Preconditions:

- A run with a network of its own, which can be cut, and a peer with our chat module: `build logos`, then `LOCAL=1 PEER=phi` before `start logos`.
- Logos Chat is connected, and its network is there: `app connect logos`, `app click sidebar.app.hurdling_cats_logos_ui`, `app wait connection Connected 120`, `app click sidebar.app.hurdling_cats_ui`.

- **Start the video.** `app film logos-delivery`
- **Write, and see it arrive.** `app key ctrl+n`, `app click addressField`, `app type addressField {peer}`, `app click startButton`, `app wait messageField "" 60`, `app click messageField`, `app type messageField "Is the kettle on"`, `app key Return`, `app peer heard "Is the kettle on"`, `app shot sent`, `app wait sentState Delivered 300`, `app shot delivered`.
- **Be answered.** `app peer reply "Is the kettle on" "It is now"`, `app wait quoteText "Is the kettle on" 60`, `app peer react "Is the kettle on" 👍`, `app wait has=👍 "" 60`, `app shot answered`.
- **React, and take it back.** `app click "text=It is now@2" hover`, `app click react`, `app click text=👋`, `app peer reacted "It is now" 👋`, `app shot reacted`, `app click has=👋`, `app gone has=👋`, `app peer reacted "It is now" !👋`.
- **Answer.** `app click "text=It is now@2" hover`, `app click reply`, `app wait composerContext`, `app type messageField "Two sugars"`, `app key Return`, `app peer answered "It is now" "Two sugars"`, `app shot replied`.
- **Lose the network.** `app network cut`, `app click messageField`, `app type messageField "Anyone there"`, `app key Return`, `app wait sentState "Not sent" 180`, `app shot not-sent`, `app peer lacks "Anyone there"`.
- **Send it again.** `app network back`, `app click "text=Send again"`, `app peer heard "Anyone there"`, `app gone "text=Not sent" 90`, `app shot sent-again`.
- **Restart, both.** `app quit`, `app peer say "While you were out"`, `app pause 3`, `app open`, `app click sidebar.app.hurdling_cats_ui`, `app wait "rowLine=While you were out" "" 120`, `app click "rowLine=While you were out"`, `app wait "text=Is the kettle on"`, `app peer restart`, `app peer say "Me too"`, `app wait "rowLine=Me too" "" 90`, `app shot restarted`.
- **Proof.** End the video: `app cut`.

## Gotchas

- "It is now" is on screen twice: in the chat's row, and in the chat. Hence `@2`.
- "Delivered" took from five seconds to over a minute, as the other side's app confirms in its own time. An answer confirms at once.
- A minute later the module tries a failed message again by itself. On a slow computer that can come before "Send again" is pressed, which is then gone. The message has the same id, and `peer heard` fails if it is there twice.
- With Logos' own module as the peer there are neither replies nor reactions, and "Delivered" comes only once they write back. See [logos-chat](logos-chat.md).
- A message that can't be sent again, as the group has changed since, says why in the chat. That isn't driven here; a unit test of the adapter covers it.
