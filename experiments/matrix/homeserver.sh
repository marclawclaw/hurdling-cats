#!/usr/bin/env bash
# Runs a throwaway homeserver on localhost, without federation, with users alice and bob (password
# "pw"), then the given command with HOMESERVER and LIVE_DIR set. Everything goes when it ends.
# Usage: TUWUNEL=/path/to/tuwunel homeserver.sh <command...>
set -euo pipefail
port=${PORT:-18448}
dir=$(mktemp -d)
"${TUWUNEL:-tuwunel}" -O 'server_name="localhost"' -O "database_path=\"$dir/db\"" -O 'address="127.0.0.1"' \
  -O "port=$port" -O 'allow_federation=false' -O 'allow_registration=true' -O 'trusted_servers=[]' \
  -O 'yes_i_am_very_very_sure_i_want_an_open_registration_server_prone_to_abuse=true' >"$dir/server.log" 2>&1 &
server=$!
trap 'if [ -n "${SERVER_LOG:-}" ]; then cp "$dir/server.log" "$SERVER_LOG"; fi; kill $server 2>/dev/null; wait $server 2>/dev/null || true; rm -rf "$dir"' EXIT
export HOMESERVER=http://127.0.0.1:$port LIVE_DIR=$dir/clients
for _ in $(seq 100); do curl -sf "$HOMESERVER/_matrix/client/versions" >/dev/null && break; sleep 0.2; done
for user in alice bob; do
  curl -sf "$HOMESERVER/_matrix/client/v3/register" -H 'content-type: application/json' \
    -d "{\"username\":\"$user\",\"password\":\"pw\",\"auth\":{\"type\":\"m.login.dummy\"},\"inhibit_login\":true}" >/dev/null \
    || { echo "could not register $user" >&2; tail -20 "$dir/server.log" >&2; exit 1; }
done
"$@"
