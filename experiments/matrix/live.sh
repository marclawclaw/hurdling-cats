#!/usr/bin/env bash
# The live tests, against throwaway Tuwunel servers: with a password, with OAuth, and with a keyring.
# Needs nix, or TUWUNEL, DBUS and GNOME_KEYRING as homeserver.sh and keyring.sh take them, and openssl.
set -euo pipefail
cd "$(dirname "$0")"
repo=$(cd ../.. && pwd)
# shellcheck source=../../ci/lib.sh
source "$repo/ci/lib.sh"
export TUWUNEL=${TUWUNEL:-$(tool matrix-tuwunel)/bin/tuwunel}
export DBUS=${DBUS:-$(tool dbus^out)} GNOME_KEYRING=${GNOME_KEYRING:-$(tool gnome-keyring^out)}
command -v openssl >/dev/null || PATH=$(tool openssl^bin)/bin:$PATH
# It starts over a thousand threads otherwise, which containers may refuse.
export TUWUNEL_DB_POOL_WORKERS=32
tests() { cargo test --locked --test "$1" -- --ignored --test-threads=1 "${@:2}"; }
export -f tests
cargo test --locked --no-run
./homeserver.sh bash -c 'tests live'
OAUTH=1 ./homeserver.sh bash -c 'tests oauth'
./homeserver.sh ./keyring.sh bash -c 'tests live keyring secret'
