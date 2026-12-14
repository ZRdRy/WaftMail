#!/bin/sh
# Type-checks the native workspace under the build lock and prints, per file,
# how many errors it has. Run it after every batch of edits: with many people
# editing one tree, a file left half-edited blocks everyone else's builds.
#   scripts/check-tree.sh            # the app and the core, with their tests
#   scripts/check-tree.sh -p waftmail-core
set -eu
cd "$(dirname "$0")/.."
full=0
if [ "$#" -eq 0 ]; then set -- -p waftmail-native -p waftmail-core --tests; full=1; fi
# Only a full check (no arguments) records the tree status the coordinator watches.
if [ "$full" = 1 ]; then status="target/tree-status.txt"; else status=/dev/null; fi
out=$(scripts/locked.sh cargo check --release "$@" --message-format short 2>&1 || true)
errors=$(printf '%s\n' "$out" | grep -E '^[^ ]+:[0-9]+:[0-9]+: error' || true)
if [ -z "$errors" ]; then
  echo "$(date +%H:%M:%S) tree compiles" > "$status"
  echo "tree compiles"
  exit 0
fi
{ echo "$(date +%H:%M:%S) errors:"; printf '%s\n' "$errors" | cut -d: -f1 | sort | uniq -c | sort -rn; } > "$status"
printf '%s\n' "$errors" | cut -d: -f1 | sort | uniq -c | sort -rn
echo
printf '%s\n' "$errors" | head -40
echo
echo "If none of these files are yours: the coordinator sees this result automatically and"
echo "chases the owner. Don't message about it unless the same error is still there after"
echo "20 minutes; carry on with work that doesn't need a build and check again later."
exit 1
