------------------------------ MODULE SendOnce ------------------------------
(* One message on its way from the chat UI through the hub to a protocol's     *)
(* adapter, while the adapter may stop and start again at any moment, and the  *)
(* person may quit Basecamp and open it again.                                 *)
(*                                                                             *)
(* Store = ui/qml/HurdlingCats/Store.qml      Link = hub/rust-lib/core/src/link.rs *)
(* Ipc   = hub/rust-lib/src/ipc.rs            Send = `Action::Send` in the adapters *)
EXTENDS Naturals, Sequences

CONSTANTS
  MaxRuns,      \* how often the adapter runs, at most
  MaxPresses,   \* how often the person presses "Send again", at most
  MaxQuits,     \* how often the person quits Basecamp, and with it the UI, the hub and the adapter, at most
  Fault         \* "none", or a deliberate mistake that the check must catch

VARIABLES
  \* The adapter, a process of its own.
  up, run,      \* `run` is also the id that it gives in `Account::run`, which is new with every start
  remembers,    \* this run has the message's request id in its `requests`
  copies,       \* how often the adapters took the message to send it
  inbox,        \* attempts that reached this run and wait there, each with the run that it is meant for
  replying,     \* its answer to the attempt under way, not given yet, or "none"
  \* The hub's Link: what the SDK has yet to tell, `news.up`, `work`'s `up`, its read, and `view`: the run it lists, or 0.
  signals, news, hubUp, reading, stumbled, view,
  \* The UI's list of adapters.
  dirty, listCall, listed,
  \* The message in the UI's outbox. `entryRun` is the run it is meant for, or 0 as long as the UI knew of none.
  state, entryRun, attempts,
  stage,        \* how far the attempt under way is
  presses, warned,
  kept,         \* the message is in the file of what isn't sent, as the hub's kept.rs last wrote it
  quits

app     == <<kept, quits>>
adapter == <<up, run, remembers, copies, inbox, replying>>
hub     == <<signals, news, hubUp, reading, stumbled, view>>
list    == <<dirty, listCall, listed>>
entry   == <<state, entryRun, attempts, stage, presses, warned, app>>
vars    == <<adapter, hub, list, entry>>

\* Beside the number of a run, and 0 for not running.
None == 97
Reads == 98
Before == 99   \* The null of Store._loadKept, which is no run's id.
Runs == 1..MaxRuns

Init ==
  /\ up = TRUE /\ run = 1 /\ remembers = FALSE /\ copies = 0 /\ inbox = {} /\ replying = "none"
  /\ signals = <<>> /\ news = "none" /\ hubUp = TRUE /\ reading = None /\ stumbled = FALSE /\ view = 1
  /\ dirty = FALSE /\ listCall = None /\ listed = 1
  /\ state = "unwritten" /\ entryRun = 0 /\ attempts = 0 /\ stage = "none"
  /\ presses = 0 /\ warned = FALSE /\ kept = FALSE /\ quits = 0

(* --- the adapter's process --- *)

\* `requests` lives in memory only, in every adapter.
AdapterStops ==
  /\ up
  /\ up' = FALSE /\ remembers' = FALSE /\ inbox' = {} /\ replying' = "none"
  /\ signals' = Append(signals, "down") /\ stumbled' = TRUE
  /\ UNCHANGED <<run, copies, news, hubUp, reading, view, list, entry>>

AdapterStarts ==
  /\ ~up /\ run < MaxRuns
  /\ up' = TRUE /\ run' = run + 1 /\ signals' = Append(signals, "up")
  /\ UNCHANGED <<remembers, copies, inbox, replying, news, hubUp, reading, stumbled, view, list, entry>>

\* Send: refuses what is meant for another run, then looks the request up and takes the message, under one lock. Its answer
\* to an attempt that was given up goes nowhere.
AdapterTakes == \E a \in inbox:
  /\ up
  /\ inbox' = inbox \ {a}
  /\ LET mine == a.run = run \/ Fault = "adapter takes any run" IN
     /\ replying' = IF a.waited THEN (IF mine THEN "ok" ELSE "unavailable") ELSE replying
     /\ copies' = IF mine /\ (~remembers \/ Fault = "adapter forgets requests") THEN copies + 1 ELSE copies
     /\ remembers' = (remembers \/ mine)
  /\ UNCHANGED <<up, run, hub, list, entry>>

AdapterAnswers ==
  /\ up /\ replying # "none"
  /\ stage' = replying /\ replying' = "none"
  /\ UNCHANGED <<up, run, remembers, copies, inbox, hub, list, state, entryRun, attempts, presses, warned, app>>

(* --- the hub --- *)

\* Link::tell: `Down` and `Up` overwrite each other until `work` looks.
HubIsTold ==
  /\ signals # <<>>
  /\ news' = Head(signals) /\ signals' = Tail(signals)
  /\ UNCHANGED <<hubUp, reading, stumbled, view, adapter, list, entry>>

\* Link::next in Link::work: on news, or by itself every so often while the adapter is up.
HubLooks ==
  /\ reading = None /\ (news # "none" \/ hubUp)
  /\ hubUp' = IF news = "none" THEN hubUp ELSE news = "up"
  /\ news' = "none" /\ stumbled' = ~up
  /\ reading' = IF hubUp' THEN Reads ELSE 0
  /\ UNCHANGED <<signals, view, adapter, list, entry>>

\* Link::read_all: several calls, of which `accounts` tells the run. It finds the adapter stopped only if one of them fails.
HubReads ==
  /\ reading = Reads
  /\ \/ up /\ reading' = run
     \/ (~up \/ stumbled) /\ reading' = 0
  /\ UNCHANGED <<signals, news, hubUp, stumbled, view, adapter, list, entry>>

\* Link::publish: says `AdaptersChanged` only if the view is another one than before.
HubPublishes ==
  /\ reading \in Runs \cup {0}
  /\ view' = reading /\ reading' = None
  /\ dirty' = (dirty \/ view # reading)
  /\ UNCHANGED <<signals, news, hubUp, stumbled, listCall, listed, adapter, entry>>

\* Link::call: the look at the state, and then the call, which are not one step.
HubChecksSend ==
  /\ stage = "asked"
  /\ stage' = IF view # 0 THEN "checked" ELSE "unavailable"
  /\ UNCHANGED <<adapter, hub, list, state, entryRun, attempts, presses, warned, app>>

HubPassesSendOn ==
  /\ stage = "checked"
  /\ stage' = "called"
  /\ inbox' = IF up THEN inbox \cup {[run |-> entryRun, waited |-> TRUE]} ELSE inbox
  /\ UNCHANGED <<up, run, remembers, copies, replying, hub, list, state, entryRun, attempts, presses, warned, app>>

\* Ipc::ask: after 5 seconds, or when the adapter can't be reached. The attempt may still be carried out.
HubGivesUp ==
  /\ stage = "called"
  /\ stage' = "unavailable"
  /\ inbox' = {[a EXCEPT !.waited = FALSE]: a \in inbox} /\ replying' = "none"
  /\ UNCHANGED <<up, run, remembers, copies, hub, list, state, entryRun, attempts, presses, warned, app>>

(* --- the UI --- *)

\* Store.runOf: what Store.send and Store.sendAgain write down. 0 if the UI knows of no run.
\* Store.send, at any moment, also while the adapter isn't running.
PersonSends ==
  /\ state = "unwritten"
  /\ state' = "sending" /\ entryRun' = listed /\ stage' = "keeping"
  /\ UNCHANGED <<adapter, hub, list, attempts, presses, warned, app>>

\* Store._attempt. A message that was never meant for a run goes to the one there is now.
Attempt ==
  /\ attempts' = attempts + 1 /\ stage' = "asked"
  /\ entryRun' = IF entryRun = 0 \/ Fault = "retry goes to any run" THEN listed ELSE entryRun

\* Store.keep, before the first attempt and after "Send again": the message is written down, or that fails. Then it
\* is tried.
UiKeeps ==
  /\ stage = "keeping"
  /\ kept' \in {kept, TRUE}
  /\ Attempt
  /\ UNCHANGED <<adapter, hub, list, state, presses, warned, quits>>

\* Store.keep, once it is sent.
UiKeepsSent ==
  /\ state = "sent" /\ kept
  /\ kept' = FALSE
  /\ UNCHANGED <<adapter, hub, list, state, entryRun, attempts, stage, presses, warned, quits>>

\* Store.refreshAdapters through `coalesce`: one read at a time, and one more if asked meanwhile.
UiAsksForList ==
  /\ dirty /\ listCall = None
  /\ dirty' = FALSE /\ listCall' = Reads
  /\ UNCHANGED <<listed, adapter, hub, entry>>

HubAnswersList ==
  /\ listCall = Reads
  /\ listCall' = view
  /\ UNCHANGED <<dirty, listed, adapter, hub, entry>>

\* Store._setAdapters.
UiTakesList ==
  /\ listCall \in Runs \cup {0}
  /\ listed' = listCall /\ listCall' = None
  /\ UNCHANGED <<dirty, adapter, hub, entry>>

MayDuplicate == entryRun # 0 /\ entryRun # listed   \* Store.mayDuplicate

\* The answer in Store._attempt.
UiHears ==
  /\ state = "sending" /\ stage \in {"ok", "unavailable"}
  /\ state' = IF stage = "ok" THEN "sent"
              ELSE IF ~MayDuplicate /\ listed # 0 /\ attempts < 3 THEN "waiting" ELSE "failed"
  /\ stage' = "none" /\ attempts' = IF state' = "waiting" THEN attempts ELSE 0
  /\ UNCHANGED <<adapter, hub, list, entryRun, presses, warned, app>>

\* The timer for what waits, near the end of Store.
UiTriesAgain ==
  /\ state = "waiting"
  /\ IF MayDuplicate /\ Fault # "retry goes to any run"
     THEN state' = "failed" /\ attempts' = 0 /\ UNCHANGED <<entryRun, stage>>
     ELSE state' = "sending" /\ Attempt
  /\ UNCHANGED <<adapter, hub, list, presses, warned, app>>

\* Store.sendAgain. MessageList.qml warns next to the button if Store.mayDuplicate says so.
PersonSendsAgain ==
  /\ state = "failed" /\ presses < MaxPresses
  /\ presses' = presses + 1
  /\ warned' = (warned \/ (MayDuplicate /\ Fault # "no warning"))
  /\ entryRun' = IF listed # 0 THEN listed ELSE entryRun
  /\ state' = "sending" /\ attempts' = 0 /\ stage' = "keeping"
  /\ UNCHANGED <<adapter, hub, list, app>>

(* --- the person quits Basecamp, and opens it again --- *)

\* All three end. What the file has comes back as failed, even if it was sent and that wasn't written down yet. What it
\* doesn't have is gone. The adapter starts again as after any stop.
PersonReopens ==
  /\ quits < MaxQuits
  /\ quits' = quits + 1
  /\ up' = FALSE /\ remembers' = FALSE /\ inbox' = {} /\ replying' = "none"
  /\ signals' = <<>> /\ news' = "none" /\ hubUp' = FALSE /\ reading' = None /\ stumbled' = FALSE /\ view' = 0
  /\ dirty' = FALSE /\ listCall' = None /\ listed' = 0
  /\ state' = IF state = "unwritten" THEN state ELSE IF kept THEN "failed" ELSE "gone"
  /\ entryRun' = IF state = "unwritten" \/ Fault = "forgets that it quit" THEN 0 ELSE Before
  /\ stage' = "none" /\ attempts' = 0
  /\ UNCHANGED <<run, copies, presses, warned, kept>>

Next ==
  \/ AdapterStops \/ AdapterStarts \/ AdapterTakes \/ AdapterAnswers
  \/ HubIsTold \/ HubLooks \/ HubReads \/ HubPublishes
  \/ HubChecksSend \/ HubPassesSendOn \/ HubGivesUp
  \/ UiAsksForList \/ HubAnswersList \/ UiTakesList
  \/ PersonSends \/ UiKeeps \/ UiKeepsSent \/ UiHears \/ UiTriesAgain \/ PersonSendsAgain \/ PersonReopens

Spec == Init /\ [][Next]_vars

(* A message goes out twice only if the person pressed "Send again" next to the warning that it may. *)
NoUnwarnedCopy == copies > 1 => warned

(* Nothing after these can break that rule, so the checker needn't go on from there: the warning was seen, or the *)
(* message is gone, or it is sent, nobody will offer it again, and no attempt is left. *)
Undecided == ~warned /\ state # "gone" /\ ~(state = "sent" /\ ~kept /\ inbox = {})

(* What the warning rests on: once all news has arrived, the UI knows the run that there is. *)
AllHeard == signals = <<>> /\ news = "none" /\ reading = None /\ ~dirty /\ listCall = None
RunIsKnown == AllHeard => listed = (IF up THEN run ELSE 0)

(* The other way around, so that a model in which nothing happens doesn't pass for a proof: each of these *)
(* must be found reachable. *)
NeverSent == state # "sent"
NeverSentAfterRestart == ~(state = "sent" /\ run > 1 /\ copies = 1)
NeverWarnedCopy == ~(copies > 1 /\ warned)
NeverSentAfterQuitting == ~(state = "sent" /\ quits > 0 /\ copies = 1)
=============================================================================
