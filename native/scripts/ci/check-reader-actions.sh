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
if [[ $# == 0 ]]; then set -- webkit_selection reader_actions wide_mail; fi
tests=()
snapshot=false
selection=false
for target in "$@"; do
    case "$target" in
        webkit_selection) selection=true ;;
        reader_actions) selection=true; snapshot=true ;;
        wide_mail) snapshot=true ;;
        *) echo "Unknown reader target" >&2; exit 2 ;;
    esac
    tests+=(--test "$target")
done
if "$snapshot"; then swiftc -O scripts/webkit-snapshot.swift -o "$tmp/webkit-snapshot"; fi
if "$selection"; then bash scripts/record-webkit-selection.sh; fi
# The packages the CI test steps select (test-lists.sh), so this run finds their build.
# shellcheck disable=SC2046
cargo test --release --locked --no-fail-fast $(scripts/ci/test-lists.sh packages) \
    "${tests[@]}" -- --test-threads=1 --nocapture
