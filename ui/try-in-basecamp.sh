#!/usr/bin/env bash
# Builds Hurdling Cats and the two mock adapters with their settings apps, installs them into a
# Basecamp profile of their own, and starts Basecamp on it.
#
#   ui/try-in-basecamp.sh [profile-dir]      a new temporary profile if not given
#
# Then, in Basecamp: open "Mock Settings", press "Add to Hurdling Cats" and confirm; do the same with
# "Mock 2 Settings". To crash a mock: pkill -f 'logos_host.*hurdling_cats_mock_module'.
# Only files that git knows are built (git add new ones).
set -euo pipefail
repo=$(cd "$(dirname "$0")/.." && pwd)
profile=${1:-$(mktemp -d -t hurdling-cats-XXXXXX)}
out=$profile/builds
mkdir -p "$profile/modules" "$profile/plugins" "$out"

# The latest Basecamp release when this was written, with the package manager it was built with.
basecamp=github:logos-co/logos-basecamp/0.4.2
lgpm=github:logos-co/logos-package-manager/88fd48e985fb566b2dfd50b1a5b69b3264a7125e

build() { nix build --accept-flake-config "$1" -o "$out/$2"; }
local_flake() { build "git+file://$repo?dir=$1#$2" "$3"; }

build "$basecamp#app" basecamp
build "$lgpm#cli" lgpm
local_flake hub lgx hub
local_flake ui lgx ui
local_flake protocols/mock/adapter lgx mock
local_flake protocols/mock/adapter lgx2 mock2
local_flake protocols/mock/settings lgx settings
local_flake protocols/mock/settings lgx2 settings2

for package in hub ui mock mock2 settings settings2; do
  "$out/lgpm/bin/lgpm" --modules-dir "$profile/modules" --ui-plugins-dir "$profile/plugins" \
    --allow-unsigned --file "$out/$package"/*.lgx install >/dev/null
done

echo "profile: $profile"
LOGOS_NO_SCHEME_REGISTER=1 exec "$out/basecamp/bin/LogosBasecamp" --user-dir "$profile"
