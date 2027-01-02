# Hurdling Cats: UI design

What the chat app looks like, says and does. Written against contract 0.2 (`interface/src`), now 0.4. What it needs beyond 0.2 is listed under "Needed from the
contract and the hub" and marked **[C1]** to **[H3]** where used.

## Principles
1. **People and places first, protocols second.** Titles are names. The protocol is a small badge on the avatar, never a grouping.
2. **Say a thing once.** Address, account, send state and protocol appear where they help a decision, not on every row.
3. **Orange means "for you".** Orange counts are direct messages and mentions. Orange also marks you, what is open and what can be pressed. Other colours say
   who somebody is or what state something is in, and nothing else is coloured. See "Colour and glyphs".
4. **Never lose anything quietly.** Failed sends, ended chats, offline accounts and unreadable messages stay in sight until dealt with.
5. **Nothing depends on which protocol it is.** The UI reads `kind`, `state`, `can`, `security`, `info`. Words that only one protocol needs come from its
   adapter or live in its settings app.

## Where things are
The sidebar has two tabs, **Chats** and **Spaces**, and one search over both. The main pane shows one conversation and, beside it, one panel: Details or a
thread. **Settings** is a page in place of both. Sign-in, keys and networks are in each protocol's own settings app.

**What goes in Chats:** every `direct` and `group`; every invitation; a `channel` that is pinned or is in no space. **What goes in Spaces:** everything a
space lists. A group that is in a space shows in both.

**Order in Chats:** invitations, pinned, the rest by `activity_ms`, then one "Earlier chats" row. **Order in Spaces:** pinned, then alphabetical by shown
name. Spaces must not move about, so activity never reorders them. Sections and channels keep the adapter's order.

**No merging.** The same person or server on two protocols is two rows, because encryption, account and history differ. Giving both the same local name puts
them together in search.

## Layout
`LogosListDetail { list: Sidebar; detail: LogosSidePanel { content: Conversation; panel: Details or Thread } }`. Both measure themselves. Basecamp's window
can be 360 wide, which leaves the app 280.

| App width | Shows |
|---|---|
| under 600 | One thing at a time: sidebar, conversation or panel, with a back arrow |
| 600 to 839 | Sidebar 260 and conversation; a panel covers the conversation |
| 840 and up | Sidebar 320 and conversation; the panel (320) sits beside it if the conversation pane is 600 or more |

Wide, with a thread open. Orange counts are drawn `(2)`, bold is `*name*`:
```
+--------------------------+----------------------------------+-----------------------+
| Chats 3   Spaces 2   + ⋯ | Core dev                    i  ⋯ | Thread             x  |
| [ Search          Ctrl+F]| End-to-end encrypted · Matrix    | Core dev              |
|--------------------------|----------------------------------|-----------------------|
| Bob                    • |              Today               | Alice           13:40 |
|   Invited you            | Alice                      13:40 | Ship it on Monday?    |
| Alice ^pin     14:02 (2) | Ship it on Monday?               |-----------------------|
|   see you there          |   3 replies · 14:02 · 1 new      | You             13:52 |
| Core dev       13:58 (@1)| ------------- New -------------- | Tests are green       |
|   Bob: @fry can          | Carol @carol:example.org   13:55 | Bob             14:02 |
| a2a5fa09…989d60    13:20 | I can review                     | Then yes              |
|   Draft: hello, about    | tomorrow morning                 |                       |
| Dave               Sun   | You                        13:58 |                       |
|   Ended                  | Great, thanks                    |                       |
| Earlier chats (12)     > | Sent                             |                       |
|--------------------------|----------------------------------|-----------------------|
| ! Logos Chat: offline  > | [ Message Core dev as fry ][Send]| [ Reply in thread ][Send]
+--------------------------+----------------------------------+-----------------------+
```

The Spaces tab, then two pages of the same app under 600 wide:
```
+--------------------------+     +---------------------------+   +---------------------------+
| Chats 3   Spaces 2   + ⋯ |     | Chats 3   Spaces 2    + ⋯ |   | <  Core dev          i  ⋯ |
| [ Search          Ctrl+F]|     | [ Search                 ]|   |    End-to-end encrypted…  |
|--------------------------|     |---------------------------|   |---------------------------|
| v Logos                  |     | Alice         14:02   (2) |   | Alice               13:40 |
|     general         (@1) |     |   see you there           |   | Ship it on Monday?        |
|     *random*             |     | Core dev      13:58  (@1) |   |   3 replies · 1 new       |
|   v Engineering          |     |   Bob: @fry can           |   | ---------- New ---------- |
|     *nix*                |     | a2a5fa09…989d60    13:20  |   | Carol @carol:example.org  |
|   4 more to join       > |     | Earlier chats (12)      > |   | I can review              |
| > Rust                   |     |---------------------------|   | [ Message Core dev…  ][>] |
| > Nix             Matrix |     | ! Logos Chat: offline   > |   |                           |
+--------------------------+     +---------------------------+   +---------------------------+
```

## Names and addresses
One function, `Logic.title`, used everywhere (rows, headers, senders, members, notices). First that exists:
1. The local name: the person's **[H1]**, or the mark's name for a group or channel.
2. The protocol's own name **[C2]**.
3. The short address, for a direct chat's `peer` **[C1]** or a sender; else "Unnamed group" / "Unnamed channel".

**Short address:** up to 32 characters is shown whole; longer is the first 8, `…`, the last 6. `@fry:example.org` stays whole, a Logos address becomes
`a2a5fa09…989d60`. A short address always has the full one on hover (`LogosToolTip`) and copies in full.

**Trust:** a name people chose for themselves proves nothing. So a person with no local name has the short address beside their name: in the header of a
direct chat, in Details, and once per message group in groups and channels. A person you named shows only that name; Details keeps their own name and address.
If two rows in a list have the same title, both get the short address, or the account if there is no address, after the title.

**Verified** means "I compared this address with the person myself". It is offered only where the adapter says that an address is its owner's public key or a
hash of it (`info.address_is_key`): elsewhere a server decides whose key an address has, and comparing proves nothing. The mark belongs to module and address,
never to a name, so nobody gets it by taking a name, and check marks that people put in their own names are left out. It stands beside the name in the header,
Details, members, the first message of a group and the list, and never beside your own messages. Nobody is told.

*Why by comparing:* Basecamp gives apps no camera, so nothing can be scanned in the app, and it must not say so. Two people read the address to each other, in
person or on a call. In the chat itself it would prove nothing, as whoever answers there could send an address of their own.

**Naming** is one step: a direct chat with no local name has a "Name this person" link in its header, which opens `RenameDialog`. Names belong to the person,
so they survive a new chat and show in groups too.

## Colour and glyphs
**Avatars** tell people and places apart at a glance: a circle for a person, a rounded square for a group, channel or space, with the first letter or digit of
the shown name, or a glyph if it has none. `Logic.face` picks one of the 8 muted colours of `Tints` from who it is, module and address (for a place, its key),
never from the name. So a person has one colour in the list, header, messages, members and threads, and nobody gets it by taking their name. Two people can share
a colour, so it proves nothing: the address beside the name does. You are orange. No tint can be taken for orange, red or yellow, and each has a contrast of 4.5 or
more on every ground. The fill is opaque, a fifth tint, so that holds for the letter too.

**States** have a glyph beside their words, never colour alone:

| State | Glyph |
|---|---|
| Not sent; draft; invited; ended (line 2 of a row) | warning, red; pencil, blue; envelope, orange; archive box, grey |
| Sending; sent, or arrival not confirmed; delivered | clock; one check; two checks, green |
| Attachment; deleted; can't be read; other things not shown | paperclip; bin; lock; info |
| Verified | a check in a ring, green, with the word, or a tooltip where there is no room (messages, members, list) |
| A line under the header (`StatusLine`) | `severity`: info, blue; warning, yellow; error, red. The ground has a faint tint of it |
| An app or account in Settings | a dot, green if it runs or is online, else yellow |

Two checks are only for `delivered`. `security` has no glyph: it is the adapter's own text, and a lock could be wrong. No bubbles, gradients or animation.

**Protocols** have a badge (14, or 12 on an avatar of 20) at the avatar's bottom right corner, in the list, the spaces and the chat's header. It is the adapter's
own icon (`info.icon`), or the first letter of the protocol's name, so the UI knows no protocol. They differ in shape, not only in colour. Pointing at it shows the
name, a screen reader says it with the row, and Details has it in words. In the list it shows only while more than one adapter is connected.

## Sidebar
**Top bar:** `LogosTabBar` with two `LogosTabButton`, then `+` and `⋯` (`LogosIconButton`, flat). No app title: Basecamp's tab says it. `+` opens New chat.
`⋯` is a `LogosMenu`: "Unread only" (check mark when on), one entry per account if there are several ("Only fry · Matrix"), "Settings", "Keyboard shortcuts".
With a filter on, a line sits under the search: "Unread only" and a `LogosLink` "Clear".

**Search:** `LogosSearchBar`, 36 high, `shortcutHint: "Ctrl+F"`. While it holds text, results replace the list, from both tabs, under the headings "Chats",
"Channels", "Spaces", "Earlier chats". It matches local name, own name, address, protocol and space name, and messages. Names that start with the text
come first. Enter opens the first, Down moves into the results, Esc clears. If the text could be an address (no spaces, 8 or more characters) and no name
matches, the last row is "Start a chat with <text>…".

**Found messages** come under these, headed "Messages", from 2 characters and 0.4 s after the last one typed. `MessageSearch` reads the newest 500 messages of
the 50 chats and channels with the latest activity, one `window` call at a time, and adds what it finds as it goes. It never reads invitations or channels to
join, marks nothing as read and writes nothing to disk: what it read is forgotten when the search is cleared. It looks for all words, in any order and anywhere
in a word, without regard to case or accents, in texts and names of files. Replies in threads aren't covered, as each thread is a conversation of its own.
- A row is as high as a chat's: the chat with its avatar, the time; then the sender, and the text around the first match with what was found in bold.
- At most 3 of a chat, newest first, then "12 more in Core dev", which opens the rest.
- The last row is small and says how far it is: "Searching… 12 of 50 chats", then "Searched the newest 500 messages of 50 chats", with "3 of them only in part"
  and "2 chats couldn't be searched" where so. "No match for <text>" waits for that.
- A click opens the chat and loads back to the message, a quarter down the pane, on a light ground for 2 seconds. "Loading…" shows at the top on the way. The
  search stays, for the next one. If it can't be reached, a toast says so: "That message is no longer there."

**Chat row**, 44 high (touch: 52): an avatar (32), then two lines, no chips. The open one has an orange bar (3) on the left, as in Basecamp's sidebar.
- Line 1: title (14, bold when unread), pin glyph if pinned, mute glyph if muted, time (11, grey).
- Line 2 (12, grey), then the badge at the right. The first that applies: "Not sent" in red, if a send failed here; "Draft: …"; "Invited you" or the adapter's
  preview; "Ended"; the preview. All but the last have a glyph before them.
- With two accounts on one protocol, the last three start with the account's name or short address: `work · see you there`.

**Space row**, 32 high: chevron, avatar (20), name (bold when something in it is unread), the account if its protocol has several, badge. **Section row**, 28 high: chevron, name.
**Channel row**, 28 high: `#` (or the glyph of a group), name and badge only, with the same bar if open. Open or closed state is remembered **[H3]**; new spaces
start closed. A closed space or section still shows its channels with mentions, and the open channel. Sections without a name have no row. `Joinable` channels
are left out; the space's last row is "4 more to join", which shows them in grey, and opening one offers "Join".

**Hundreds of channels:** one flat `ListView` over a `ListModel` built from the tree, so only visible rows exist. Reuse `Logic.sync`. Read the list from the
hub at most every 300 ms, however many events arrive.

**Row menu** (right click, long press, Menu key; `LogosMenu.contextFor`): Mark as unread / Mark as read, Pin / Unpin, Mute / Unmute, Name this person… /
Rename for me…, Copy address (direct), Details, Leave… ("Leave group…" for a group). A space has: Pin, Mute, Rename for me… **[H2]**.

**Foot:** one row per account that is not online, or doesn't protect you as you asked (Logos Chat's "Hide where you write from", until it is in force), at most two, then "3 accounts need attention" which opens Settings > Accounts: "Matrix: connecting…",
"Matrix: offline", "Matrix needs attention", "Matrix isn't running". It replaces the notices across the top. Tapping a row does its fix: opens that settings
app, or reconnects.

## Conversation
**Header:** `LogosPageBar` with an avatar (32) and two lines in `leading`, actions Details (`LogosIcons.info`) and `⋯` (the row menu). Line 2 is, in
this order and cut at the end:
security, short address with a copy button (direct), "Name this person", account if there are several. The protocol is the badge on the avatar. Accounts of one protocol are told apart by their name, or else their short address: "Logos Chat (Night cat)", also in the lists of accounts. Tapping the title opens Details. Security is
first so that it survives narrow widths.

**Messages** run left, without bubbles, newest at the bottom.
- Consecutive messages from one sender within 5 minutes are a group. Only the first shows avatar (28), name and time; the others show their time on hover.
- Avatars have a gutter of their own, so that everything said lines up. Day lines, "New", notices and folds use the full width. Where the messages have less than
  420, there is neither avatar nor gutter.
- The name is in the sender's colour. "You" is orange, with no background behind your messages. A thin grey rule between days says "Today", "Yesterday",
  "Mon 21 December".
- Two or more notices in a row (joins, renames) fold into "5 events", which opens on a tap.
- `Locked`: "Encrypted. This device can't read it." Several in a row fold into "12 messages this device can't read", with the link "Open Matrix settings"
  (from `info.protocol`).
- Quotes, reactions and plain-text rendering stay as now. Actions float over the row on hover or focus, as icons with tooltips: React, Reply, Thread, `⋯`. The
  `⋯` menu, also on right click and long press, holds everything `can` allows, plus "Copy text" and "Message info" (full time, address, send state). Nothing
  is hover-only.

**Send state** is a line under a message only when it says something new:

| State | Shown |
|---|---|
| `accepted` / `delivered` | "Sent" / "Delivered", under your newest message only |
| `handed_off` | "Sent, arrival not confirmed" and a `LogosInfoButton`, under your newest message only |
| `queued` | "Sending…" after 2 seconds, on every such message |
| `failed` | "Not sent" in red with "Send again" (if it can be) on every such message |
| our own call failed | As now: "Not sent: <reason>", "Send again", "Discard" |

The info button says: "Hurdling Cats hasn't heard that it arrived. Some networks and apps never say. If it matters, ask for a reply."

**Composer:** `LogosTextArea`, one to five lines, and Send. The placeholder says who is speaking: "Message Alice as fry". If the protocol has more than one
account, "as fry" also stays above the field while you type. The sender is fixed by the chat; to write as another account, open that account's chat. Drafts
are kept per chat and per thread. See "What survives quitting".

**Pictures** show in the chat, up to 360 by 280, with their caption under them. Their place is kept from the size that the sender gives, so nothing moves when
they come. One that can't be shown says why, with "Try again". A click, or Enter on the message, shows it over the whole app; a click or Esc closes that. The
button left of the field picks a file. It lies above the field, and in the draft, until it is sent, with what is written as its caption or alone. The button is
only there where the account has `sends_images`, and not in a chat that is `text_only`.

- The app's sandbox can't read files or reach the network, so the hub does both (`image`, `open_image`), and makes every picture anew: upright, as JPEG or PNG,
  within 2048 px and 1 MiB to show, 2560 px and 3 MiB to send. What a file says of the camera and the place is gone then.
- `Pictures` loads two at a time, the last one that came into view first, and keeps the last 40 that were on screen.
- A moving GIF stands still. What an account can't send or open, such as a video in Matrix, shows as its name.

**Files and voice messages** go where the account has a `max_file`, which is the largest it takes, and not in a chat that is `text_only`. There the button left
of the field is a paperclip and picks any file: a picture is sent as one, all else as it is. A file shows as a card with its name, its size and "Save", and
Enter on the message saves it too: in Downloads, next to what has its name already, and the toast says under which name. "Save in Downloads" is in the menu of pictures too.
It is never opened from here.

- The microphone, between the field and Send, records. In place of the field are then the time, how long it can get, how loud it is, and four ways on: discard
  (Esc), stop, which lays it above the field to be heard first, and send (Return). When it is full, it stops by itself and waits there. Opening another
  chat discards it.
- A voice message shows as a card with Play, which is then Stop, how far it is, and its length. Enter on the message plays it. One plays at a time, and it stops when
  its chat is left.
- Basecamp gives an app neither microphone nor speakers, so the hub does both (`record`, `recorded`, `play`, `sound`), through the computer's sound server:
  PipeWire or PulseAudio. It gives up a recording that the UI doesn't ask about for four seconds, so that none goes on unseen.
- Speech is Ogg Opus, as in Signal, WhatsApp and Matrix: 16 kHz, 16 kbit/s, and less for a longer one. About 50 seconds fit in 40 KB.

**In place of the composer.** Invited: "You're invited to this chat.", Accept, Decline. Joinable: "You haven't joined this channel.", Join. Read-only and
ended: the adapter's reason, and on an ended direct chat the button "Continue in a new chat".

## What survives quitting
Drafts, and every message that isn't sent, for whatever reason. The hub keeps them in a file of their own, encrypted, with the key in the system keyring, or in a
file beside it if there is no keyring. What was typed over a sent message isn't kept, and neither is a picture, a file or a recording, which can be larger than all of the rest.
- After a restart their rows say "Draft: …" and "Not sent", as before. In the chat, the draft is in the field, and the message has its old reason, "Send again" and
  "Discard". Nothing is sent by itself.
- A message that was on its way says "Closed while sending. It may or may not have been sent." Each one has the warning that sending again may repeat it, because
  adapters forget what they have sent when they stop.
- If the message that it answers can't be found any more, it says so, and "Send again" sends it without the quote.
- Where one was, its name stays, and that it wasn't kept. "Send again" then sends the words alone, and isn't there if there were none.
- What is sent, discarded or emptied is removed at once. So is what belongs to a chat that was left or to an account that was signed out, ten seconds later. What belongs to an account that
  isn't running, or whose protocol was disconnected, stays.
- Nothing of a throwaway account (`temporary`) is kept: no draft, no unsent message, no mark. Details says "throwaway" beside it. Only a name that you gave to somebody stays, as it is
  about them.
- If nothing can be kept, such as with a locked keyring, everything else works, and sending waits for nothing. Settings > Chats says so.

## Ended chats
A chat is ended when nothing new can ever arrive in it **[C3]**, as with a group that you left. A read-only channel is not.
- **One row per person.** With an ended direct chat and no live one, the newest ended chat is that person's row, in its normal place, with "Ended" on line 2.
- When a live chat with the same `peer` on the same account exists, the ended ones leave the list. At the start of the live chat a line links back: "Earlier
  chat, until Sun 23:51 · Open".
- Ended groups, and older ended chats, are under "Earlier chats (12)" at the end of the list, newest first. Unread or pinned ones stay in the main list.
  "Leave…" reads "Delete chat…" on every ended chat.
- "Continue in a new chat" calls `open_chat(module, account, peer)`, shows "Starting a new chat. This can take a minute.", moves the draft across and focuses
  the composer. Name, pin and mute carry over because they belong to the person **[H1]**.

## Threads
- A message with a thread shows one line under it: "3 replies · 14:02 · 1 new". Tapping opens the thread panel.
- "Reply in thread" shows where `can` has `thread`. It calls `Action::Thread` and opens the panel, empty. The first send starts the thread. Where both exist,
  Reply stays the default.
- The panel: title "Thread", the chat's name under it, the parent message, a line, the replies, and a composer with "Reply in thread as fry". It is a second
  instance of the same timeline and composer, on `Place { …, conversation: thread.conversation }`.
- Replies never appear in the main timeline. `unread_threads > 0` shows as a grey badge with the thread glyph on the row. In the chat, a bar under the header
  says "2 threads with new replies"; it opens the list of threads in the panel **[C5]**.
- A thread follows its chat's mute and has no row, pin or name. Only one panel shows at a time; opening another chat closes it.

## Unread, mentions and mute
| What | Direct | Group | Channel | Counts on its tab |
|---|---|---|---|---|
| New messages | bold, orange `2` | bold, grey `2` | bold, no badge | Chats: 1 per chat. Spaces: no |
| Mentions (`mentions`) | same thing | orange `@1` instead | orange `@1` | 1 per chat or channel |
| Only threads unread | | grey thread badge | grey thread badge | no |
| Marked unread | bold, orange dot | same | same | yes |
| Invitation | orange dot | same | same | Chats |
| Muted | grey `2`, not bold | grey `2`, orange `@1` | nothing, orange `@1` | never |
| Muted space | | | its channels as muted | never |

A tab's number counts chats, not messages. Counts stop at `99+`. A space's badge is the sum of its unmuted channels' mentions. "Marked unread" shows only when
there is no count.

| Event | Result |
|---|---|
| Open a chat with unread | Goes to the "New" line, a quarter down the pane. If everything new fits, to the bottom |
| The "New" line | Set when the chat opens, from `Window.read_to` **[C4]**. Stays until you leave the chat |
| More unread than one window (200) | Opens at the newest, with "312 new · Go to first" at the top, which loads back to it |
| Reading | `MarkRead` for the newest message that was on screen for 1 second, with the app shown and active. At most once a second. Reading a thread marks only the thread |
| Go to a found message | Reads only what was on screen. If new messages were passed over, nothing until the person is at the newest, or the first new one is on screen. A mark of unread stays until then |
| Scrolled up when something arrives | Nothing moves. A button at the bottom right: "3 new", or a down arrow if none are new |
| Send a message | Goes to the bottom; everything is read, except new messages that were passed over by going to a found one: they are read once the first of them is on screen |
| Mark as unread | `MarkUnread { on: true }`. If the chat is open it stays open, and reading pauses until it is opened again. Opening it sends `on: false` |
| Mark as read, from a row | Reads the newest key with `window(place, "", 1)`, then `MarkRead` |
| "Mark chats read when I see them" is off | Only sending and "Mark as read" do it |

## Panels and dialogs
**Details** (replaces Members), a `LogosSidePanel` with one scrolling page: name with "Name this person" or "Rename for me", and "Calls themselves <name>" if
that differs; "Address" in full, wrapped, in a `LogosCopyableText` (direct only), and under it "Verify this person…", or "Verified" and "Remove"; "Protocol", "Your account", "Who can read this" (`security`), "In spaces";
`LogosListRow` with `LogosSwitch` for "Pinned" and "Muted"; "Members (24)", or "Who was here (24)" once it is over, with a filter field from 20 up, and per member a menu: Message, Name this person…,
Verify this person… (or Remove the Verified mark), Copy address; "Invite people…" beside "Members" unless the chat's `invites` is `none`; last "Leave…" or "Delete chat…".

"Messages disappear", a `LogosListRow` with a `LogosComboBox`, where the chat's `disappearing` says that we may set it: Off, 30 seconds, 5 minutes, 1 hour, 8 hours,
1 day, 1 week, 4 weeks, and what somebody else chose elsewhere. While it is on, line 2 of the header has a clock and how long, right after the security, and Message info says when a
message disappears.

**Running a group**, in Details. Everything here is shown only where the adapter offers it, in the conversation's `can` or the member's `can`, so most members
see none of it.
- "Rename for everyone", a link under "Rename for me", turns into a field with the group's own name, "Save" and "Cancel". Enter saves, Esc cancels. What was
  typed stays if it fails.
- "Who can invite", a `LogosListRow` with a `LogosComboBox`: "Everyone" or "Only admins". Who may not change it reads it as a fact, under "Who can read this".
- An admin has a `LogosBadge` "Admin", in grey, as it says what somebody may do and is nothing for you to act on. The member's menu gets "Make admin…" or "Remove as
  admin", and "Remove from group…". Until the change shows, their row says "Changing…" or "Removing…".
- Some changes take minutes, which the conversation's `changing` tells, also after the panel was closed. Then the name says "Renaming to Cat people…" under it, and "Who can
  invite" says "Changing…". What is shown is always what holds now.
- "Leave group…" says what it does, which the conversation's `leaving` tells: see "Exact wording". It is left out where leaving isn't possible. If you are the only
  admin and could make somebody else one, it asks for that first. Where leaving only deletes the chat here, it doesn't.
- A group that you left, or were removed from, is ended: it stays open to read, and moves to "Earlier chats".

**New chat**, `LogosDialog`: "From" (account; hidden if there is one, else the last used), "Address" (`address_hint` as placeholder), "Name for this person
(only you see it)" (optional, sets the local name). Where `group_address` says that what is typed leads to a group, which has a name already, that field goes and the
main button says "Join". Under a line: "Your address, to give to others" with a copy button and "QR code or link". Where rooms or invitations are taken too, the field is "Address or invitation", and "Invitation" where nothing else is.
An account without an address has nothing under the line. Line breaks in a pasted invitation are dropped. Last line, unless every account's `new_groups` is `none`: the link
"Make a group instead", to New group with the same account. Main button "Start chat". If the account is `attention`, the adapter's text and "Open settings" are
under "From", such as "Nobody can be reached yet…". The dialog stays open meanwhile, and the line goes once the account is well.

**Your address as a QR code**, `LogosDialog`: account and protocol, the code (`LogosQrCode`, black on white in both themes) of exactly the address, the address in
full with a copy button, and what to do with it. "Copy link" copies a link that starts a chat with you. "QR code or link" opens it beside your address in New chat,
Settings > Accounts, the empty list and "Verify this person". Not for an account without an address, and never for an invitation link: that is a secret, and a code on a screen can be photographed.

**A link to somebody, or to their group**, clicked or pasted in "Address": New chat becomes "Start this chat?" with their address, or "Join this group?". It says that
anybody can make such a link, with any name in it, and never takes that name for one that you gave. Nothing has the keyboard. A chat that is there already opens at once.
Without an account of that protocol it first offers to add one, and goes on afterwards.

**Verify this person**, `LogosDialog`: their address, large, in groups of 4 characters and 4 groups to a line, so that both people see the same lines; then yours in
the same way, as they want to check you too. Buttons "Cancel", which has the keyboard, and "It matches".

**New group**, `LogosDialog`: "From" (not accounts whose `new_groups` is `none`; hidden if there is one), "Group name", "People, optional" (addresses with spaces
or commas between them, `address_hint` as placeholder). Main button "Create group". Then the group opens. Once it is made, the same dialog is **Invite people**:
only "People", with the main button "Invite". So if inviting fails, it stays open with the addresses, says "The group is made, but inviting didn't work." and why,
and never makes a second group. Details opens it like that too. Where `new_groups` is `link`, "People" gives way to "Once it is made, its details give you a link
to invite people with."

**Invite people, with a link** (`invites` is `link`), `LogosDialog`: asks for a link as it opens, "Making a link. This can take a minute." Then the protocol's
`note` on what giving it away means, and the link in full, wrapped, in a `LogosCopyableText`. Buttons "Close" and "Make another link", as one may serve only one
person; after a failure, the reason and "Try again". The link is gone when the dialog closes.

**Settings**, `LogosSections`:
- *Accounts.* A card per adapter: protocol, state, and per account its name, address with a copy button and "QR code or link" (if it has one), state. Buttons "Open settings" and, in `⋯`,
  "Disconnect…". Page button "Add account". "Reconnect" when one isn't running. The module name is small print.
- *Chats.* "Send with" (Enter / Ctrl+Enter), "Mark chats read when I see them" (on), "Show message previews in the list" (on), and a line without a switch, "Drafts and
  unsent messages": "Kept on this computer when you quit, encrypted", or "…, without real encryption: no system keyring can be reached for the key", or "Lost when you quit:
  <reason>". A third section, *Keyboard*, is the table below.

## First run and more accounts
With nothing connected, one `LogosStateView` fills the app, with no empty panes. "Add account" opens Basecamp's chooser, then the protocol's settings app.
Back here comes the connect dialog, then the Chats tab with "Loading chats…". With no chats yet it says "No chats yet", with "New chat" and the address of every
account that has one, with a copy button and "QR code or link". A second account is the same button in Settings > Accounts, for the same or another protocol. From then on rows have their
protocol's badge. The settings app says so if its protocol allows only one account.

## States
| Where | When | Shown |
|---|---|---|
| App | hub not answering | `LogosStateView.Loading`: "Starting…"; after 10 s `.Error`: "Hurdling Cats isn't answering." "Try again" |
| Chats | none, and an account is connecting / none | "Loading chats…" with a spinner / "No chats yet" and the addresses, as above |
| Spaces, lists | none; filter or search finds nothing | "No spaces" / "Spaces you join show up here."; "Nothing unread" / "No match for <text>" and how far was searched |
| Main pane | nothing open | "Select a chat" and "Ctrl+F to search" |
| Messages | `older` is `start` / `gone` / `more` | "Start of the chat" / "Older messages are no longer available." / spinner. The first load shows a spinner after 300 ms |
| Messages | reading failed | `LogosNotice` Error above the messages, which stay: "Couldn't read the messages. <reason>" "Try again" |
| Chat | account `connecting` | nothing for 5 s, then a thin line "Connecting…" |
| Chat | account `offline` / `attention` | thin line: "Offline: <reason>. You can read; sending may fail.", composer usable / the adapter's text and "Open settings" |
| Chat | adapter not running | "Matrix isn't running." "Reconnect". Messages on screen stay; composer off |
| New group | no answer | "No answer. The group may have been made: look in the list before trying again." Inviting: "No answer. They may have been invited: look at the members before trying again." |
| Any action | failed | `LogosToast`, stays 8 s: "Couldn't leave: <reason>" |

When there was no answer, keep today's wording: "No answer. It may or may not have happened."

## Exact wording
| Place | Text |
|---|---|
| First run | **Your chats, in one list** / Add an account to begin. You sign in in the protocol's own settings app, then come back here. / *Add account* |
| No settings app installed | No installed app can add a chat account. Install a protocol's settings app in Basecamp first. |
| Connect dialog | **Connect Matrix?** / Hurdling Cats will read and send in all Matrix chats, for the accounts it has now and later. / Module: … · Asked by: … / Names aren't signed, so connect only what you installed yourself. / *Cancel* *Connect* |
| Disconnect | **Disconnect Matrix?** / Its chats leave this list. Your account and its messages stay. / *Cancel* *Disconnect* |
| Name a person | **Name this person** / Only you see it. Leave it empty to use their own name or address. / *Cancel* *Save*. For the rest: **Rename for me** / Only you see it. Leave it empty to use its own name. |
| Your address as a code | Give it to people who should be able to write to you. A phone's camera reads it from the code, as plain text to put in a new chat. |
| Verify a person | **Verify this person** / Is this the address on their own screen? Compare all of it, in person or on a call. Not in this chat, where somebody else could be answering. / *Cancel* *It matches* |
| Leave | **Leave Core dev?** / You may need an invitation to come back. / *Cancel* *Leave*. Where it stays to be read: You get nothing new from it, and need an invitation to come back. What was said stays here to read, until you delete it. Where nobody is told: Its messages are removed from this computer. Nobody else is told. |
| Leave, as the only admin | **Choose another admin first** / You're the only admin of Core dev. Once you leave, nobody could run it. Make somebody else an admin in the menu beside their name, then leave. / *Cancel* *Show members* |
| Make an admin | **Make Bob an admin?** / They can then do here what you can, such as removing people. You may not be able to take it back. / *Cancel* *Make admin* |
| Remove from a group | **Remove Bob from Core dev?** / They get nothing new from it. What they already have stays with them. / *Cancel* *Remove* |
| Delete an ended chat, a message | **Delete this chat?** / Its messages are removed from this computer. / *Cancel* *Delete*. **Delete this message?** / This can't be undone, and others may have seen it. / *Cancel* *Delete* |

Sentence case, contractions, no exclamation marks. Say "chat" for direct chats and groups, "channel" and "space" for the rest; never "room", "server",
"conversation" or "adapter" outside Settings > Accounts.

## Keyboard
| Keys | Does |
|---|---|
| Ctrl+F (or Ctrl+K), Ctrl+N, Ctrl+1, Ctrl+2 | Search, new chat, Chats, Spaces |
| Alt+Down, Alt+Up; with Shift | Next, previous in the list; the same, unread only |
| Ctrl+Shift+R, Ctrl+I, Ctrl+End | Mark as unread or read, Details, newest message |
| Ctrl+, and Ctrl+/ | Settings, keyboard list |
| Enter, Shift+Enter | Send, new line (swapped by the setting: Ctrl+Enter sends, Enter is a new line) |
| Up, in an empty composer | Edit your last message, if `can` has `edit` |
| Shift+Tab, in the composer | To the messages. Then Up/Down moves, R reply, T thread, E edit, Del delete, C copy, Enter shows the picture, plays or saves, Menu the menu, Esc back |
| Up/Down, Enter, Menu, in the list | Move, open, row menu. In Spaces, Left/Right close and open |
| Esc | The first that applies: close the menu or dialog, stop editing or replying, clear the search, close the panel, go back (narrow), go to the newest message |

- Declare the Ctrl and Alt ones as `Shortcut` items directly in `Main.qml`, never in a `Loader` or delegate: Basecamp copies an app's shortcuts when its tab
  is shown and misses later ones. Turn them off with `enabled` while a dialog is open or another app is in front. Single letters are `Keys` handlers on the
  message list, or they would fire while typing.
- Basecamp uses Ctrl+Q, Ctrl+M (minimise) and Ctrl+Shift+L. Linux input methods use Ctrl+Shift+U.
- Two bugs of Basecamp 0.4.2: its hidden Welcome page takes every third Ctrl+K, so we show Ctrl+F; and an app's shortcut is activated twice on every other
  press, so toggles and steps go through `once()` in `Main.qml`.
- Tab order: tabs, search, list, header, messages, composer. The focused row has a visible ring (`Theme.palette.focus`). Every icon button has an
  `Accessible.name`.

## Design-system components
All in the local clone and in what Basecamp 0.4.2 ships:
- `LogosListDetail`, `LogosSidePanel`, `LogosPageBar`, `LogosSections`, `LogosFormLayout`, `LogosFormField`, `LogosTabBar`, `LogosTabButton`,
  `LogosSearchBar`, `LogosListRow` (Details, Settings), `LogosSwitch`, `LogosMenu`, `LogosMenuItem`, `LogosMenuSeparator`, `LogosIconButton`, `LogosButton`,
  `LogosLink`, `LogosDialog`, `LogosWarningDialog` (leave, delete), `LogosNotice`, `LogosToast`, `LogosStateView`, `LogosSpinner`, `LogosInfoButton`,
  `LogosToolTip`, `LogosCopyableText`, `LogosCopyButton`, `LogosTextArea`, `LogosTextField`, `LogosComboBox`, `LogosScrollBar`.
- Ours, in `qml/HurdlingCats/`: `Avatar`, `Glyph`, `Tints`, `ChatRow`, `TreeRow`, `CountBadge`, `StatusLine`, `Timeline`, `MessageSearch`, `MessageRow`,
  `Picture`, `PictureView`, `FileCard`, `Composer`, `DetailsPanel`, `ThreadPanel`, `AccountPicker`, `VerifiedMark`. `Chip` goes.
  `LogosListRow` is too tall (52 to 64) for the sidebar.
- `LogosIcons` has info, more, search, copy, close, back, arrows, check, warning, trash and refresh. Ship our own SVGs for plus, pin, mute, reply, thread,
  react, arrow-down, send, chat, channel, person, group, pencil, envelope, archive, clock, two checks, check in a ring, paperclip and lock in `qml/icons/`: 20 by 20, white, strokes
  of 1.5. `Icons` names them, with those of `LogosIcons` that a `Glyph` shows.

## What the settings apps contain
Same order in each, on one `LogosFormLayout` page with headings, so that the second one feels known. The chat app never shows any of this.

| Section | Every app | Matrix | Logos Chat |
|---|---|---|---|
| Request | Who asks for an account, and the answer | | |
| Account | Address with copy, own name (editable if the protocol allows), state and its fix | Sign in: server, then browser or password | Start account; each identity with name and address, "New identity…" with the switch "Throwaway", "Remove…", which says what is lost; "Give it to people who should be able to write to you." |
| Hurdling Cats | "Connected", or the button "Add to Hurdling Cats" if not | | |
| Security | Is this device trusted; how messages are kept on this computer | Recovery key, verified or not, keyring warning; later emoji verification and device list | "Messages are kept here without real encryption." |
| Privacy | What others learn from you | "Send read receipts" (on). Off sends private ones | "Hide where you write from" (off), and under it whether it is in force, never more than the network's node confirms. Say that no read receipts exist |
| Network | Where it connects | Homeserver | Network, with "Everyone you talk to must be on the same one." |
| Limits | What will surprise you, in two or three sentences | Videos and other files show as names only; one account | If somebody restarted Logos' own app, what you send is lost until they write; groups, pictures, files and voice messages only with Hurdling Cats users; changes to a group take about two minutes; separate from the Logos Chat app's account |
| Leave | Sign out, and what is lost | As now | "Delete all ended chats"; stopping the account |

For later apps: **Signal** needs linking by QR code, the linked device's name and safety numbers.

## Needed from the contract and the hub
Contract:
- **[C1]** `Conversation.peer: Option<String>`: the other person's address in a direct chat.
- **[C2]** `Conversation.name` and `Sender.name` hold only real names: `name` is empty when there is none, never an address or a shortened one.
- **[C3]** `ConversationState::Ended(String)`: nothing new will ever arrive, and why. `ReadOnly` keeps meaning "you can't write here". An account that is only
  stopped is `Attention` on the account, and leaves its chats `Joined`. The reason must not repeat the address.
- **[C4]** `Window.read_to: Option<String>`: the key of the newest message already read, if it is in this window.
- **[C5]** `threads(account, conversation) -> Vec<Message>`: up to 50 messages that have threads, latest activity first. Without it `unread_threads` counts
  things nobody can find.

Hub:
- **[H1]** A direct chat's name is stored by module and `peer`, its pin and mute by module, account and `peer`, none by conversation. `people()` lists the
  named and verified ones, `verify_person(module, address, on)` sets the latter, and `name_person(module, address, name)` sets one, so names also show on senders and members.
- **[H2]** `Mark` for spaces: pinned, muted, name.
- **[H3]** `ui_state()` and `set_ui_state(json)`, up to 64 KB: open spaces, last tab and account, the three settings. No message text.
- `notify`, `withdraw`, `set_count`, `clear_notifications`: notifications of the desktop and the number on Basecamp's icon, over the session bus, as Basecamp
  0.4.2 has neither for apps. What they say and when is up to `Alerts.qml`: none while the app is in front, none of a muted chat, of a channel only
  mentions, one for each chat, and of a throwaway identity never a name. The text of a message only if the person chose that.
- `kept()` and `set_kept(text)`, up to 1 MB, encrypted: drafts and unsent messages.

## Order of work
**Now**, each step usable by itself:
1. Move the UI to contract 0.2: `CONTRACT = "0.2"` in `logic.js` (it refuses every adapter until then), `kind` for `direct`, `mentions`, `marked_unread`,
   `Joinable`.
2. `logic.js`: title, short address, line 2, badges, message grouping, as pure functions with tests. Use them everywhere. Until [C1] and [C2], treat a name
   that is 40 or more hex digits as an address.
3. The new `ChatRow`, message groups, day lines and send state. This fixes most of what is ugly today.
4. The shell: `LogosListDetail`, `LogosSidePanel`, top bar, foot, `LogosPageBar`, states, first run. Settings page in place of Adapters.
5. Unread: rules above, the "New" line [C4], the jump button, "Mark as unread" and "Mark as read". `_markRead` must also act when only `marked_unread` is set.
6. People: [C1], [C2], [H1], "Name this person", the name in New chat, Details.
7. Ended chats [C3]: one row per person, "Continue in a new chat", Earlier chats.
8. Spaces tab: tree, badges, join, mute [H2], remembered state [H3]. Read `spaces()` with `conversations()`.
9. Search over both tabs and the keyboard table.
10. Threads: first split the window handling out of `Store.qml` into a `Timeline` object used twice, then the summary line, the panel, and the list [C5].
11. Settings apps: the common order, "Connected" state, Matrix read receipts, Logos limits and deleting ended chats.

**Later:**
- Files and voice messages in Matrix and Signal. Avatars, pasting and dropping a picture, link opening.
- "Mark space as read", sending from an ended chat straight into a new one, `@` completion (needs mentions in `Send`), a full emoji picker, search further back
  and in threads (needs a contract method).

## Choices the owner may want to overturn
1. The same person on two protocols stays two rows.
2. Channels show no unread number, only bold text. Muted chats still show `@1` on their row, but never on a tab.
3. The account you send as is always visible only if a protocol has several accounts; else only in the placeholder. PLAN.md says always.
4. No avatars yet.
5. Drafts and unsent messages are on disk, encrypted, rather than lost when the app closes.
6. Thread replies never show in the chat itself.
