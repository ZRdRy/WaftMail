#!/bin/bash
# Launches the GPUI client with the given arguments (which should open a compose window, e.g.
# --demo compose or --select t03 --demo compose-reply), captures the 720-wide compose window
# (without its shadow) to the last argument, and quits the client.
# Usage: scripts/capture-compose.sh [client args...] <out.png>
# WAFT_BIN picks the client binary (default ./target/release/waftmail-native), for helpers that
# build into their own CARGO_TARGET_DIR. WAFT_COMPOSE_WIDTH is the compose window's width to
# look for (default 720; 520 for the smallest window).
set -euo pipefail
cd "$(dirname "$0")/.."
out="${@: -1}"
args=("${@:1:$#-1}")
"${WAFT_BIN:-./target/release/waftmail-native}" "${args[@]}" >/dev/null 2>&1 &
pid=$!
trap 'kill $pid 2>/dev/null || true' EXIT
sleep "${WAFT_CAPTURE_WAIT:-4}"
wid=$(swift scripts/window-id-size.swift "$pid" "${WAFT_COMPOSE_WIDTH:-720}" | head -1)
screencapture -x -o -l "$wid" "$out"
