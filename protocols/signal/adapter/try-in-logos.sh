#!/usr/bin/env bash
# The packages in a Logos daemon: they load, answer only their apps, and survive having no network. It gives itself
# none, so it can't reach Signal. Needs LOGOSCTL and two .lgx files: SIGNAL and SIGNAL_UI (.#lgx and .#test-ui-lgx).
set -euo pipefail
if [[ -z ${ISOLATED:-} ]]; then
  ISOLATED=1 DBUS_SESSION_BUS_ADDRESS=unix:path=/nonexistent exec unshare -rn "$0"
fi
[[ $(wc -l < /proc/net/route) -le 1 ]] || { echo "there is a network here" >&2; exit 1; }
A=hurdling_cats_signal_module
root=$(mktemp -d)
ctl() { HOME="$root/home" "$LOGOSCTL" --json --config-dir "$root/logos" "$@"; }
trap 'ctl daemon stop >/dev/null 2>&1 || true; rm -rf "$root"' EXIT
fail() { echo "FAILED: $1" >&2; tail -n 15 "$root"/logos/logs/daemon.log | cut -c1-300 >&2; exit 1; }
set_up() { local method=$1; shift; ctl call hurdling_cats_signal_ui_backend adapter "$method" "json:$(jq -nc '$ARGS.positional | tojson' --jsonargs -- "$@")" | jq -r .result; }
until_true() { # what, jq condition on the settings
  local reply=
  for _ in $(seq 100); do reply=$(set_up settings); jq -e ".ok | $2" <<<"$reply" >/dev/null 2>&1 && return; sleep 0.25; done
  fail "never $1: ${reply:0:900}"
}

mkdir "$root/home"
ctl daemon start --detach >/dev/null
for lgx in "$SIGNAL" "$SIGNAL_UI"; do ctl install "$lgx" -y >/dev/null; done
ctl module load hurdling_cats_signal_ui_backend >/dev/null || fail "load"

until_true "started" '.account == null and .key_in == "file"'
for call in accounts settings "unlink true" "link_device x" "threads x y"; do
  # shellcheck disable=SC2086
  [[ $(ctl call $A $call | jq -r .result | jq -r .error.code) == not_allowed ]] || fail "logosctl may call $call"
done
for method in accounts provider_info; do
  [[ $(set_up $method | jq -r .error.code) == not_allowed ]] || fail "the settings app may call $method"
done
[[ $(set_up link_device '" "' | jq -r .error.code) == invalid ]] || fail "a device without a name"
[[ $(set_up link_device '"Hurdling Cats"' | jq -c .) == '{"ok":null}' ]] || fail "link_device"
until_true "refused for lack of a network" '.busy == null and .error != null and .account == null'
set_up settings
[[ -z $(find "$root" -name 'signal.db*' -o -name chats.db -o -name key) ]] || fail "files are left"
echo PASSED
