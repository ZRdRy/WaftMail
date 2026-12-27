#!/bin/sh
# Measures the app on the connected device, or writes down anew what Android compiles when it installs it:
#
#   ./scripts/measure.sh speed      how long it takes to start, and whether pages keep up with the finger
#   ./scripts/measure.sh reader     whether a screen reader finds the words of every letter, and keeps its place
#   ./scripts/measure.sh profile    app/src/main/baselineProfiles, after larger changes to what is shown first
#
# With more than one device, ANDROID_SERIAL says which. The app that is measured is a release with the
# fictional mailbox, and stands beside the others. Compare numbers of the same device only.
set -eu

android=$(cd "$(dirname "$0")/.." && pwd)
cd "$android"
found=measure/build/outputs/connected_android_test_additional_output

run() {
    test=$1
    shift
    rm -rf "$found"
    ./gradlew :measure:connectedMeasuredAndroidTest "-Pandroid.testInstrumentationRunnerArguments.class=app.waftmail.measure.$test" "$@"
}

case ${1:-} in
    speed)
        run Speed
        find "$found" -name '*.json'
        ;;
    reader)
        run Reader
        ;;
    profile)
        run Profile -Preadable
        profiles=app/src/main/baselineProfiles
        mkdir -p "$profiles"
        find "$found" -name '*-baseline-prof.txt' ! -name '*-[0-9][0-9][0-9][0-9]-*' -exec cat {} + | sort -u > "$profiles/baseline-prof.txt"
        find "$found" -name '*-startup-prof.txt' ! -name '*-[0-9][0-9][0-9][0-9]-*' -exec cat {} + | sort -u > "$profiles/startup-prof.txt"
        wc -l "$profiles"/*.txt
        ;;
    *)
        echo "Use: measure.sh speed|reader|profile" >&2
        exit 1
        ;;
esac
