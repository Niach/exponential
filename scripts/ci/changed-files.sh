#!/usr/bin/env bash
# #EXP-2787: the repo paths this CI run changes, one per line, for a step that
# scopes itself (desktop-touched.ts). eCode CI hands a pull_request or
# merge_train run's diff to every job as EXP_CI_CHANGED_FILES (set, maybe
# empty = known; apps/web/src/lib/ci/changed-files.ts): the runner fetches
# only the tested commit, so the job cannot diff against its base itself.
# Unset (a push, a manual run, a server without it, a diff too big): the
# tested commit's own change against its first parent, which on master (a
# squash merge) is the whole PR. Says on stderr which one it used.
set -euo pipefail
if [ -n "${EXP_CI_CHANGED_FILES+set}" ]; then
  echo "changed files: from the run (EXP_CI_CHANGED_FILES)" >&2
  [ -z "$EXP_CI_CHANGED_FILES" ] || printf '%s\n' "$EXP_CI_CHANGED_FILES"
else
  echo "changed files: EXP_CI_CHANGED_FILES unset, using HEAD's own change against its first parent" >&2
  git diff-tree --no-commit-id --name-only -r -m --first-parent HEAD
fi
