#!/bin/bash
# Runs waftmail-native's window tests with the compile kept out of the window queue.
#
#   scripts/e2e.sh [--times N] [--all] [--keep] TEST [TEST...] [-- ARGS for each test]
#
#   --times N  run each test N times (default 1; use 3 only for a final check)
#   --all      keep going after a failed run (default: a test stops at its first failure)
#   --keep     keep the job directory with the copied binaries afterwards
#   TEST       an integration test of apps/waftmail, e.g. compose_e2e
#   ARGS       passed to the test executable, as after `cargo test ... --`, e.g. --nocapture
#
# 1. A compile of its own (lock target/.e2e.lock, target dir ~/.cargo/targets/WaftMail-native-e2e,
#    stock cargo) builds: cargo test --release --no-run --test TEST... It waits for neither
#    lane, and nothing else builds into that directory.
# 2. The app and the test executables are cloned into target/e2e-jobs/<job>/, so the next
#    e2e compile can't replace them while they run.
# 3. The build lane (the one that owns the screen) runs each copy, with WAFT_E2E_APP pointing
#    the test at the copied app, from apps/waftmail as cargo would.
#
# Only the runs hold the screen; a compile no longer does. Window-free tests may set
# WAFT_E2E_RUN_LANE=test to run in the test lane instead.
set -uo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root" || exit 2

times=1 all=0 keep=0 tests=() args=()
while [ $# -gt 0 ]; do
  case "$1" in
    --times) times=${2:?--times needs a number}; shift 2 ;;
    --times=*) times=${1#--times=}; shift ;;
    --all) all=1; shift ;;
    --keep) keep=1; shift ;;
    --) shift; args=("$@"); break ;;
    -*) echo "scripts/e2e.sh: unknown option $1" >&2; exit 2 ;;
    *) tests+=("$1"); shift ;;
  esac
done
[ ${#tests[@]} -gt 0 ] || { sed -n '2,10p' "$root/scripts/e2e.sh" >&2; exit 2; }
case "$times" in '' | *[!0-9]* | 0) echo "scripts/e2e.sh: --times must be a positive number" >&2; exit 2 ;; esac

# Each test must start the app through WAFT_E2E_APP, or the copy would still launch the
# compile's own binary, which the next e2e compile may replace mid-run.
for t in "${tests[@]}"; do
  src="apps/waftmail/tests/$t.rs"
  [ -f "$src" ] || { echo "scripts/e2e.sh: no test $src" >&2; exit 2; }
  if grep -q 'CARGO_BIN_EXE_waftmail-native' "$src" && grep 'CARGO_BIN_EXE_waftmail-native' "$src" | grep -vq 'WAFT_E2E_APP'; then
    echo "scripts/e2e.sh: $src starts the app without WAFT_E2E_APP; use" >&2
    echo '  Command::new(std::env::var_os("WAFT_E2E_APP").unwrap_or_else(|| env!("CARGO_BIN_EXE_waftmail-native").into()))' >&2
    exit 2
  fi
done

job="$root/target/e2e-jobs/$(date +%Y%m%d-%H%M%S)-$$"
mkdir -p "$job"
cleanup() { [ "$keep" = 1 ] || rm -rf "$job"; }
trap cleanup EXIT
trap 'exit 143' TERM INT HUP

# 1. Compile. The JSON names every executable it built.
test_flags=()
for t in "${tests[@]}"; do test_flags+=(--test "$t"); done
stock_cargo="$HOME/.cargo/bin/cargo.rustup"
[ -x "$stock_cargo" ] || stock_cargo=cargo
echo "[e2e] $(date +%H:%M:%S) compiling ${tests[*]}"
CARGO_TARGET_DIR="$HOME/.cargo/targets/WaftMail-native-e2e" lockf -k target/.e2e.lock \
  "$stock_cargo" test --release --locked -p waftmail-native --no-run --message-format=json-render-diagnostics "${test_flags[@]}" \
  > "$job/build.json" 2> "$job/build.err"
status=$?
if [ $status -ne 0 ]; then
  tail -40 "$job/build.err" >&2
  keep=1
  echo "[e2e] the compile failed (exit $status); full log: $job/build.err" >&2
  exit $status
fi

# 2. Clone what the runs need.
python3 -I - "$job/build.json" "$job" "${tests[@]}" > "$job/plan" <<'PY' || { echo "[e2e] could not find the built executables" >&2; exit 1; }
import json, os, shutil, subprocess, sys
build, job, wanted = sys.argv[1], sys.argv[2], sys.argv[3:]
app, found = None, {}
for line in open(build):
    try:
        m = json.loads(line)
    except ValueError:
        continue
    if m.get("reason") != "compiler-artifact" or not m.get("executable"):
        continue
    t = m["target"]
    if t["name"] == "waftmail-native" and "bin" in t["kind"]:
        app = m["executable"]
    elif "test" in t["kind"] and t["name"] in wanted:
        found[t["name"]] = m["executable"]
missing = [w for w in wanted if w not in found]
if app is None or missing:
    sys.exit(f"missing: {'app ' if app is None else ''}{' '.join(missing)}")
def clone(src, name):
    dst = os.path.join(job, name)
    subprocess.run(["cp", "-c", src, dst], check=True)
    return dst
print("APP", clone(app, "waftmail-native"))
for w in wanted:
    print("TEST", w, clone(found[w], w))
PY
app=$(awk '$1 == "APP" { print $2 }' "$job/plan")

# 3. Run the copies where the screen is free.
cat > "$job/run.sh" <<'RUN'
#!/bin/bash
# Arguments: plan file, times, all, then the test arguments.
plan=$1 times=$2 all=$3; shift 3
app=$(awk '$1 == "APP" { print $2 }' "$plan")
cd "$WAFT_E2E_ROOT/apps/waftmail" || exit 2
export WAFT_E2E_APP="$app" CARGO_MANIFEST_DIR="$WAFT_E2E_ROOT/apps/waftmail" CARGO_PKG_NAME=waftmail-native
failed=0
while read -r kind name exe; do
  [ "$kind" = TEST ] || continue
  for n in $(seq 1 "$times"); do
    start=$(date +%s)
    "$exe" "$@"
    status=$?
    echo "[e2e] $name run $n/$times: $([ $status = 0 ] && echo PASS || echo "FAIL (exit $status)") in $(( $(date +%s) - start ))s"
    if [ $status != 0 ]; then
      failed=1
      [ "$all" = 1 ] || break
    fi
  done
done < "$plan"
exit $failed
RUN
chmod +x "$job/run.sh"
lane=${WAFT_E2E_RUN_LANE:-build}
echo "[e2e] $(date +%H:%M:%S) built; queuing the runs in the $lane lane"
WAFT_QUEUE_AHEAD=20 WAFT_E2E_ROOT="$root" WAFT_LANE=$lane scripts/locked.sh "$job/run.sh" "$job/plan" "$times" "$all" "${args[@]+"${args[@]}"}"
