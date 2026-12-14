#!/usr/bin/env bash
# Replay the same reader scenarios against this Mac's WebKit and native
# layout policy. The normal test run keeps the macOS 27 recordings intact.
set -euo pipefail
cd "$(dirname "$0")/../.."
[[ "$(uname -s)" == Darwin ]] || { echo "requires macOS" >&2; exit 2; }
mkdir -p target
tmp=$(mktemp -d "$PWD/target/reader-actions.XXXXXX")
trap 'rm -rf "$tmp"' EXIT
export WAFT_WEBKIT_ACTION_DIR="$tmp"
swiftc -O scripts/webkit-snapshot.swift -o "$tmp/webkit-snapshot"
bash scripts/record-webkit-selection.sh
cargo test --release --locked --no-fail-fast -p waftmail-mail-html \
    --test webkit_selection --test reader_actions --test wide_mail -- --test-threads=1 --nocapture
