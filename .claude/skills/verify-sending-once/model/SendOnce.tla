------------------------------ MODULE SendOnce ------------------------------
(* One message on its way from the chat UI through the hub to a protocol's     *)
(* adapter, while the adapter may stop and start again at any moment.          *)
(*                                                                             *)
(* Store = ui/qml/HurdlingCats/Store.qml      Link = hub/rust-lib/core/src/link.rs *)
(* Ipc   = hub/rust-lib/src/ipc.rs            Send = `Action::Send` in the adapters *)
EXTENDS Naturals, Sequences

CONSTANTS
  MaxRuns,      \* how often the adapter runs, at most
  MaxPresses,   \* how often the person presses "Send again", at most
  CalmRestart,  \* TRUE: it starts again only when the UI has seen it stopped and no send is on its way
  Fault         \* "none", or a deliberate mistake that the check must catch

VARIABLES
  \* The adapter, a process of its own.
  up, run,
  remembers,    \* this run has the message's request id in its `requests`
  copies,       \* how often the adapters took the message to send it
  inbox,        \* attempts that reached this run and wait there
  replying,     \* attempts that it has carried out but not answered yet
  \* The hub's Link: what the SDK has yet to tell, `news.up`, `work`'s `up`, its read, `view.state`.
  signals, news, hubUp, reading, stumbled, view,
  \* The UI's list of adapters.
  dirty, listCall, listed, epoch,
  \* The message in the UI's outbox.
  state, entryEpoch, attempts,
  call, stage,  \* the attempt under way, by number, and how far it is
  presses, warned

adapter == <<up, run, remembers, copies, inbox, replying>>
hub     == <<signals, news, hubUp, reading, stumbled, view>>
list    == <<dirty, listCall, listed, epoch>>
entry   == <<state, entryEpoch, attempts, call, stage, presses, warned>>
vars    == <<adapter, hub, list, entry>>

Init ==
  /\ up = TRUE /\ run = 1 /\ remembers = FALSE /\ copies = 0 /\ inbox = {} /\ replying = {}
  /\ signals = <<>> /\ news = "none" /\ hubUp = TRUE /\ reading = "no" /\ stumbled = FALSE /\ view = "running"
  /\ dirty = FALSE /\ listCall = "none" /\ listed = "running" /\ epoch = 0
  /\ state = "sending" /\ entryEpoch = 0 /\ attempts = 1 /\ call = 1 /\ stage = "asked"
  /\ presses = 0 /\ warned = FALSE

InFlight == stage \in {"asked", "checked", "called"}

(* --- the adapter's process --- *)

\* `requests` lives in memory only, in every adapter.
AdapterStops ==
  /\ up
  /\ up' = FALSE /\ remembers' = FALSE /\ inbox' = {} /\ replying' = {}
  /\ signals' = Append(signals, "down") /\ stumbled' = TRUE
  /\ UNCHANGED <<run, copies, news, hubUp, reading, view, list, entry>>

AdapterStarts ==
  /\ ~up /\ run < MaxRuns
  /\ CalmRestart => epoch = run /\ ~InFlight
  /\ up' = TRUE /\ run' = run + 1 /\ signals' = Append(signals, "up")
  /\ UNCHANGED <<remembers, copies, inbox, replying, news, hubUp, reading, stumbled, view, list, entry>>

\* Send: looks the request up and takes the message, under one lock.
AdapterTakes == \E c \in inbox:
  /\ up
  /\ inbox' = inbox \ {c} /\ replying' = replying \cup {c}
  /\ copies' = IF remembers /\ Fault # "adapter forgets requests" THEN copies ELSE copies + 1
  /\ remembers' = TRUE
  /\ UNCHANGED <<up, run, hub, list, entry>>

\* An answer to an attempt that was given up goes nowhere.
AdapterAnswers == \E c \in replying:
  /\ up
  /\ replying' = replying \ {c}
  /\ stage' = IF c = call /\ stage = "called" THEN "ok" ELSE stage
  /\ UNCHANGED <<up, run, remembers, copies, inbox, hub, list, state, entryEpoch, attempts, call, presses, warned>>

(* --- the hub --- *)

\* Link::tell: `Down` and `Up` overwrite each other until `work` looks.
HubIsTold ==
  /\ signals # <<>>
  /\ news' = Head(signals) /\ signals' = Tail(signals)
  /\ UNCHANGED <<hubUp, reading, stumbled, view, adapter, list, entry>>

\* Link::next in Link::work: on news, or by itself every so often while the adapter is up.
HubLooks ==
  /\ reading = "no" /\ (news # "none" \/ hubUp)
  /\ hubUp' = IF news = "none" THEN hubUp ELSE news = "up"
  /\ news' = "none" /\ stumbled' = ~up
  /\ reading' = IF hubUp' THEN "reads" ELSE "not_running"
  /\ UNCHANGED <<signals, view, adapter, list, entry>>

\* Link::read_all: several calls. It finds the adapter stopped only if one of them fails.
HubReads ==
  /\ reading = "reads"
  /\ \/ up /\ reading' = "running"
     \/ (~up \/ stumbled) /\ reading' = "not_running"
  /\ UNCHANGED <<signals, news, hubUp, stumbled, view, adapter, list, entry>>

\* Link::publish: says `AdaptersChanged` only if the view is another one than before.
HubPublishes ==
  /\ reading \in {"running", "not_running"}
  /\ view' = reading /\ reading' = "no"
  /\ dirty' = (dirty \/ view # reading)
  /\ UNCHANGED <<signals, news, hubUp, stumbled, listCall, listed, epoch, adapter, entry>>

\* Link::call: the look at the state, and then the call, which are not one step.
HubChecksSend ==
  /\ stage = "asked"
  /\ stage' = IF view = "running" THEN "checked" ELSE "unavailable"
  /\ UNCHANGED <<adapter, hub, list, state, entryEpoch, attempts, call, presses, warned>>

HubPassesSendOn ==
  /\ stage = "checked"
  /\ stage' = "called"
  /\ inbox' = IF up THEN inbox \cup {call} ELSE inbox
  /\ UNCHANGED <<up, run, remembers, copies, replying, hub, list, state, entryEpoch, attempts, call, presses, warned>>

\* Ipc::ask: after 5 seconds, or when the adapter can't be reached. The attempt may still be carried out.
HubGivesUp ==
  /\ stage = "called"
  /\ stage' = "unavailable"
  /\ UNCHANGED <<adapter, hub, list, state, entryEpoch, attempts, call, presses, warned>>

(* --- the UI --- *)

\* Store.refreshAdapters through `coalesce`: one read at a time, and one more if asked meanwhile.
UiAsksForList ==
  /\ dirty /\ listCall = "none"
  /\ dirty' = FALSE /\ listCall' = "asked"
  /\ UNCHANGED <<listed, epoch, adapter, hub, entry>>

HubAnswersList ==
  /\ listCall = "asked"
  /\ listCall' = view
  /\ UNCHANGED <<dirty, listed, epoch, adapter, hub, entry>>

\* Store._setAdapters: a restart counts if the list shows the adapter stopped.
UiTakesList ==
  /\ listCall \in {"running", "not_running"}
  /\ epoch' = IF listed = "running" /\ listCall # "running" THEN epoch + 1 ELSE epoch
  /\ listed' = listCall /\ listCall' = "none"
  /\ UNCHANGED <<dirty, adapter, hub, entry>>

MayDuplicate == epoch # entryEpoch   \* Store.mayDuplicate

\* The answer in Store._attempt.
UiHears ==
  /\ state = "sending" /\ stage \in {"ok", "unavailable"}
  /\ state' = IF stage = "ok" THEN "sent"
              ELSE IF ~MayDuplicate /\ listed = "running" /\ attempts < 3 THEN "waiting" ELSE "failed"
  /\ stage' = "none"
  /\ UNCHANGED <<adapter, hub, list, entryEpoch, attempts, call, presses, warned>>

\* The timer for what waits, near the end of Store.
UiTriesAgain ==
  /\ state = "waiting"
  /\ IF MayDuplicate /\ Fault # "retry ignores restarts"
     THEN state' = "failed" /\ UNCHANGED <<attempts, call, stage>>
     ELSE state' = "sending" /\ attempts' = attempts + 1 /\ call' = call + 1 /\ stage' = "asked"
  /\ UNCHANGED <<adapter, hub, list, entryEpoch, presses, warned>>

\* Store.sendAgain. MessageList.qml warns next to the button if Store.mayDuplicate says so.
PersonSendsAgain ==
  /\ state = "failed" /\ presses < MaxPresses
  /\ presses' = presses + 1
  /\ warned' = (warned \/ (MayDuplicate /\ Fault # "no warning"))
  /\ entryEpoch' = epoch
  /\ state' = "sending" /\ attempts' = 1 /\ call' = call + 1 /\ stage' = "asked"
  /\ UNCHANGED <<adapter, hub, list>>

Next ==
  \/ AdapterStops \/ AdapterStarts \/ AdapterTakes \/ AdapterAnswers
  \/ HubIsTold \/ HubLooks \/ HubReads \/ HubPublishes
  \/ HubChecksSend \/ HubPassesSendOn \/ HubGivesUp
  \/ UiAsksForList \/ HubAnswersList \/ UiTakesList
  \/ UiHears \/ UiTriesAgain \/ PersonSendsAgain

Spec == Init /\ [][Next]_vars

(* A message goes out twice only if the person pressed "Send again" next to the warning that it may. *)
NoUnwarnedCopy == copies > 1 => warned

(* What the warning rests on: once all news has arrived, the UI has counted every time the adapter stopped. *)
AllHeard == signals = <<>> /\ news = "none" /\ reading = "no" /\ ~dirty /\ listCall = "none"
RestartsAreCounted == AllHeard => epoch = (IF up THEN run - 1 ELSE run)

(* The other way around, so that a model in which nothing happens doesn't pass for a proof: each of these *)
(* must be found reachable. *)
NeverSent == state # "sent"
NeverSentAfterRestart == ~(state = "sent" /\ run > 1 /\ copies = 1)
NeverWarnedCopy == ~(copies > 1 /\ warned)
=============================================================================
