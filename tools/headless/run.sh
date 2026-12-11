#!/bin/bash
# Run TEST_SCRIPT inside a private headless GNOME Shell (1920x1080 virtual
# monitor) on its own D-Bus session, with its own dconf database, so nothing
# touches the real desktop's settings or shortcuts.
#
# Usage: SCRATCH=/some/tmp/dir tools/headless/run.sh TEST_SCRIPT
# The test script gets $SCRATCH, $HARNESS (this folder) and
# WAYLAND_DISPLAY=markshot-test-0. Extensions placed in
# $SCRATCH/xdgdata/gnome-shell/extensions/ are visible to the shell.
set -eu
: "${SCRATCH:?set SCRATCH to a temporary folder}"
HARNESS="$(cd "$(dirname "$0")" && pwd)"
export SCRATCH HARNESS
# A fresh settings database for every run.
rm -rf "$SCRATCH/xdgconf"
mkdir -p "$SCRATCH/xdgconf" "$SCRATCH/xdgdata"
export XDG_CONFIG_HOME="$SCRATCH/xdgconf"
export XDG_DATA_DIRS="$SCRATCH/xdgdata:/usr/local/share:/usr/share"
exec timeout "${TIMEOUT:-180}" dbus-run-session -- bash "$HARNESS/headless.sh" "$1"
