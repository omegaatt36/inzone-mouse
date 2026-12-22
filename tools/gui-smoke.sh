#!/usr/bin/env bash
# Starts inzone-gui against the fake mouse on the current X display and
# waits for its window. CI runs it under xvfb-run; it shows the app starts and
# maps a window, not that anything in it looks right.
set -euo pipefail

bin=${1:-target/debug/inzone-gui}
"$bin" --fake dongle &
pid=$!
trap 'kill "$pid" 2>/dev/null || true' EXIT

for _ in $(seq 1 30); do
    if xwininfo -root -tree | grep -q '"INZONE Mouse-A"'; then
        echo "inzone-gui window is up"
        exit 0
    fi
    if ! kill -0 "$pid" 2>/dev/null; then
        echo "inzone-gui exited before opening a window" >&2
        exit 1
    fi
    sleep 1
done
echo "no inzone-gui window after 30 s" >&2
exit 1
