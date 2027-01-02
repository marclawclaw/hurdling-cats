#!/usr/bin/env bash
# The packages in a Logos daemon: they load, answer only their apps, and have a Ratspeak node run once the person has a name,
# which then chats with another. It gives itself a network with loopback only, so it can't reach anybody. Needs LOGOSCTL,
# five .lgx files, RATSPEAK, RATSPEAK_UI and NODE (.#lgx, .#test-ui-lgx and .#ratspeak_node_module-lgx), HUB and HUB_UI
# (#lgx and #test-ui-lgx of hub), and the programs HC_RATSPEAKD and HC_RATSPEAKCTL (.#ratspeak).
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
if [[ -z ${ISOLATED:-} ]]; then
  ISOLATED=1 DBUS_SESSION_BUS_ADDRESS=unix:path=/nonexistent exec "$here/../../../experiments/freenet/offline.sh" "$here/${0##*/}"
fi
[[ $(wc -l < /proc/net/route) -le 1 ]] || { echo "there is a network here" >&2; exit 1; }
A=hurdling_cats_ratspeak_module
PORT=7611
root=$(mktemp -d)
pia=
ctl() { HOME="$root/home" "$LOGOSCTL" --json --config-dir "$root/logos" "$@"; }
trap 'ctl daemon stop >/dev/null 2>&1 || true; [[ -z $pia ]] || { kill "$pia"; wait "$pia"; } || true; rm -rf "$root"' EXIT
fail() { echo "FAILED: $1" >&2; tail -n 15 "$root"/logos/logs/daemon.log "$root/pia/out.log" | cut -c1-300 >&2; exit 1; }
arguments() { jq -nc '$ARGS.positional | tojson' --jsonargs -- "$@"; }
str() { jq -nc --arg s "$1" '$s'; }
set_up() { local method=$1; shift; ctl call hurdling_cats_ratspeak_ui_backend adapter "$method" "json:$(arguments "$@")" | jq -r .result; }
hub() { local method=$1; shift; ctl call hurdling_cats_ui_backend hub "$method" "json:$(arguments "$@")" | jq -r .result; }
until_true() { # what, jq condition on the answer, what to ask
  local what=$1 test=$2 reply=; shift 2
  for _ in $(seq 160); do reply=$("$@"); jq -e ".ok | $test" <<<"$reply" >/dev/null 2>&1 && return; sleep 0.25; done
  fail "never $what: ${reply:0:900}"
}
done_with() { [[ $(set_up "$@" | jq -c .) == '{"ok":null}' ]] || fail "$1"; }
refused() { [[ $(set_up "${@:2}" | jq -r .error.code) == "$1" ]] || fail "$2 was not refused as $1"; }
ours() { pgrep -f "^$root/logos/.*ratspeakd" || true; }
# The other person, at a node of their own.
hers() { HOME="$root/pia" XDG_RUNTIME_DIR="$root/pia" "$HC_RATSPEAKCTL" --data-dir "$root/pia/data" "$@"; }

mkdir -p "$root"/{home,pia}
HOME="$root/pia" XDG_RUNTIME_DIR="$root/pia" "$HC_RATSPEAKD" --data-dir "$root/pia/data" >"$root/pia/out.log" 2>&1 &
pia=$!
for _ in $(seq 100); do hers api_identity >/dev/null 2>&1 && break; sleep 0.1; done
address=$(hers api_setup_create '{"displayName":"Pia"}' | jq -r .lxmf_hash)
hers api_setup_restart >/dev/null
for _ in $(seq 100); do
  hers add_tcp_server "{\"args\":{\"name\":\"here\",\"listen_ip\":\"127.0.0.1\",\"listen_port\":$PORT}}" >/dev/null 2>&1 && break
  sleep 0.1
done

ctl daemon start --detach >/dev/null
for lgx in "$NODE" "$RATSPEAK" "$RATSPEAK_UI" "$HUB" "$HUB_UI"; do ctl install "$lgx" -y >/dev/null; done
for module in hurdling_cats_ratspeak_ui_backend hurdling_cats_ui_backend; do ctl module load $module >/dev/null || fail "load $module"; done

echo "-- nobody but the hub and the settings app may ask"
until_true "waiting for a name" '.state.type == "attention" and .open == false and .name == ""' set_up settings
for call in accounts settings "set_name x" "add_connection x" "join_server rmap true" "discover join" "join_found x" "window x y z 1"; do
  # shellcheck disable=SC2086
  [[ $(ctl call $A $call | jq -r .result | jq -r .error.code) == not_allowed ]] || fail "logosctl may call $call"
done
for method in accounts provider_info; do refused not_allowed $method; done

echo "-- a name, an address and a connection"
refused invalid set_name '" "'
[[ -z $(ours) ]] || fail "a node runs that nobody needs"
done_with set_name '"Marmalade"'
until_true "named" '.open and .name == "Marmalade" and (.address | length) == 32 and .state.type == "attention"' set_up settings
[[ -n $(ours) ]] || fail "our node doesn't run"
refused invalid add_connection '"nonsense"'
refused invalid join_server '"ratspeak-diamond"' false
refused invalid discover '"everything"'
done_with add_connection "\"127.0.0.1:$PORT\""
until_true "online" '.state.type == "online" and .connections == [{name: "127.0.0.1:'$PORT'", state: "up"}]' set_up settings

echo "-- a chat through the hub"
hub connect_adapter "\"$A\"" >/dev/null
place=$(jq -nc --arg m $A --arg c "$address" '{module: $m, account: "ratspeak", conversation: $c} | tojson')
until_true "listed by the hub" 'any(.[].accounts[]; .state.type == "online")' hub adapters
hub open_chat "$(str $A)" '"ratspeak"' "$(str "$address")" | jq -e .ok >/dev/null || fail "open_chat"
run=$(hub adapters | jq -r '.ok[].accounts[0].run')
hub act "$place" "$(jq -nc --arg r "$run" '{type: "send", text: "hello Pia", reply_to: null, request: "r1", run: $r} | tojson')" | jq -e .ok >/dev/null || fail "send"
until_true "delivered" '.messages[-1] | .body.value.plain == "hello Pia" and .sent.type == "delivered"' hub window "$place" '""' 5
me=$(set_up settings | jq -r .ok.address)
hers api_conversation "{\"destHash\":\"$me\"}" | jq -e '.[-1].content == "hello Pia"' >/dev/null || fail "Pia has no message"
hers send_lxmf_message "{\"args\":{\"dest_hash\":\"$me\",\"content\":\"hi Marmalade\"}}" >/dev/null
until_true "answered" 'any(.conversation.unread == 1 and .conversation.preview == "hi Marmalade")' hub conversations

echo "-- the node ends with the adapter, and comes back with it"
for module in hurdling_cats_ui_backend hurdling_cats_module hurdling_cats_ratspeak_ui_backend $A; do
  ctl module unload $module >/dev/null 2>&1 || true
done
for _ in $(seq 60); do [[ -z $(ours) ]] && break; sleep 0.25; done
[[ -z $(ours) ]] || fail "our node goes on without the adapter"
ctl module load hurdling_cats_ratspeak_ui_backend >/dev/null || fail "load again"
until_true "online again" ".state.type == \"online\" and .address == \"$me\"" set_up settings
if grep -rl "hello Pia\|hi Marmalade" "$root/logos"; then fail "a message was written down in the clear"; fi
echo PASSED
