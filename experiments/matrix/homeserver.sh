#!/usr/bin/env bash
# Runs a throwaway homeserver on localhost, without federation, with users alice, bob, carol, dave, erin and frank
# (password "pw"), then the given command with HOMESERVER, LIVE_DIR and SERVER_PID set. Everything goes
# when it ends. With OAUTH=1 the server logs people in with OAuth, over https with a certificate made here
# (needs openssl), and access tokens last 4 seconds.
# Usage: TUWUNEL=/path/to/tuwunel homeserver.sh <command...>
set -euo pipefail
port=${PORT:-18448}
dir=$(mktemp -d)
url=http://127.0.0.1:$port oauth=()
if [ -n "${OAUTH:-}" ]; then
  url=https://localhost:$port
  export SSL_CERT_FILE=$dir/ca.pem CURL_CA_BUNDLE=$dir/ca.pem
  openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 2 -subj /CN=ca -keyout "$dir/ca.key" -out "$dir/ca.pem" 2>/dev/null
  openssl req -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -subj /CN=localhost -keyout "$dir/tls.key" 2>/dev/null |
    openssl x509 -req -CA "$dir/ca.pem" -CAkey "$dir/ca.key" -days 2 -extfile <(echo subjectAltName=DNS:localhost) -out "$dir/tls.pem" 2>/dev/null
  oauth=(-O "well_known.client=\"$url\"" -O 'authentication.oidc.native_auth=true' -O 'authentication.access_token_ttl=4'
    -O "tls.certs=\"$dir/tls.pem\"" -O "tls.key=\"$dir/tls.key\"")
fi
"${TUWUNEL:-tuwunel}" -O 'server_name="localhost"' -O "database_path=\"$dir/db\"" -O 'address="127.0.0.1"' \
  -O "port=$port" -O 'allow_federation=false' -O 'allow_registration=true' -O 'trusted_servers=[]' \
  -O 'rate_limiting.login.account.burst_count=1000' \
  -O 'yes_i_am_very_very_sure_i_want_an_open_registration_server_prone_to_abuse=true' "${oauth[@]}" >"$dir/server.log" 2>&1 &
server=$!
trap 'kill -CONT $server 2>/dev/null; if [ -n "${SERVER_LOG:-}" ]; then cp "$dir/server.log" "$SERVER_LOG"; fi; kill $server 2>/dev/null; wait $server 2>/dev/null || true; rm -rf "$dir"' EXIT
export HOMESERVER=$url LIVE_DIR=$dir/clients SERVER_PID=$server
for _ in $(seq 100); do curl -sf "$HOMESERVER/_matrix/client/versions" >/dev/null && break; sleep 0.2; done
for user in alice bob carol dave erin frank; do
  curl -sf "$HOMESERVER/_matrix/client/v3/register" -H 'content-type: application/json' \
    -d "{\"username\":\"$user\",\"password\":\"pw\",\"auth\":{\"type\":\"m.login.dummy\"},\"inhibit_login\":true}" >/dev/null \
    || { echo "could not register $user" >&2; tail -20 "$dir/server.log" >&2; exit 1; }
done
"$@"
