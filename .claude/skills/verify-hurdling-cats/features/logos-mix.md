# Logos Chat: hide where you write from

A switch in Logos Chat Settings sends everything through the mix network, where other computers pass it on, so that it is hard to see where it comes from. Nothing is ever sent openly while it is on: not before it has taken effect, and not when no route is free.

## Sub-features

- `not-yet` says, in the settings and in the chat list, that it starts with the next restart, and sends nothing until then.
- `on` says that it is in force, once the network's node confirms it.
- `write` sends a message, which arrives.
- `no-route` says "Not sent" when the mix network is away. The message doesn't arrive.
- `again` sends it once there is a route.
- `off` says that it is still on until the next restart.

## How to get to it (user POV)

- "Hide where you write from" in Logos Chat Settings. "Logos Chat needs attention" at the foot of the chat list opens that too.

## Driving it with app

Preconditions:

- A run with a mix network of its own, and a peer with our chat module: `build logos`, then `LOCAL=1 MIX=1 PEER=phi` before `start logos`.
- Logos Chat is connected, and its network is there: `app connect logos`, `app click sidebar.app.hurdling_cats_logos_ui`, `app wait connection Connected 120`.

- **Start the video.** `app film logos-mix`
- **Switch it on.** `app scroll hide`, `app shot off`, `app click hide`, `app wait hiding "Not yet: it starts when you restart Basecamp"`, `app shot not-yet`.
- **See that nothing goes out yet.** `app click sidebar.app.hurdling_cats_ui`, `app wait troubleText "Logos Chat needs attention"`, `app key ctrl+n`, `app click addressField`, `app type addressField {peer}`, `app click startButton`, `app wait openError "what you write in Logos Chat isn't sent"`, `app shot refused`, `app key Escape`.
- **Restart.** `app restart`, `app click sidebar.app.hurdling_cats_logos_ui`, `app wait hiding "On: your messages only go out through other computers" 120`, `app shot on`.
- **Write.** `app click sidebar.app.hurdling_cats_ui`, `app wait chatsTab "" 40`, `app gone troubleText 60`, `app key ctrl+n`, `app click addressField`, `app type addressField {peer}`, `app click startButton`, `app wait messageField "" 120`, `app click messageField`, `app type messageField "Nobody sees from where"`, `app key Return`, `app peer heard "Nobody sees from where"`, `app peer say "No idea where you are"`, `app wait "text=No idea where you are" "" 60`, `app shot hidden`.
- **Lose the route.** The mix network goes away, while the way that an open message would take is still there: `app network cut mix`, `app click messageField`, `app type messageField "Never sent openly"`, `app key Return`, `app wait sentState "Not sent" 120`, `app pause 20`, `app peer lacks "Never sent openly"`, `app shot not-sent`.
- **Send it again.** `app network back mix`, `app click "text=Send again"`, `app peer heard "Never sent openly"`, `app gone "text=Not sent" 60`, `app shot sent-again`.
- **Switch it off.** `app click sidebar.app.hurdling_cats_logos_ui`, `app scroll hide`, `app click hide`, `app wait hiding "Still on: it stops when you restart Basecamp"`, `app shot still-on`.
- **Proof.** End the video: `app cut`.

## Gotchas

- This shows what the app says and what arrives. That each message really left through the mix network is shown by `tests/mix/run.py` of the chat module, from the logs of every node.
- Here a file tells the app's network node how to send, and `app` writes the person's choice into it before each click and each start. On `logos.dev` the chat module says it by itself, so this run doesn't prove that part.
- The switch hides the sender's IP address and no more: receiving, and looking somebody up in Logos' directory, don't go through the mix network.
- Without `MIX=1` there is no mix network, and with the switch on nothing is ever sent.
