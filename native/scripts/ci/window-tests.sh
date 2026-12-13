#!/usr/bin/env bash
# Reads scripts/ci/window-tests.txt (see there) for .github/workflows/native.yml.
#
#   window-tests.sh check     fails unless the list names exactly the test targets in
#                             apps/waftmail/tests that start the app, and their #[test] functions
#   window-tests.sh targets   prints `--test <target>` for each listed target
#   window-tests.sh skip      prints `--skip <function>` for each listed test (use with --exact)
set -euo pipefail
cd "$(dirname "$0")/../.."
list=scripts/ci/window-tests.txt
entries() { grep -vE '^[[:space:]]*(#|$)' "$list"; }

case "${1:-}" in
  check)
    problems=0
    # Every test file that starts the app's binary is a window test.
    for file in apps/waftmail/tests/*.rs; do
      grep -q 'CARGO_BIN_EXE_waftmail-native' "$file" || continue
      target="$(basename "$file" .rs)"
      # The functions marked #[test] in it.
      for fn in $(awk '/#\[test\]/ { want = 1; next } want && /fn [A-Za-z0-9_]+/ { match($0, /fn [A-Za-z0-9_]+/); print substr($0, RSTART + 3, RLENGTH - 3); want = 0 }' "$file"); do
        if ! entries | grep -qx "$target $fn"; then
          echo "::error file=native/$list::$target::$fn starts the app's window but is not listed in native/$list"
          problems=1
        fi
      done
    done
    while read -r target fn; do
      file="apps/waftmail/tests/$target.rs"
      if [[ ! -f "$file" ]] || ! grep -q "fn $fn(" "$file"; then
        echo "::error file=native/$list::$target::$fn is listed in native/$list but no such test exists"
        problems=1
      fi
    done < <(entries)
    exit "$problems"
    ;;
  targets)
    entries | awk '{ print $1 }' | sort -u | while read -r target; do printf -- '--test %s ' "$target"; done
    echo
    ;;
  skip)
    entries | while read -r _ fn; do printf -- '--skip %s ' "$fn"; done
    echo
    ;;
  *)
    echo "usage: $0 check|targets|skip" >&2
    exit 2
    ;;
esac
