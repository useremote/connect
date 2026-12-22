#!/usr/bin/env bash
# Runs cargo test and repeats each failed test's panic as an annotation, so a failure is readable on the run's page
# without signing in to download the log.
set -uo pipefail
log="$(mktemp)"
cargo test --locked "$@" 2>&1 | tee "$log"
status=${PIPESTATUS[0]}
if [ "$status" -ne 0 ]; then
  grep -A4 -E "panicked at|^error(\[|:)" "$log" | tr -d '\r' | awk '
    /panicked at|^error/ { if (m != "") print "::error::" m; m = $0; next }
    /^--$/ { next }
    { m = m "%0A" $0 }
    END { if (m != "") print "::error::" m }' | head -10
fi
exit "$status"
