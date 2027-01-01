---
name: verify-sending-once
description: Check that a chat message can't go out twice without a warning. Use when changing how messages are sent, retried or marked failed (ui/qml/HurdlingCats/Store.qml), how the hub notices that an adapter stopped (hub/rust-lib/core/src/link.rs, hub/rust-lib/src/ipc.rs), or how an adapter handles `Action::Send` and its `request` id.
---

# Verify that a message is sent once

**The rule:** a message goes out twice only if the person pressed "Send again" next to the warning that this may repeat it.
**The harm:** otherwise others get your message twice, and you don't know.

The UI tries again by itself when it gets no answer. That is safe only while the adapter still remembers the message's `request` id, which it forgets when it stops. So each start of an adapter is a **run** with an id of its own (`Account::run`), a send names the run it is meant for (`Action::Send::run`), and an adapter refuses what is meant for another (`Action::meant_for`). Nobody has to notice a restart in time for the rule to hold; it is noticed for the warning.

Tests reach few of the orders in which these things can happen. The model in `model/SendOnce.tla` goes through all of them, within its bounds.

## Does a change touch this?

It does if it changes one of these. The names in the right column are steps in the model.

| Code | What it does | Step |
|---|---|---|
| `Store.qml`: `send`, `keep`, `_attempt` | Writes the message down, then one attempt at a time; up to 3 while nothing answers. It is meant for the run there was, or the first there is | `PersonSends`, `Attempt`, `UiKeeps`, `UiHears`, `UiKeepsSent` |
| `Store.qml`: the timer for entries in state `waiting` | Tries again, unless it knows of another run | `UiTriesAgain` |
| `Store.qml`: `mayDuplicate`, `sendAgain`; `MessageList.qml`: `pendingState` | The warning, and "Send again" | `MayDuplicate`, `PersonSendsAgain` |
| `Store.qml`: `_loadKept`; `logic.js`: `toKeep`, `fromKept` | Brings back what wasn't sent when the person quit, always as failed and with the warning | `PersonReopens` |
| `Store.qml`: `coalesce`, `refreshAdapters`, `_setAdapters`, `runOf` | Reads the adapters, and with them their runs | `UiAsksForList`, `HubAnswersList`, `UiTakesList` |
| `link.rs`: `tell`, `next`, `work`, `read_all`, `failed`, `publish` | How the hub notices a stop or another run, and says so | `HubIsTold`, `HubLooks`, `HubReads`, `HubPublishes` |
| `link.rs`: `call`; `ipc.rs`: `ask`, `act`, `subscribe` | Passes a send on, and gives up after 5 seconds | `HubChecksSend`, `HubPassesSendOn`, `HubGivesUp` |
| `contract.rs`: `new_run`, `meant_for`. Adapters: `Account::run`, `Action::Send` and `requests` (`outbox` in the Logos one, `answered` in the Freenet one, which remembers requests for good; in the Ratspeak one the node remembers them, by an id made from the request) | Refuses what is meant for another run, and takes a request once per run, under one lock | `AdapterTakes`, `AdapterAnswers`, `AdapterStops` |

Sync commit: `c4f41cc0db8902f3c34cb46d75477199209f9093`

Covered file: `ui/qml/HurdlingCats/Store.qml`
Covered file: `ui/qml/HurdlingCats/MessageList.qml`
Covered file: `ui/qml/HurdlingCats/logic.js`
Covered file: `hub/rust-lib/core/src/kept.rs`
Covered file: `hub/rust-lib/core/src/link.rs`
Covered file: `hub/rust-lib/src/ipc.rs`
Covered file: `interface/src/contract.rs`
Covered file: `protocols/freenet/adapter/rust-lib/core/src/adapter.rs`
Covered file: `protocols/freenet/adapter/rust-lib/core/src/store.rs`
Covered file: `protocols/logos/adapter/rust-lib/core/src/adapter.rs`
Covered file: `protocols/matrix/adapter/rust-lib/core/src/session.rs`
Covered file: `protocols/ratspeak/adapter/rust-lib/core/src/adapter.rs`
Covered file: `protocols/ratspeak/adapter/rust-lib/core/src/node.rs`
Covered file: `protocols/signal/adapter/rust-lib/core/src/session.rs`

A new adapter belongs in this list. Its run must last exactly as long as what it remembers of requests: in the Matrix and Signal ones both belong to the session, so signing in again is another run. `conformance::send_to_another_run` checks that it refuses.

## Run it

```sh
.claude/skills/verify-sending-once/check.sh             # about a minute
.claude/skills/verify-sending-once/check.sh self-test   # after changing the model or the script
```

It needs only Nix. The checker, TLC, comes from the nixpkgs that `ci/lib.sh` pins.

| Exit | Meaning | What to do |
|---|---|---|
| 0 | The rule holds | If it also says `CHANGED`, go on with "When the code changed" |
| 1 | A way to break the rule | "Is it a real bug?" |
| 2 | The check itself failed, or no longer catches mistakes | Repair the model or the script |

The script prints the shortest way to a broken rule in plain words. For more, read the result with pstack's `/statechart`. It shows each violation as its shortest path, and draws a chart when the check passes.

## When the code changed

**The check reads the model, not the code.** It can't see a mistake in the code until the model says the same as the code.

1. Look at what changed: `git diff <sync commit> -- <file>`. Go by the functions in the table; the files hold much else.
2. If none of the listed functions changed in what they do, the model still fits.
3. Otherwise change the matching steps first, and exactly as the code now is, not as it should be. What the code does in two steps, with something else possible in between, must be two steps in the model. Then run `check.sh` and `check.sh self-test`.
4. Only when you have confirmed that every step in the table describes the code at the new commit, set "Sync commit" to it.

## Is it a real bug?

Walk through the printed steps in the code, one function per step.

- **A step that the code can't take there:** the model is wrong. Correct that step, and say in a comment what in the code rules it out.
- **Every step is possible:** it is a bug, however unlikely the timing. Repeat it on the real code: `ui/tests/tst_store.qml` with `FakeBridge` for the UI (start from `test_a_quick_restart_sends_nothing_twice`), and `hub/rust-lib/core/tests/hub.rs` for the hub (`crash()` and `load()` are a restart). In the app, follow the feature `quick-restart` of `verify-hurdling-cats`.

Report it to the user with the steps. Don't change the rule or the model so that it passes.

## What was found with it

A message could go out twice by itself: the adapter sent it and restarted before it had answered, and the UI tried again with the new one, which had forgotten the request. The hub keeps only the last of "stopped" and "started", so after a quick restart the UI also never learned of it, and "Send again" had no warning. Runs ended both. The fault `adapter takes any run` is how it was before.

## What it covers

- One message, written at any moment, also while its adapter isn't running. Stops and starts of the adapter at any moment, and one press of "Send again", in every order: with up to 3 runs, and with 2 runs and quitting Basecamp and opening it once. 3,633,071 states. All of it at once, with 3 runs, holds too (3,761,316 states), and takes longer than a minute.
- What was kept when the person quit, even if it was sent and that wasn't written down in time: it is never sent by itself, and "Send again" has the warning beside it. That the file holds what the hub was last told is in `hub/rust-lib/core/tests/kept.rs`, and the rest in the section "what survives quitting" of `ui/tests/tst_store.qml`.
- Once all news has arrived, the UI knows the run there is.
- `check.sh self-test` breaks the model in five ways (the adapter forgets requests, it takes what is meant for any run, the UI means each try for whichever run there is, the warning is missing, a message from before quitting has no warning) and expects the rule to fail each time.

It takes for granted:

- The SDK reports every stop and start, in order. The rule doesn't rest on this, only how soon the warning is there.
- No two runs get the same id: `new_run` has 64 bits seeded by the system.
- The UI waits longer for the hub (15 s) than the hub for the adapter (5 s), so an entry has one attempt under way.
- Quitting Basecamp ends the adapter too.

It leaves out:

- The hub or the UI stopping without the others, and disconnecting an adapter and connecting it again.
- Whether a message arrives at all, and what an adapter does with it afterwards: its own retries towards the network, and `Action::Retry`.
- Refusals. The UI may say "Not sent" of a message whose first attempt did go out.
