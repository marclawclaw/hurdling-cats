#!/usr/bin/env bash
# Builds Hurdling Cats and its adapters, and starts them in a Basecamp of their own, whose profile is
# kept between runs and is separate from any other Basecamp's. Run it again to update.
#
#   ./dogfood.sh [profile-dir]      ~/.local/share/hurdling-cats if not given
#
# Needs Nix with flakes. What it installs, and the Basecamp it uses, are in scaffold.toml. Only files
# that git knows are built. To start over, log out in each settings app first, then delete the profile.
set -euo pipefail
repo=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=ci/lib.sh
source "$repo/ci/lib.sh"
profile=${1:-${XDG_DATA_HOME:-$HOME/.local/share}/hurdling-cats}
out=$profile/builds
mkdir -p "$profile/modules" "$profile/plugins" "$out"
chmod 700 "$profile"

list=$(modules)
build() { nix build --accept-flake-config "$1" -o "$out/$2"; }
echo "Building. The first time takes a while."
build "github:logos-co/logos-basecamp/$(pinned basecamp)#app" basecamp
build "github:logos-co/logos-package-manager/$(pinned lgpm)#cli" lgpm
build "$nixpkgs#noto-fonts-color-emoji" emoji
while read -r name dir output; do build "$(ours "$dir" "$output")" "$name"; done <<<"$list"

if pgrep -f "LogosBasecamp.*--user-dir $profile\$" >/dev/null; then
  echo "Hurdling Cats is running. Close it, then run this again to update." >&2
  exit 1
fi
while read -r name _; do
  "$out/lgpm/bin/lgpm" --modules-dir "$profile/modules" --ui-plugins-dir "$profile/plugins" \
    --allow-unsigned --file "$out/$name"/*.lgx install >/dev/null
done <<<"$list"

# Not every system has an emoji font, and Matrix shows emoji to compare when it verifies a device.
cat >"$profile/fonts.conf" <<EOF
<?xml version="1.0"?>
<!DOCTYPE fontconfig SYSTEM "fonts.dtd">
<fontconfig>
  <include ignore_missing="yes">${FONTCONFIG_FILE:-/etc/fonts/fonts.conf}</include>
  <dir>$out/emoji/share/fonts</dir>
</fontconfig>
EOF
export FONTCONFIG_FILE=$profile/fonts.conf

echo "Profile: $profile"
LOGOS_NO_SCHEME_REGISTER=1 exec "$out/basecamp/bin/LogosBasecamp" --user-dir "$profile"
