---
name: verify-sending-once
description: Check that a chat message can't go out twice without a warning. Use when changing how messages are sent, retried or marked failed (ui/qml/HurdlingCats/Store.qml), how the hub notices that an adapter stopped (hub/rust-lib/core/src/link.rs, hub/rust-lib/src/ipc.rs), or how an adapter handles `Action::Send` and its `request` id.
---

# Verify that a message is sent once

**The rule:** a message goes out twice only if the person pressed "Send again" next to the warning that this may repeat it.
**The harm:** otherwise others get your message twice, and you don't know.

The UI tries again by itself when it gets no answer. That is safe only while the adapter still remembers the message's `request` id, which it forgets when it stops. So the UI has to notice every restart. Tests reach few of the orders in which these things can happen. The model in `model/SendOnce.tla` goes through all of them, within its bounds.

## Does a change touch this?

It does if it changes one of these. The names in the right column are steps in the model.

| Code | What it does | Step |
|---|---|---|
| `Store.qml`: `send`, `keep`, `_attempt` | Writes the message down, then one attempt at a time; up to 3 while nothing answers | `Init`, `UiKeeps`, `UiHears`, `UiKeepsSent` |
| `Store.qml`: the timer for entries in state `waiting` | Tries again, unless it knows of a restart | `UiTriesAgain` |
| `Store.qml`: `mayDuplicate`, `sendAgain`; `MessageList.qml`: `pendingState` | The warning, and "Send again" | `MayDuplicate`, `PersonSendsAgain`, `UiKeeps` |
| `Store.qml`: `_loadKept`; `logic.js`: `toKeep`, `fromKept` | Brings back what wasn't sent when the person quit, always as failed and with the warning | `PersonReopens` |
| `Store.qml`: `coalesce`, `refreshAdapters`, `_setAdapters` | Reads the adapters, and counts the restarts it sees | `UiAsksForList`, `HubAnswersList`, `UiTakesList` |
| `link.rs`: `tell`, `next`, `work`, `read_all`, `failed`, `publish` | How the hub notices a stop and says so | `HubIsTold`, `HubLooks`, `HubReads`, `HubPublishes` |
| `link.rs`: `call`; `ipc.rs`: `ask`, `act`, `subscribe` | Passes a send on, and gives up after 5 seconds | `HubChecksSend`, `HubPassesSendOn`, `HubGivesUp` |
| Adapters: `Action::Send` and `requests` (`outbox` in the Logos one, `answered` in the Freenet one, which remembers requests for good; in the Ratspeak one the node remembers them, by an id made from the request) | Takes a request once per run, under one lock | `AdapterTakes`, `AdapterAnswers`, `AdapterStops` |

Sync commit: `c4f41cc0db8902f3c34cb46d75477199209f9093`

Covered file: `ui/qml/HurdlingCats/Store.qml`
Covered file: `ui/qml/HurdlingCats/MessageList.qml`
Covered file: `ui/qml/HurdlingCats/logic.js`
Covered file: `hub/rust-lib/core/src/kept.rs`
Covered file: `hub/rust-lib/core/src/link.rs`
Covered file: `hub/rust-lib/src/ipc.rs`
Covered file: `protocols/freenet/adapter/rust-lib/core/src/adapter.rs`
Covered file: `protocols/freenet/adapter/rust-lib/core/src/store.rs`
Covered file: `protocols/logos/adapter/rust-lib/core/src/adapter.rs`
Covered file: `protocols/matrix/adapter/rust-lib/core/src/session.rs`
Covered file: `protocols/ratspeak/adapter/rust-lib/core/src/adapter.rs`
Covered file: `protocols/ratspeak/adapter/rust-lib/core/src/node.rs`
Covered file: `protocols/signal/adapter/rust-lib/core/src/session.rs`

A new adapter belongs in this list.

## Run it

```sh
.claude/skills/verify-sending-once/check.sh             # about a minute
.claude/skills/verify-sending-once/check.sh self-test   # after changing the model or the script
```

It needs only Nix. The checker, TLC, comes from the nixpkgs that `ci/lib.sh` pins.

| Exit | Meaning | What to do |
|---|---|---|
| 0 | The rule holds as far as it did, and only the known findings remain | If it also says `CHANGED`, go on with "When the code changed" |
| 1 | A new way to break the rule | "Is it a real bug?" |
| 2 | The check itself failed, or no longer catches mistakes | Repair the model or the script |
| 3 | A known finding is gone | "When a finding is fixed" |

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
- **Every step is possible:** it is a bug, however unlikely the timing. Repeat it on the real code: `ui/tests/tst_store.qml` with `FakeBridge` for the UI (start from `test_a_repeat_does_not_wait_out_a_restart`), and `hub/rust-lib/core/tests/hub.rs` for the hub (`crash()` and `load()` are a restart).

Report it to the user with the steps. Don't change the rule or the model so that it passes.

## Known findings

Both were repeated on the real code at the sync commit. They are not fixed.

1. **The UI can miss a restart for good** (`RestartsAreCounted`). `Link::tell` keeps only the last of "stopped" and "started", and `_setAdapters` counts a restart only if it reads the list while the adapter is stopped. After a quick restart, "Send again" shows no warning.
2. **A message can go out twice by itself** (`NoUnwarnedCopy`). The adapter sends the message, and restarts before it has answered. The UI still takes it for running, and tries again. This can happen even if every restart is counted, because an attempt may be under way before the news arrives.

A fix that holds in a copy of this model, with restarts at any moment: each run of an adapter gets an id of its own, `Send` names the run it is meant for, and the adapter refuses a request meant for another run. Counting better in the hub fixes only the first finding.

### When a finding is fixed

Change the model to what the code now does. In `check.sh`, turn its `known` line into a check that must hold, like the one for `rule`. Remove it from this list, and keep the repeated case as a test in the code.

## What it covers

- One message, up to 3 runs of its adapter, one press of "Send again", and quitting Basecamp and opening it once, in every order: 4,539,501 states.
- What was kept when the person quit, even if it was sent and that wasn't written down in time: it is never sent by itself, and "Send again" has the warning beside it. That the file holds what the hub was last told is in `hub/rust-lib/core/tests/kept.rs`, and the rest in the section "what survives quitting" of `ui/tests/tst_store.qml`.
- There, restarts are calm: the adapter starts only after the UI has seen it stopped, and no attempt is under way. The two findings are what happens without that, with 2 runs.
- `check.sh self-test` breaks the model in five ways (the adapter forgets requests, the retry ignores restarts, the warning is missing, a restart while the message is written down goes unnoticed, a message from before quitting has no warning) and expects the rule to fail each time.

It takes for granted:

- The SDK reports every stop and start, in order.
- The UI waits longer for the hub (15 s) than the hub for the adapter (5 s), so an entry has one attempt under way.
- Quitting Basecamp ends the adapter too.

It leaves out:

- The hub or the UI stopping without the others, and disconnecting an adapter and connecting it again.
- Signing out and in again while the adapter runs. The Matrix and Signal adapters keep `requests` by sign-in, so they forget them then too.
- Whether a message arrives at all, and what an adapter does with it afterwards: its own retries towards the network, and `Action::Retry`.
- Refusals. The UI may say "Not sent" of a message whose first attempt did go out.
