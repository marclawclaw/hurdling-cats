# shellcheck shell=bash
# What check.sh, dogfood.sh and ci/release.sh share. Sourced.
: "${repo:?the root of the repository}"

# Pinned, so that everybody and CI use the same tools.
nixpkgs=github:NixOS/nixpkgs/08188e72276848880a783b2a36619fe3766f3173

# The store path of a tool from nixpkgs.
tool() { nix build --no-link --print-out-paths "$nixpkgs#$1"; }

# The same from the nixpkgs that Basecamp 0.4.2 is built with, whose Qt, 6.9.2, our QML runs in.
basecamp_tool() { nix build --no-link --print-out-paths "github:NixOS/nixpkgs/e9f00bd893984bc8ce46c895c3bf7cac95331127#$1"; }

# The modules in scaffold.toml with this role (project or dependency, or both if not given), one a
# line: name, directory, flake output.
modules() {
  awk -F'"' -v want="${1:-}" '
    /^\[/ { name = ""; if ($0 ~ /^\[modules\./) { name = $0; gsub(/^\[modules\.|\].*/, "", name) } }
    name && /^flake *=/ { flake = $2 }
    name && /^role *=/ && (want == "" || $2 == want) {
      if (split(flake, part, /\?dir=|#/) != 3) { print "scaffold.toml: odd flake of " name > "/dev/stderr"; exit 1 }
      print name, part[2], part[3]
    }' "$repo/scaffold.toml"
}

# The commit scaffold.toml pins a [repos.<name>] to.
pinned() { awk -F'"' -v want="[repos.$1]" '/^\[/ { on = ($0 == want) } on && /^pin *=/ { print $2 }' "$repo/scaffold.toml"; }

# A flake output of this repository, as Nix takes it. Only files that git knows are built.
ours() { echo "git+file://$repo?dir=$1#$2"; }

# Whether a module's directory is kept out of releases. NO_RELEASE counts for the whole adapter.
held_back() { # directory
  local whole=$1
  [[ $1 == protocols/*/* ]] && whole=$(cut -d/ -f1,2 <<<"$1")
  [[ -n $(find "$whole" -name NO_RELEASE -print -quit) ]]
}
