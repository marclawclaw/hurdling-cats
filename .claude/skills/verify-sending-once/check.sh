#!/usr/bin/env bash
# Checks model/SendOnce.tla: whether a message can go out twice without a warning.
#
#   ./check.sh              the rule, and what changed in the code since the last sync
#   ./check.sh self-test    whether the check still catches deliberate mistakes
#   ./check.sh drift        only what changed in the code
#
# Exit status: 0 the rule holds, 1 a way to break it, 2 the check itself is broken. Needs Nix, which brings
# the checker. Takes about a minute.
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd)
repo=$(git -C "$here" rev-parse --show-toplevel) || exit 2
# shellcheck source=/dev/null
source "$repo/ci/lib.sh"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
worst=0
# A broken check outweighs a broken rule.
result() { (($1 > worst)) && worst=$1; return 0; }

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
tlc() { # name rule runs presses quits fault [constraint]
  local dir=$work/$1
  mkdir -p "$dir"
  cp "$here/model/SendOnce.tla" "$dir"
  printf '%s\n' "SPECIFICATION Spec" "INVARIANT $2" ${7:+"CONSTRAINT $7"} "CHECK_DEADLOCK FALSE" "CONSTANTS" "MaxRuns = $3" "MaxPresses = $4" \
    "MaxQuits = $5" "Fault = \"$6\"" >"$dir/SendOnce.cfg"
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
      t["PersonSends"] = "You press Send."
      t["AdapterStops"] = "The adapter stops. It forgets which requests it has carried out."
      t["AdapterStarts"] = "The adapter starts again."
      t["AdapterTakes"] = "The adapter takes the message and sends it, or refuses it as meant for another run."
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
      t["UiKeeps"] = "The UI has written the message down, and tries to send it."
      t["UiKeepsSent"] = "The UI writes down that the message is sent."
      t["PersonReopens"] = "The person quits Basecamp and opens it again."
      t["UiHears"] = "The UI hears what became of its attempt."
      t["UiTriesAgain"] = "The UI tries again by itself, or gives up if it knows of a restart."
      t["PersonSendsAgain"] = "The person presses \"Send again\"."
    }
    /^State [0-9]+: </ && !/Initial/ { step = substr($3, 2) }
    step == "HubIsTold" && /news = / { print "   " ++n ". The hub is told that the adapter " (/down/ ? "stopped." : "started."); step = "" }
    step && step != "HubIsTold" { print "   " ++n ". " (step in t ? t[step] : step); step = "" }' "$work/$1/log"
}

holds() { # what it means, then the names of its runs
  local what=$1 name all=0; shift
  for name; do
    outcome "$name"
    case $? in
      0) ((all += $(states "$name"))) ;;
      1) echo "BROKEN: $what:"; way "$name"; result 1; return ;;
      *) result 2; return ;;
    esac
  done
  echo "HOLDS: $what ($all states)."
}

check() {
  tlc restarts NoUnwarnedCopy 3 1 0 none Undecided &
  tlc quits NoUnwarnedCopy 2 1 1 none Undecided &
  tlc known RunIsKnown 2 0 0 none &
  drift; result $?
  echo
  wait
  holds "no message goes out twice without a warning" restarts quits
  holds "the UI always hears of a restart" known
}

self_test() {
  local fault rule
  local faults=("adapter forgets requests" "adapter takes any run" "retry goes to any run" "no warning" "forgets that it quit")
  # Were these out of reach, the rule would hold only because nothing happens.
  local reached=(NeverSent NeverSentAfterRestart NeverWarnedCopy NeverSentAfterQuitting)
  for fault in "${faults[@]}"; do tlc "${fault// /-}" NoUnwarnedCopy 2 1 1 "$fault" Undecided & done
  wait
  for rule in "${reached[@]}"; do tlc "$rule" "$rule" 2 1 1 none & done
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
