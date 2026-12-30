#!/usr/bin/env bash
# The packages in a Logos daemon: they load, answer only their apps, and have a Freenet node run when they need one, which
# finds another. It gives itself a network with loopback only, so it can't reach Freenet. Needs LOGOSCTL, five .lgx files,
# FREENET, FREENET_UI and NODE (.#lgx, .#test-ui-lgx and .#freenet_node_module-lgx), HUB and HUB_UI (#lgx and #test-ui-lgx of
# hub), and HC_FREENET_NODE, the program `freenet` (.#freenet).
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
if [[ -z ${ISOLATED:-} ]]; then
  ISOLATED=1 DBUS_SESSION_BUS_ADDRESS=unix:path=/nonexistent exec "$here/../../../experiments/freenet/offline.sh" "$here/${0##*/}"
fi
[[ $(wc -l < /proc/net/route) -le 1 ]] || { echo "there is a network here" >&2; exit 1; }
A=hurdling_cats_freenet_module
PORT=7611
root=$(mktemp -d)
node=
ctl() { HOME="$root/home" "$LOGOSCTL" --json --config-dir "$root/logos" "$@"; }
trap 'ctl daemon stop >/dev/null 2>&1 || true; [[ -z $node ]] || kill "$node" || true; rm -rf "$root"' EXIT
fail() { echo "FAILED: $1" >&2; tail -n 15 "$root"/logos/logs/daemon.log "$root/node/out.log" | cut -c1-300 >&2; exit 1; }
set_up() { local method=$1; shift; ctl call hurdling_cats_freenet_ui_backend adapter "$method" "json:$(jq -nc '$ARGS.positional | tojson' --jsonargs -- "$@")" | jq -r .result; }
until_true() { # what, jq condition on the settings
  local reply=
  for _ in $(seq 160); do reply=$(set_up settings); jq -e ".ok | $2" <<<"$reply" >/dev/null 2>&1 && return; sleep 0.25; done
  fail "never $1: ${reply:0:900}"
}
ours() { pgrep -f "^$root/logos/.*/freenet network " || true; }
# Another node, which ours finds.
start_node() {
  "$HC_FREENET_NODE" network --ws-api-address 127.0.0.1 --ws-api-port $PORT --telemetry-enabled=false --disable-auto-update \
    --skip-load-from-network --is-gateway --network-address 127.0.0.1 --network-port $PORT \
    --public-network-address 127.0.0.1 --public-network-port $PORT --shutdown-drain-secs 1 \
    --config-dir "$root/node/config" --data-dir "$root/node/data" --log-dir "$root/node/log" >"$root/node/out.log" 2>&1 &
  node=$!
  for _ in $(seq 100); do [[ -s $root/node/data/secrets/transport_keypair ]] && return; sleep 0.1; done
  fail "the other node"
}

mkdir -p "$root"/{home,node/{config,data,log}}
start_node
ctl daemon start --detach >/dev/null
for lgx in "$NODE" "$FREENET" "$FREENET_UI" "$HUB" "$HUB_UI"; do ctl install "$lgx" -y >/dev/null; done
ctl module load hurdling_cats_freenet_ui_backend >/dev/null || fail "load"
arguments=$(echo "$root"/logos/data/freenet_node_module/*)/test-arguments
printf '%s\n' --skip-load-from-network --network-address 127.0.0.1 --gateway "127.0.0.1:$PORT,$("$here/../../../experiments/freenet/public-key" "$root/node/data")" >"$arguments"

until_true "opened" '.open and .key_in == "file" and .nickname == "Member" and .node == "" and .own_node.state == "stopped"'
for call in accounts settings "set_node x" "invite_link x y" "threads x y"; do
  # shellcheck disable=SC2086
  [[ $(ctl call $A $call | jq -r .result | jq -r .error.code) == not_allowed ]] || fail "logosctl may call $call"
done
for method in accounts provider_info; do
  [[ $(set_up $method | jq -r .error.code) == not_allowed ]] || fail "the settings app may call $method"
done
[[ $(set_up set_nickname '" "' | jq -r .error.code) == invalid ]] || fail "a blank name"
[[ $(set_up set_node '"example.org:7509"' | jq -r .error.code) == invalid ]] || fail "a node elsewhere"
[[ $(set_up set_nickname '"Marmalade"' | jq -c .) == '{"ok":null}' ]] || fail "set_nickname"
[[ -z $(ours) ]] || fail "a node runs that nobody needs"

# The person's own.
[[ $(set_up set_node "\"$PORT\"" | jq -c .) == '{"ok":null}' ]] || fail "set_node"
until_true "online" '.state.type == "online" and .nickname == "Marmalade" and .own_node == null'
kill "$node"; wait "$node" || true; node=
until_true "offline" '.state.type == "offline"'
start_node
until_true "online again" '.state.type == "online"'

# Ours, once the hub shows the rooms.
[[ $(set_up set_node '""' | jq -c .) == '{"ok":null}' ]] || fail "clear the node"
until_true "waiting for the hub" '.state.type == "connecting" and .own_node.state == "stopped"'
[[ -z $(ours) ]] || fail "a node runs that nobody needs yet"
ctl module load hurdling_cats_ui_backend >/dev/null || fail "load the hub"
hub() { local method=$1; shift; ctl call hurdling_cats_ui_backend hub "$method" "json:$(jq -nc '$ARGS.positional | tojson' --jsonargs -- "$@")" | jq -r .result; }
hub connect_adapter "\"$A\"" >/dev/null
until_true "connected through our own node" '.state.type == "online" and .own_node.peers == 1 and .in_hub'
[[ -n $(ours) ]] || fail "our node doesn't run"

# Away with the adapter, and back with it.
for module in hurdling_cats_ui_backend hurdling_cats_module hurdling_cats_freenet_ui_backend $A; do
  ctl module unload $module >/dev/null 2>&1 || true
done
for _ in $(seq 60); do [[ -z $(ours) ]] && break; sleep 0.25; done
[[ -z $(ours) ]] || fail "our node goes on without the adapter"
if grep -rl Marmalade "$root/logos"; then fail "the name was written down in the clear"; fi
echo PASSED
