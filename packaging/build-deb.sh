#!/usr/bin/env bash
# Build the MarkShot .deb and leave exactly one file in dist/.
#
# Normally run inside the Ubuntu 24.04 build container via `make deb`.
# Run directly (`make deb-local`) to build against the host's libraries;
# that package will only install on the host's distro version or newer.
set -euo pipefail

cd "$(dirname "$0")/.."

rm -rf dist
mkdir -p dist

cargo deb --locked --output dist/

debs=(dist/*.deb)
if [[ ${#debs[@]} -ne 1 ]]; then
    echo "error: expected exactly one .deb in dist/, found ${#debs[@]}" >&2
    exit 1
fi

if command -v lintian >/dev/null; then
    # Report only; warnings are tracked in PLAN.md phase 10.
    lintian --tag-display-limit 0 "${debs[0]}" || true
fi

echo
echo "Built: ${debs[0]}"
echo "Install with: sudo apt install ./${debs[0]}"
