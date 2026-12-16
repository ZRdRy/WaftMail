#!/usr/bin/env bash
# Renders every exported reader frame with the current WebKit reader frame (baseline) and
# with the native renderer, then diffs them. Usage: scripts/compare.sh <theme> [filter]
# WAFT_COMPARE_OUT=dir writes there instead of target/compare (for runs side by side).
set -euo pipefail
cd "$(dirname "$0")/.."
# Use the same device scale for both engines. The headless path draws
# exceptionally tall frames in strips even on 16,384-pixel Metal devices.
export WAFT_COMPARE_OUT="${WAFT_COMPARE_OUT:-target/compare}"
exec scripts/compare-2x.sh "${1:-light}" "${2:-}" --scale 1
