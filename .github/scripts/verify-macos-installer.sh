#!/usr/bin/env bash
set -euo pipefail

if (( $# < 2 || $# > 3 )) || [[ ! -f "$1" || ! "$2" =~ ^(arm64|x86_64)$ ]]; then
  echo '::error::Expected one macOS disk image and its architecture (arm64 or x86_64).'
  exit 1
fi
if (( $# == 3 )) && [[ "$3" != --ci-install || ${GITHUB_ACTIONS:-} != true || ${RUNNER_ENVIRONMENT:-} != github-hosted || ! -d ${RUNNER_TEMP:-} || $(uname -m) != "$2" ]]; then
  echo '::error::The installation smoke test requires a GitHub-hosted test environment.'
  exit 1
fi

repo=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
artwork=waftmail-dmg.tiff
mount_dir=$(hdiutil attach "$1" -readonly -nobrowse -noautoopen -plist | python3 -c '
import plistlib
import sys

entities = plistlib.loads(sys.stdin.buffer.read())["system-entities"]
mounts = [entity["mount-point"] for entity in entities if "mount-point" in entity]
if len(mounts) != 1:
    sys.exit("Expected one mounted installer volume.")
print(mounts[0])
')
trap 'hdiutil detach "$mount_dir" >/dev/null' EXIT

app="$mount_dir/Waft.app"
if [[ ! -x "$app/Contents/MacOS/Waft" || ! -L "$mount_dir/Applications" ]] ||
    [[ $(readlink "$mount_dir/Applications") != /Applications ]]; then
  echo '::error::The disk image must contain Waft.app and the Applications link.'
  exit 1
fi
if [[ $(lipo -archs "$app/Contents/MacOS/Waft") != "$2" ]]; then
  echo "::error::Waft.app must contain the $2 binary."
  exit 1
fi

if [[ ! -s "$app/Contents/Resources/Assets.car" || ! -s "$app/Contents/Resources/icon.icns" ]] ||
    [[ $(/usr/libexec/PlistBuddy -c 'Print CFBundleIconName' "$app/Contents/Info.plist") != Icon ]] ||
    [[ $(/usr/libexec/PlistBuddy -c 'Print CFBundleIconFile' "$app/Contents/Info.plist") != icon.icns ]]; then
  echo '::error::Waft.app must include the system app icon and the legacy ICNS fallback.'
  exit 1
fi

if [[ ! -s "$mount_dir/.DS_Store" ]] ||
    ! LC_ALL=C grep -aFq 'backgroundImageAlias' "$mount_dir/.DS_Store" ||
    ! cmp -s "$repo/src-tauri/installer/macos/$artwork" "$mount_dir/.background/$artwork"; then
  echo '::error::The branded disk image is missing its Finder layout or background.'
  exit 1
fi

echo 'Verified Waft.app, the Applications link, and the branded Finder layout and artwork.'

if [[ -n "${GPUI_ARCHIVE_APP:-}" ]]; then
  codesign --verify --deep --strict "$app"
  cmp "$app/Contents/Info.plist" "$GPUI_ARCHIVE_APP/Contents/Info.plist"
  cmp "$app/Contents/MacOS/Waft" "$GPUI_ARCHIVE_APP/Contents/MacOS/Waft"
fi

cli_help=$("$app/Contents/MacOS/Waft" agent --help)
if [[ $cli_help != *'Usage: Waft agent'* || $cli_help != *'draft reply'* ]]; then
  echo '::error::The Waft app in the disk image must include the Agent CLI.'
  exit 1
fi
echo 'Verified the Agent CLI in the Waft app executable.'

if (( $# == 3 )); then
  database="$HOME/Library/Application Support/app.waftmail.desktop/waftmail.sqlite"
  if [[ -e "${database%/*}" || -L "${database%/*}" ]]; then
    echo '::error::The macOS installation smoke test requires a fresh application profile.'
    exit 1
  fi

  install_dir=$(mktemp -d "$RUNNER_TEMP/waft-installed.XXXXXX")
  ditto "$app" "$install_dir/Waft.app"
  codesign --verify --deep --strict "$install_dir/Waft.app"
  "$install_dir/Waft.app/Contents/MacOS/Waft" > "$install_dir/launch.log" 2>&1 &
  app_pid=$!
  trap 'kill "$app_pid" 2>/dev/null || true; wait "$app_pid" 2>/dev/null || true; hdiutil detach "$mount_dir" >/dev/null' EXIT

  for ((attempt=0; attempt<60; attempt++)); do
    if ! kill -0 "$app_pid" 2>/dev/null; then break; fi
    if [[ -f "$database" ]]; then
      seeded=$(/usr/bin/sqlite3 -readonly "$database" "SELECT COUNT(*) FROM messages WHERE account_id='demo-waftmail'" 2>/dev/null || true)
      if [[ "$seeded" =~ ^[0-9]+$ ]] && (( seeded >= 6 )); then
        sleep 3
        if ! kill -0 "$app_pid" 2>/dev/null; then break; fi
        echo 'Installed Waft.app from the disk image and launched it with the synthetic mailbox.'
        welcome_probe="$repo/native/scripts/package/check-macos-welcome.sh"
        if [[ -n "${GPUI_ARCHIVE_APP:-}" ]]; then
          bash "$welcome_probe" "$database" before-click
        fi
        swift "$repo/.github/scripts/check-macos-context-menu.swift" "$app_pid" "$RUNNER_TEMP/waft-macos-appearance"
        if [[ -n "${GPUI_ARCHIVE_APP:-}" ]]; then
          bash "$welcome_probe" "$database" after-click
        fi
        saved_language=$(/usr/bin/sqlite3 -readonly "$database" "SELECT json_extract(value_json, '$.language') FROM kv_settings WHERE key='app_settings'")
        if [[ "$saved_language" != zh-CN ]]; then
          echo "::error::The language selected in Settings was not saved ($saved_language)."
          exit 1
        fi
        kill "$app_pid"
        wait "$app_pid" 2>/dev/null || true
        "$install_dir/Waft.app/Contents/MacOS/Waft" >> "$install_dir/launch.log" 2>&1 &
        app_pid=$!
        sleep 2
        swift "$repo/.github/scripts/check-macos-context-menu.swift" "$app_pid" "$RUNNER_TEMP/waft-macos-appearance" --after-language-change
        if [[ -n "${GPUI_ARCHIVE_APP:-}" ]]; then
          bash "$welcome_probe" "$database" after-restart
        fi
        kill "$app_pid"
        wait "$app_pid" 2>/dev/null || true

        # GPUI keeps a hidden window briefly at startup, then frees it. Require a
        # real release before the Dock request and a fresh rebuild on each run.
        rebuilt="main window rebuilt"
        if [[ -n "${GPUI_ARCHIVE_APP:-}" ]]; then
          rebuilt="main window built again"
          export WAFT_RELEASE_HIDDEN_WINDOW_AFTER_SECS=3
        fi
        "$install_dir/Waft.app/Contents/MacOS/Waft" --minimized > "$install_dir/launch.log" 2>&1 &
        app_pid=$!
        sleep 4
        if ! kill -0 "$app_pid" 2>/dev/null; then
          echo '::error::Waft.app exited during --minimized startup.'
          exit 1
        fi
        swift -e '
          import CoreGraphics
          import Foundation
          let pid = Int32(CommandLine.arguments[1])!
          let info = (CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]]) ?? []
          let visible = info.filter {
            ($0[kCGWindowOwnerPID as String] as? Int32) == pid &&
            ($0[kCGWindowLayer as String] as? Int ?? -1) == 0
          }
          if !visible.isEmpty {
            fputs("Unexpected visible window on --minimized launch: \(visible)\n", stderr)
            exit(1)
          }
        ' "$app_pid"
        echo 'Verified cold --minimized launch on macOS stayed hidden without opening a window.'

        # Asked for (as a click on the Dock icon does), the background Waft builds its window.
        window_tool="$repo/.github/scripts/macos-app-window.js"
        fail_background() {
          echo "::error::$1"
          exit 1
        }
        await_window() {
          local seen=0
          for ((tick=0; tick<120; tick++)); do
            seen=$(osascript -l JavaScript "$window_tool" windows "$app_pid")
            if [[ "$seen" == "$1" ]] || { [[ "$1" == some ]] && (( seen > 0 )); }; then return 0; fi
            sleep 0.25
          done
          return 1
        }
        reopen() {
          local answer
          answer=$(osascript -l JavaScript "$window_tool" reopen "$app_pid" 2>&1) || true
          echo "Asked the running Waft to reopen: $answer"
          # Where scripts may not message other apps, ask through Launch Services instead.
          [[ "$answer" == sent ]] || open "$install_dir/Waft.app"
        }
        if [[ -n "${GPUI_ARCHIVE_APP:-}" ]]; then
          for ((tick=0; tick<240; tick++)); do
            grep -q 'main window released in the background' "$install_dir/launch.log" && break
            kill -0 "$app_pid" 2>/dev/null || fail_background 'Waft exited during hidden startup.'
            sleep 0.25
          done
          grep -q 'main window released in the background' "$install_dir/launch.log" ||
            fail_background 'The GPUI window was not released after cold minimized startup.'
          await_window 0 || fail_background 'The GPUI window appeared before a Dock request.'
        fi
        reopen || fail_background 'Could not ask the background Waft to reopen.'
        await_window some || fail_background 'The background Waft did not build its window when reopened.'
        grep -q "$rebuilt" "$install_dir/launch.log" ||
          fail_background 'Reopening the background Waft did not go through the rebuilt window.'
        echo 'Verified reopening the background Waft builds its window.'
        kill "$app_pid"
        wait "$app_pid" 2>/dev/null || true

        # Hidden for a while, Waft lets go of its window and page, keeps running, and builds
        # the window again when it is asked for.
        start_minimized() {
          /usr/bin/sqlite3 "$database" "UPDATE kv_settings SET value_json = json_set(value_json, '$.startMinimized', json('$1')) WHERE key='app_settings'"
        }
        start_minimized true
        WAFT_RELEASE_HIDDEN_WINDOW_AFTER_SECS=3 "$install_dir/Waft.app/Contents/MacOS/Waft" > "$install_dir/launch.log" 2>&1 &
        app_pid=$!
        for ((tick=0; tick<240; tick++)); do
          if grep -q 'main window released in the background' "$install_dir/launch.log" ||
              ! kill -0 "$app_pid" 2>/dev/null; then break; fi
          sleep 0.25
        done
        kill -0 "$app_pid" 2>/dev/null || fail_background 'Waft quit instead of releasing its hidden window.'
        grep -q 'main window released in the background' "$install_dir/launch.log" ||
          fail_background 'The hidden Waft window was not released within 60 seconds.'
        await_window 0 || fail_background 'A Waft window is on screen after its page was released.'
        sleep 2
        kill -0 "$app_pid" 2>/dev/null || fail_background 'Waft quit after releasing its hidden window.'
        reopen || fail_background 'Could not ask the released Waft to reopen.'
        await_window some || fail_background 'The released Waft did not build its window when reopened.'
        grep -q "$rebuilt" "$install_dir/launch.log" ||
          fail_background 'Reopening the released Waft did not rebuild its window.'
        kill "$app_pid"
        wait "$app_pid" 2>/dev/null || true
        start_minimized false
        echo 'Verified the hidden Waft window is released in the background and rebuilt when reopened.'
        exit 0
      fi
    fi
    sleep 1
  done

  echo '::error::The installed Waft.app did not start with its synthetic mailbox.'
  exit 1
fi
