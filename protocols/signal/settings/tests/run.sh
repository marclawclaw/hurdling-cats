#!/usr/bin/env bash
# The settings app's tests, offscreen, against a stand-in for the adapter. Needs qmltestrunner, and nix
# or LOGOS_DESIGN_SYSTEM=<a checkout of logos-design-system> and ZBARIMG=<zbar's zbarimg>.
set -euo pipefail
cd "$(dirname "$0")"
# The design system Basecamp 0.4.2 ships.
ds=${LOGOS_DESIGN_SYSTEM:-$(nix flake prefetch --json \
  github:logos-co/logos-design-system/0d1210c960b1722b4e2944b7db6a2298304dd187 | jq -r .storePath)}
rm -f qr.out.png
QT_QPA_PLATFORM=offscreen qmltestrunner -import "$ds/src/qml" -input . "$@"
[[ $# == 0 ]] || exit 0

# What a phone would read from the code that the tests drew.
zbarimg=${ZBARIMG:-$(nix build --no-link --print-out-paths --inputs-from .. logos-module-builder/nixpkgs#zbar.bin 2>/dev/null || nix build --no-link --print-out-paths nixpkgs#zbar.out)/bin/zbarimg}
want=$(sed -n 's/.*property string url: "\(.*\)"$/\1/p' tst_settings.qml)
got=$("$zbarimg" --quiet --raw qr.out.png)
rm qr.out.png
[[ -n $want && $got == "$want" ]] || { echo "FAILED: the QR code reads as '$got'" >&2; exit 1; }
echo "PASS   : the QR code reads as it should"
