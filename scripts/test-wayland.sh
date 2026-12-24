#!/usr/bin/env bash
# Only use the clipboard of a private compositor, even when run from a Wayland desktop.
set -euo pipefail
unset DISPLAY WAYLAND_DISPLAY WAYLAND_SOCKET SWAYSOCK
runtime=$(mktemp -d)
export XDG_RUNTIME_DIR="$runtime" XDG_SESSION_TYPE=wayland
printf 'xwayland disable\n' >"$runtime/config"
WLR_BACKENDS=headless WLR_RENDERER=pixman WLR_LIBINPUT_NO_DEVICES=1 \
    sway -c "$runtime/config" >"$runtime/sway.log" 2>&1 &
server=$!
cleanup() {
    kill "$server" 2>/dev/null || true
    wait "$server" || true
    rm -rf "$runtime"
}
trap cleanup EXIT

for attempt in {1..100}; do
    for socket in "$runtime"/wayland-*; do
        if [[ -S "$socket" ]] && kill -0 "$server" 2>/dev/null; then
            export WAYLAND_DISPLAY="${socket##*/}" ELEGANT_WAYLAND_TEST_SERVER=private-sway
            cargo test --locked -p clipboard-platform wayland_empty_selection_and_utf8_round_trip -- --ignored
            exit 0
        fi
    done
    kill -0 "$server" 2>/dev/null || break
    sleep 0.05
done
cat "$runtime/sway.log" >&2
exit 1
