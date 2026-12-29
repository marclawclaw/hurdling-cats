---
name: verify-read-by-person
description: Check that no message counts as read unless the person read it in the UI. Use when changing unread counts, `read_to`, `MarkRead` or `MarkUnread` in an adapter (protocols/*/adapter/rust-lib/core/src), when the UI marks chats read (Store.qml, Timeline.qml), or when adding an adapter.
---

# Verify that only the person marks messages read

**The rule:** a message counts as read only if the person had it in front of them in an open chat for a second, or pressed "Mark as read" on it.
**The harm:** otherwise a message they never saw stops being shown as new, and they miss it.

This is a set of tests with generated inputs, not a proof and not a model. No verifier runs on QML, or on adapters this size, so the checks run the real code through **every order** of a list of events (messages arrive, the person reads, sends or looks away, the adapter restarts, and so on), up to a length. After each event they compare what the code calls read with what the person did.

## Does a change touch this?

| Code | What it decides |
|---|---|
| `Timeline.qml`: `seen`, `unseen`, `markRead`, `paused`; `Store.qml`: `seen`, `markReadTo`, `markRead`, `_unmark`, `open`, `_attempt` | When the UI says `MarkRead` or takes the unread mark away, and up to which message |
| Discord `world.rs`: `read_to`, `unread`, `unread_of_person`, `counted`, `read_elsewhere`, `has_read`, `slice`, `Action::MarkRead` | |
| Logos `adapter.rs`: `unread`, `window`, `Action::MarkRead` | |
| Signal `chats.rs`: `add`, `read_up_to`, `first_unread`, `summary`, `take`; `session.rs`: `window`, `Action::MarkRead` | |
| Matrix `session.rs`: `still_unread`, `read_to`, `mark_read`, `tell_read` | |

Sync commit: `1affb001275707b2f53c84ad4d1cc6ad166a1e2b`

Covered file: `ui/qml/HurdlingCats/Store.qml`
Covered file: `ui/qml/HurdlingCats/Timeline.qml`
Covered file: `protocols/discord/adapter/rust-lib/core/src/world.rs`
Covered file: `protocols/logos/adapter/rust-lib/core/src/adapter.rs`
Covered file: `protocols/signal/adapter/rust-lib/core/src/chats.rs`
Covered file: `protocols/signal/adapter/rust-lib/core/src/session.rs`
Covered file: `protocols/matrix/adapter/rust-lib/core/src/session.rs`

## Run it

```sh
.claude/skills/verify-read-by-person/check.sh                 # everything, about a minute; several the first time
.claude/skills/verify-read-by-person/check.sh discord ui      # only these; also logos, signal, matrix
.claude/skills/verify-read-by-person/check.sh self-test       # after changing the checks; also takes names
```

It needs Nix, `jq` and Cargo. It runs your files as they are, committed or not, in a copy under `target/verify-read-by-person`, and never changes them. `VERBOSE=1` also prints the orders of events that lead to each known finding. `LENGTH=<n>` tries longer orders, and takes about ten times as long or more for each event added. Logos has been tried up to 5, with nothing new. The UI needs well over ten minutes for 5, and Matrix fails at 3, as the throwaway server can't keep up with 3,000 rooms.

| Exit | Meaning | What to do |
|---|---|---|
| 0 | Nothing new; the known findings remain | If it also says `CHANGED`, go on with "When the code changed" |
| 1 | A new way to break the rule | "Is it a real bug?" |
| 2 | A check itself failed, or no longer catches mistakes | Read the log it names. Often the code no longer compiles, or a test's stand-in changed |
| 3 | A known finding is gone | "When a finding is fixed" |

## When the code changed

The checks run the real code, so a change in how it handles a known event is seen at once. What they can't see is a **new event**: a new thing the network tells, a new action, a new button.

1. Read `git diff <sync commit> -- <file>` for the functions in the table.
2. For each new way in which a read position can move or a message can arrive, add an event to `EVENTS` in `checks/<adapter>.rs`, or to `events` in `checks/tst_ui.qml`, and what it does beside the others. An event that can't happen at that point answers so (`false` or `skipped`).
3. Run `check.sh` and `check.sh self-test`.
4. Only then set "Sync commit" to the new commit.

**A new adapter** needs a `checks/<name>.rs` with events of its own. Start from `signal.rs` if its tests have a stand-in for the network. Then add it to `all`, `run` and `mistakes` in `check.sh`, and to the lists above.

## Is it a real bug?

`check.sh` prints each order of events that breaks the rule and holds no shorter one with the same end, and what the code then says. The last event is when the message became read. Walk through them in the code.

- **The stand-in did something the network never does,** or left out something the session always does: correct `checks/<adapter>.rs`. Two such mistakes were made while writing it: a fetch under way that was never answered, and a forum post whose first message never came.
- **The checks looked too early** (Logos, Signal, Matrix): the result differs from run to run. Correct `settle` or `settled`.
- **Otherwise it is a bug.** Report it to the user with the steps. Don't loosen `judge.rs`, and don't add it to `findings.tsv` to make the check pass unless the user has seen it.

## Known findings

All happen on the real code at the sync commit. None is fixed.

1. **Sending marks everything above as read.** `Store.qml`'s `_attempt` says `MarkRead` up to the message just sent, also when the person has turned "mark read automatically" off. `counted` in `world.rs` does the same for a person's Discord account, and so do the Matrix SDK's counts. Existing test: `test_reading_can_be_left_to_the_person` expects it ("sending reads").
2. **Sending from another device does the same** (Discord as a person, Matrix).
3. **Reading on another device marks it read here** (Discord as a person, Matrix, Signal). This is what these networks mean by it, and was built on purpose.
4. **"Mark as read" also takes what arrives after the click.** `markRead` in `Store.qml` first asks the hub for the newest message, and marks that one.
5. **Opening a chat takes its unread mark away at once,** without waiting for the second. The messages' own counts stay. Existing test: `test_opening_a_chat_marked_unread_takes_the_mark_away` expects it.
6. **Logos compares times.** `adapter.rs` keeps the time of the last message read, so a message that arrives in the same millisecond, or after the computer's clock was set back, is never shown as new.
7. **Discord: a gap counts as read.** After a lost connection or a restart, or in a channel of which Discord only says that something is new, a newer message can be on show before the missed ones are fetched. Reading it also marks those. Seen with a person's account. A bot's fetch is answered at once in this check, so the same gap, which lasts as long as the fetch, isn't seen there.
8. **Reading up to a message that moves.** An unsent message of yours is shown last. If another arrives before `MarkRead` with its key does, Discord and Logos count that one too. In Signal it takes a message that was sent earlier but arrives late, as it is put in between. The time in which this can happen is short.

### When a finding is fixed

Remove its line for that check from `findings.tsv`, or narrow the pattern to what is left, and correct the list above. From then on the check fails if it comes back. For 1 and 5, the existing tests named there have to change too.

If the user decides that one is wanted, keep its line, and say so here.

## What it covers

| Check | Real code | Stand-in | Events | Longest order |
|---|---|---|---|---|
| `ui` | `Store.qml`, `Timeline.qml` | the hub (`FakeBridge`) | 13, with automatic reading on and off | 4 |
| `discord` | `world.rs` | Discord, in `discord.rs` | 16, as a person and as a bot, in a direct chat, a channel, a thread and a forum | 5 |
| `logos` | the adapter | chat_module, from the adapter's tests | 8, and a restart at any point | 4 |
| `signal` | the adapter with its database | Signal's servers, from the adapter's tests | 12, and a restart at any point | 3 |
| `matrix` | the adapter and the Matrix SDK | none: a throwaway Tuwunel server | 10, and a restart at any point | 2 |

It takes for granted:

- What the network does is what the stand-ins do. The Discord one was written from reading, and never compared with Discord.
- `MessageList.qml` tells the timeline rightly which message is the newest on screen. All above that one counts as seen, whether or not the person scrolled past it.

It leaves out:

- The hub. It passes `MarkRead` on as it is, and keeps its own unread marks (`act` and `mark_unread` in `hub/rust-lib/core/src/lib.rs`).
- What counts as read from the start: messages from before the account was added. If the Logos adapter can't read its `state.json`, it starts over, and everything until then counts as read.
- Encrypted rooms and threads in Matrix, groups in Signal, the thread pane in the UI, several chats influencing each other, disappearing messages, and Discord's permissions.
- A new break in an order that also holds a known one with the same last event. It shows once the known one is fixed.
- The opposite: messages that stay unread although they were read.
