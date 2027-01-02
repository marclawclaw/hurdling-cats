#!/usr/bin/env bash
# The tests of where keys lie, with a real keyring: one as usual, and one that isn't the default.
# Needs nix, or DBUS and GNOME_KEYRING as keyring.sh takes them.
set -euo pipefail
cd "$(dirname "$0")/../.."
repo=$PWD
# shellcheck source=../../ci/lib.sh
source "$repo/ci/lib.sh"
export DBUS=${DBUS:-$(tool dbus^out)} GNOME_KEYRING=${GNOME_KEYRING:-$(tool gnome-keyring^out)}
for unnamed in '' 1; do
  (cd interface && UNNAMED=$unnamed "$repo/experiments/matrix/keyring.sh" cargo test --quiet --locked --features keys --test keys)
  (cd hub/rust-lib/core && UNNAMED=$unnamed "$repo/experiments/matrix/keyring.sh" cargo test --quiet --locked --test kept)
done
