#!/usr/bin/env bash
# Run MarkShot in dev mode: rebuild and restart on every save.
# Ctrl+C stops it; `markshot --background` brings back the installed app.
set -euo pipefail
cd "$(dirname "$0")"
[ -f "$HOME/.cargo/env" ] && source "$HOME/.cargo/env"

# Only one MarkShot can run; stop the installed (or an old dev) copy first.
markshot --quit 2>/dev/null || true
pkill -f 'target/debug/markshot' 2>/dev/null || true
sleep 0.5

exec watchexec -r -e rs,ui,css,xml -- make run ARGS=--background
