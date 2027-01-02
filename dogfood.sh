#!/usr/bin/env bash
# Starts Hurdling Cats and its adapters in a Basecamp of their own, whose profile is kept between runs and
# is separate from any other Basecamp's. Run it again to update.
#
#   ./dogfood.sh [profile-dir]                 build this checkout, with Nix
#   ./dogfood.sh --nightly [profile-dir]       download the newest nightly build; compiles nothing
#   ./dogfood.sh --build <tag> [profile-dir]   download that build
#   ./dogfood.sh --list                        the builds there are
#
# The profile is ~/.local/share/hurdling-cats if not given. What is installed, and the Basecamp it is for, are in
# scaffold.toml. Only files that git knows are built. To start over, log out in each settings app first, then
# delete the profile. When the build changes, <profile>.backup gets a copy of your data as it was.
set -euo pipefail
repo=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=ci/lib.sh
source "$repo/ci/lib.sh"
home=https://github.com/marclawclaw/hurdling-cats
tags() { git ls-remote --tags --refs "$home" 'nightly-*' 'try-*' | sed 's|.*refs/tags/||' | sort; }

build=
case ${1:-} in
  --list) tags; exit ;;
  --nightly)
    build=$(tags | grep '^nightly-' | tail -1) || { echo "There is no nightly build yet." >&2; exit 1; }
    shift ;;
  --build) build=${2:?a build, see --list}; shift 2 ;;
  -*) sed -n '2,/^set/s/^# \{0,1\}//p' "$0" >&2; exit 2 ;;
esac
profile=${1:-${XDG_DATA_HOME:-$HOME/.local/share}/hurdling-cats}
out=$profile/builds
mkdir -p "$profile/modules" "$profile/plugins" "$out"
chmod 700 "$profile"
profile=$(cd "$profile" && pwd) out=$profile/builds

running() { pgrep -f "LogosBasecamp.*--user-dir $profile\$" >/dev/null; }
stop_if_running() {
  running || return 0
  echo "Hurdling Cats is running. Close it, then run this again to update." >&2
  exit 1
}
nix_build() { nix build --accept-flake-config "$1" -o "$out/$2"; }

# Both set `basecamp` and `lgpm`, the programs, and `packages`, in the order to install them.
packages=()
compile() {
  local list name dir output
  echo "Building. The first time takes a while."
  nix_build "github:logos-co/logos-basecamp/$(pinned basecamp)#app" basecamp
  nix_build "github:logos-co/logos-package-manager/$(pinned lgpm)#cli" lgpm
  list=$(modules)
  while read -r name dir output; do
    nix_build "$(ours "$dir" "$output")" "$name"
    packages+=("$out/$name"/*.lgx)
  done <<<"$list"
  basecamp=$out/basecamp/bin/LogosBasecamp lgpm=$out/lgpm/bin/lgpm
}
download() { # tag
  local dir=$out/$1 sum image app part
  if [[ ! -d $dir ]]; then
    echo "Downloading $1."
    part=$(mktemp -d "$out/part.XXXXXX")
    curl -fL --progress-bar --output-dir "$part" -O "$home/releases/download/$1/hurdling-cats.tar.gz" \
      -O "$home/releases/download/$1/hurdling-cats.tar.gz.sha256"
    (cd "$part" && sha256sum --quiet -c hurdling-cats.tar.gz.sha256 && mkdir new && tar -xzf hurdling-cats.tar.gz -C new &&
      cd new && sha256sum --quiet -c SHA256SUMS)
    mv "$part/new" "$dir"
    rm -r "$part"
  fi
  read -r sum image <"$dir/BASECAMP"
  app=$out/basecamp-${sum::12}
  if [[ ! -d $app ]]; then
    echo "Downloading Basecamp ${image%%/*}."
    part=$(mktemp -d "$out/part.XXXXXX")
    curl -fL --progress-bar -o "$part/basecamp" "https://github.com/logos-co/logos-basecamp/releases/download/$image"
    echo "$sum  $part/basecamp" | sha256sum --quiet -c
    chmod +x "$part/basecamp"
    # Unpacked, because containers can't mount it.
    (cd "$part" && ./basecamp --appimage-extract >/dev/null)
    mv "$part/squashfs-root" "$app"
    rm -r "$part"
  fi
  packages=("$dir"/dependencies/*.lgx "$dir"/*.lgx)
  basecamp=$app/AppRun lgpm=$dir/lgpm/bin/lgpm
}
if [[ $build ]]; then download "$build"; else compile; fi
nix_build "$nixpkgs#noto-fonts-color-emoji" emoji
nix_build "$nixpkgs#unifont^out" symbols
stop_if_running

now=${build:-checkout}
before=$(cat "$profile/build" 2>/dev/null || true)
if [[ -d $profile/module_data && $now != "$before" ]]; then
  echo "Copying your data to $profile.backup"
  rm -rf "$profile.backup"
  mkdir -m 700 "$profile.backup"
  tar -C "$profile" --exclude=./builds --exclude=./modules --exclude=./plugins --exclude=./logs -c . | tar -C "$profile.backup" -x
fi
# All of ours are installed anew, so that modules that Hurdling Cats no longer has are gone. Their data stays.
rm -rf "$profile"/modules/hurdling_cats_* "$profile"/plugins/hurdling_cats_*
for package in "${packages[@]}"; do
  "$lgpm" --modules-dir "$profile/modules" --ui-plugins-dir "$profile/plugins" --allow-unsigned --file "$package" install >/dev/null
done
echo "$now" >"$profile/build"
# This build and the one before stay, to go back to without a download.
for old in "$out"/nightly-* "$out"/try-*; do
  [[ ! -d $old || ${old##*/} == "$now" || ${old##*/} == "$before" ]] || rm -rf "$old"
done

# Not every system has an emoji font, and Matrix shows emoji to compare when it verifies a device. Nor do all have
# the symbols that people put in names: Unifont has nearly every character, and is used where other fonts lack one.
cat >"$profile/fonts.conf" <<EOF
<?xml version="1.0"?>
<!DOCTYPE fontconfig SYSTEM "fonts.dtd">
<fontconfig>
  <include ignore_missing="yes">${FONTCONFIG_FILE:-/etc/fonts/fonts.conf}</include>
  <dir>$out/emoji/share/fonts</dir>
  <dir>$out/symbols/share/fonts/opentype</dir>
</fontconfig>
EOF
export FONTCONFIG_FILE=$profile/fonts.conf

echo "Profile: $profile, build: $now"
# Whether it answers, and not what it has. An address that leads nowhere may take long to fail.
nix_build "$nixpkgs#dbus^out" dbus
if timeout 5 "$out/dbus/bin/dbus-send" --session --print-reply --dest=org.freedesktop.secrets /org/freedesktop/secrets \
  org.freedesktop.DBus.Peer.Ping >/dev/null 2>&1; then
  echo "Keyring: found. The keys that encrypt your logins and messages are in it, or move there now."
else
  cat >&2 <<EOF
Keyring: NOT FOUND. Your logins and messages are barely protected on disk: the keys lie in files beside them.
  If your desktop has a keyring and this is a container, give it a way there: see "Keyring" in $home#keyring
EOF
fi
LOGOS_NO_SCHEME_REGISTER=1 exec "$basecamp" --user-dir "$profile"
