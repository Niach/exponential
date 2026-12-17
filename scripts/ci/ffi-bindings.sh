#!/usr/bin/env bash
# #EXP-2803 follow-up: the COMMITTED UniFFI bindings (Swift + Kotlin, doc
# comments included) must be exactly what each crate's generate-bindings.sh
# writes. #312 edited a doc comment in chat-store-ffi, which moved UniFFI's
# API checksum; the Swift binding kept the old one and every iOS build
# crashed at launch ("UniFFI API checksum mismatch"). Nothing compiled on a
# PR notices: the mismatch only shows at runtime.
#
#   bash scripts/ci/ffi-bindings.sh            # debug build (CI), then diff
#   BINDINGS_PROFILE=release bash scripts/ci/ffi-bindings.sh
#
# Covers the crates no other check regenerates; eNet (test-ios.yml),
# etalk-ffi (release-etalk.yml) and exponential-ui-ffi (exponential-ui.yml)
# have their own. Fix a failure by running the named script and committing.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT"
export BINDINGS_PROFILE="${BINDINGS_PROFILE:-dev}"
CRATES=(chat-store-ffi domain-ffi eengine-ffi phone-runner-ffi)
for c in "${CRATES[@]}"; do
  echo "== $c"
  bash "apps/desktop/crates/$c/generate-bindings.sh"
done
paths=()
for c in "${CRATES[@]}"; do paths+=("apps/desktop/crates/$c/bindings"); done
drift="$(git status --porcelain --untracked-files=all -- "${paths[@]}")"
if [ -n "$drift" ]; then
  echo "$drift"
  git --no-pager diff --stat -- "${paths[@]}"
  git --no-pager diff -- "${paths[@]}" | head -200
  for c in "${CRATES[@]}"; do
    if [ -n "$(git status --porcelain --untracked-files=all -- "apps/desktop/crates/$c/bindings")" ]; then
      echo "##[error]stale UniFFI bindings in $c: run bash apps/desktop/crates/$c/generate-bindings.sh and commit"
    fi
  done
  exit 1
fi
echo "every committed binding matches its generate-bindings.sh"
