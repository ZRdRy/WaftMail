#!/bin/bash
# Only for the targeted Intel Share… job on a disposable GitHub desktop.
set -euo pipefail
if [[ "$RUNNER_OS-$RUNNER_ARCH" != macOS-X64 || "$WAFT_RUNNER_ENVIRONMENT" != github-hosted ]]; then
  echo 'The share session needs a hosted Intel macOS desktop.' >&2
  exit 1
fi

umask 077
root=$(mktemp -d "$RUNNER_TEMP/waft-share.XXXXXXXX")
trap 'rm -rf "$root"' EXIT
app="$root/WaftShareSession.app"
exe="$app/Contents/MacOS/WaftShareSession"
mkdir -p "$app/Contents/MacOS"
cat > "$app/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleName</key><string>WaftShareSession</string>
<key>CFBundleExecutable</key><string>WaftShareSession</string>
<key>CFBundleIdentifier</key><string>app.waftmail.native-dev.share-session</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleVersion</key><string>1</string>
</dict></plist>
PLIST
xcrun clang -fobjc-arc -fblocks -framework AppKit -framework CoreServices \
  scripts/ci/intel-share-session.m -o "$exe"
/usr/bin/codesign --force --sign - "$app"
/usr/bin/codesign --verify --strict "$app"

# LaunchServices only confirms launch. Require the app's own proof of a
# returned show call, a visible system picker and dismissal back to zero.
echo '[share-session] starting AppKit in the login session'
rc=0
/usr/bin/open -n -W "$app" || rc=$?
if [[ -f "$root/timeout" ]]; then
  echo '[share-session] desktop app timed out after 90 s' >&2
fi
stage=$(cat "$root/stage" 2>/dev/null || echo missing)
case "$stage" in
  shown-and-dismissed)
    [[ $rc == 0 && ! -f "$root/timeout" ]] || exit 1
    echo '[share-session] system picker shown and dismissed' ;;
  launch|waiting-for-focus|initializing|presenting|returned|visible|no-clean-anchor|not-visible|did-not-dismiss)
    echo "[share-session] failed at $stage; GPUI has not run" >&2
    exit 1 ;;
  *) echo '[share-session] no valid result; GPUI has not run' >&2; exit 1 ;;
esac

# Keep the original release build, exact Rust test, real client exit status
# and all post-action checks. No other integration test runs in this job.
export WAFT_SHARE_REGISTRAR="$exe"
cargo test --release --locked -p waftmail-native --test text_menu_e2e -- \
  --exact share_picker_opens_and_dismisses --nocapture 2>&1 | tee "$RUNNER_TEMP/share-check.log"
grep -Fq 'test result: ok. 1 passed; 0 failed; 0 ignored;' "$RUNNER_TEMP/share-check.log"
