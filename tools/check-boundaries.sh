#!/usr/bin/env bash
# Fails if a crate that must work without hardware depends on a HID library.
# `cargo build` would not notice: the workspace builds hidapi either way.
set -euo pipefail

depends_on_hidapi() {
    local tree
    tree=$(cargo tree --locked -p "$1" -e normal,build,dev --prefix none --format '{p}')
    grep -q '^hidapi ' <<<"$tree"
}

# Control: if this stops finding hidapi, the checks below prove nothing.
if ! depends_on_hidapi inzone-hid; then
    echo "check is broken: hidapi not found under inzone-hid" >&2
    exit 1
fi

for crate in inzone-core inzone-transport inzone-backup inzone-transaction; do
    if depends_on_hidapi "$crate"; then
        echo "$crate depends on hidapi; device code belongs in inzone-hid" >&2
        exit 1
    fi
done
echo "inzone-core, inzone-transport, inzone-backup and inzone-transaction are free of hidapi"

# The painter takes numbers and returns pixels; anything it needs from a window
# or a device belongs in inzone-gui.
packages=$(cargo tree --locked -p inzone-picture -e normal,build,dev --prefix none --format '{p}')
if [ "$(wc -l <<<"$packages")" -ne 1 ]; then
    echo "inzone-picture has dependencies:" >&2
    echo "$packages" >&2
    exit 1
fi
echo "inzone-picture has no dependencies"
