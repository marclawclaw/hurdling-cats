# Hurdling Cats verification map

This directory is the maintained source for verifying what people do with Hurdling Cats. Read this page before driving the app, then use the file of the feature as the recipe.

## Baseline preconditions

- `app` stands for `.claude/skills/verify-hurdling-cats/app`, run from the root of the repository.
- `app build`, then `app start`: Basecamp with an empty profile, on a display and a homeserver of its own. Installed are Hurdling Cats, the mock and Matrix adapters and their settings apps. No account is connected.
- The homeserver has the users alice, bob, carol, dave, erin and frank, with the password `pw`. The app is alice; `app` plays the others.
- The mock is an adapter that keeps made-up chats in memory: "Alice" (failed messages, one unread), "Cat herders" (450 messages), "Book club" (an invitation), "Old room" (closed), "Street party" (invites with links), and the space "Mock cat club".
- Only the Logos Chat features need `build logos` and `start logos`. They need the internet, or `LOCAL=1` and no network at all, and take one to ten minutes.
- Only the Freenet feature needs `build freenet` and `start freenet`. They need no network once built; the first build takes some minutes.
- Only the Ratspeak feature needs `build ratspeak` and `start ratspeak`. They need no network once built; the first build takes about ten minutes.
- Only the Signal feature needs `build signal` and `start signal`. They need no network once built; the first build takes some minutes.
- `app doctor` finds nothing wrong.
- Never drive an instance that this run did not start, such as the person's own Basecamp.

## Driving conventions

- Start each feature in a fresh run, unless its preconditions say otherwise.
- `app follow <feature>` runs every command in backticks that starts with `app`, up to the feature's Gotchas, in order, until one fails. So each such command there must be complete, and commands meant as an example belong elsewhere.
- Clicks and keys are real: a pointer and a keyboard on the run's display. The inspector only finds things and reads them. Don't change anything through it.
- Prefer object names and visible texts as handles. `app list` shows those on screen.
- A command is a check: `wait`, `gone`, `heard`, `told`, `untold` fail when it isn't so. Stop at the first failure. Going on would type into the wrong place.

## Proof and skip reporting

- Every proof has a video and screenshots, and somebody has looked at both. `app cut` makes a sheet of stills from the video for that.
- Take a screenshot of the state before, and of the state that the claim is about.
- What leaves the app is checked on the other side: `app heard` and `app told` ask the homeserver.
- `steps.log` has every command with its time and result. Give the feature and the sub-features with the evidence.
- Report what could not be reached with the command that failed. Don't count it as verified by another way.
- Say which sub-features and entry points were not driven. Each file's Gotchas lists the ones that its recipe leaves out.

## Feature entry contract

Each file starts with a title and one paragraph on what the person sees. Then it has exactly four H2 sections in this order.

1. `Sub-features` lists short IDs with one line each.
2. `How to get to it (user POV)` lists every way in.
3. `Driving it with app` starts with `Preconditions:` and pairs each action of the person with the exact command and what must be seen. It starts with `app film`, and ends with a Proof that has `app cut`.
4. `Gotchas` lists what can waste or spoil a run, and what isn't covered.

Leave out how it is built. Never weaken a journey to make it pass: a journey that can't be made is reported as failed, with the reason in Gotchas.

## Features

- [Connect an account](./connect-account.md): first page, "Add account", the question, refusing it, signing in to Matrix, two protocols in one list.
- [Read and send messages](./read-and-send.md): invitation, reading, sending, replying, a new encrypted chat, sending again.
- [Pictures](./pictures.md): receiving, enlarging, picking, sending and finding, and quitting before one is sent, in Matrix.
- [Pictures in Signal](./signal-pictures.md): receiving and sending, with a friend and in a group.
- [Pictures in Logos Chat](./logos-pictures.md): sending and receiving, in pieces that fit the mixnet, and after a restart.
- [Files and voice messages in Logos Chat](./logos-files-and-voice.md): recording, listening, sending, playing and saving.
- [Unread chats](./unread.md): when the mark comes and goes, being away, marking by hand, what the other side is told.
- [Notifications](./notifications.md): while the app is closed into the tray, a click that opens the chat, taken away when read, what they show, the number on the icon.
- [Search](./search.md): finding a message by its words, old ones and in Matrix, going to it, no match, what a search doesn't mark as read.
- [Spaces and threads](./spaces-and-threads.md): the Spaces tab, a channel, a thread and an answer in it.
- [After a restart](./restart.md): chats, history and sending after quitting, and bringing back an account that isn't running.
- [A quick restart](./quick-restart.md): a message that was sent just before its adapter crashed, and came back at once.
- [Drafts and unsent messages](./kept.md): after quitting while a message couldn't be sent, one was on its way, and another was half written.
- [The key in the system keyring](./keyring.md): it moves out of its file once there is a keyring, and the warning goes.
- [The same for Logos Chat](./logos-keyring.md): the warning goes, and the chat goes on.
- [Logos Chat](./logos-chat.md): starting an account, writing first, being written to, going on in the same chat after a restart, with somebody on Logos' own module.
- [Logos Chat: delivery, replies and reactions](./logos-delivery.md): delivered, not sent, sending again, answering, reacting, restarts on both sides.
- [Logos Chat: ended at once, and hanging](./logos-killed.md): Basecamp or the other side killed while writing, and what the app says while the chat module doesn't answer.
- [Logos Chat: edit and delete](./logos-edit-delete.md): correcting and deleting for everyone, a picture, what the other person changes, after a restart.
- [Logos Chat: disappearing messages](./logos-disappearing.md): choosing how long, ours and theirs going, unread ones waiting, the other person changing it.
- [Logos Chat identities](./logos-identities.md): a second one, a throwaway and what is left of it, whose chat it is, removing one.
- [One Logos Chat identity on several computers](./logos-computers.md): a backup, using it on another computer, talking on both, taking one off and bringing it back.
- [Logos Chat: hide where you write from](./logos-mix.md): when it takes effect, writing, no route, sending again.
- [Logos Chat on a private network](./logos-private-network.md): joining a family's network with its invitation, chatting there, after a restart, passing the invitation on, going back to Logos' network and returning.
- [Freenet](./freenet.md): adding the account, another node, making a River room, inviting with a link, talking, taking an invitation, after a restart.
- [Ratspeak](./ratspeak.md): making an address, a server, writing first, a reaction, somebody who is away, unread, after a restart.
- [Signal](./signal.md): linking with the QR code, reading, answering, a group, writing on the phone, after a restart, unlinking.
- [Older messages in Signal](./signal-history.md): the phone sends its chats when it links the app, what comes of them, a damaged archive, a phone that declines.
- [Matrix groups](./matrix-groups.md): making a group, an invite that fails, inviting later, talking.
- [Running a group](./manage-group.md): renaming it, who can invite, admins, removing somebody, leaving it, being removed.
- [Invitation links](./invite-link.md): getting a link to a group, copying it, another one, a new chat from a pasted one that is refused.
- [Links that add people](./links.md): your link, clicked by somebody without an account, and a link to a group, with two people in the app.
- [Your code and verified contacts](./verified-contacts.md): your address as a QR code, comparing an address, who has the mark and who doesn't, taking it back.
- [Logos Chat groups](./logos-groups.md): making a group with somebody, seeing them join, talking, after a restart, running it, leaving.

Not mapped yet: message menus elsewhere than in Logos Chat (edit, delete, react), naming people, most settings, disconnecting an account.
