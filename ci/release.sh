#!/usr/bin/env bash
# What a release consists of: the project modules of scaffold.toml, as portable packages.
#
#   ci/release.sh check [tag]    that versions agree, with the tag if given, and nothing is test-only
#   ci/release.sh build <dir>    builds the packages into dir, with SHA256SUMS and NOTES.md
#
# An adapter is left out, with its settings app, if there is a file named NO_RELEASE anywhere in protocols/<name>/.
set -euo pipefail
repo=$(cd "$(dirname "$0")/.." && pwd)
cd "$repo"
# shellcheck source=lib.sh
source ci/lib.sh
fail() { echo "error: $1" >&2; exit 1; }

test_only() { # directory
  case $1/ in protocols/mock/* | */test-ui/*) return 0 ;; esac
  [[ $(jq -r .category "$1/metadata.json") == test ]]
}
released() { modules project | while read -r name dir _; do held_back "$dir" || echo "$name $dir"; done; }

check() { # tag
  local version file name dir output listed bad=0
  complain() { echo "error: $1" >&2; bad=1; }
  version=$(jq -r .version hub/metadata.json)
  [[ -z ${1:-} || $1 == "v$version" ]] || complain "the tag is $1, but the version in hub/metadata.json is $version"
  while read -r file; do
    [[ $(jq -r .version "$file") == "$version" ]] || complain "$file does not have version $version"
  done < <(git ls-files '*metadata.json')

  listed=$(modules project)
  while read -r name dir output; do
    [[ -f $dir/metadata.json ]] || { complain "$name: no $dir/metadata.json"; continue; }
    [[ $(jq -r .name "$dir/metadata.json") == "$name" ]] || complain "$dir is not called $name"
    [[ $output == lgx ]] || complain "$name: a project module has to be #lgx, not #$output"
    test_only "$dir" && complain "$name is test-only and must not be in scaffold.toml"
  done <<<"$listed"
  while read -r dir; do
    test_only "$dir" || grep -q " $dir " <<<"$listed" || complain "$dir is not in scaffold.toml"
  done < <(git ls-files '*flake.nix' | xargs -n1 dirname)
  no_held_back released || bad=1
  return $bad
}
# Looks again, from the NO_RELEASE files that git has: none of their modules may be in what the command lists.
no_held_back() { # command
  local file name listed bad=0
  listed=$("$@")
  while read -r file; do
    for name in $(git ls-files "$(cut -d/ -f1,2 <<<"$file")/*metadata.json" | xargs jq -r .name); do
      ! grep -q "^$name\b" <<<"$listed" || { echo "error: $name must not be released: $file" >&2; bad=1; }
    done
  done < <(git ls-files '*NO_RELEASE')
  return $bad
}

build() { # directory
  local out name dir version package manifest forbidden
  mkdir -p "$1"
  out=$(cd "$1" && pwd)
  [[ -z $(ls -A "$out") ]] || fail "$1 is not empty"
  version=$(jq -r .version hub/metadata.json)
  # By name as well, whatever directory they came from. The second mock is made up by its flake.
  forbidden='^hurdling_cats_mock|_ui_backend$'
  while read -r name dir; do
    package=$(nix build --accept-flake-config --no-link --print-out-paths "$(ours "$dir" lgx-portable)" | tail -1)
    package=$(find "$package" -name '*.lgx')
    [[ -f $package ]] || fail "$name: not one package"
    manifest=$(tar -xOf "$package" manifest.json)
    jq -e --arg n "$name" --arg v "$version" '.name == $n and .version == $v and .category != "test"' <<<"$manifest" >/dev/null ||
      fail "$name: the package says $(jq -c '{name, version, category}' <<<"$manifest")"
    [[ ! $name =~ $forbidden ]] || fail "$name is test-only"
    # What a released Basecamp installs. Development packages say linux-amd64-dev and need /nix/store.
    [[ $(tar -tf "$package" | sed -n 's|^variants/\([^/]*\)/$|\1|p') == linux-amd64 ]] || fail "$name: not only linux-amd64"
    cp "$package" "$out/$name-$version.lgx"
    chmod 644 "$out/$name-$version.lgx"
  done < <(released)
  no_held_back ls "$out"
  # Once there is a key, sign here with `lgx sign`, before the checksums. See README.md.
  (cd "$out" && sha256sum ./*.lgx | sed 's|\./||' >SHA256SUMS)
  notes "$version" >"$out/NOTES.md"
}

notes() { # version
  local commit names held
  commit=$(git show -s --format=%h HEAD)
  names=$(released)
  cat <<END
Hurdling Cats $1, for Basecamp 0.4.2 on x86-64 Linux. Built from $commit.

Download the \`.lgx\` files and install them in Basecamp in this order: \`hurdling_cats_module\`,
\`hurdling_cats_ui\`, then for each protocol its \`_module\` and its \`_ui\`.

- The packages are not signed. Compare them with \`SHA256SUMS\`: \`sha256sum -c SHA256SUMS\`.
END
  if grep -q '^hurdling_cats_logos_module ' <<<"$names"; then
    echo "- Logos Chat also needs \`chat_module\` $(jq -r '.dependencies[] | select(.name? == "chat_module").version' protocols/logos/adapter/metadata.json) and the modules it depends on, which are not included."
  fi
  held=$(modules project | while read -r name dir _; do held_back "$dir" && echo "$name"; done | paste -sd' ' || true)
  [[ -z $held ]] || echo "- Not released yet: $held."
}

case ${1:-} in
  check) check "${2:-}" ;;
  build) check; build "${2:?a directory}" ;;
  *) sed -n '2,/^set/s/^# \{0,1\}//p' "$0" >&2; exit 2 ;;
esac
