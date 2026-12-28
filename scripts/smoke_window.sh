#!/usr/bin/env bash
# Open the application on a virtual display, check that it stays up and saves traffic, and close it.
# Then start it in the background.
set -euo pipefail

binary=$(realpath "$1")
SLOTHBAR_DATA_DIR=$(mktemp -d)
export SLOTHBAR_DATA_DIR
unpacked=$(mktemp -d)
trap 'rm -rf "$SLOTHBAR_DATA_DIR" "$unpacked"' EXIT

# Without a file system driver, an AppImage starts the program as a child and ends before it. Then
# nobody can wait for a clean end, so the contents are started directly.
if [[ "$binary" == *.AppImage ]]; then
    (cd "$unpacked" && "$binary" --appimage-extract > /dev/null)
    binary=$unpacked/squashfs-root/AppRun
fi

# Run for $1 seconds with the remaining arguments. `timeout` exits with 124 when the application was
# still running at the end, which is the pass.
stays_open() {
    local seconds=$1 status=0
    shift
    xvfb-run --auto-servernum --server-args="-screen 0 1280x800x24" timeout "$seconds" "$binary" "$@" || status=$?
    if [ "$status" -ne 124 ]; then
        echo "The application exited early with status $status" >&2
        exit 1
    fi
    # `timeout` asks it to end as the system does at sign-out. Only a clean end removes the socket.
    if [ -e "$SLOTHBAR_DATA_DIR/instance.sock" ]; then
        echo "The application did not end cleanly" >&2
        exit 1
    fi
}

stays_open 10
test -s "$SLOTHBAR_DATA_DIR/history.db" || { echo "No history database was created" >&2; exit 1; }
echo "The window stayed open and created its history database."
# At sign-in, the desktop's tray can appear later than SlothBar.
stays_open 5 --background
echo "It also waits in the background for a tray."
