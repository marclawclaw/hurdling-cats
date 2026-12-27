#!/usr/bin/env bash
# The live test's chat again, between two Logos daemons running the built module. Run it under
# experiments/matrix/homeserver.sh, with LOGOSCTL and LGX (the module's .lgx) set.
set -euo pipefail
M=hurdling_cats_matrix_module
root=$(mktemp -d)
ctl() { local who=$1; shift; HOME="$root/home-$who" "$LOGOSCTL" --json --config-dir "$root/$who" "$@"; }
call() {
  local who=$1 out; shift
  out=$(ctl "$who" call $M "$@" 2>&1) || { echo "call $who $*: $out" >&2; return 1; }
  jq -r '.result // .' <<<"$out"
}
stop() { for who in alice bob; do ctl $who daemon stop >/dev/null 2>&1 || true; done; rm -rf "$root"; }
trap stop EXIT
trap 'echo "FAILED at line $LINENO" >&2; tail -n 15 "$root"/*/logs/daemon.log | cut -c1-300 >&2' ERR
fail() { echo "FAILED: $1" >&2; for w in alice bob; do echo "-- $w"; tail -25 "$root/$w/logs/daemon.log" | cut -c1-300; done >&2; exit 1; }
until_has() { # who, text, method and arguments
  local who=$1 text=$2 out=; shift 2
  for _ in $(seq 60); do out=$(call "$who" "$@" 2>&1 || true); [[ $out == *"$text"* ]] && return; sleep 0.25; done
  fail "$who $*: wanted '$text', got: $out"
}
up() { mkdir -p "$root/home-$1"; ctl $1 daemon start --detach >/dev/null; }
for who in alice bob; do
  up $who
  ctl $who install "$LGX" -y >/dev/null
  ctl $who module load $M >/dev/null || fail "load"
  echo "login $who: $(call $who login "$HOMESERVER" $who pw)"
done
until_has alice Running status; until_has bob Running status
chat=$(call alice open_chat 'json:"@bob:localhost"'); echo "chat: $chat"
until_has bob "$chat invited" conversations
call bob accept_invite "$chat" >/dev/null
until_has bob "$chat joined encrypted" conversations
call bob show "$chat" >/dev/null
call alice send "$chat" "hello from a Logos module" >/dev/null
until_has bob "hello from a Logos module" show "$chat"
call bob send "$chat" "hello back" >/dev/null
until_has alice "hello back" show "$chat"
echo "changes announced to bob: $(call bob changes)"
ctl bob daemon stop >/dev/null; sleep 1; up bob
ctl bob module load $M >/dev/null || fail "load after a restart"
until_has bob Running status
call alice send "$chat" "still there?" >/dev/null
until_has bob "still there?" show "$chat"
echo "-- bob, after a restart"; call bob show "$chat"
ctl bob module stats 2>/dev/null | head -c 600 || true; echo
echo PASSED
