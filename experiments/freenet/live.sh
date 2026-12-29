#!/usr/bin/env bash
# The Freenet adapter's tests against a real node, with riverctl as the other person. Needs the programs: HC_FREENET_NODE is
# `freenet` 1.0 and HC_RIVERCTL is `riverctl` 0.2.38. Runs where only this computer can be reached, so no test can touch
# Freenet itself.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
cd "$here/../../protocols/freenet/adapter/rust-lib/core"
if [[ -z ${HC_FREENET_NODE:-} || -z ${HC_RIVERCTL:-} ]]; then
  echo "SKIPPED: the tests against a real Freenet node. Set HC_FREENET_NODE and HC_RIVERCTL to run them." >&2
  exit 0
fi
cargo test --locked --test live --no-run
"$here/offline.sh" cargo test --locked --offline --test live -- --ignored --test-threads=2 "$@"
