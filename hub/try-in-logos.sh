#!/usr/bin/env bash
# The hub with two mock adapters in one Logos daemon: connecting, merging, sending, events, and one
# adapter hanging, crashing and coming back. Needs LOGOSCTL and four .lgx files: HUB (.#lgx),
# TEST_UI (.#test-ui-lgx), and MOCK and MOCK2 (#lgx and #lgx2 of protocols/mock/adapter).
#
# The hub refuses logosctl, so the script calls it through TEST_UI. See test-ui/rust-lib/src/lib.rs.
set -euo pipefail
A=hurdling_cats_mock_module B=hurdling_cats_mock2_module
root=$(mktemp -d); mkdir "$root/home"
ctl() { HOME="$root/home" "$LOGOSCTL" --json --config-dir "$root/logos" "$@"; }
stop() { ctl daemon stop >/dev/null 2>&1 || true; rm -rf "$root"; }
trap stop EXIT
fail() { echo "FAILED: $1" >&2; tail -n 25 "$root/logos/logs/daemon.log" | cut -c1-300 >&2; exit 1; }
call() { ctl call "$@" | jq -r .result; }

# Calls the hub as its UI: a method, then JSON arguments.
ask() { local method=$1; shift; call hurdling_cats_ui_backend hub "$method" "json:$(jq -nc '$ARGS.positional | tojson' --jsonargs -- "$@")"; }
ok() { local reply; reply=$(ask "$@"); jq -c 'if has("ok") then .ok else error end' <<<"$reply" 2>/dev/null || fail "$1: $reply"; }
# The same, in under a second.
quick() {
  local start=$EPOCHREALTIME ms; ok "$@"
  ms=$(( (${EPOCHREALTIME/./} - ${start/./}) / 1000 )); echo "   $1 took $ms ms" >&2
  ((ms < 1000)) || fail "$1 took $ms ms"
}
until_true() { # what, jq condition, hub method and arguments
  local what=$1 test=$2 reply=; shift 2
  for _ in $(seq 60); do reply=$(ask "$@"); jq -e ".ok | $test" <<<"$reply" >/dev/null && return; sleep 0.25; done
  fail "never $what: ${reply:0:600}"
}
str() { jq -nc --arg s "$1" '$s'; }
# As JSON in a string, which is how the hub takes places and actions.
place() { jq -nc --arg m "$1" --arg c "${2:-direct}" '{module: $m, account: "main", conversation: $c} | tojson'; }
message() { # module, text
  jq -nc --arg r "$(ok adapters | jq -r --arg m "$1" '.[] | select(.module == $m).accounts[0].run')" --arg t "$2" \
    '{type: "send", text: $t, reply_to: null, request: $t, run: $r} | tojson'
}
round_trip() { # module, text
  local key; key=$(quick act "$(place "$1")" "$(message "$1" "$2")")
  quick window "$(place "$1")" '""' 1 | jq -e --argjson k "$key" --arg t "$2" \
    '.messages[0] | .key == $k and .body.value.plain == $t' >/dev/null || fail "$2 is not in $1's window"
}
heard() { # an event's text, among those since `forget`
  for _ in $(seq 40); do call hurdling_cats_ui_backend heard >>"$root/heard"; grep -qF "$1" "$root/heard" && return; sleep 0.25; done
  fail "no event $1, only: $(cat "$root/heard")"
}
forget() { call hurdling_cats_ui_backend heard >/dev/null; : >"$root/heard"; }

ctl daemon start --detach >/dev/null
for lgx in "$HUB" "$TEST_UI" "$MOCK" "$MOCK2"; do ctl install "$lgx" -y >/dev/null; done
for module in hurdling_cats_ui_backend $A $B; do ctl module load $module >/dev/null || fail "load $module"; done

echo "-- nobody but the UI may ask"
for method in adapters conversations; do
  [[ $(call hurdling_cats_module $method | jq -r .error.code) == not_allowed ]] || fail "logosctl may call $method"
done
[[ $(call hurdling_cats_module connect_adapter $A | jq -r .error.code) == not_allowed ]] || fail "logosctl may connect"
[[ $(ok adapters) == '[]' ]] || fail "connected without being asked"

echo "-- connect both"
for module in $A $B; do
  ok inspect_adapter "$(str $module)" | jq -c .
  ok connect_adapter "$(str $module)" >/dev/null
done
until_true "both listed" 'map(.place.module) | unique | length == 2' conversations
ok conversations | jq -r '.[] | "\(.protocol)\t\(.conversation.name)\t\(.conversation.preview)"'
sleep 1; forget

echo "-- send through each and read it back"
round_trip $A "sent to one"
heard "$A"
round_trip $B "sent to two"
heard "$B"

echo "-- an adapter's news arrives"
forget
call $B receive main direct 'json:"@alice:mock"' "news from alice" >/dev/null
heard "$B"; heard conversations_changed
grep -q "news from" "$root/heard" && fail "an event carries text"
until_true "listed" 'any(.conversation.preview == "news from alice")' conversations

echo "-- spaces, a thread, and marking unread"
quick spaces | jq -e 'length == 2 and .[0].space.sections[1].conversations == ["kittens", "lobby"]' >/dev/null || fail "spaces: $(ok spaces)"
thread=$(ok window "$(place $A general)" '""' 9 | jq -r '.messages[0].thread.conversation')
ok act "$(place $A "$thread")" "$(message $A "sent to a thread")" >/dev/null
ok window "$(place $A general)" '""' 9 | jq -e '.messages[0].thread.count == 3 and all(.messages[]; .body.value.plain != "sent to a thread")' >/dev/null \
  || fail "the thread's reply is not where it belongs"
# The first mock has this mark, and the hub keeps it for the second.
for module in $A $B; do
  ok act "$(place $module group)" "$(jq -nc '{type: "mark_unread", on: true} | tojson')" >/dev/null
  until_true "marked unread" "any(.place.module == \"$module\" and .place.conversation == \"group\" and .conversation.marked_unread)" conversations
done

echo "-- a group is run, and left"
ok manage "$(place $A group)" "$(jq -nc '{type: "set_role", address: "@bob:mock", role: "admin"} | tojson')" >/dev/null
ok members "$(place $A group)" | jq -e 'map(select(.role == "admin")) | length == 2' >/dev/null || fail "roles: $(ok members "$(place $A group)")"
ok leave "$(place $A group)" >/dev/null
until_true "ended" "any(.place.module == \"$A\" and .place.conversation == \"group\" and .conversation.state.type == \"ended\")" conversations

echo "-- one hangs"
call $A delay 3000 >/dev/null
ask window "$(place $A)" '""' 1 >"$root/slow" & slow=$!
sleep 0.3
quick conversations >/dev/null
round_trip $B "sent past a hanging one"
kill -0 $slow 2>/dev/null || fail "the hanging one did not hang"
wait $slow
jq -e .ok "$root/slow" >/dev/null || fail "slow but good: $(cat "$root/slow")"
call $A delay 0 >/dev/null

echo "-- one crashes"
forget
before=$(message $A "sent before the crash")
ok act "$(place $A)" "$before" >/dev/null
# In the background, because no answer comes.
ctl --timeout 1000 call $A crash >/dev/null 2>&1 &
sleep 0.3
round_trip $B "sent past a crashed one"
quick conversations >/dev/null
until_true "seen as stopped" "any(.module == \"$A\" and .state == \"not_running\" and .info.protocol == \"Mock\")" adapters
until_true "without its chats" "(map(.place.module) | unique) == [\"$B\"]" conversations
heard adapters_changed
[[ $(ask window "$(place $A)" '""' 1 | jq -r .error.code) == unavailable ]] || fail "a stopped adapter answers"

echo "-- and comes back"
ctl module load $A >/dev/null || ctl module reload $A >/dev/null || fail "load again"
until_true "running again" "all(.state == \"running\")" adapters
until_true "its chats again" 'map(.place.module) | unique | length == 2' conversations
[[ $(ask act "$(place $A)" "$before" | jq -r .error.code) == unavailable ]] || fail "what was meant for the run before is taken"
round_trip $A "sent after coming back"
sleep 1; forget
call $A receive main direct 'json:"@alice:mock"' "still here" >/dev/null
heard "$A"

echo "-- the hub restarts, and one is disconnected"
ctl module reload hurdling_cats_module >/dev/null || fail "reload the hub"
until_true "both back by themselves" 'map(.place.module) | unique | length == 2' conversations
until_true "still marked unread" "any(.place.module == \"$B\" and .conversation.marked_unread)" conversations
ok disconnect_adapter "$(str $A)" >/dev/null
until_true "only one left" "(map(.place.module) | unique) == [\"$B\"]" conversations

saved=$(find "$root/logos" -name hub.json)
[[ -n $saved ]] || fail "nothing saved"
grep -rlE "sent (to|past|after)|news from alice|Cat herders" "$(dirname "$saved")" "$root/logos/logs" && fail "text was written down"
echo PASSED
