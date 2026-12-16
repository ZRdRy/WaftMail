#!/usr/bin/env bash
# Compares the native reader's translation with the WebView reader's (src/lib/emailTranslator.ts)
# on every exported reader frame (target/frames, from export-frames.mjs): the paragraphs sent,
# the text once a stand-in translator answered, and the original coming back.
# Usage: scripts/compare-translation.sh [target-language]
set -euo pipefail
cd "$(dirname "$0")/.."
node scripts/export-translation.mjs "${1:-zh-CN}"
cargo build --release -p waftmail-mail-html --example translation_parity >/dev/null 2>&1
./target/release/examples/translation_parity target/frames target/translation-webkit
