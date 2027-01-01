#!/usr/bin/env bash
# Two people chatting, encrypted, each with a Logos daemon that runs the hub and the Matrix adapter, on
# a homeserver on localhost; then a restart, and who is refused. Run it by
# experiments/matrix/homeserver.sh. Needs LOGOSCTL and four .lgx files: HUB and TEST_UI (.#lgx and
# .#test-ui-lgx of hub/), MATRIX and MATRIX_UI (the same of this flake).
#
# The adapter and the hub answer only their apps, so the script calls them through the test ones.
set -euo pipefail
A=hurdling_cats_matrix_module
root=$(mktemp -d)
ctl() { local who=$1; shift; HOME="$root/$who/home" "$LOGOSCTL" --json --config-dir "$root/$who/logos" "$@"; }
stop() { for who in alice bob; do ctl $who daemon stop >/dev/null 2>&1 || true; done; rm -rf "$root"; }
trap stop EXIT
fail() { echo "FAILED: $1" >&2; tail -n 15 "$root"/*/logos/logs/daemon.log | cut -c1-300 >&2; exit 1; }
call() { ctl "$@" | jq -r .result; }

# As the app of the hub, or of the adapter: who, a method, then JSON arguments.
args() { echo "json:$(jq -nc '$ARGS.positional | tojson' --jsonargs -- "$@")"; }
ask() { local who=$1 method=$2; shift 2; call "$who" call hurdling_cats_ui_backend hub "$method" "$(args "$@")"; }
set_up() { local who=$1 method=$2; shift 2; call "$who" call hurdling_cats_matrix_ui_backend adapter "$method" "$(args "$@")"; }
good() { jq -c 'if has("ok") then .ok else error end' <<<"$1" 2>/dev/null || fail "$2: $1"; }
ok() { local reply; reply=$(ask "$@"); good "$reply" "$1 $2"; }
until_true() { # what, jq condition, then a command that answers a reply
  local what=$1 test=$2 reply=; shift 2
  for _ in $(seq 100); do reply=$("$@"); jq -e ".ok | $test" <<<"$reply" >/dev/null 2>&1 && return; sleep 0.25; done
  fail "never $what: ${reply:0:900}"
}
str() { jq -nc --arg s "$1" '$s'; }
place() { jq -nc --arg m $A --arg a "@$1:localhost" --arg c "$2" '{module: $m, account: $a, conversation: $c} | tojson'; }
message() { # who, text
  jq -nc --arg r "$(ok "$1" adapters | jq -r --arg m $A '.[] | select(.module == $m).accounts[0].run')" --arg t "$2" \
    '{type: "send", text: $t, reply_to: null, request: $t, run: $r} | tojson'
}
say() { ok "$1" act "$(place "$1" "$room")" "$(message "$1" "$2")" >/dev/null; }
reads() { until_true "$1 reads '$2'" "any(.messages[]; .body.value.plain? == \"$2\")" ask "$1" window "$(place "$1" "$room")" '""' 50; }

start() { # who
  ctl "$1" daemon start --detach >/dev/null
  for module in hurdling_cats_ui_backend hurdling_cats_matrix_ui_backend; do ctl "$1" module load $module >/dev/null || fail "load $module"; done
}
for who in alice bob; do
  mkdir -p "$root/$who/home"
  ctl $who daemon start --detach >/dev/null
  for lgx in "$HUB" "$TEST_UI" "$MATRIX" "$MATRIX_UI"; do ctl $who install "$lgx" -y >/dev/null; done
  for module in hurdling_cats_ui_backend hurdling_cats_matrix_ui_backend; do ctl $who module load $module >/dev/null || fail "load $module"; done
done

echo "-- log in"
for who in alice bob; do
  good "$(set_up $who discover "$(str "$HOMESERVER")")" discover >/dev/null
  until_true "$who's server found" '.login.step == "ready" and .busy == null' set_up $who settings
  good "$(set_up $who login_password "$(str $who)" '"pw"')" login >/dev/null
  until_true "$who logged in" '.account.open and .busy == null' set_up $who settings
  ok $who connect_adapter "$(str $A)" >/dev/null
  until_true "$who online" 'any(.[].accounts[]; .state.type == "online")' ask $who adapters
done
set_up alice settings | jq -c .ok

echo "-- nobody else may ask"
code() { jq -r '.error.code'; }
refused() { [[ $(call alice call $A "$@" | code) == not_allowed ]] || fail "logosctl may call $1"; }
refused accounts; refused settings; refused verify; refused log_out true; refused create_group 'json:"@alice:localhost"' x
refused conversations 'json:"@alice:localhost"'; refused spaces 'json:"@alice:localhost"'
for method in accounts provider_info; do
  [[ $(set_up alice $method | code) == not_allowed ]] || fail "the settings app may call $method"
done
[[ $(set_up alice window '"@alice:localhost"' '"!x:localhost"' '""' 1 | code) == not_allowed ]] || fail "the settings app may read chats"
[[ $(set_up alice accept_invite '"@alice:localhost"' '"!x:localhost"' | code) == not_allowed ]] || fail "the settings app may join"

echo "-- chat"
room=$(ok alice open_chat "$(str $A)" '"@alice:localhost"' '"@bob:localhost"' | jq -r 'if type == "object" then .conversation else . end')
invited() { until_true "bob $1" "any(.[]; .place.conversation == \"$room\" and .conversation.state.type == \"$1\")" ask bob conversations; }
invited invited
ok bob accept_invite "$(place bob "$room")" >/dev/null
until_true "encrypted" "any(.[]; .place.conversation == \"$room\" and .conversation.state.type == \"joined\" and .conversation.security == \"End-to-end encrypted\")" ask bob conversations
say alice "hello from the marmalade cat"; reads bob "hello from the marmalade cat"
say bob "hello from the tortoiseshell"; reads alice "hello from the tortoiseshell"

echo "-- a group"
group=$(ok alice create_group "$(str $A)" '"@alice:localhost"' '"Marmalades"' | jq -r 'if type == "object" then .conversation else . end')
until_true "alice has the group" "any(.[]; .place.conversation == \"$group\" and .conversation.invites == \"addresses\")" ask alice conversations
ok alice invite "$(place alice "$group")" "$(jq -nc '["@bob:localhost"] | tojson')" >/dev/null
until_true "bob is invited to it" "any(.[]; .place.conversation == \"$group\" and .conversation.state.type == \"invited\")" ask bob conversations

echo "-- a thread, and a space"
key=$(ok alice window "$(place alice "$room")" '""' 50 | jq -r 'first(.messages[] | select(.body.value.plain? | tostring | startswith("hello from the marm"))).key')
thread=$(ok alice act "$(place alice "$room")" "$(jq -nc --arg k "$key" '{type: "thread", key: $k} | tojson')" | jq -r .)
ok alice act "$(place alice "$thread")" "$(message alice "a marmalade aside")" >/dev/null
until_true "bob sees the thread" "any(.messages[]; .thread.conversation == \"$thread\" and .thread.count == 1)" ask bob window "$(place bob "$room")" '""' 50
until_true "bob reads it" 'any(.messages[]; .body.value.plain? == "a marmalade aside")' ask bob window "$(place bob "$thread")" '""' 50
until_true "bob finds it" "map(.thread.conversation) == [\"$thread\"]" ask bob threads "$(place bob "$room")"
# Someone with another client makes a space.
matrix() { curl -sf -X "$1" "$HOMESERVER/_matrix/client/v3/$2" -H "authorization: Bearer ${token:-}" -d "$3"; }
token=$(matrix POST login '{"type":"m.login.password","identifier":{"type":"m.id.user","user":"dave"},"password":"pw"}' | jq -r .access_token)
space=$(matrix POST createRoom '{"name":"Cat club","creation_content":{"type":"m.space"},"invite":["@bob:localhost"]}' | jq -r .room_id)
lobby=$(matrix POST createRoom '{"name":"lobby","preset":"public_chat"}' | jq -r .room_id)
matrix PUT "rooms/${space/!/%21}/state/m.space.child/${lobby/!/%21}" '{"via":["localhost"]}' >/dev/null
until_true "bob is invited to the space" "any(.[]; .place.conversation == \"$space\" and .conversation.state.type == \"invited\")" ask bob conversations
ok bob accept_invite "$(place bob "$space")" >/dev/null
until_true "bob sees what he could join" "any(.[]; .place.conversation == \"$lobby\" and .conversation.state.type == \"joinable\")" ask bob conversations
until_true "bob has the space" "any(.[]; .space.name == \"Cat club\" and .space.sections[0].conversations == [\"$lobby\"])" ask bob spaces
ok bob accept_invite "$(place bob "$lobby")" >/dev/null
until_true "bob is in" "any(.[]; .place.conversation == \"$lobby\" and .conversation.state.type == \"joined\" and .conversation.kind == \"channel\")" ask bob conversations

echo "-- restart"
ctl bob daemon stop >/dev/null
say alice "while the tortoiseshell slept"
start bob
until_true "bob's chat again" "any(.[]; .place.conversation == \"$room\")" ask bob conversations
reads bob "while the tortoiseshell slept"; reads bob "hello from the marmalade cat"
say bob "awake"; reads alice "awake"
ask bob window "$(place bob "$room")" '""' 50 | jq -r '.ok.messages[] | "   \(.sender.address): \(.body.value.plain? // .body.value // .body.type)"'

echo "-- nothing is written down"
grep -rlE --exclude="*.so" "marmalade|tortoiseshell|access_token|\"pw\"" "$root" && fail "text or tokens were written down"
grep -rl "@alice:localhost" "$root/alice" >/dev/null || fail "the search finds nothing at all"

echo "-- log out"
good "$(set_up bob log_out false)" "log out" >/dev/null
until_true "bob logged out" '.account == null and .busy == null and .error == null' set_up bob settings
[[ -z $(find "$root/bob" -path "*$A*" \( -name account.json -o -name session -o -name key \)) ]] || fail "files are left"
echo PASSED
