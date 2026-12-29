#!/usr/bin/env bash
# Runs a command with a keyring of its own, empty and unlocked, and KEYRING=1 set.
# Usage: DBUS=/path/to/dbus GNOME_KEYRING=/path/to/gnome-keyring keyring.sh <command...>
set -euo pipefail
home=$(mktemp -d)
trap 'rm -rf "$home"' EXIT
mkdir "$home/run"; chmod 700 "$home/run"
# The bus and the keyring daemon end with the inner shell.
XDG_RUNTIME_DIR=$home/run XDG_DATA_HOME=$home/data KEYRING=1 \
  "$DBUS/bin/dbus-run-session" --config-file="$DBUS/share/dbus-1/session.conf" --dbus-daemon="$DBUS/bin/dbus-daemon" -- bash -c '
    printf pw | "$GNOME_KEYRING/bin/gnome-keyring-daemon" --unlock --components=secrets >/dev/null
    # It returns before it can be reached. An account made until then would keep its key in a file.
    for _ in $(seq 200); do
      "$DBUS/bin/dbus-send" --session --print-reply --dest=org.freedesktop.secrets /org/freedesktop/secrets \
        org.freedesktop.Secret.Service.ReadAlias string:default 2>/dev/null | grep -q /collection/ && break
      sleep 0.1
    done
    "$@"' keyring "$@"
