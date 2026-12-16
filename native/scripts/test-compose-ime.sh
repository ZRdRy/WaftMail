#!/bin/sh
# Run from the repository root, with the Mac unlocked, in a foreground session.
#   WAFT_COMPOSE_APPKIT_IME=1 native/scripts/test-compose-ime.sh
#     Use ABC for a normal key, then replay Chinese NSTextInputClient callbacks.
#   WAFT_COMPOSE_APPKIT_IME=pinyin native/scripts/test-compose-ime.sh
#     Start with Apple's Pinyin – Simplified already active. Keep the compose
#     window focused. Only the live IME may supply marked text or commit a word.
# Neither mode changes the input source or posts keyboard events to the system.
set -eu
cd "$(dirname "$0")/.."
case "${WAFT_COMPOSE_APPKIT_IME:-}" in
    1|pinyin) ;;
    *) sed -n '2,9p' scripts/test-compose-ime.sh >&2; exit 2 ;;
esac
if [ "$(uname -s)" != Darwin ]; then
    echo "Not covered. This test requires macOS." >&2
    exit 1
fi
if [ "$WAFT_COMPOSE_APPKIT_IME" = pinyin ] &&
   ! /usr/bin/defaults read com.apple.HIToolbox AppleSelectedInputSources 2>/dev/null |
     grep -Fq 'com.apple.inputmethod.SCIM.ITABC'; then
    echo "Live Pinyin not covered. First activate Apple's Pinyin – Simplified. No input source was changed." >&2
    exit 1
fi
exec scripts/e2e.sh --all compose_e2e -- --test-threads=1 --nocapture
