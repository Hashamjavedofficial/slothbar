#!/usr/bin/env bash
# Open a disk image, check the application's signature and processors, and start it for ten seconds.
set -euo pipefail

mount=$(mktemp -d)
SLOTHBAR_DATA_DIR=$(mktemp -d)
export SLOTHBAR_DATA_DIR
hdiutil attach "$1" -nobrowse -readonly -mountpoint "$mount" > /dev/null
trap 'hdiutil detach "$mount" > /dev/null; rm -rf "$SLOTHBAR_DATA_DIR"' EXIT

app="$mount/SlothBar.app"
codesign --verify --strict --deep "$app"
plutil -lint "$app/Contents/Info.plist"
lipo -info "$app/Contents/MacOS/slothbar"
"$app/Contents/MacOS/slothbar-cli" --version
"$app/Contents/MacOS/slothbar-cli" sample cpu memory network > /dev/null

"$app/Contents/MacOS/slothbar" &
running=$!
sleep 10
kill -0 "$running" || { echo "The application exited early" >&2; exit 1; }
test -s "$SLOTHBAR_DATA_DIR/history.db" || { echo "No history database was created" >&2; exit 1; }
kill "$running"
wait "$running" || true
echo "The application started from the disk image and stayed open."
