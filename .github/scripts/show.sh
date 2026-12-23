#!/usr/bin/env bash
# Runs a command and, when it fails, repeats its error lines and its last lines as annotations, so a failure is readable
# on the run's page without signing in to download the log.
set -uo pipefail
log="$(mktemp)"
"$@" 2>&1 | tee "$log"
status=${PIPESTATUS[0]}
if [ "$status" -ne 0 ]; then
  clean() { tr -d '\r' | sed -E $'s/\x1b\\[[0-9;]*m//g; s/%/%25/g' | cut -c1-400 | awk '{ m = m (NR > 1 ? "%0A" : "") $0 } END { if (m != "") print "::error::" m }'; }
  grep -iE "error|fatal|panicked" "$log" | head -15 | clean
  tail -25 "$log" | clean
fi
exit "$status"
