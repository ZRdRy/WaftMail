#!/bin/bash
# Launches the GPUI client with the given arguments, captures its window (without the window
# shadow) to the last argument, and quits it.
# Usage: scripts/capture-native.sh [client args...] <out.png>
# WAFT_BIN picks the client binary (default ./target/release/waftmail-native), for helpers that
# build into their own CARGO_TARGET_DIR.
set -euo pipefail
cd "$(dirname "$0")/.."
out="${@: -1}"
args=("${@:1:$#-1}")
"${WAFT_BIN:-./target/release/waftmail-native}" "${args[@]}" >/dev/null 2>&1 &
pid=$!
trap 'kill $pid 2>/dev/null || true' EXIT
sleep "${WAFT_CAPTURE_WAIT:-4}"
wid=$(swift scripts/window-id.swift "$pid" | head -1)
screencapture -x -o -l "$wid" "$out"
