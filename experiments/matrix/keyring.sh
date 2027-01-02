#!/usr/bin/env bash
# Runs a command with a keyring of its own, empty and unlocked, and KEYRING=1 set. With UNNAMED=1, no part of it is the
# default one, as in KWallet until the person chooses one.
# Usage: DBUS=/path/to/dbus GNOME_KEYRING=/path/to/gnome-keyring keyring.sh <command...>
set -euo pipefail
home=$(mktemp -d)
trap 'rm -rf "$home"' EXIT
mkdir "$home/run"; chmod 700 "$home/run"
# The bus and the keyring daemon end with the inner shell.
XDG_RUNTIME_DIR=$home/run XDG_DATA_HOME=$home/data KEYRING=1 \
  "$DBUS/bin/dbus-run-session" --config-file="$DBUS/share/dbus-1/session.conf" --dbus-daemon="$DBUS/bin/dbus-daemon" -- bash -c '
    call() { "$DBUS/bin/dbus-send" --session --print-reply --dest=org.freedesktop.secrets /org/freedesktop/secrets "$@" 2>/dev/null; }
    if [[ ${UNNAMED:-} ]]; then
      mkdir -p "$XDG_DATA_HOME/keyrings"
      printf "[keyring]\ndisplay-name=Work\nctime=0\nmtime=0\nlock-on-idle=false\nlock-after=false\n" >"$XDG_DATA_HOME/keyrings/work.keyring"
      "$GNOME_KEYRING/bin/gnome-keyring-daemon" --start --components=secrets >/dev/null </dev/null
      there() { call org.freedesktop.DBus.Properties.Get string:org.freedesktop.Secret.Service string:Collections | grep -q /collection/work; }
    else
      printf pw | "$GNOME_KEYRING/bin/gnome-keyring-daemon" --unlock --components=secrets >/dev/null
      there() { call org.freedesktop.Secret.Service.ReadAlias string:default | grep -q /collection/; }
    fi
    # It returns before it can be reached. An account made until then would keep its key in a file.
    for _ in $(seq 200); do there && break; sleep 0.1; done
    "$@"' keyring "$@"
