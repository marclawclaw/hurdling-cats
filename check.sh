#!/usr/bin/env bash
# Runs the checks that CI runs.
#
#   ./check.sh                  everything, in three lanes at once that use about 6 cores together
#   ./check.sh quick            scripts, workflows, module list, formatting, licences, advisories, QML tests
#   ./check.sh rust [group...]  clippy, tests and live tests of the crates that build without Nix
#   ./check.sh nix [group...]   every #lgx package, and the hub with two mocks in a Logos daemon
#   ./check.sh changed [commit] for CI: the groups that differ from the commit, or all, as JSON
#
# A group is an adapter by its directory in protocols/, or "core" for everything else. New adapters are
# found by themselves. Needs Nix with flakes, Cargo, jq and shellcheck. JOBS is how many cores a part may
# use. Nix builds only files that git knows.
set -uo pipefail
repo=$(cd "$(dirname "$0")" && pwd)
cd "$repo" || exit 1
# shellcheck source=ci/lib.sh
source ci/lib.sh
export JOBS=${JOBS:-6} CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$repo/target}
export CARGO_BUILD_JOBS=$JOBS

failed=()
# Runs a command, and carries on if it fails.
try() {
  echo "== $*"
  "$@" || { failed+=("$*"); echo "== FAILED: $*"; }
}
finish() {
  ((${#failed[@]} == 0)) && return
  printf 'FAILED: %s\n' "${failed[@]}" >&2
  exit 1
}

group_of() { # directory
  local name
  case $1 in
    protocols/mock/*) echo core ;;
    protocols/*) name=${1#protocols/}; echo "${name%%/*}" ;;
    experiments/*) name=${1#experiments/}; name=${name%%/*}; [[ -d protocols/$name ]] && echo "$name" || echo core ;;
    *) echo core ;;
  esac
}
in_group() { while read -r dir; do [[ $(group_of "$dir") == "$1" ]] && echo "$dir"; done; return 0; }
groups_of() { while read -r dir; do group_of "$dir"; done | sort -u; }
crates() { git ls-files interface/Cargo.toml '*/rust-lib/core/Cargo.toml' 'experiments/*/Cargo.toml' | xargs -n1 dirname; }
flakes() { git ls-files '*flake.nix' | xargs -n1 dirname; }

formatted() { (cd "$1" && cargo fmt --check >/dev/null) || { echo "run cargo fmt in $1"; return 1; }; }
dependencies() { # crate
  local rules=deny.toml own
  own=protocols/$(group_of "$1")/deny.toml
  [[ -f $own ]] && rules=$own
  "$deny" --config "$rules" --manifest-path "$1/Cargo.toml" --locked check --hide-inclusion-graph -A license-not-encountered
}
# The lock files that packages are built with, which cargo-deny can't read: they need the builder's SDK.
shipped_lock() { "$audit" audit --quiet --file "$1"; }
quick() {
  local dir lock qt svg deny audit
  try bash -c "git ls-files '*.sh' | xargs shellcheck -x -S warning"
  # Without shellcheck, whose notes on style would fail it.
  try "$(tool actionlint)/bin/actionlint" -shellcheck=
  try ci/release.sh check
  deny=$(tool cargo-deny)/bin/cargo-deny
  for dir in $(crates); do
    try formatted "$dir"
    # The experiments never ship.
    [[ $dir == experiments/* ]] || try dependencies "$dir"
  done
  audit=$(tool cargo-audit)/bin/cargo-audit
  for lock in $(git ls-files '*/rust-lib/Cargo.lock' ':!*/test-ui/*'); do try shipped_lock "$lock"; done
  # Basecamp's own, as a newer Qt hides what crashes in it.
  qt=$(basecamp_tool qt6.qtdeclarative) svg=$(basecamp_tool qt6.qtsvg)
  for dir in $(git ls-files '*/tests/run.sh'); do
    try env PATH="$qt/bin:$PATH" QT_PLUGIN_PATH="$svg/lib/qt-6/plugins" "$dir" -import "$qt/lib/qt-6/qml" -silent
  done
}

clippy() { (cd "$1" && cargo clippy --quiet --locked --all-targets --all-features -- -D warnings); }
tests() { (cd "$1" && cargo test --quiet --locked --all-features); }
rust() {
  local group dir protobuf
  # With its include files, which distributions package apart. libsignal looks for it in PATH only.
  protobuf=$(tool protobuf)
  export PATH=$protobuf/bin:$PATH PROTOC=$protobuf/bin/protoc PROTOC_INCLUDE=$protobuf/include
  # shellcheck disable=SC2046
  (($#)) || set -- $(crates | groups_of)
  for group; do
    for dir in $(crates | in_group "$group"); do try clippy "$dir"; try tests "$dir"; done
    [[ -x experiments/$group/live.sh ]] && try "experiments/$group/live.sh"
  done
}

package() { nix build --accept-flake-config --no-link --print-out-paths --max-jobs 1 --cores "$JOBS" "$(ours "$1" "$2")"; }
lgx() { local out; out=$(package "$@") && echo "$out"/*.lgx; }
hub_in_logos() {
  local ctl
  ctl=$(nix build --accept-flake-config --no-link --print-out-paths github:logos-co/logos-logoscore-cli/0.4.0#ctl) &&
    HUB=$(lgx hub lgx) && TEST_UI=$(lgx hub test-ui-lgx) &&
    MOCK=$(lgx protocols/mock/adapter lgx) && MOCK2=$(lgx protocols/mock/adapter lgx2) &&
    LOGOSCTL=$ctl/bin/logosctl HUB=$HUB TEST_UI=$TEST_UI MOCK=$MOCK MOCK2=$MOCK2 hub/try-in-logos.sh
}
nix_builds() {
  local group dir
  # shellcheck disable=SC2046
  (($#)) || set -- $(flakes | groups_of)
  for group; do
    for dir in $(flakes | in_group "$group"); do
      try package "$dir" lgx
      [[ $dir == protocols/mock/* ]] && try package "$dir" lgx2
    done
    [[ $group == core ]] && try hub_in_logos
  done
}

# {"rust": [{"group", "crates"}], "nix": [group]}, with crates as rust-cache wants them.
changed() {
  local files file rust="" nix="" group list
  local all_rust all_nix
  all_rust=$(crates | groups_of) all_nix=$(flakes | groups_of)
  if [[ ${1:-} ]]; then files=$(git diff --name-only --no-renames "$1" HEAD) || exit 1; else files=check.sh; fi
  while read -r file; do
    case $file in
      check.sh | ci/lib.sh | .github/workflows/ci.yml | interface/*) rust+=" $all_rust" nix+=" $all_nix" ;;
      deny.toml | protocols/*/deny.toml | *.md | */tests/*.qml | */settings/tests/* | ui/tests/*) ;;
      experiments/*) rust+=" $(group_of "$file")" ;;
      */rust-lib/core/* | */rust-lib/matrix-sdk/*) rust+=" $(group_of "$file")" nix+=" $(group_of "$file")" ;;
      hub/* | ui/* | protocols/*) nix+=" $(group_of "$file")" ;;
    esac
  done <<<"$files"
  # Only groups that still exist: a deleted adapter has nothing to build.
  only() { comm -12 <(xargs -n1 <<<"$1" | sort -u) <(sort -u <<<"$2"); }
  for group in $(only "$rust" "$all_rust"); do
    list=$(crates | in_group "$group" | while read -r dir; do echo "$dir -> $(realpath -m --relative-to="$dir" target)"; done)
    jq -nc --arg group "$group" --arg crates "$list" '{$group, $crates}'
  done | jq -sc '"rust=\(.)"' -r
  only "$nix" "$all_nix" | jq -Rnrc '"nix=\([inputs | select(. != "")])"'
}

everything() {
  local logs part pids=() bad=0
  logs=$(mktemp -d)
  echo "Logs: $logs"
  export JOBS=3
  for part in quick rust nix; do "$repo/check.sh" $part >"$logs/$part" 2>&1 & pids+=($!); done
  for part in quick rust nix; do
    if wait "${pids[0]}"; then echo "$part: ok"; else bad=1; echo "$part:"; grep '^FAILED: ' "$logs/$part" || tail "$logs/$part"; fi
    pids=("${pids[@]:1}")
  done
  exit $bad
}

part=${1:-everything}
(($#)) && shift
case $part in
  everything) everything ;;
  quick) quick; finish ;;
  rust) rust "$@"; finish ;;
  nix) nix_builds "$@"; finish ;;
  changed) changed "$@" ;;
  *) sed -n '2,/^set/s/^# \{0,1\}//p' "$0" >&2; exit 2 ;;
esac
