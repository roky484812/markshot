#!/usr/bin/env bash
# Install the built .deb in clean containers of every supported distro and
# check it: dependencies resolve, the binary runs, the schema compiles, the
# files land where they should, and it uninstalls cleanly.
#
#   make deb && tools/distro-test.sh [image …]
#
# The GUI itself isn't run here (no desktop in a container); see
# tools/headless/ for that.
set -euo pipefail
cd "$(dirname "$0")/.."

CONTAINER=${CONTAINER:-$(command -v podman || command -v docker)}
images=("$@")
[[ ${#images[@]} -gt 0 ]] || images=(ubuntu:24.04 ubuntu:26.04 debian:13)
debs=(dist/markshot_*.deb)
[[ -e "${debs[0]}" ]] || { echo "no .deb in dist/; run make deb first" >&2; exit 1; }
deb=$(basename "${debs[0]}")

check='
set -e
export DEBIAN_FRONTEND=noninteractive
apt-get update -qq
apt-get install -y -qq --no-install-recommends "/dist/'"$deb"'" >/tmp/install.log 2>&1 \
  || { tail -30 /tmp/install.log; exit 1; }
markshot --version
markshot --help | grep -q -- "--launcher"
glib-compile-schemas --strict --dry-run /usr/share/glib-2.0/schemas
test -f /usr/share/applications/io.github.roky.MarkShot.desktop
test -f /etc/xdg/autostart/io.github.roky.MarkShot-autostart.desktop
test -f /usr/share/metainfo/io.github.roky.MarkShot.metainfo.xml
dpkg-deb -c "/dist/'"$deb"'" | grep -q "usr/share/man/man1/markshot.1.gz"  # minimal images skip man pages
test -f /usr/share/gnome-shell/extensions/markshot-helper@roky.github.io/extension.js
tesseract --list-langs | grep -qx eng  # Copy Text works out of the box
ldd /usr/bin/markshot | grep "not found" && exit 1
apt-get remove -y -qq markshot >/dev/null
test ! -e /usr/bin/markshot
'

status=0
for image in "${images[@]}"; do
    printf '%-14s ' "$image"
    if out=$("$CONTAINER" run --rm -v "$PWD/dist":/dist:ro,Z "docker.io/library/$image" bash -c "$check" 2>&1); then
        echo "ok  ($(echo "$out" | grep -m1 '^markshot'))"
    else
        echo "FAILED"
        echo "$out" | sed 's/^/    /'
        status=1
    fi
done
exit $status
