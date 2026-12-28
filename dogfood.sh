#!/usr/bin/env bash
# Builds Hurdling Cats and its adapters, and starts them in a Basecamp of their own, whose profile is
# kept between runs and is separate from any other Basecamp's. Run it again to update.
#
#   ./dogfood.sh [profile-dir]      ~/.local/share/hurdling-cats if not given
#
# Needs Nix with flakes. Only files that git knows are built. To start over, log out in each settings
# app first, then delete the profile.
set -euo pipefail
repo=$(cd "$(dirname "$0")" && pwd)
profile=${1:-${XDG_DATA_HOME:-$HOME/.local/share}/hurdling-cats}
out=$profile/builds
mkdir -p "$profile/modules" "$profile/plugins" "$out"
chmod 700 "$profile"

basecamp=github:logos-co/logos-basecamp/0.4.2
# The package manager that release was built with.
lgpm=github:logos-co/logos-package-manager/88fd48e985fb566b2dfd50b1a5b69b3264a7125e
packages=(hub#lgx ui#lgx protocols/matrix/adapter#lgx protocols/matrix/settings#lgx protocols/logos/adapter#lgx protocols/logos/settings#lgx)
# What Logos Chat runs on, at the versions its adapter was built with.
for module in chat_module delivery_module rln_module rln_lez_module membership_allocation_client_module; do
  packages+=("protocols/logos/adapter#$module-lgx")
done

link() { tr "/#" "--" <<<"$1"; }
build() { nix build --accept-flake-config "$1" -o "$out/$2"; }
echo "Building. The first time takes a while."
build "$basecamp#app" basecamp
build "$lgpm#cli" lgpm
for p in "${packages[@]}"; do build "git+file://$repo?dir=$p" "$(link "$p")"; done

if pgrep -f "LogosBasecamp.*--user-dir $profile\$" >/dev/null; then
  echo "Hurdling Cats is running. Close it, then run this again to update." >&2
  exit 1
fi
for p in "${packages[@]}"; do
  "$out/lgpm/bin/lgpm" --modules-dir "$profile/modules" --ui-plugins-dir "$profile/plugins" \
    --allow-unsigned --file "$out/$(link "$p")"/*.lgx install >/dev/null
done

echo "Profile: $profile"
LOGOS_NO_SCHEME_REGISTER=1 exec "$out/basecamp/bin/LogosBasecamp" --user-dir "$profile"
