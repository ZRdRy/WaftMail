#!/usr/bin/env bash
# Exercise the actual production DEB and AppImage, only in a clean hosted VM.
set -euo pipefail
shopt -s nullglob
fail() { echo "::error::$*" >&2; exit 1; }
[[ ${GITHUB_ACTIONS:-} == true && ${RUNNER_ENVIRONMENT:-} == github-hosted && -d ${RUNNER_TEMP:-} ]] ||
  fail "Use a clean GitHub-hosted Linux runner."
native=$(cd "$(dirname "$0")/../../native" && pwd)
identifier=app.waftmail.desktop

if [[ -z ${WAFT_X11_SESSION:-} ]]; then
  debs=("$1"/*.deb)
  images=("$1"/*.AppImage)
  [[ ${#debs[@]} == 1 && ${#images[@]} == 1 ]] || fail "Expected one DEB and one AppImage."
  deb=$(realpath "${debs[0]}")
  image=$(realpath "${images[0]}")
  [[ $(dpkg-deb -f "$deb" Package) == waft && $(dpkg-deb -f "$deb" Architecture) == amd64 ]] ||
    fail "Expected the production Waft amd64 package."
  if dpkg-query -W -f='${Status}' waft 2>/dev/null | grep -qx 'install ok installed'; then
    fail "Waft already installed."
  fi
  export WORK
  WORK=$(mktemp -d "$RUNNER_TEMP/waft-linux.XXXXXX")
  installed=0
  cleanup() {
    local status=$?
    if (( installed )); then sudo dpkg --remove waft || status=1; fi
    rm -rf -- "$WORK"
    exit "$status"
  }
  trap cleanup EXIT
  mkdir -p "$2"
  export OUT
  OUT=$(realpath "$2")
  session() { "$native/scripts/ci/x11-session.sh" bash "$0" "$@"; }
  # The installer has no fixture drivers. Prepare a separate synthetic mailbox with
  # the shared core, then exercise only the installed executable in each session.
  (cd "$native" && cargo run --locked --release -p waftmail-core --example seed -- "$WORK/sample" >/dev/null)
  sudo apt-get install -y --install-recommends "$deb"
  installed=1
  binary=$(dpkg-query -L waft | grep -E '^/usr/bin/[^/]+$')
  desktop=$(dpkg-query -L waft | grep -E '^/usr/share/applications/.*\.desktop$')
  [[ -x "$binary" && $(basename "$binary") == Waft ]] || fail "Missing Waft executable."
  grep -Fxq 'Exec=Waft' "$desktop"
  grep -Fxq "StartupWMClass=$identifier" "$desktop"
  desktop-file-validate "$desktop"
  dpkg-query -L waft | grep -E '^/usr/share/icons/hicolor/.*/apps/.*\.png$' >/dev/null
  sh "$native/scripts/ci/check-release-binary.sh" --packaged --identity production "$binary"
  session "$binary" deb
  snapshot() { (cd "$WORK/deb/data" && find . -type f -print0 | sort -z | xargs -0 sha256sum); }
  before=$(snapshot)
  sudo apt-get install -y --reinstall "$deb"
  [[ $(dpkg-query -W -f='${Status}' waft) == 'install ok installed' && -x "$binary" && -f "$desktop" ]]
  [[ $(snapshot) == "$before" ]] || fail "DEB reinstall changed application data."
  session "$binary" deb-reopened
  sudo dpkg --remove waft
  installed=0
  [[ ! -e "$binary" && ! -e "$desktop" ]] || fail "DEB uninstall left the executable or desktop entry."
  (cd "$WORK" && "$image" --appimage-extract >/dev/null)
  sh "$native/scripts/ci/check-release-binary.sh" --packaged --identity production "$WORK/squashfs-root/usr/bin/Waft"
  session "$WORK/squashfs-root/AppRun" appimage
  echo "Verified GPUI DEB install, reopen and removal, and AppImage startup."
  exit 0
fi

binary=$1
kind=$2
profile="$WORK/${kind%-reopened}"
export XDG_CONFIG_HOME="$profile/config" XDG_DATA_HOME="$profile/data" XDG_CACHE_HOME="$profile/cache"
mkdir -p "$XDG_CONFIG_HOME" "$XDG_DATA_HOME" "$XDG_CACHE_HOME"
db="$XDG_DATA_HOME/$identifier/waftmail.sqlite"
pid=""
stop() {
  if [[ -n $pid ]]; then
    kill "$pid" 2>/dev/null || true
    wait "$pid" 2>/dev/null || true
    pid=""
  fi
}
trap stop EXIT
launch() {
  WAFT_RELEASE_HIDDEN_WINDOW_AFTER_SECS=3 "$binary" "$@" >"$profile/app.log" 2>&1 &
  pid=$!
}
window() { xdotool search --all --onlyvisible --pid "$pid" --name '^Waft$' 2>/dev/null | head -1 || true; }
painted() {
  local name=$1 id colors count=0
  for _ in $(seq 90); do
    kill -0 "$pid" 2>/dev/null || fail "$name exited at startup."
    id=$(window)
    if [[ -n "$id" ]] && import -window "$id" "$OUT/$name.png" &&
       colors=$(convert "$OUT/$name.png" -alpha off -gravity center -crop 80%x80%+0+0 +repage -format '%k' info:) &&
       [[ "$colors" =~ ^[0-9]+$ ]] && (( colors > 1 )); then
      count=$((count + 1))
      if (( count == 2 )); then
        kill -0 "$pid"
        echo "$name painted twice ($colors colors)."
        return
      fi
    else
      count=0
    fi
    sleep 1
  done
  fail "$name did not show a painted Waft window."
}
launch
painted "$kind"
stop
[[ -s "$db" ]] || fail "$kind did not create the production database."
python3 - "$db" <<'PY'
import sqlite3, sys
with sqlite3.connect(sys.argv[1]) as db:
    if db.execute('PRAGMA quick_check').fetchone() != ('ok',):
        raise SystemExit('Invalid Waft database')
    if db.execute("SELECT COUNT(*) FROM messages WHERE account_id='demo-waftmail'").fetchone()[0] < 6:
        raise SystemExit('The fresh installation lacks the offline starter mailbox')
PY
if [[ "$kind" != deb ]]; then exit 0; fi

# No WebDriver or WebView in GPUI. Exercise the actual windows on a synthetic mailbox.
for scene in light:1280x820:en dark:1280x820:en light:740x560:zh-CN dark:740x560:fr; do
  IFS=: read -r theme size lang <<< "$scene"
  launch --data-dir "$WORK/sample" --theme "$theme" --size "$size" --lang "$lang"
  painted "$theme-$size-$lang"
  grep -Fq 'sample mailbox: mail sync and sending are off' "$profile/app.log"
  [[ $(identify -format '%wx%h' "$OUT/$theme-$size-$lang.png") == "$size" ]] ||
    fail "Unexpected installed window dimensions."
  stop
done

launch --data-dir "$WORK/sample" --minimized
for _ in $(seq 60); do
  kill -0 "$pid" || fail "Waft exited in the background."
  grep -Fq 'main window released in the background' "$profile/app.log" && break
  sleep 1
done
grep -Fq 'main window released in the background' "$profile/app.log" || fail "Hidden window not released."
[[ -z $(window) ]] || fail "The background window remained visible."
timeout 30 "$binary" --data-dir "$WORK/sample" >"$profile/second.log" 2>&1
grep -Fq 'Waft is already running on this data directory' "$profile/second.log"
painted deb-rebuilt
grep -Fq 'main window built again' "$profile/app.log" || fail "Window not rebuilt."
