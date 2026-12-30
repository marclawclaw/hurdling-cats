#!/usr/bin/env bash
# The settings app's tests, offscreen, against a stand-in for the adapter. Needs qmltestrunner, and nix
# or LOGOS_DESIGN_SYSTEM=<a checkout of logos-design-system>.
set -euo pipefail
cd "$(dirname "$0")"
# The design system Basecamp 0.4.2 ships.
ds=${LOGOS_DESIGN_SYSTEM:-$(nix flake prefetch --json \
  github:logos-co/logos-design-system/0d1210c960b1722b4e2944b7db6a2298304dd187 | jq -r .storePath)}
QT_QPA_PLATFORM=offscreen qmltestrunner -import "$ds/src/qml" -input . "$@"
