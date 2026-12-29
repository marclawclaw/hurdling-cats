#!/usr/bin/env bash
# The packages in a Logos daemon: they load, answer only their apps, and find a Freenet node of their own. It gives itself
# a network with loopback only, so it can't reach Freenet. Needs LOGOSCTL, two .lgx files, FREENET and FREENET_UI (.#lgx and
# .#test-ui-lgx), and HC_FREENET_NODE, the program `freenet`.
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
fail() { echo "FAILED: $1" >&2; tail -n 15 "$root"/logos/logs/daemon.log | cut -c1-300 >&2; exit 1; }
set_up() { local method=$1; shift; ctl call hurdling_cats_freenet_ui_backend adapter "$method" "json:$(jq -nc '$ARGS.positional | tojson' --jsonargs -- "$@")" | jq -r .result; }
until_true() { # what, jq condition on the settings
  local reply=
  for _ in $(seq 100); do reply=$(set_up settings); jq -e ".ok | $2" <<<"$reply" >/dev/null 2>&1 && return; sleep 0.25; done
  fail "never $1: ${reply:0:900}"
}
start_node() {
  "$HC_FREENET_NODE" local --ws-api-address 127.0.0.1 --ws-api-port $PORT --telemetry-enabled=false --disable-auto-update \
    --config-dir "$root/node/config" --data-dir "$root/node/data" --log-dir "$root/node/log" >"$root/node/out.log" 2>&1 &
  node=$!
}

mkdir -p "$root"/{home,node/{config,data,log}}
ctl daemon start --detach >/dev/null
for lgx in "$FREENET" "$FREENET_UI"; do ctl install "$lgx" -y >/dev/null; done
ctl module load hurdling_cats_freenet_ui_backend >/dev/null || fail "load"

until_true "opened" '.open and .key_in == "file" and .nickname == "Member" and .state.type == "offline"'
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
start_node
[[ $(set_up set_node "\"$PORT\"" | jq -c .) == '{"ok":null}' ]] || fail "set_node"
until_true "online" '.state.type == "online" and .nickname == "Marmalade"'
kill "$node"; wait "$node" || true; node=
until_true "offline again" '.state.type == "offline"'
start_node
until_true "online again" '.state.type == "online"'
set_up settings
if grep -rl Marmalade "$root/logos"; then fail "the name was written down in the clear"; fi
echo PASSED
