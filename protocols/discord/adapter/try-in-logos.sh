#!/usr/bin/env bash
# The adapter in a Logos daemon with the hub: it loads, says that no bot is signed in, turns away what isn't
# a token, connects to the hub, and answers nobody else. It contacts nothing: how it behaves with Discord
# is tested in rust-lib/core/tests, over a small Discord of their own that the module can't be pointed at.
# Needs LOGOSCTL and four .lgx files: HUB and TEST_UI (.#lgx and .#test-ui-lgx of hub/), DISCORD and
# DISCORD_UI (the same of this flake).
set -euo pipefail
A=hurdling_cats_discord_module
root=$(mktemp -d)
ctl() { HOME="$root/home" "$LOGOSCTL" --json --config-dir "$root/logos" "$@"; }
trap 'ctl daemon stop >/dev/null 2>&1 || true; rm -rf "$root"' EXIT
fail() { echo "FAILED: $1" >&2; tail -n 15 "$root"/logos/logs/daemon.log | cut -c1-300 >&2; exit 1; }
call() { ctl "$@" | jq -r .result; }

# As the hub's app, or the adapter's settings app: a method, then JSON arguments.
args() { echo "json:$(jq -nc '$ARGS.positional | tojson' --jsonargs -- "$@")"; }
ask() { local method=$1; shift; call call hurdling_cats_ui_backend hub "$method" "$(args "$@")"; }
set_up() { local method=$1; shift; call call hurdling_cats_discord_ui_backend adapter "$method" "$(args "$@")"; }
code() { jq -r '.error.code'; }
until_true() { # what, jq condition, then a command that answers a reply
  local what=$1 test=$2 reply=; shift 2
  for _ in $(seq 60); do reply=$("$@"); jq -e ".ok | $test" <<<"$reply" >/dev/null 2>&1 && return; sleep 0.25; done
  fail "never $what: ${reply:0:900}"
}

mkdir -p "$root/home"
ctl daemon start --detach >/dev/null
for lgx in "$HUB" "$TEST_UI" "$DISCORD" "$DISCORD_UI"; do ctl install "$lgx" -y >/dev/null || fail "install $lgx"; done
for module in hurdling_cats_ui_backend hurdling_cats_discord_ui_backend; do ctl module load $module >/dev/null || fail "load $module"; done

echo "-- no bot yet"
until_true "up" '.account == null and .busy == false and .token_in != null' set_up settings
set_up settings
[[ $(set_up sign_in '"not a token"' | code) == invalid ]] || fail "anything passes for a token"
[[ $(set_up disconnect | code) == not_possible ]] || fail "disconnected nothing"

echo "-- the hub"
until_true "connected" '. == null' ask connect_adapter "\"$A\""
until_true "known to the hub" "any(.[]; .module == \"$A\" and .state == \"running\" and .info.protocol == \"Discord\")" ask adapters

echo "-- nobody else may ask"
for call in provider_info accounts settings retry disconnect "sign_in x" "sign_in_as_person x" "conversations x" "threads x x"; do
  # shellcheck disable=SC2086
  [[ $(call call $A $call | code) == not_allowed ]] || fail "logosctl may call $call"
done
for method in accounts provider_info; do
  [[ $(set_up $method | code) == not_allowed ]] || fail "the settings app may call $method"
done
[[ $(set_up window '"x"' '"x"' '""' 1 | code) == not_allowed ]] || fail "the settings app may read chats"
echo PASSED
