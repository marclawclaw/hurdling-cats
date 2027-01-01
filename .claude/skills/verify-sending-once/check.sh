#!/usr/bin/env bash
# Checks model/SendOnce.tla: whether a message can go out twice without a warning.
#
#   ./check.sh              the rule, the known findings, and what changed in the code since the last sync
#   ./check.sh self-test    whether the check still catches deliberate mistakes
#   ./check.sh drift        only what changed in the code
#
# Exit status: 0 as expected, 1 a new way to break the rule, 2 the check itself is broken, 3 a known finding
# is gone. Needs Nix, which brings the checker. Takes about 20 seconds.
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd)
repo=$(git -C "$here" rev-parse --show-toplevel) || exit 2
# shellcheck source=/dev/null
source "$repo/ci/lib.sh"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
worst=0
# A broken check outweighs a broken rule, and that outweighs a finding that is gone.
result() {
  local first
  for first in 2 1 3 0; do (($1 == first || worst == first)) && { worst=$first; return; }; done
}

drift() {
  local sync files
  # shellcheck disable=SC2016 # The backquotes are those of the file.
  sync=$(sed -n 's/^Sync commit: `\([0-9a-f]*\)`.*/\1/p' "$here/SKILL.md")
  # shellcheck disable=SC2016
  mapfile -t files < <(sed -n 's/^Covered file: `\(.*\)`.*/\1/p' "$here/SKILL.md")
  if [[ -z $sync || ${#files[@]} == 0 ]] || ! git -C "$repo" cat-file -e "$sync^{commit}" 2>/dev/null; then
    echo "DRIFT UNKNOWN: SKILL.md names no commit or files that this repository has."
    return 2
  fi
  if git -C "$repo" diff --quiet "$sync" -- "${files[@]}"; then
    echo "The covered files are as they were at ${sync:0:7}."
  else
    echo "CHANGED since ${sync:0:7}. The results below hold for the model, not yet for this code:"
    git -C "$repo" diff --stat "$sync" -- "${files[@]}"
    echo "See \"When the code changed\" in SKILL.md."
  fi
}

# Leaves 0 in "status" if the rule holds, 1 if it is broken, and 2 if the checker failed.
tlc() { # name rule runs presses calm fault quits
  local dir=$work/$1
  mkdir -p "$dir"
  cp "$here/model/SendOnce.tla" "$dir"
  printf '%s\n' "SPECIFICATION Spec" "INVARIANT $2" "CHECK_DEADLOCK FALSE" "CONSTANTS" "MaxRuns = $3" "MaxPresses = $4" \
    "CalmRestart = $5" "Fault = \"$6\"" "MaxQuits = $7" >"$dir/SendOnce.cfg"
  # One worker, so that the way shown is always a shortest one.
  (cd "$dir" && JAVA_TOOL_OPTIONS="-Djava.io.tmpdir=$dir" "$checker/bin/tlc" -workers 1 -metadir "$dir/states" SendOnce.tla) >"$dir/log" 2>&1
  case $? in 0) echo 0 ;; 12) echo 1 ;; *) echo 2 ;; esac >"$dir/status"
}
outcome() { # name
  local status
  status=$(cat "$work/$1/status")
  ((status != 2)) || { tail -n 25 "$work/$1/log" >&2; echo "THE CHECK IS BROKEN: $1" >&2; }
  return "$status"
}
states() { sed -n 's/.* \([0-9]*\) distinct states found, 0 states left.*/\1/p' "$work/$1/log"; }

# The way to the broken rule, in words.
way() {
  awk '
    BEGIN {
      t["Initial"] = "You press Send."
      t["AdapterStops"] = "The adapter stops. It forgets which requests it has carried out."
      t["AdapterStarts"] = "The adapter starts again."
      t["AdapterTakes"] = "The adapter takes the message and sends it."
      t["AdapterAnswers"] = "The adapter answers."
      t["HubLooks"] = "The hub looks at the last thing it was told."
      t["HubReads"] = "The hub reads the adapter again."
      t["HubPublishes"] = "The hub updates its list, and tells the UI if the list changed."
      t["HubChecksSend"] = "The hub looks whether it takes the adapter for running."
      t["HubPassesSendOn"] = "The hub passes the message to the adapter."
      t["HubGivesUp"] = "The hub gets no answer and says so."
      t["UiAsksForList"] = "The UI asks for the list of adapters."
      t["HubAnswersList"] = "The hub answers with its list."
      t["UiTakesList"] = "The UI takes in the list."
      t["UiKeeps"] = "The UI has written the message down, and tries to send it, or gives up if it knows of a restart since the press."
      t["UiKeepsSent"] = "The UI writes down that the message is sent."
      t["PersonReopens"] = "The person quits Basecamp and opens it again."
      t["UiHears"] = "The UI hears what became of its attempt."
      t["UiTriesAgain"] = "The UI tries again by itself, or gives up if it knows of a restart."
      t["PersonSendsAgain"] = "The person presses \"Send again\"."
    }
    /^State [0-9]+: </ { step = substr($3, 2) }
    step == "HubIsTold" && /news = / { print "   " ++n ". The hub is told that the adapter " (/down/ ? "stopped." : "started."); step = "" }
    step && step != "HubIsTold" { print "   " ++n ". " (step in t ? t[step] : step); step = "" }' "$work/$1/log"
}

known() { # name text
  outcome "$1"
  case $? in
    1) echo "KNOWN FINDING, still there: $2"; way "$1" ;;
    0) echo "GONE: $2. If the code was fixed, see \"When a finding is fixed\" in SKILL.md."; return 3 ;;
    *) return 2 ;;
  esac
}

check() {
  tlc rule NoUnwarnedCopy 3 1 TRUE none 1 &
  tlc uncounted RestartsAreCounted 2 0 FALSE none 0 &
  tlc copy NoUnwarnedCopy 2 0 FALSE none 0 &
  drift; result $?
  echo
  wait
  outcome rule
  case $? in
    0) echo "HOLDS while restarts are calm: no message goes out twice without a warning ($(states rule) states)." ;;
    1) echo "BROKEN: a message goes out twice without a warning, even if restarts are calm:"; way rule; result 1 ;;
    *) result 2 ;;
  esac
  echo
  known uncounted "the UI can miss a restart for good"
  result $?
  echo
  known copy "a message can go out twice, by itself and without a warning"
  result $?
}

self_test() {
  local fault rule
  local faults=("adapter forgets requests" "retry ignores restarts" "no warning" "restart while writing" "forgets that it quit")
  # Were these out of reach, the rule would hold only because nothing happens.
  local reached=(NeverSent NeverSentAfterRestart NeverWarnedCopy NeverSentAfterQuitting)
  for fault in "${faults[@]}"; do tlc "${fault// /-}" NoUnwarnedCopy 2 1 TRUE "$fault" 1 & done
  wait
  for rule in "${reached[@]}"; do tlc "$rule" "$rule" 2 1 TRUE none 1 & done
  wait
  for fault in "${faults[@]}"; do
    outcome "${fault// /-}"
    case $? in 1) echo "caught: $fault" ;; 0) echo "MISSED: $fault"; result 2 ;; *) result 2 ;; esac
  done
  for rule in "${reached[@]}"; do
    outcome "$rule"
    case $? in 1) echo "reachable: the opposite of $rule" ;; 0) echo "OUT OF REACH: the opposite of $rule"; result 2 ;; *) result 2 ;; esac
  done
}

[[ ${1:-} == drift ]] && { drift; exit; }
checker=$(tool tlaplus) || exit 2
case ${1:-} in
  "") check ;;
  self-test) self_test ;;
  *) sed -n '2,9p' "$0"; exit 2 ;;
esac
exit "$worst"
