#!/bin/sh
# #EXP-2582: lane.sh as a thin client of the device job queue
# (`exponential lane`, packages/eagent fixtures/lanes.json; sourced by
# lane.sh). While a CLI on this machine knows `lane`, the queue orders the
# lane's jobs (FIFO per class, memory admission, the disk floor, max hold)
# and a granted session is woken on its `lane:<class>` watch; lane.sh still
# takes the lock files after the grant, so older lane.sh copies (locks only)
# and this one never share a slot. LANE_QUEUE=0, or no such CLI = the locks
# alone, as before.

# The first CLI that knows `exponential lane` ($LANE_QUEUE_CLI, then PATH).
lane_queue_cli() {
  [ "${LANE_QUEUE:-1}" != 0 ] || return 1
  for cli in ${LANE_QUEUE_CLI:-} $(command -v exponential 2>/dev/null); do
    [ -x "$cli" ] || continue
    "$cli" lane status >/dev/null 2>&1 && { echo "$cli"; return 0; }
  done
  return 1
}

# This session's full id (the watch the server fires names it), `-` = none.
lane_queue_session() {
  echo "${EXP_MCP_SESSION_ID:-${EXP_SESSION_ID:--}}"
}

# lane_queue_take <cli> <lane> <job> <owner>: ask, then wait for the grant.
# 0 = granted; 75 = refused (disk); 1 = the queue failed (the caller falls
# back to the locks alone). Leaves when the caller is gone (lane_orphaned).
lane_queue_take() {
  q_cli=$1 q_lane=$2 q_job=$3 q_owner=$4
  q_out=$("$q_cli" lane ask "$q_lane" --job "$q_job" --owner "$q_owner" --pid "$$" --session "$(lane_queue_session)" 2>&1)
  q_rc=$?
  q_said=
  while :; do
    case $q_rc in
      0) [ -n "$q_said" ] && echo "lane.sh: $q_lane: granted by the queue ($q_out)" >&2; return 0 ;;
      75) echo "lane.sh: $q_lane: REFUSED by the queue: below the disk floor. Delete the targets this session no longer needs, then run again." >&2; return 75 ;;
      10)
        # `queued N` / `waiting N`: said once per place.
        q_place=${q_out##* }
        if [ "$q_place" != "$q_said" ]; then
          echo "lane.sh: $q_lane: number $q_place in the device queue (exponential lane status)" >&2
          q_said=$q_place
        fi
        ;;
      11)
        # Gone (released or ended meanwhile): ask again.
        q_out=$("$q_cli" lane ask "$q_lane" --job "$q_job" --owner "$q_owner" --pid "$$" --session "$(lane_queue_session)" 2>&1)
        q_rc=$?
        continue
        ;;
      *) echo "lane.sh: $q_lane: the device queue failed ($q_out); using the lane locks alone" >&2; return 1 ;;
    esac
    if command -v lane_orphaned >/dev/null 2>&1 && lane_orphaned; then
      "$q_cli" lane release --job "$q_job" >/dev/null 2>&1
      echo "lane.sh: $q_lane: the caller (pid $lane_parent) is gone; not waiting any longer" >&2
      exit 129
    fi
    sleep "${LANE_LOCK_POLL_SECONDS:-5}"
    q_out=$("$q_cli" lane state --job "$q_job" 2>&1)
    q_rc=$?
  done
}
