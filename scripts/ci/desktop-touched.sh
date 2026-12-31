#!/usr/bin/env bash
# The `ecode desktop-touched` check's build and tests, run by warm-build.sh in
# its copy of the checkout (cwd) with CARGO_TARGET_DIR set.
set -euo pipefail
# #EXP-2892: the link peaks near this job's memory limit, so it does not start
# beside a big run (30 min at most, the lock wait included).
bash scripts/ci/wait-big-run.sh "$((${EXP_CI_WARM_WAITED:-0} + SECONDS))"
# Test binaries are about half of the target: they go before and after each
# run, or one busy hour leaves 48 GB (2026-12-16).
drop_binaries() { find "$CARGO_TARGET_DIR"/*/deps -maxdepth 1 -type f ! -name '*.*' -delete 2>/dev/null || true; }
trap drop_binaries EXIT
drop_binaries
bash scripts/ci/changed-files.sh | bun scripts/ci/desktop-touched.ts
