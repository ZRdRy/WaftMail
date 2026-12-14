#!/bin/bash
# Runs a capture or comparison script against a waftmail-native built beforehand, so the
# compile doesn't hold the window queue.
#
#   scripts/prebuilt.sh [--features F] [--keep] SCRIPT [ARGS...]
#
#   --features F  build waftmail-native with these cargo features (e.g. ui-snapshot)
#   --keep        keep the job directory with the copied binary afterwards
#   SCRIPT        a script that takes the client from WAFT_BIN: capture-native.sh,
#                 capture-compose.sh, and the compare-*.sh scripts that call them or say so
#
# 1. A compile of its own (lock target/.prebuilt.lock, target dir
#    ~/.cargo/targets/WaftMail-native-prebuilt, stock cargo) builds the release client. It waits
#    for neither lane.
# 2. The binary is cloned into target/prebuilt-jobs/<job>/, so the next compile can't replace
#    it mid-run.
# 3. The build lane runs SCRIPT with WAFT_BIN pointing at the copy, 20 places ahead in line,
#    like scripts/e2e.sh's runs. A script that builds anything itself would compile while
#    holding the screen again; those still go through scripts/locked.sh directly.
#    WAFT_PREBUILT_LANE=test runs it in the test lane instead, for headless captures only
#    (the client's --snapshot); never for one that opens a window.
set -uo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root" || exit 2

features="" keep=0
while [ $# -gt 0 ]; do
  case "$1" in
    --features) features=${2:?--features needs a list}; shift 2 ;;
    --features=*) features=${1#--features=}; shift ;;
    --keep) keep=1; shift ;;
    --) shift; break ;;
    -*) echo "scripts/prebuilt.sh: unknown option $1" >&2; exit 2 ;;
    *) break ;;
  esac
done
[ $# -gt 0 ] || { sed -n '2,12p' "$root/scripts/prebuilt.sh" >&2; exit 2; }
case "$(basename "$1")" in
  cargo | cargo.rustup)
    echo "scripts/prebuilt.sh: runs scripts, not cargo; use scripts/e2e.sh for window tests" >&2
    exit 2
    ;;
esac
# A script that runs cargo itself would compile inside the lane after all.
if [ -f "$1" ] && grep -Eq '^[^#]*\bcargo (build|run|test)\b' "$1"; then
  echo "scripts/prebuilt.sh: $1 runs cargo itself; run it with scripts/locked.sh instead" >&2
  exit 2
fi

job="$root/target/prebuilt-jobs/$(date +%Y%m%d-%H%M%S)-$$"
mkdir -p "$job"
cleanup() { [ "$keep" = 1 ] || rm -rf "$job"; }
trap cleanup EXIT
trap 'exit 143' TERM INT HUP

feature_flags=()
[ -n "$features" ] && feature_flags=(--features "$features")
stock_cargo="$HOME/.cargo/bin/cargo.rustup"
[ -x "$stock_cargo" ] || stock_cargo=cargo
echo "[prebuilt] $(date +%H:%M:%S) compiling waftmail-native${features:+ (features $features)}"
CARGO_TARGET_DIR="$HOME/.cargo/targets/WaftMail-native-prebuilt" lockf -k target/.prebuilt.lock \
  "$stock_cargo" build --release --locked -p waftmail-native --bin waftmail-native "${feature_flags[@]+"${feature_flags[@]}"}" \
  --message-format=json-render-diagnostics > "$job/build.json" 2> "$job/build.err"
status=$?
if [ $status -ne 0 ]; then
  tail -40 "$job/build.err" >&2
  keep=1
  echo "[prebuilt] the compile failed (exit $status); full log: $job/build.err" >&2
  exit $status
fi
exe=$(python3 -I -c '
import json, sys
for line in open(sys.argv[1]):
    try:
        m = json.loads(line)
    except ValueError:
        continue
    t = m.get("target") or {}
    if m.get("reason") == "compiler-artifact" and m.get("executable") and t.get("name") == "waftmail-native" and "bin" in t.get("kind", []):
        print(m["executable"])
' "$job/build.json" | tail -1)
[ -n "$exe" ] || { echo "[prebuilt] could not find the built client" >&2; exit 1; }
cp -c "$exe" "$job/waftmail-native" || exit 1

lane=${WAFT_PREBUILT_LANE:-build}
echo "[prebuilt] $(date +%H:%M:%S) built; queuing $(basename "$1") in the $lane lane"
WAFT_BIN="$job/waftmail-native" WAFT_QUEUE_AHEAD=20 WAFT_LANE=$lane scripts/locked.sh "$@"
