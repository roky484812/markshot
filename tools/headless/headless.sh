#!/bin/bash
# Started by run.sh inside dbus-run-session: start GNOME Shell, run the test.
export XDG_CURRENT_DESKTOP=GNOME XDG_SESSION_TYPE=wayland
export WAYLAND_DISPLAY=markshot-test-0
unset DISPLAY
# Never share the real session's dconf database: two dconf services writing
# one file overwrite each other's changes.
case "${XDG_CONFIG_HOME:-}" in
  "$SCRATCH"/*) ;;
  *) echo "headless.sh: XDG_CONFIG_HOME must be inside \$SCRATCH (use run.sh)" >&2; exit 1 ;;
esac
dbus-update-activation-environment WAYLAND_DISPLAY XDG_CURRENT_DESKTOP \
  XDG_SESSION_TYPE XDG_CONFIG_HOME XDG_DATA_DIRS
gnome-shell --headless --wayland --no-x11 --virtual-monitor 1920x1080 \
  --wayland-display "$WAYLAND_DISPLAY" > "$SCRATCH/shell.log" 2>&1 &
SHELL_PID=$!
for _ in $(seq 1 100); do
  gdbus call --session --dest org.gnome.Shell --object-path /org/gnome/Shell \
    --method org.freedesktop.DBus.Peer.Ping >/dev/null 2>&1 && break
  sleep 0.1
done
sleep 2
bash "$1"
status=$?
kill $SHELL_PID 2>/dev/null; wait $SHELL_PID 2>/dev/null
exit $status
