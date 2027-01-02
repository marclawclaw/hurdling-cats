#!/usr/bin/env bash
# Makes the small icon that each adapter hands to the chat list, out of the icon of its settings app. Run it when that
# one changes. Needs ImageMagick.
set -euo pipefail
cd "$(dirname "$0")/.."
for settings in protocols/*/settings/icon.png; do
  to=${settings%/settings/icon.png}/adapter/rust-lib/core/src/icon.b64
  [[ $settings = protocols/mock/* ]] && to=interface/src/mock-icon.b64
  # Three times as large as it is shown, for fine screens.
  convert "$settings" -trim +repage -filter Lanczos -resize 42x42 -strip -define png:color-type=6 png:- | base64 -w0 >"$to"
done
