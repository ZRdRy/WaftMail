#!/bin/sh
# Turns one CI job's test logs into tab-separated lines for the run's summary of all jobs
# (scripts/ci/summary.py). Each test step tees its output to <dir>/<step>.log; this reads
# them and prints, per step:
#   counts  <step>  <passed>  <failed>  <ignored>  <test binaries>
#   failed  <step>  <test>                     (every "test <name> ... FAILED")
#   known   <step>  <still fails | passes now>  <package target test>
#   skipped <step>  <test>  <check>  <reason>  (a check the runner could not do, from a test's
#                                               "ci-skipped: <test> <check>: <reason>" line)
# and the outcomes the workflow passes in as OUTCOME_<NAME> variables:
#   outcome <name>  <success | failure | skipped | cancelled>
# after a first line naming the job (JOB_NAME):
#   job     <name>
#   usage: scripts/ci/results.sh <dir>
set -eu
dir=$1
printf 'job\t%s\n' "${JOB_NAME:-}"
for log in "$dir"/*.log; do
  [ -f "$log" ] || continue
  step=$(basename "$log" .log)
  # Windows logs have CRLF line ends.
  tr -d '\r' < "$log" | awk -v step="$step" '
    # test result: ok. 12 passed; 0 failed; 3 ignored; 0 measured; 0 filtered out; ...
    /^test result: / { passed += $4; failed += $6; ignored += $8; binaries++ }
    /^test .* \.\.\. FAILED$/ { print "failed\t" step "\t" $2 }
    /: still fails$/ { sub(/: still fails$/, ""); print "known\t" step "\tstill fails\t" $0 }
    /: passes now: take it off the list$/ { sub(/: passes now: take it off the list$/, ""); print "known\t" step "\tpasses now\t" $0 }
    # ci-skipped: text_menu_e2e share_picker: environment: the system sharing service did not answer
    /^ci-skipped: [^ :]+ [^ :]+: / {
      rest = substr($0, 13); sp = index(rest, " "); test = substr(rest, 1, sp - 1)
      rest = substr(rest, sp + 1); colon = index(rest, ": ")
      print "skipped\t" step "\t" test "\t" substr(rest, 1, colon - 1) "\t" substr(rest, colon + 2)
    }
    END { print "counts\t" step "\t" passed + 0 "\t" failed + 0 "\t" ignored + 0 "\t" binaries + 0 }
  '
done
env | sort | awk '
  /^OUTCOME_[A-Z_]*=/ {
    eq = index($0, "=")
    name = tolower(substr($0, 9, eq - 9)); gsub(/_/, "-", name)
    value = substr($0, eq + 1); if (value == "") value = "not run"
    print "outcome\t" name "\t" value
  }
'
