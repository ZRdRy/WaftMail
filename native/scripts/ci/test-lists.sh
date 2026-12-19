#!/usr/bin/env bash
# The test steps of .github/workflows/native.yml, from scripts/ci/window-tests.txt and
# scripts/ci/known-failures.txt (see both). <os> is the runner's: macOS, Windows or Linux.
#
#   test-lists.sh check         fails unless window-tests.txt names exactly the test targets in
#                               apps/waftmail/tests that start the app and their #[test]
#                               functions, and every line of known-failures.txt names a test
#                               that exists
#   test-lists.sh packages      prints `-p <package>` for every package the test steps select
#   test-lists.sh skip <os>     prints `--skip <test>` for each window test and each known
#                               failure on <os> (use with --exact)
#   test-lists.sh window <os>   runs the window tests, except the known failures on <os>
#                               (under Xvfb on Linux); fails if one fails
#   test-lists.sh known <os>    runs each known failure on <os> on its own; never fails
#
# `window` and `known` append a table to $GITHUB_STEP_SUMMARY when it is set.
set -o pipefail
cd "$(dirname "$0")/../.."
windows_list=scripts/ci/window-tests.txt
known_list=scripts/ci/known-failures.txt
summary="${GITHUB_STEP_SUMMARY:-/dev/null}"
entries() { grep -vE '^[[:space:]]*(#|$)' "$1"; }
known_on() { entries "$known_list" | awk -v os="$1" '$1 == os { print $2, $3, $4 }'; }
# Every test step selects these packages. Cargo resolves features for the selected set, so a
# step that names fewer of them builds the app and the vendored crates again before it runs
# (ten minutes for the window tests and seven for the known failures on the Intel runner,
# run 50465889105). The unit, window and known steps therefore share one build.
packages=(waftmail-core waftmail-mail-html waftmail-mail-view waftmail-remote-images
  waftmail-rich-text waftmail-native waftmail-keychain waftmail-dirs waftmail-mail-print
  waftmail-avif)
selection=()
for package in "${packages[@]}"; do selection+=(-p "$package"); done
is_selected() {
  local package
  for package in "${packages[@]}"; do [[ "$package" == "$1" ]] && return 0; done
  return 1
}
is_window_target() {
  awk -v target="$1" '$1 == target { found = 1 } END { exit !found }' "$windows_list"
}

# The directory of a workspace package, from its Cargo.toml.
package_dir() {
  local manifest
  for manifest in crates/*/Cargo.toml apps/*/Cargo.toml; do
    if grep -qE "^name = \"$1\"$" "$manifest"; then
      dirname "$manifest"
      return
    fi
  done
  return 1
}

# Runs a command where it can open a window: in a session of its own on Linux (x11-session.sh).
in_session() {
  if [[ "$(uname -s)" == Linux ]]; then
    scripts/ci/x11-session.sh "$@"
  else
    "$@"
  fi
}

case "${1:-}" in
  check)
    problems=0
    # Every test file that starts the app's binary is a window test.
    for file in apps/waftmail/tests/*.rs; do
      grep -q 'CARGO_BIN_EXE_waftmail-native' "$file" || continue
      target="$(basename "$file" .rs)"
      # The functions marked #[test] in it.
      for fn in $(awk '/#\[test\]/ { want = 1; next } want && /fn [A-Za-z0-9_]+/ { match($0, /fn [A-Za-z0-9_]+/); print substr($0, RSTART + 3, RLENGTH - 3); want = 0 }' "$file"); do
        # A quiet grep may close a pipe on its first match. With pipefail,
        # the writer's broken pipe then looks like a missing test.
        if ! grep -Fqx -- "$target $fn" "$windows_list"; then
          echo "::error file=native/$windows_list::$target::$fn starts the app's window but is not listed in native/$windows_list"
          problems=1
        fi
      done
    done
    while read -r target fn; do
      file="apps/waftmail/tests/$target.rs"
      if [[ ! -f "$file" ]] || ! grep -q "fn $fn(" "$file"; then
        echo "::error file=native/$windows_list::$target::$fn is listed in native/$windows_list but no such test exists"
        problems=1
      fi
    done < <(entries "$windows_list")
    while read -r os package target test; do
      dir="$(package_dir "$package")" || dir=""
      case "$target" in
        lib | bin) files=("$dir"/src) ;;
        *) files=("$dir/tests/$target.rs") ;;
      esac
      if [[ "$os" != macOS && "$os" != Windows && "$os" != Linux ]] || [[ -z "$dir" ]] \
        || ! grep -rqE "fn ${test##*::}\(" "${files[@]}" 2>/dev/null; then
        echo "::error file=native/$known_list::$os $package $target $test is listed in native/$known_list but no such test exists"
        problems=1
      fi
    done < <(entries "$known_list")
    exit "$problems"
    ;;

  packages)
    echo "${selection[*]}"
    ;;

  skip)
    os="${2:?usage: $0 skip <os>}"
    { entries "$windows_list" | awk '{ print $2 }'; known_on "$os" | awk '{ print $3 }'; } \
      | sort -u | while read -r test; do printf -- '--skip %s ' "$test"; done
    echo
    ;;

  window)
    os="${2:?usage: $0 window <os>}"
    targets=() skips=()
    for target in $(entries "$windows_list" | awk '{ print $1 }' | sort -u); do targets+=(--test "$target"); done
    for test in $(known_on "$os" | awk '{ print $3 }'); do skips+=(--skip "$test"); done
    if [[ "${WAFT_INTEL_MENU_ONLY:-}" == 1 ]]; then
      if [[ "$os" != macOS || "${RUNNER_ARCH:-}" != X64 || "${GITHUB_ACTIONS:-}" != true ]]; then
        echo "::error::The picker exclusion is restricted to hosted Intel macOS"
        exit 2
      fi
      skips+=(--skip share_picker_opens_and_dismisses)
      echo "ci-skipped: text_menu_e2e share_picker: hosted Intel macOS 26 cannot present the system picker, checking menu and selection only"
    fi
    log="$(mktemp)"
    in_session cargo test --release --locked --no-fail-fast "${selection[@]}" "${targets[@]}" \
      -- --exact "${skips[@]}" 2>&1 | tee "$log"
    status=${PIPESTATUS[0]}
    {
      echo "### Window tests ($os)"
      echo
      echo "| test | result |"
      echo "| --- | --- |"
      sed -nE 's/^test ([A-Za-z0-9_:]+) \.\.\. (ok|FAILED|ignored)$/| \1 | \2 |/p' "$log"
      if [[ "${WAFT_INTEL_MENU_ONLY:-}" == 1 ]]; then
        echo "| share_picker_opens_and_dismisses | skipped on hosted Intel macOS 26, no picker interaction in the field menu test either |"
      fi
      for test in $(known_on "$os" | awk -v t="$(entries "$windows_list" | awk '{ print $2 }' | tr '\n' ' ')" 'index(" " t, " " $3 " ") { print $3 }'); do
        echo "| $test | known failure, see the next step |"
      done
      echo
    } >> "$summary"
    rm -f "$log"
    exit "$status"
    ;;

  known)
    os="${2:?usage: $0 known <os>}"
    {
      echo "### Known failures ($os), from native/$known_list"
      echo
      echo "| test | result |"
      echo "| --- | --- |"
    } >> "$summary"
    found=0
    while read -r package target test; do
      found=1
      case "$target" in
        lib) selector=(--lib) ;;
        bin) selector=(--bins) ;;
        *) selector=(--test "$target") ;;
      esac
      echo "::group::$package $target $test"
      if is_window_target "$target"; then run=(in_session); else run=(); fi
      # With the shared selection, Cargo also starts the other packages' targets of that kind,
      # where the exact name matches nothing. A package outside it is built by itself.
      if is_selected "$package"; then chosen=("${selection[@]}"); else chosen=(-p "$package"); fi
      if "${run[@]}" cargo test --release --locked "${chosen[@]}" "${selector[@]}" -- --exact "$test"; then
        result="passes now: take it off the list"
        echo "::notice file=native/$known_list::$test passes on $os now; take it off native/$known_list"
      else
        result="still fails"
      fi
      echo "::endgroup::"
      echo "$package $target $test: $result"
      echo "| $package \`$target\` $test | $result |" >> "$summary"
    done < <(known_on "$os")
    [[ "$found" == 1 ]] || echo "| (none) | |" >> "$summary"
    echo >> "$summary"
    exit 0
    ;;

  *)
    echo "usage: $0 check | packages | skip <os> | window <os> | known <os>" >&2
    exit 2
    ;;
esac
