#!/usr/bin/env bash
# Runs the real code of the UI and of every adapter through all orders of events up to a length, and looks whether
# a message ever becomes read without the person having read it.
#
#   ./check.sh [check...]             the rule, the known findings, and what changed since the last sync
#   ./check.sh self-test [check...]   whether the checks still catch deliberate mistakes in the code
#   ./check.sh drift                  only what changed in the code
#
# The checks are ui, discord, logos, signal and matrix; without any, all of them. Works on a copy of the files as
# they are now, committed or not, in target/verify-read-by-person. LENGTH=<n> tries longer orders.
# Exit status: 0 as expected, 1 a new way to break the rule, 2 a check itself is broken, 3 a known finding is gone.
# Needs Nix, jq and Cargo. Takes about a minute, and the first time several, to build.
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd)
repo=$(git -C "$here" rev-parse --show-toplevel) || exit 2
cd "$repo" || exit 2
# shellcheck source=/dev/null
source ci/lib.sh
base=$repo/target/verify-read-by-person tree=$repo/target/verify-read-by-person/tree logs=$repo/target/verify-read-by-person/logs
all=(ui discord logos signal matrix)
worst=0
# A broken check outweighs a broken rule, and that outweighs a finding that is gone.
result() {
  local first
  for first in 2 1 3 0; do (($1 == first || worst == first)) && { worst=$first; return; }; done
}

drift() {
  local sync files
  # shellcheck disable=SC2016 # The backquotes are those of the file.
  sync=$(sed -n 's/^Sync commit: `\([0-9a-f]*\)`.*/\1/p' "$here/SKILL.md")
  # shellcheck disable=SC2016
  mapfile -t files < <(sed -n 's/^Covered file: `\(.*\)`.*/\1/p' "$here/SKILL.md")
  if [[ -z $sync || ${#files[@]} == 0 ]] || ! git cat-file -e "$sync^{commit}" 2>/dev/null; then
    echo "DRIFT UNKNOWN: SKILL.md names no commit or files that this repository has."
    return 2
  fi
  if git diff --quiet "$sync" -- "${files[@]}"; then
    echo "The covered files are as they were at ${sync:0:7}."
  else
    echo "CHANGED since ${sync:0:7}. The checks ran the code as it is now, but may not know of new events:"
    git diff --stat "$sync" -- "${files[@]}"
    echo "See \"When the code changed\" in SKILL.md."
  fi
}

# Where the source of a check is.
sources() {
  case $1 in
    ui) echo ui ;;
    matrix) echo interface protocols/matrix/adapter/rust-lib experiments/matrix ;;
    *) echo interface "protocols/$1/adapter/rust-lib" ;;
  esac
}
# Only touches what differs, so that Cargo builds only that.
put() { # from to
  [[ -L $1 || -L $2 ]] || cmp -s "$1" "$2" || { mkdir -p "$(dirname "$2")" && cp "$1" "$2"; } || return
  [[ ! -L $1 || -L $2 ]] || { mkdir -p "$(dirname "$2")" && cp -P "$1" "$2"; }
}
copy() { # check
  local file from=$here/checks core=protocols/$1/adapter/rust-lib/core made
  made=$(mktemp)
  # shellcheck disable=SC2046
  while read -r file; do
    # world.rs gets its own copy below.
    [[ ! -e $file && ! -L $file || $1/$file == "discord/$core/src/world.rs" ]] || put "$file" "$tree/$1/$file" || return
  done < <(git ls-files --cached --others --exclude-standard -- $(sources "$1"))
  case $1 in
    ui) cp "$from/tst_ui.qml" "$tree/ui/ui/tests/tst_read_by_person.qml" ;;
    discord)
      { cat "$core/src/world.rs"; printf '\n#[cfg(test)]\n#[path = "read_by_person.rs"]\nmod read_by_person;\n'; } >"$made"
      put "$made" "$tree/discord/$core/src/world.rs"
      put "$from/judge.rs" "$tree/discord/$core/src/judge.rs"
      put "$from/discord.rs" "$tree/discord/$core/src/read_by_person.rs"
      ;;
    matrix)
      put "$from/judge.rs" "$tree/matrix/experiments/matrix/tests/judge.rs"
      put "$from/matrix.rs" "$tree/matrix/experiments/matrix/tests/read_by_person.rs"
      ;;
    *)
      # After the adapter's own tests, whose stand-in for the network it uses.
      sed 's,^//!,//,' "$core/tests/adapter.rs" "$from/$1.rs" >"$made"
      put "$from/judge.rs" "$tree/$1/$core/tests/judge.rs"
      put "$made" "$tree/$1/$core/tests/read_by_person.rs"
      ;;
  esac
  rm "$made"
}

in_core() { cd "$tree/$1/protocols/$1/adapter/rust-lib/core" && cargo test --quiet --locked "${@:2}" read_only_by_the_person -- --nocapture; }
ui_part() { # number of
  local file=$tree/ui/ui/tests/tst_read_by_person_$1.qml
  sed "s,: [0-9]* // LENGTH$,: ${LENGTH:-4},; s,: [0-9]* // WORKER$,: $1,; s,: [0-9]* // WORKERS$,: $2," "$tree/ui/ui/tests/tst_read_by_person.qml" >"$file"
  QT_QPA_PLATFORM=offscreen "$qt/bin/qmltestrunner" -import "$qt/lib/qt-6/qml" -import "$design/src/qml" -input "$file"
}
run() { # check
  local n parts=8 pids=() bad=0
  export CARGO_TARGET_DIR=$base/build/$1
  case $1 in
    ui)
      for ((n = 0; n < parts; n++)); do ui_part "$n" "$parts" >"$logs/ui.$n" 2>&1 & pids+=($!); done
      for n in "${pids[@]}"; do wait "$n" || bad=1; done
      cat "$logs"/ui.[0-9]
      return "$bad"
      ;;
    discord) (in_core discord --release --lib) ;;
    matrix)
      # Built first, so that the server isn't kept waiting.
      (cd "$tree/matrix/experiments/matrix" && cargo test --quiet --locked --test read_by_person --no-run &&
        TUWUNEL_DB_POOL_WORKERS=4 ./homeserver.sh cargo test --quiet --locked --test read_by_person -- --ignored --nocapture)
      ;;
    *) (in_core "$1" --test read_by_person) ;;
  esac
}
run_logged() { run "$1" >"$logs/$1" 2>&1; echo $? >"$logs/$1.status"; }

# The breaks a check found, one a line: who and the order of events, and what was seen. Shortest first, and without
# those that hold a shorter one with the same end: the parts of a check that run side by side don't know of each other.
breaks() {
  sed -n 's/^BREAK\t//p' "$logs/$1" | awk -F'\t' '{ print split($1, s, "|") "\t" $0 }' | sort -t$'\t' -k1,1n -k2 | cut -f2- | awk -F'\t' '
    {
      who = $1; sub(/: .*/, "", who); n = split(substr($1, length(who) + 3), step, "|"); held = 0
      for (w = 1; w <= ways[who, step[n]] && !held; w++) {
        m = split(way[who, step[n], w], old, "|"); at = 1
        for (i = 1; i <= n; i++) if (at <= m && step[i] == old[at]) at++
        held = at > m
      }
      if (!held) { way[who, step[n], ++ways[who, step[n]]] = substr($1, length(who) + 3); print }
    }'
}
finding() { # check order
  local check number pattern
  while IFS=$'\t' read -r check number pattern; do
    [[ $check == "$1" && $2 =~ $pattern ]] && { echo "$number"; return; }
  done < <(grep -v '^#' "$here/findings.tsv")
  return 1
}
ran() { # check
  local tried
  tried=$(sed -n 's/^TRIED\t//p' "$logs/$1" | awk -F'\t' '{ n += $2; if ($4 == 0) idle = 1 } END { print idle ? 0 : n + 0 }')
  if [[ $(cat "$logs/$1.status") != 0 || $tried == 0 ]]; then
    echo "THE CHECK IS BROKEN: $1. The end of $logs/$1:" >&2
    tail -n 25 "$logs/$1" >&2
    return 2
  fi
  echo "$tried"
}
way() { tr '|' '\n' <<<"$1" | awk '{ print "   " NR ". " toupper(substr($0, 1, 1)) substr($0, 2) "." }'; }

report() { # check
  local tried order seen number pattern check new=0 orders=() known=()
  tried=$(ran "$1") || { result 2; return; }
  while IFS=$'\t' read -r order seen; do
    orders+=("$order")
    if number=$(finding "$1" "$order"); then
      known+=("$number")
      [[ ${VERBOSE:-} ]] && { echo "Finding $number, ${order%%: *}:"; way "${order#*: }"; echo "   => $seen"; }
      continue
    fi
    new=1
    echo "BROKEN in a new way: ${order%%: *}"
    way "${order#*: }"
    echo "   => $seen"
  done < <(breaks "$1")
  ((new)) && result 1
  number=$(printf '%s\n' "${known[@]}" | sort -un | paste -sd' ')
  ((new)) || echo "$1: nothing new in $tried orders.${number:+ Known findings still there: $number.}"
  while IFS=$'\t' read -r check number pattern; do
    [[ $check == "$1" ]] || continue
    # Not through a pipe, which grep closes at the first match.
    grep -Eq -- "$pattern" <<<"$(printf '%s\n' "${orders[@]}")" && continue
    echo "GONE from $1: finding $number. If the code was fixed, see \"When a finding is fixed\" in SKILL.md."
    result 3
  done < <(grep -v '^#' "$here/findings.tsv")
}

# Deliberate mistakes: file, what is there, and what is put in its place.
mistakes() {
  local core=protocols/$1/adapter/rust-lib/core/src
  case $1 in
    ui)
      echo "what flashed by counts|ui/qml/HurdlingCats/Timeline.qml|markRead(Math.min(indexOf(was), indexOf(newestShown)))|markRead(indexOf(newestShown))"
      # This one and "what is fetched is read" end like known findings, and must not pass for them.
      echo "opening reads|ui/qml/HurdlingCats/Timeline.qml|        loaded = true|        loaded = true; if (first) markRead(list.length - 1)"
      echo "half a second is enough|ui/qml/HurdlingCats/Store.qml|if (time - _sampled < 1000)|if (time - _sampled < 400)"
      ;;
    discord)
      echo "what arrives is read|$core/world.rs|c.message_count += 1;|c.message_count += 1; self.saved.read.insert(home, m.id);"
      echo "what is fetched is read|$core/world.rs|(t.fetched, t.complete) = (Some(era), end);|(t.fetched, t.complete) = (Some(era), end); if let Some(last) = t.held.keys().next_back().copied() { self.saved.read.insert(id, last); }"
      echo "a bot reads past the message it was told|$core/world.rs|self.saved.read.insert(place.id, id);|self.saved.read.insert(place.id, Id(u64::MAX >> 1));"
      ;;
    logos) echo "reading counts until now|$core/adapter.rs|let at = found.map_or(0, \|m\| m.timestamp_ms);|let at = found.map_or(0, \|_\| now_ms());" ;;
    signal) echo "an edit makes it read|$core/chats.rs|\"UPDATE messages SET body = ? WHERE|\"UPDATE messages SET unread = 0, body = ? WHERE" ;;
    matrix) echo "reading goes to the end|$core/session.rs|let last = view.position(key).ok_or_else(|let last = view.position(key).map(\|_\| view.items.len() - 1).ok_or_else(" ;;
  esac
}
self_test() { # check
  local line name file old new order seen caught bad=0
  while IFS= read -r line; do
    line=${line//\\|/$'\x01'}
    IFS='|' read -r name file old new <<<"$line"
    old=${old//$'\x01'/|} new=${new//$'\x01'/|}
    copy "$1" || return 2
    OLD=$old NEW=$new awk '
      { at = index($0, ENVIRON["OLD"]) }
      at { n++; $0 = substr($0, 1, at - 1) ENVIRON["NEW"] substr($0, at + length(ENVIRON["OLD"])) }
      { print } END { exit n != 1 }' "$tree/$1/$file" >"$logs/$1.changed" || { echo "NO PLACE for the mistake \"$name\" in $file"; bad=2; continue; }
    cp "$logs/$1.changed" "$tree/$1/$file"
    run_logged "$1"
    caught=
    if ran "$1" >/dev/null; then
      while IFS=$'\t' read -r order seen; do
        finding "$1" "$order" >/dev/null || caught=${caught:-$order}
      done < <(breaks "$1")
      if [[ $caught ]]; then echo "caught: $name (${caught})"; else echo "MISSED: $name"; bad=2; fi
    else
      bad=2
    fi
  done < <(mistakes "$1")
  copy "$1" || return 2
  return "$bad"
}

mode=check
case ${1:-} in
  drift) drift; exit ;;
  self-test) mode=self-test; shift ;;
esac
for check; do
  [[ " ${all[*]} " == *" $check "* ]] || { sed -n '2,13p' "$0"; exit 2; }
done
(($#)) || set -- "${all[@]}"
mkdir -p "$logs"
exec 9>"$base/lock"
flock -n 9 || { echo "Another run is under way. Waiting for it."; flock 9; }

# From the nixpkgs that ci/lib.sh pins, except the design system, which is the one the UI's tests take.
for check; do
  case $check in
    ui)
      qt=$(tool qt6.qtdeclarative) && svg=$(tool qt6.qtsvg) || exit 2
      export QT_PLUGIN_PATH=$svg/lib/qt-6/plugins
      design=${LOGOS_DESIGN_SYSTEM:-$(nix flake prefetch --json "$(grep -o 'github:logos-co/logos-design-system/[0-9a-f]*' ui/tests/run.sh)" | jq -r .storePath)}
      [[ $design ]] || exit 2
      ;;
    signal) protobuf=$(tool protobuf) || exit 2
      export PATH=$protobuf/bin:$PATH PROTOC=$protobuf/bin/protoc PROTOC_INCLUDE=$protobuf/include ;;
    matrix) TUWUNEL=$(tool matrix-tuwunel)/bin/tuwunel || exit 2; export TUWUNEL ;;
  esac
done

if [[ $mode == self-test ]]; then
  pids=()
  for check; do self_test "$check" >"$logs/$check.self-test" 2>&1 & pids+=("$!"); done
  for pid in "${pids[@]}"; do wait "$pid"; result $?; done
  for check; do sed "s/^/$check: /" "$logs/$check.self-test"; done
  exit "$worst"
fi
for check; do rm -f "$logs/$check"*; copy "$check" || exit 2; done
for check; do run_logged "$check" & done
drift
result $?
wait
for check; do report "$check"; done
exit "$worst"
