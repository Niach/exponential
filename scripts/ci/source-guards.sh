#!/usr/bin/env bash
# #EXP-2859: guard tests that only read source files (no crate, no dependency),
# built by rustc alone: the whole list takes seconds, so every PR runs it.
# #300's spawn guard sat in the Mac jobs and the release suite only, and two
# PRs broke it with every check green. A guard belongs here when
# `rustc --test` builds it (std only); cargo still runs each one in its crate.
#
#   bash scripts/ci/source-guards.sh            # all
#   bash scripts/ci/source-guards.sh spawn_guard
set -euo pipefail
cd "$(dirname "$0")/../../apps/desktop"

GUARDS=(
  app/pinned_revs              # the gpui stack's exact versions
  cloud-host/dependency_gate
  eagent/spawn_guard           # no process start outside the spawn wrapper
  emcp/dependency_gate
  etalk-gpui/dependency_gate
  eui-gpui/accessible_names    # every control has an accessible name
)

edition="$(sed -n 's/^edition = "\(.*\)"$/\1/p' Cargo.toml | head -1)"
out="$(mktemp -d)"
trap 'rm -rf "$out"' EXIT
failed=() ran=0
for guard in "${GUARDS[@]}"; do
  crate="$PWD/crates/${guard%%/*}" name="${guard##*/}"
  [ $# -eq 0 ] || [ "$1" = "$name" ] || continue
  echo "== $guard"
  ran=$((ran + 1))
  bin="$out/${guard//\//-}"
  if ! (cd "$crate" && CARGO_MANIFEST_DIR="$crate" rustc --edition "$edition" --test "tests/$name.rs" -o "$bin" && "$bin"); then
    failed+=("$guard")
  # A guard that lost its tests (a moved file, a new cfg) must not pass empty.
  elif [ -z "$("$bin" --list | grep ': test$')" ]; then
    echo "no tests in $guard"
    failed+=("$guard")
  fi
done
[ "$ran" -gt 0 ] || { echo "no guard named $1"; exit 1; }
if [ ${#failed[@]} -gt 0 ]; then
  echo "##[error]source guards failed: ${failed[*]}"
  exit 1
fi
echo "$ran source guards passed"
