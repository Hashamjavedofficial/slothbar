#!/usr/bin/env bash
# Open the application on a virtual display, check that it stays up and saves traffic, and close it.
set -euo pipefail

binary=$(realpath "$1")
SLOTHBAR_DATA_DIR=$(mktemp -d)
export SLOTHBAR_DATA_DIR
trap 'rm -rf "$SLOTHBAR_DATA_DIR"' EXIT

status=0
# `timeout` exits with 124 when the application was still running at the end, which is the pass.
timeout 10 xvfb-run --auto-servernum --server-args="-screen 0 1280x800x24" "$binary" || status=$?
if [ "$status" -ne 124 ]; then
    echo "The application exited early with status $status" >&2
    exit 1
fi
test -s "$SLOTHBAR_DATA_DIR/history.db" || { echo "No history database was created" >&2; exit 1; }
echo "The window stayed open and created its history database."
