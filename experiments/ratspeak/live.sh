#!/usr/bin/env bash
# The Ratspeak adapter's test against two real nodes, with ratspeakctl as the other person. Needs the programs of
# Ratspeak Core 1.0.3: HC_RATSPEAKD is `ratspeakd` and HC_RATSPEAKCTL is `ratspeakctl`. Runs where only this computer can
# be reached, so no test can touch a real network.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
cd "$here/../../protocols/ratspeak/adapter/rust-lib/core"
if [[ -z ${HC_RATSPEAKD:-} || -z ${HC_RATSPEAKCTL:-} ]]; then
  echo "SKIPPED: the test against real Ratspeak nodes. Set HC_RATSPEAKD and HC_RATSPEAKCTL to run it." >&2
  exit 0
fi
cargo test --locked --test live --no-run
ALSO=10.9.9.9 "$here/../freenet/offline.sh" cargo test --locked --offline --test live -- --ignored "$@"
