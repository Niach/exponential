#!/bin/sh
# #EXP-2571: one Gradle build at a time on the Mint's two runners.
#
#   .github/scripts/mint-gradle-lock.sh ./gradlew <tasks…>
#
# The Mint's runners share a tool cache volume (/opt/hostedtoolcache, compose
# volume `toolcache`): an flock on a file in it serializes the Gradle steps of
# both runners (flock works across containers on one kernel). 41 of mint's 94
# OOM kills (2026-11-21..12-04) hit Gradle in a CI container, 39 of them on
# 2026-12-03 while both runners built Android at once next to the agents.
# A GitHub-hosted runner, a runner without that volume or without flock runs
# the command as it is. EXP_GRADLE_LOCK overrides the lock file.
lock=${EXP_GRADLE_LOCK:-/opt/hostedtoolcache/.exp-gradle.lock}
if [ "${RUNNER_ENVIRONMENT:-}" != github-hosted ] && command -v flock >/dev/null 2>&1 \
  && [ -d "$(dirname "$lock")" ] && [ -w "$(dirname "$lock")" ]; then
  if ! flock -n "$lock" true; then
    echo "mint-gradle-lock: another runner's Gradle build holds $lock; waiting for it"
  fi
  exec flock "$lock" "$@"
fi
exec "$@"
