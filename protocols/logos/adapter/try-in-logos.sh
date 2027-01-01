#!/usr/bin/env bash
# Two people chatting, each with a Logos daemon that runs the hub, this adapter and the real
# chat_module, over a public Logos network with throwaway identities; then one restarts, and who is
# refused. Needs LOGOSCTL and these .lgx files: HUB and TEST_UI (.#lgx and .#test-ui-lgx of hub/),
# LOGOS and LOGOS_UI (the same of this flake), and CHAT, DELIVERY, RLN, RLN_LEZ and ALLOCATION (its
# .#phi_chat_module-lgx, .#delivery_module-lgx, .#rln_module-lgx, .#rln_lez_module-lgx and
# .#membership_allocation_client_module-lgx). NETWORK is the preset, logos.dev unless set. GROUP=1
# adds a group, which takes about three minutes more. KEEP=1 leaves the daemons' files behind.
set -euo pipefail
A=hurdling_cats_logos_module
network=${NETWORK:-logos.dev}
root=$(mktemp -d)
ctl() { local who=$1; shift; HOME="$root/$who/home" "$LOGOSCTL" --json --config-dir "$root/$who/logos" "$@"; }
stop() {
  for who in alice bob; do ctl $who daemon stop >/dev/null 2>&1 || true; done
  [[ ${KEEP:-} ]] && echo "kept $root" >&2 || rm -rf "$root"
}
trap stop EXIT
fail() { echo "FAILED: $1" >&2; tail -n 15 "$root"/*/logos/logs/daemon.log | cut -c1-300 >&2; exit 1; }
call() { ctl "$@" | jq -r .result; }

# As the hub's app, or the adapter's settings app: who, a method, then JSON arguments.
args() { echo "json:$(jq -nc '$ARGS.positional | tojson' --jsonargs -- "$@")"; }
ask() { local who=$1 method=$2; shift 2; call "$who" call hurdling_cats_ui_backend hub "$method" "$(args "$@")"; }
set_up() { local who=$1 method=$2; shift 2; call "$who" call hurdling_cats_logos_ui_backend adapter "$method" "$(args "$@")"; }
good() { jq -c 'if has("ok") then .ok else error end' <<<"$1" 2>/dev/null || fail "$2: $1"; }
ok() { local reply; reply=$(ask "$@"); good "$reply" "$1 $2"; }
until_true() { # seconds, what, jq condition, then a command that answers a reply
  local end=$((SECONDS + $1)) what=$2 test=$3 reply=; shift 3
  until reply=$("$@"); jq -e ".ok | $test" <<<"$reply" >/dev/null 2>&1; do
    ((SECONDS < end)) || fail "never $what: ${reply:0:900}"
    sleep 0.5
  done
}
str() { jq -nc --arg s "$1" '$s'; }
place() { jq -nc --arg m $A --arg a "${address[$1]}" --arg c "$2" '{module: $m, account: $a, conversation: $c} | tojson'; }
message() { # who, text
  jq -nc --arg r "$(ok "$1" adapters | jq -r --arg m $A '.[] | select(.module == $m).accounts[0].run')" --arg t "$2" \
    '{type: "send", text: $t, reply_to: null, request: $t, run: $r} | tojson'
}
say() { ok "$1" act "$(place "$1" "$2")" "$(message "$1" "$3")" | jq -r .; }
window() { ask "$1" window "$(place "$1" "$2")" '""' 50; }
reads() { until_true 120 "$1 reads '$3'" "any(.messages[]; .body.value.plain? == \"$3\")" window "$1" "$2"; }
chats() { ask "$1" conversations; }
has_chat() { until_true 120 "$1 has the chat" "any(.[]; .place.conversation == \"$2\")" chats "$1"; }
dump() { window "$1" "$2" | jq -r '.ok.messages[] | "   \(if .sender.me then "me  " else "them" end) \(.sent.type // "-") \(.body.value.plain)"'; }
took() { echo "   ($((SECONDS - mark)) s)"; mark=$SECONDS; }

load() { for module in hurdling_cats_ui_backend hurdling_cats_logos_ui_backend; do ctl "$1" module load $module >/dev/null || fail "load $module"; done; }
online() { until_true 90 "$1 online" '.connection.type == "online" and .address != null' set_up "$1" settings; }

mark=$SECONDS
for who in alice bob; do
  mkdir -p "$root/$who/home"
  ctl $who daemon start --detach >/dev/null
  for lgx in "$DELIVERY" "$RLN" "$RLN_LEZ" "$ALLOCATION" "$CHAT" "$HUB" "$TEST_UI" "$LOGOS" "$LOGOS_UI"; do
    ctl $who install "$lgx" -y >/dev/null || fail "install $lgx"
  done
  load $who
done

echo "-- start both accounts on $network"
declare -A address
for who in alice bob; do
  until_true 20 "$who's adapter is up" '.running == false' set_up $who settings
  good "$(set_up $who start "$(str "$network")")" start >/dev/null
  online $who
  address[$who]=$(set_up $who settings | jq -r .ok.address)
  ok $who connect_adapter "$(str $A)" >/dev/null
  until_true 20 "$who's account in the hub" 'any(.[].accounts[]; .state.type == "online")' ask $who adapters
done
took

echo "-- nobody else may ask"
code() { jq -r '.error.code'; }
for method in accounts settings provider_info; do
  [[ $(call alice call $A $method | code) == not_allowed ]] || fail "logosctl may call $method"
done
[[ $(call alice call $A start logos.dev | code) == not_allowed ]] || fail "logosctl may start the account"
for method in accounts provider_info; do
  [[ $(set_up alice $method | code) == not_allowed ]] || fail "the settings app may call $method"
done
[[ $(set_up alice window "$(str "${address[alice]}")" '"x"' '""' 1 | code) == not_allowed ]] || fail "the settings app may read chats"

echo "-- chat"
# A chat is named after the other person, so each side has its own name for it.
chat_with_bob=$(ok alice open_chat "$(str $A)" "$(str "${address[alice]}")" "$(str "${address[bob]}")" | jq -r 'if type == "object" then .conversation else . end')
[[ $(say alice "$chat_with_bob" "hello from the marmalade cat") ]]
chat=p-${address[alice]}
has_chat bob "$chat"; reads bob "$chat" "hello from the marmalade cat"
[[ $(say bob "$chat" "hello from the tortoiseshell") ]]
reads alice "$chat_with_bob" "hello from the tortoiseshell"
until_true 10 "bob has one unread" "any(.[]; .place.conversation == \"$chat\" and .conversation.unread == 1)" chats bob
dump alice "$chat_with_bob"
took

if [[ ${GROUP:-} ]]; then
  echo "-- group"
  group=$(ok alice create_group "$(str $A)" "$(str "${address[alice]}")" '"Cats"' | jq -r 'if type == "object" then .conversation else . end')
  until_true 60 "group made" "any(.[]; .place.conversation == \"$group\" and .conversation.invites == \"addresses\")" chats alice
  ok alice invite "$(place alice "$group")" "$(jq -nc --arg b "${address[bob]}" '[$b] | tojson')" >/dev/null
  members() { ask alice members "$(place alice "$group")"; }
  until_true 60 "bob joining" 'any(.[]; .name // "" | contains("(joining"))' members
  until_true 300 "bob joined" "any(.[]; .place.conversation == \"$group\")" chats bob
  until_true 60 "applied" 'length == 2 and all(.[]; .name // "" | contains("(joining") | not)' members
  [[ $(say alice "$group" "a marmalade group") ]]; reads bob "$group" "a marmalade group"
  [[ $(say bob "$group" "a tortoiseshell group") ]]; reads alice "$group" "a tortoiseshell group"
  # chat_module learns of delivery from what members send afterwards, if at all.
  for _ in $(seq 60); do
    window alice "$group" | jq -e 'any(.ok.messages[]; .sent.type? == "delivered")' >/dev/null && break
    sleep 1
  done
  dump alice "$group"
  took
fi

echo "-- bob restarts"
ctl bob daemon stop >/dev/null
ctl bob daemon start --detach >/dev/null
load bob
online bob
[[ $(set_up bob settings | jq -r .ok.address) == "${address[bob]}" ]] || fail "bob's address changed"
# The chat goes on, though chat_module ended its conversation, and says what bob misses until he writes.
until_true 30 "bob's chat is back" "any(.[]; .place.conversation == \"$chat\" and .conversation.state.type == \"joined\")" chats bob
reads bob "$chat" "hello from the marmalade cat"
notice() { until_true 30 "$1" "[.messages[] | select(.body.type == \"notice\")] | length == $2" window bob "$chat"; }
notice "bob is told that he can't be reached" 1
# Alice is told nothing, and her chat still looks fine.
[[ $(say alice "$chat_with_bob" "are you still there") ]]
[[ $(ok bob open_chat "$(str $A)" "$(str "${address[bob]}")" "$(str "${address[alice]}")" | jq -r 'if type == "object" then .conversation else . end') == "$chat" ]] ||
  fail "bob is offered another chat with alice"
[[ $(say bob "$chat" "awake") ]]
reads alice "$chat_with_bob" "awake"
notice "the notice goes away" 0
[[ $(say alice "$chat_with_bob" "welcome back") ]]; reads bob "$chat" "welcome back"
for who in alice bob; do
  until_true 5 "$who has one chat with the other" '[.[] | select(.conversation.kind == "direct")] | length == 1' chats $who
done
if window bob "$chat" | grep -q "are you still there"; then
  echo "   what alice wrote before bob did has arrived"
else
  echo "   what alice wrote before bob did has not arrived"
fi
took

echo "-- no text is written down in the clear"
grep -rlE --exclude="*.so" "marmalade|tortoiseshell|welcome back" "$root" && fail "text was written down"
grep -rql "logos.dev" "$root/alice/logos/data" || fail "the search finds nothing at all"
echo "   what the adapter itself keeps:"
find "$root/bob" -path "*$A*" -name state.json -exec cat {} \; -printf '\n'
echo PASSED
