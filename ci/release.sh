#!/usr/bin/env bash
# What a release consists of: the project modules of scaffold.toml, as portable packages.
#
#   ci/release.sh check [tag]    that versions agree, with the tag if given, and nothing is test-only
#   ci/release.sh build <dir>    builds the packages into dir, with licences, sources, SHA256SUMS and NOTES.md
#   ci/release.sh legal <dir>    only the licences and sources
#   ci/release.sh nightly <dir>  what `./dogfood.sh --nightly` installs: build, and all else that takes compiling
#
# An adapter is left out, with its settings app, if there is a file named NO_RELEASE anywhere in protocols/<name>/.
set -euo pipefail
repo=$(cd "$(dirname "$0")/.." && pwd)
cd "$repo"
# shellcheck source=ci/lib.sh
source ci/lib.sh
fail() { echo "error: $1" >&2; exit 1; }

test_only() { # directory
  case $1/ in protocols/mock/* | */test-ui/*) return 0 ;; esac
  [[ $(jq -r .category "$1/metadata.json") == test ]]
}
# Set for nightly builds, which also have the adapters that aren't ready for a release.
everything=
released() { modules project | while read -r name dir _; do [[ -z $everything ]] && held_back "$dir" || echo "$name $dir"; done; }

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
  [[ -z $everything ]] || return 0
  listed=$("$@")
  while read -r file; do
    for name in $(git ls-files "$(cut -d/ -f1,2 <<<"$file")/*metadata.json" | xargs jq -r .name); do
      ! grep -q "^$name\b" <<<"$listed" || { echo "error: $name must not be released: $file" >&2; bad=1; }
    done
  done < <(git ls-files '*NO_RELEASE')
  return $bad
}

# The one package of a module for a released Basecamp. Development packages say linux-amd64-dev and need /nix/store.
portable() { # directory, flake output
  local package
  package=$(nix build --accept-flake-config --no-link --print-out-paths "$(ours "$1" "$2-portable")" | tail -1)
  package=$(find "$package" -name '*.lgx')
  [[ -f $package && $(tar -tf "$package" | sed -n 's|^variants/\([^/]*\)/$|\1|p') == linux-amd64 ]] || return 1
  echo "$package"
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
    package=$(portable "$dir" lgx) || fail "$name: not one package"
    manifest=$(tar -xOf "$package" manifest.json)
    jq -e --arg n "$name" --arg v "$version" '.name == $n and .version == $v and .category != "test"' <<<"$manifest" >/dev/null ||
      fail "$name: the package says $(jq -c '{name, version, category}' <<<"$manifest")"
    [[ ! $name =~ $forbidden ]] || fail "$name is test-only"
    cp "$package" "$out/$name-$version.lgx"
    chmod 644 "$out/$name-$version.lgx"
  done < <(released)
  no_held_back ls "$out"
  legal "$out"
  # Once there is a key, sign here with `lgx sign`, before the checksums. See README.md.
  (cd "$out" && find . -type f ! -name SHA256SUMS -print0 | sort -z | xargs -0 sha256sum | sed 's|\./||' >SHA256SUMS)
  notes "$version" >"$out/NOTES.md"
}

# The modules of others come along, unlike in a release: nobody publishes these versions for a released Basecamp.
nightly() { # directory
  local out name dir output package installer
  everything=1
  build "$1"
  out=$(cd "$1" && pwd)
  mkdir "$out/dependencies" "$out/source"
  # To be published beside the rest, as nobody needs it to run the app.
  mv "$out"/*-source.tar.xz "$out/source/"
  while read -r name dir output; do
    package=$(portable "$dir" "$output") || fail "$name: not one package"
    cp "$package" "$out/dependencies/$name.lgx"
  done < <(modules dependency)
  cp -r "$(nix build --accept-flake-config --no-link --print-out-paths "$(ours protocols/logos/adapter dependency-licences)")" "$out/dependencies/licences"
  installer=$(nix build --accept-flake-config --no-link --print-out-paths "github:logos-co/logos-package-manager/$(pinned lgpm)#cli-bundle-dir")
  cp -r "$installer" "$out/lgpm"
  [[ -z $(find "$out/lgpm" -lname '/*') ]] || fail "lgpm needs files outside its package"
  chmod -R u+w "$out/dependencies" "$out/lgpm"
  git rev-parse HEAD >"$out/COMMIT"
  # Read by dogfood.sh, so that a build brings the Basecamp it is for.
  cp ci/basecamp.sha256 "$out/BASECAMP"
  (cd "$out" && find . -type f ! -name SHA256SUMS ! -path './source/*' -print0 | sort -z | xargs -0 sha256sum | sed 's|\./||' >SHA256SUMS)
}

# What the licences of the code in the packages ask for: the notices of every crate, and for an adapter
# under the AGPL or with libraries under the LGPL (it has a LICENSE of its own) its licence and complete source. The source goes along
# with the package, because a link to a private repository would not do.
legal() { # directory
  local out=$1 version name dir whole vendor sdk stage texts
  version=$(jq -r .version hub/metadata.json)
  from() { nix build --impure --no-link --print-out-paths --file ci/sources.nix --argstr nixpkgs "$nixpkgs" --argstr adapter "$repo/$1" "$2"; }
  {
    echo "The packages contain this code by others. Crates under the MPL-2.0 are unchanged; their source is at"
    echo "https://crates.io/crates/<name>/<version>/download. matrix-sdk is changed, as its HURDLING-CATS.md says."
    echo "Every package also has OpenSSL, under the Apache-2.0, and Boost, under the BSL-1.0, both unchanged."
    while read -r name dir; do
      [[ -f $dir/rust-lib/Cargo.lock ]] || continue
      vendor=$(from "$dir" vendor) sdk=$(from "$dir" sdk)
      printf '\n######## %s\n' "$name"
      notices "$sdk" "$vendor"/*/ "$dir"/rust-lib/matrix-sdk
    done < <(released)
    # For the crates that come without a text of their own.
    texts=$(tool spdx-license-list-data.text)/text
    for name in MIT Apache-2.0 BSL-1.0 BSD-3-Clause ISC Zlib MPL-2.0 LGPL-3.0-only GPL-3.0-only LGPL-2.1-only; do printf '\n######## The text of %s\n' "$name"; cat "$texts/$name.txt"; done
  } >"$out/THIRD-PARTY-LICENCES.txt"
  while read -r name dir; do
    whole=$(cut -d/ -f1,2 <<<"$dir")
    [[ $dir == */adapter && -f $whole/LICENSE ]] || continue
    vendor=$(from "$dir" vendor) sdk=$(from "$dir" sdk)
    stage=$(mktemp -d)/$name-$version-source
    mkdir "$stage"
    git archive HEAD "$whole" interface LICENSE-MIT LICENSE-APACHE-v2 | tar -x -C "$stage"
    cp -rL "$vendor" "$stage/vendor"
    cp -r "$sdk" "$stage/logos-rust-sdk"
    chmod -R u+w "$stage"
    cat >"$stage/SOURCE.md" <<END
The complete source of \`$name-$version.lgx\` and its settings app, built from commit $(git rev-parse HEAD).

- \`$whole/\` and \`interface/\` are ours. To build, make a git repository of this directory (Nix builds
  only files that git knows), then run \`nix build ./$dir#lgx-portable\` and the same for the settings app.
- \`vendor/\` has every crate in \`$dir/rust-lib/Cargo.lock\`, and \`logos-rust-sdk/\` the Logos SDK. Nix
  fetches the same by itself, and the build tools, as the \`flake.lock\` files pin them.
END
    tar --sort=name --owner=0 --group=0 --numeric-owner --mtime=@0 -C "$(dirname "$stage")" -c "${stage##*/}" |
      xz -T0 >"$out/$name-$version-source.tar.xz"
    cp "$whole/LICENSE" "$out/$name-LICENSE.txt"
  done < <(released)
}
notices() { # directories of crates
  local crate file found
  for crate; do
    crate=${crate%/}
    [[ -f $crate/Cargo.toml ]] || continue
    printf '\n==== %s\n' "$(crate_line "$crate/Cargo.toml")"
    found=
    while read -r file; do printf -- '---- %s\n' "${file#"$crate"/}"; cat "$file"; echo; found=1; done < <(
      find -L "$crate" -maxdepth 2 -type f \( -iname 'licen[sc]e*' -o -iname 'copying*' -o -iname 'notice*' -o -iname 'copyright*' \) ! -name '*.rs' | sort)
    [[ $found ]] || echo "(comes without the text of its licence: see the end)"
  done
}
crate_line() { # Cargo.toml
  awk -F' *= *' '/^\[/ { on = ($0 == "[package]") } on && /^(name|version|license|repository) *=/ { gsub(/"/, "", $2); v[$1] = $2 }
    END { print v["name"], v["version"] "," , v["license"] ",", v["repository"] }' "$1"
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
    echo "- Logos Chat also needs \`phi_chat_module\` $(jq -r '.dependencies[] | select(.name? == "phi_chat_module").version' protocols/logos/adapter/metadata.json) and the modules it depends on, which are $([[ $everything ]] && echo 'in `dependencies`' || echo 'not included')."
  fi
  if grep -q '^hurdling_cats_signal_module ' <<<"$names"; then
    echo "- The Signal packages are under the AGPL-3.0, unlike the others: see \`hurdling_cats_signal_module-LICENSE.txt\`. Their source is \`hurdling_cats_signal_module-$1-source.tar.xz\`. Whoever passes them on has to pass that on too. Not made, supported or endorsed by Signal."
  fi
  if grep -q '^hurdling_cats_freenet_module ' <<<"$names"; then
    echo "- The Freenet adapter contains libraries under the LGPL: see \`hurdling_cats_freenet_module-LICENSE.txt\`. Its source, to build it with other versions of them, is \`hurdling_cats_freenet_module-$1-source.tar.xz\`. Whoever passes the adapter on has to pass both on too. Not made, supported or endorsed by the Freenet project."
    echo "- Freenet also needs \`freenet_node_module\`${everything:+, in \`dependencies\`,} from https://github.com/marclawclaw/freenet-logos-module$([[ $everything ]] || echo ", which is not included"). It contains Freenet's own program, under the AGPL-3.0, with its licence. Its README says where the source is."
  fi
  if grep -q '^hurdling_cats_ratspeak_module ' <<<"$names"; then
    echo "- Ratspeak also needs \`ratspeak_node_module\`${everything:+, in \`dependencies\`,} from https://github.com/marclawclaw/ratspeak-logos-module$([[ $everything ]] || echo ", which is not included"). It contains Ratspeak's own program, with its licences: **that package is for non-commercial use only**. Not made, supported or endorsed by the Ratspeak project."
  fi
  echo "- What the packages contain by others, and its licences: \`THIRD-PARTY-LICENCES.txt\`."
  held=$(modules project | while read -r name dir _; do held_back "$dir" && echo "$name"; done | paste -sd' ' || true)
  [[ -z $held ]] || echo "- Not ready for a release${everything:+, but in here to be tried}: $held."
}

case ${1:-} in
  check) check "${2:-}" ;;
  build) check; build "${2:?a directory}" ;;
  nightly) check; nightly "${2:?a directory}" ;;
  legal) mkdir -p "${2:?a directory}"; legal "$(cd "$2" && pwd)" ;;
  *) sed -n '2,/^set/s/^# \{0,1\}//p' "$0" >&2; exit 2 ;;
esac
