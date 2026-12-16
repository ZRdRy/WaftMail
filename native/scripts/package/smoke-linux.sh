#!/usr/bin/env bash
# Installs, starts and removes the native client's Linux packages made by
# scripts/package/package.sh, as the desktop's .github/scripts/smoke-linux-installers.sh does
# with the desktop's. GitHub-hosted runners only (it installs a .deb system-wide), test flavour
# only.
#
#   scripts/package/smoke-linux.sh PACKAGE-DIR OUT
#
# The .deb: installed with apt (its Depends must be satisfiable), its binary, desktop entry and
# icons checked, started in an X session (scripts/ci/x11-session.sh: Xvfb, D-Bus, Openbox) on a
# new data directory until its window shows, started again with no arguments, when an installed
# copy opens $XDG_DATA_HOME/app.waft.native; then installed again over itself (apt --reinstall:
# dpkg unpacks the package over the installed one, as an upgrade does), which must leave one
# package and the data directory as it was, and start on the same data; then removed with dpkg.
# The AppImage: unpacked and started on a new data directory until its window shows.
# Screenshots go to OUT.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
native=$(cd "$here/../.." && pwd)
fail() { echo "::error::$*" >&2; exit 1; }

if [ -z "${WAFT_X11_SESSION:-}" ]; then
  [[ "${GITHUB_ACTIONS:-}" == true && "${RUNNER_ENVIRONMENT:-}" == github-hosted && -d "${RUNNER_TEMP:-}" ]] ||
    fail "$0 installs a package system-wide: GitHub-hosted runners only"
  shopt -s nullglob
  debs=("$1"/*.deb)
  appimages=("$1"/*.AppImage)
  [ "${#debs[@]}" = 1 ] && [ "${#appimages[@]}" = 1 ] || fail "expected one .deb and one AppImage in $1"
  deb=$(realpath "${debs[0]}")
  out=$(mkdir -p "$2" && realpath "$2")
  package=$(dpkg-deb -f "$deb" Package)
  [ "$package" = waft-native ] || fail "only the test flavour (waft-native) is installed on a runner, not $package"
  [ "$(dpkg-deb -f "$deb" Architecture)" = amd64 ] || fail "not an amd64 package"
  if dpkg-query -W -f='${Status}' "$package" 2> /dev/null | grep -qx 'install ok installed'; then
    fail "$package is installed already; use a fresh runner"
  fi
  dpkg-deb -f "$deb" Depends | grep -q webkit && fail "$package depends on WebKitGTK"

  sudo apt-get install -y "$deb"
  installed_files=$(dpkg-query -L "$package") || fail "cannot list installed files for $package"
  binary=$(grep -E '^/usr/bin/[^/]+$' <<< "$installed_files")
  [ -x "$binary" ] || fail "no binary installed"
  desktop=$(grep -E '^/usr/share/applications/.*\.desktop$' <<< "$installed_files")
  grep -qx "Exec=$(basename "$binary")" "$desktop" || fail "the desktop entry does not start $(basename "$binary")"
  grep -qx 'StartupWMClass=app.waft.native' "$desktop" || fail "the desktop entry's StartupWMClass is not the window's app id"
  if command -v desktop-file-validate > /dev/null; then desktop-file-validate "$desktop"; fi
  grep -q '^/usr/share/icons/hicolor/.*/apps/.*\.png$' <<< "$installed_files" || fail "no icons installed"
  sh "$native/scripts/ci/check-release-binary.sh" --packaged --identity development "$binary"
  echo "Installed $package: $binary, $desktop"

  # Finish the other install, upgrade and removal checks even if one surface
  # stays blank. This file is shared by the otherwise isolated X sessions.
  WAFT_SMOKE_BLANK=$(mktemp "$RUNNER_TEMP/waft-blank.XXXXXX")
  export WAFT_SMOKE_BLANK
  trap 'rm -f "$WAFT_SMOKE_BLANK"' EXIT
  status=0
  data=$(mktemp -d "$RUNNER_TEMP/waft-native-data.XXXXXX")
  WAFT_SMOKE_BINARY="$binary" WAFT_SMOKE_OUT="$out" WAFT_SMOKE_NAME=deb WAFT_SMOKE_DATA="$data" \
    "$native/scripts/ci/x11-session.sh" "$0" || status=$?

  # Installed again over itself, as an upgrade unpacks a package over the installed one.
  if [ "$status" = 0 ]; then
    snapshot() { (cd "$1" && find . -type f -print0 | sort -z | xargs -0 sha256sum); }
    before=$(snapshot "$data")
    sudo apt-get install -y --reinstall "$deb"
    [ "$(dpkg-query -W -f='${Status}' "$package")" = 'install ok installed' ] || fail "$package is not installed after the upgrade"
    [ "$(dpkg-query -W -f='${Package}\n' 'waft*' 2> /dev/null | grep -c .)" = 1 ] || fail "more than one Waft package after the upgrade"
    [ -x "$binary" ] && [ -e "$desktop" ] || fail "the upgrade lost $binary or $desktop"
    [ "$(snapshot "$data")" = "$before" ] || fail "the upgrade changed the data directory"
    WAFT_SMOKE_BINARY="$binary" WAFT_SMOKE_OUT="$out" WAFT_SMOKE_NAME=deb-upgraded WAFT_SMOKE_DATA="$data" \
      "$native/scripts/ci/x11-session.sh" "$0" || status=$?
    [ "$status" = 0 ] && echo "Verified the upgrade over the installed package: one package, data untouched, starts on the same data."
  fi
  rm -rf "$data"

  sudo dpkg --remove "$package"
  [ ! -e "$binary" ] || fail "$binary is still there after removal"
  [ ! -e "$desktop" ] || fail "$desktop is still there after removal"
  echo "Removed $package."
  [ "$status" = 0 ] || exit "$status"

  unpacked=$(mktemp -d "$RUNNER_TEMP/waft-native-appimage.XXXXXX")
  (cd "$unpacked" && "$(realpath "${appimages[0]}")" --appimage-extract > /dev/null)
  WAFT_SMOKE_BINARY="$unpacked/squashfs-root/AppRun" WAFT_SMOKE_OUT="$out" WAFT_SMOKE_NAME=appimage \
    "$native/scripts/ci/x11-session.sh" "$0"
  rm -rf "$unpacked"
  [ ! -s "$WAFT_SMOKE_BLANK" ] || fail "no painted client area for: $(paste -sd, "$WAFT_SMOKE_BLANK")"
  exit 0
fi

# In the X session: start the installed copy and wait for its window.
binary=$WAFT_SMOKE_BINARY out=$WAFT_SMOKE_OUT name=$WAFT_SMOKE_NAME
pid=""
stop() { if [ -n "$pid" ]; then kill "$pid" 2> /dev/null || true; wait "$pid" 2> /dev/null || true; pid=""; fi; }
# Keep raw startup logs outside the uploaded screenshots. Only report
# fixed phase names and elapsed times, never paths or application data.
logs=$(mktemp -d "${RUNNER_TEMP:-/tmp}/waft-startup.XXXXXX")
trap 'stop; rm -rf "$logs"' EXIT
startup_phases() {
  grep -E '^\[renderer\] (trying=[A-Za-z0-9]+ type=[A-Za-z]+ legacy_mesa=(true|false)|selected=[A-Za-z0-9]+)$' "$logs/$1.log" || true
  grep -E '^\[list-perf\] (startup: [a-z ,]+ at [0-9]+[.][0-9]+ ms|first list frame [0-9]+[.][0-9]+ ms \([0-9]+ rows\))$' "$logs/$1.log" || true
}
await_window() {
  local shot=$1 window=""
  for _ in $(seq 1 90); do
    kill -0 "$pid" 2> /dev/null || { startup_phases "$shot"; fail "$shot: the installed app exited before showing its window"; }
    window=$(xdotool search --onlyvisible --pid "$pid" 2> /dev/null | head -n 1 || true)
    [ -n "$window" ] && break
    sleep 1
  done
  [ -n "$window" ] || { import -window root "$out/$shot.screen.png" || true; startup_phases "$shot"; fail "$shot: no window within 90 s"; }
  sleep 6
  # A mapped X window can still be a solid black surface while the renderer
  # starts. Check the client pixels, not the window manager's decorations.
  local colors="" attempt painted=0
  for attempt in $(seq 1 45); do
    kill -0 "$pid" 2>/dev/null || fail "$shot: the installed app exited while it was shown"
    if import -window "$window" "$out/$shot.png" && colors=$(convert "$out/$shot.png" -alpha off -gravity center -crop 80%x80%+0+0 +repage -format '%k' info:) &&
        [[ "$colors" =~ ^[0-9]+$ ]] && (( colors > 1 )); then
      kill -0 "$pid" 2>/dev/null || fail "$shot: the installed app exited during capture"
      painted=$((painted + 1))
      if (( painted == 2 )); then
        startup_phases "$shot"
        echo "$shot: the installed app showed its window $window ($colors colors, capture $attempt)"
        return
      fi
    else
      painted=0
    fi
    sleep 1
  done
  import -window root "$out/$shot.screen.png" || true
  kill -0 "$pid" 2>/dev/null || fail "$shot: the installed app exited during capture"
  startup_phases "$shot"
  echo "::error::$shot: no two consecutive non-uniform client images in 45 attempts (last color count: ${colors:-unknown})"
  printf '%s\n' "$shot" >> "${WAFT_SMOKE_BLANK:?}"
}

# A data directory from outside (kept for the upgrade) or a new one.
data=${WAFT_SMOKE_DATA:-$(mktemp -d "$RUNNER_TEMP/waft-native-data.XXXXXX")}
WAFT_LIST_PERF=1 "$binary" --data-dir "$data" > "$logs/$name-data-dir.log" 2>&1 &
pid=$!
await_window "$name-data-dir"
stop
[ -s "$data/waftmail.sqlite" ] || fail "no database in the --data-dir"
[ -n "${WAFT_SMOKE_DATA:-}" ] || rm -rf "$data"

if [ "$name" = deb ]; then
  # No arguments: an installed copy of the test flavour keeps its mail in its own folder.
  xdg=$(mktemp -d "$RUNNER_TEMP/waft-native-xdg.XXXXXX")
  WAFT_LIST_PERF=1 XDG_DATA_HOME="$xdg" "$binary" > "$logs/$name-default.log" 2>&1 &
  pid=$!
  await_window "$name-default"
  stop
  [ -s "$xdg/app.waft.native/waftmail.sqlite" ] || fail "the installed app made no database in \$XDG_DATA_HOME/app.waft.native"
  [ ! -e "$xdg/app.waftmail.desktop" ] || fail "the test flavour created the desktop app's data directory"
  echo "Verified the installed copy opens \$XDG_DATA_HOME/app.waft.native."
  rm -rf "$xdg"
fi
