# EXP-1393: the device and heavy-build lane locks, ONE implementation.
#
# A lock is a directory (`mkdir` is atomic) holding an `owner` file whose
# first word names the holder: "<owner> <epoch> <pid> <host>". Work only after your own
# take_lock returned; release only what you own. release_lock REFUSES (exit 1,
# the lock stays) when the owner file names someone else, so one lane's
# cleanup can never free another lane's device.
#
#   . scripts/lanes/lock.sh    # sh, bash or zsh; then take_lock / release_lock <dir> <owner>
#   scripts/lanes/lane.sh <lane> <owner> -- <command...>   # the whole cycle
#
# Lane locks (lane_lock_dir): ios = the simulator, android = the emulator
# (one shared slot on a Mac: lane_devices_shared),
# heavy = one heavy build or perf run at a time (cargo, gradle, xcodebuild,
# captures), light = up to 3 short jobs at once (tsc, bun/vitest tests, small
# scripts; #EXP-2570). A machine's exp-lane-slots file can change a lane's
# slots (`heavy=N`, `light=N`); lane.sh takes any free slot.
#
# The pid is LANE_LOCK_PID (lane.sh sets its own, alive for the whole run).
# A waiter on the SAME host takes over a lock whose pid is gone (a session
# ended mid-run, EXP-1393 follow-up). A lock without a pid (taken by hand
# without LANE_LOCK_PID, or by an older lock.sh) is never taken over: set
# LANE_LOCK_PID to a process that lives as long as you hold the lock.
#
# #EXP-1844: the owner file also names the session (5th word, the first 8 of
# EXP_MCP_SESSION_ID), so a waiter sees WHO holds a lane and for how long. A
# heavy- or light-lane holder past LANE_MAX_HOLD_SECONDS (default 45 min,
# 0 = never) is handed over: #FEED-306: the next waiter first ENDS the
# holder's lane.sh and its whole process tree (TERM, KILL after
# LANE_KILL_GRACE_SECONDS), and refuses the handover when it cannot (a
# survivor): a lane never runs two heavy jobs at once. #EXP-2570: a holder
# that took the lock by hand (no lane.sh) is held to the same cap: the
# waiter ends what runs UNDER its LANE_LOCK_PID (never that process itself:
# it can be a person's shell) and revokes the lock; one without a pid has
# nothing to end and is revoked. The overrun is logged. Every
# take, wait, release, handover and overrun goes to the queue log
# (lane_log_file: ~/.local/state/exponential/lanes.log); `lane.sh status`
# prints holders and waiters.

LANE_LOCK_STALE_SECONDS=${LANE_LOCK_STALE_SECONDS:-300}
LANE_LOCK_POLL_SECONDS=${LANE_LOCK_POLL_SECONDS:-5}
LANE_MAX_HOLD_SECONDS=${LANE_MAX_HOLD_SECONDS:-2700}
LANE_KILL_GRACE_SECONDS=${LANE_KILL_GRACE_SECONDS:-20}

# #FEED-306: <pid> and every descendant of it, one per line (a snapshot of
# the process table: `ps` on Linux and macOS alike).
lane_tree_pids() {
  case "$1" in '' | *[!0-9]*) return 0 ;; esac
  ps -A -o pid= -o ppid= 2>/dev/null | awk -v root="$1" '
    { parent[$1] = $2; n++; pids[n] = $1 }
    END {
      keep[root] = 1
      grown = 1
      while (grown) {
        grown = 0
        for (i = 1; i <= n; i++) {
          p = pids[i]
          if (!(p in keep) && (parent[p] in keep)) { keep[p] = 1; grown = 1 }
        }
      }
      for (p in keep) print p
    }'
}

# True when any of the pids still runs (a zombie has ended: only its
# parent's wait is left).
lane_any_alive() {
  for _lane_p in "$@"; do
    _lane_st=$(ps -o stat= -p "$_lane_p" 2>/dev/null)
    case "$_lane_st" in '' | Z*) ;; *) return 0 ;; esac
  done
  return 1
}

# True when <pid> runs scripts/lanes/lane.sh (the only holder whose process
# tree a waiter may end: never a person's shell that took a lock by hand).
lane_pid_is_lane() {
  case "$1" in '' | *[!0-9]*) return 1 ;; esac
  ps -o args= -p "$1" 2>/dev/null | grep -q 'lane\.sh'
}

# #FEED-306: ends <pid> and its whole process tree: TERM, then KILL after
# <grace> seconds for whatever is left (descendants forked meanwhile
# included). 0 = nothing of it runs any more. #EXP-2570: a third argument
# `children` ends only its descendants and leaves <pid> itself running.
lane_end_tree() {
  _lane_tree=$(lane_tree_pids "$1" | lane_drop_root "$1" "${3:-}")
  [ -n "$_lane_tree" ] || return 0
  # shellcheck disable=SC2086
  kill -TERM $_lane_tree 2>/dev/null
  _lane_waited=0
  # shellcheck disable=SC2086
  while lane_any_alive $_lane_tree && [ "$_lane_waited" -lt "$2" ]; do
    sleep 1
    _lane_waited=$((_lane_waited + 1))
  done
  # shellcheck disable=SC2086
  if lane_any_alive $_lane_tree; then
    _lane_tree="$_lane_tree $(lane_tree_pids "$1" | lane_drop_root "$1" "${3:-}")"
    kill -KILL $_lane_tree 2>/dev/null
    _lane_waited=0
    while lane_any_alive $_lane_tree && [ "$_lane_waited" -lt 5 ]; do
      sleep 1
      _lane_waited=$((_lane_waited + 1))
    done
  fi
  # shellcheck disable=SC2086
  ! lane_any_alive $_lane_tree
}

# Filters <pid> itself out of a pid list when <mode> is `children`.
lane_drop_root() {
  if [ "$2" = children ]; then grep -vx "$1"; else cat; fi
  return 0
}

# True when the ios and android lanes share ONE slot: on a Mac by default
# (EXP_LANE_DEVICES_SHARED=1/0 overrides). 2026-12-16: the MacBook ran an
# Android emulator with gradle beside an xcodebuild + simulator, swap grew
# from 4 to 16 GB in 15 minutes and free disk fell under the 30 GB floor.
# Mint keeps two device lanes.
lane_devices_shared() {
  case "${EXP_LANE_DEVICES_SHARED:-}" in
    1) return 0 ;;
    0) return 1 ;;
  esac
  [ "$(uname -s)" = Darwin ]
}

lane_lock_dir() {
  case "$1" in
    ios) echo "${EXP_LANE_LOCK_ROOT:-/tmp}/exp-ios-sim-1" ;;
    android)
      if lane_devices_shared; then echo "${EXP_LANE_LOCK_ROOT:-/tmp}/exp-ios-sim-1"
      else echo "${EXP_LANE_LOCK_ROOT:-/tmp}/exp-android-emu-1"; fi ;;
    heavy) echo "${EXP_LANE_LOCK_ROOT:-/tmp}/exp-perf-heavy-1" ;;
    light) echo "${EXP_LANE_LOCK_ROOT:-/tmp}/exp-light-1" ;;
    *) echo "lane_lock_dir: unknown lane '$1' (ios, android, heavy, light)" >&2; return 2 ;;
  esac
}

# The holder named by the lock's owner file (empty = none written).
lock_owner() {
  cut -d' ' -f1 "$1/owner" 2>/dev/null
}

# Word <n> of <dir>'s owner file: 1 owner, 2 epoch, 3 pid, 4 host, 5 session.
lock_field() {
  cut -d' ' -f"$2" "$1/owner" 2>/dev/null
}

# This session's short id (the first 8 of EXP_MCP_SESSION_ID), `-` = none.
lane_session() {
  _lane_s=${EXP_MCP_SESSION_ID:-${EXP_SESSION_ID:-}}
  _lane_s=$(printf '%s' "$_lane_s" | cut -c1-8)
  echo "${_lane_s:--}"
}

# Seconds as `1h05m`, `12m`, `40s`.
lane_age() {
  if [ "$1" -ge 3600 ]; then
    printf '%dh%02dm\n' $(($1 / 3600)) $(($1 % 3600 / 60))
  elif [ "$1" -ge 60 ]; then
    printf '%dm\n' $(($1 / 60))
  else
    printf '%ds\n' "$1"
  fi
}

# Seconds <dir>'s holder has held it (empty = no readable start).
lock_held_seconds() {
  _lane_t=$(lock_field "$1" 2)
  case "$_lane_t" in '' | *[!0-9]*) return 1 ;; esac
  echo $(( $(date +%s) - _lane_t ))
}

# "held by <owner> (session <s>, pid <p>) for <age>": what a waiter sees.
lock_describe() {
  _lane_o=$(lock_owner "$1")
  _lane_held=$(lock_held_seconds "$1") && _lane_for=" for $(lane_age "$_lane_held")" || _lane_for=
  echo "held by ${_lane_o:-nobody yet} (session $(lock_field "$1" 5 | grep . || echo -), pid $(lock_field "$1" 3 | grep . || echo -))$_lane_for"
}

# The queue log (#EXP-1844). LANE_LOG overrides it.
lane_log_file() {
  echo "${LANE_LOG:-${XDG_STATE_HOME:-$HOME/.local/state}/exponential/lanes.log}"
}

# Appends "<utc time> <lock dir name> <event> <details…>". Never a failure.
lane_log() {
  _lane_log=$(lane_log_file)
  { mkdir -p "$(dirname "$_lane_log")" && echo "$(date -u +%Y-%m-%dT%H:%M:%SZ) $(basename "$1") $2" >> "$_lane_log"; } 2>/dev/null
  return 0
}

# How long <dir>'s holder may keep it before a waiter takes over, in seconds:
# LANE_MAX_HOLD_SECONDS for a heavy or light slot, 0 (no limit) for the
# devices: a simulator or emulator in use is never shared.
lane_max_hold() {
  case "$(basename "$1")" in
    exp-perf-heavy-* | exp-light-*) echo "$LANE_MAX_HOLD_SECONDS" ;;
    *) echo 0 ;;
  esac
}

# True when <dir>'s holder is past its lane's max hold.
lock_overdue() {
  _lane_max=$(lane_max_hold "$1")
  [ "${_lane_max:-0}" -gt 0 ] 2>/dev/null || return 1
  _lane_held=$(lock_held_seconds "$1") || return 1
  [ "$_lane_held" -gt "$_lane_max" ]
}

# The waiter registry `lane.sh status` reads: one file per waiting pid,
# "<owner> <since> <pid> <session> <queue> <ticket> <poll>", named
# "<queue>.<pid>". <queue> is the lock dir's name (lane.sh: the lane's slot 1
# for every slot). #EXP-2055: try_take_lock serves the queue first come,
# first served by <ticket> (nanoseconds where `date` has them). A waiter
# touches its file every poll; one not touched for 2 polls + 60 s (a
# take_lock interrupted in a shell that lives on) is skipped, a dead pid's
# file is pruned.
lane_waiters_dir() {
  echo "${EXP_LANE_LOCK_ROOT:-/tmp}/exp-lane-waiters"
}

lane_ticket() {
  _lane_tk=$(date +%s%N 2>/dev/null)
  case "$_lane_tk" in '' | *[!0-9]*) _lane_tk="$(date +%s)000000000" ;; esac
  echo "$_lane_tk"
}

# Starts waiting for <dir> as <owner> (once per wait): logs `wait` with the
# holder, registers the waiter and remembers since when (for `take`). Every
# later call (one per poll) marks the waiter as still polling.
lane_wait_begin() {
  _lane_wf="$(lane_waiters_dir)/$(basename "$1").${LANE_LOCK_PID:-$$}"
  if [ -n "${_lane_wait_since:-}" ]; then
    touch "$_lane_wf" 2>/dev/null
    return 0
  fi
  _lane_wait_ticket=$(lane_ticket)
  _lane_wait_since=${_lane_wait_ticket%?????????}
  lane_log "$1" "wait owner=$2 session=$(lane_session) pid=${LANE_LOCK_PID:-$$} holder=$(lock_owner "$1") holder_session=$(lock_field "$1" 5) holder_pid=$(lock_field "$1" 3)"
  mkdir -p "$(lane_waiters_dir)" 2>/dev/null && echo "$2 $_lane_wait_since ${LANE_LOCK_PID:-$$} $(lane_session) $(basename "$1") $_lane_wait_ticket $LANE_LOCK_POLL_SECONDS" > "$_lane_wf" 2>/dev/null
  return 0
}

lane_wait_end() {
  rm -f "$(lane_waiters_dir)"/*."${LANE_LOCK_PID:-$$}" 2>/dev/null
  return 0
}

# True when <owner> holds a slot of <queue dir>'s lane under a live pid other
# than <pid> (slot 1 = <queue dir>, slot k its `-k` sibling).
lane_owner_holds() {
  # `ls`, not a glob: zsh aborts on a glob without matches.
  _lane_base=$(basename "$1")
  for _lane_n in $(ls "$(dirname "$1")" 2>/dev/null); do
    if [ "$_lane_n" != "$_lane_base" ]; then
      case "$_lane_base" in *-1) ;; *) continue ;; esac
      case "$_lane_n" in "${_lane_base%-1}"-*) ;; *) continue ;; esac
      case "${_lane_n#"${_lane_base%-1}"-}" in '' | *[!0-9]* | 1) continue ;; esac
    fi
    _lane_d="$(dirname "$1")/$_lane_n"
    [ -r "$_lane_d/owner" ] || continue
    [ "$(lock_field "$_lane_d" 1)" = "$2" ] || continue
    [ "$(lock_field "$_lane_d" 3)" = "$3" ] && continue
    lock_holder_dead "$_lane_d" && continue
    return 0
  done
  return 1
}

# #EXP-2055: true when no live waiter on <queue dir> is ahead of us (<owner>,
# LANE_LOCK_PID). Ahead = an earlier ticket (pid breaks a tie), or any waiter
# at all while we are not registered yet. A waiter whose owner already holds
# a slot of the lane is behind everyone; so are we when our owner does.
lane_my_turn() {
  _lane_me=${LANE_LOCK_PID:-$$}
  _lane_mine=${_lane_wait_ticket:-}
  lane_owner_holds "$1" "$2" "$_lane_me" && _lane_mine=
  _lane_now=$(date +%s)
  _lane_wd=$(lane_waiters_dir)
  for _lane_n in $(ls "$_lane_wd" 2>/dev/null); do
    case "$_lane_n" in "$(basename "$1")".*) ;; *) continue ;; esac
    _lane_f="$_lane_wd/$_lane_n"
    [ -f "$_lane_f" ] || continue
    read -r _w_owner _w_since _w_pid _w_session _w_queue _w_ticket _w_poll < "$_lane_f" || continue
    case "$_w_pid" in '' | *[!0-9]*) continue ;; esac
    [ "$_w_pid" = "$_lane_me" ] && continue
    if ! ps -p "$_w_pid" >/dev/null 2>&1; then rm -f "$_lane_f"; continue; fi
    case "$_w_ticket" in '' | *[!0-9]*) _w_ticket="${_w_since}000000000" ;; esac
    _w_poll=${_w_poll%%.*}
    case "$_w_poll" in '' | *[!0-9]*) _w_poll=$LANE_LOCK_POLL_SECONDS; _w_poll=${_w_poll%%.*} ;; esac
    _w_mtime=$(stat -c %Y "$_lane_f" 2>/dev/null || stat -f %m "$_lane_f" 2>/dev/null) || continue
    [ $(( _lane_now - _w_mtime )) -gt $(( 2 * ${_w_poll:-0} + 60 )) ] && continue
    lane_owner_holds "$1" "$_w_owner" "$_w_pid" && continue
    [ -z "$_lane_mine" ] && return 1
    [ "$_w_ticket" -lt "$_lane_mine" ] && return 1
    [ "$_w_ticket" -eq "$_lane_mine" ] && [ "$_w_pid" -lt "$_lane_me" ] && return 1
  done
  return 0
}

# Blocks until <dir> is ours. A dir left without an owner file for longer
# than LANE_LOCK_STALE_SECONDS (a holder killed between mkdir and the write)
# is reclaimed; an owned lock is never taken over. The owner file is written
# with noclobber: if two waiters reclaim the same stale dir at once, only the
# first write wins and the other keeps waiting.
take_lock() {
  [ -n "${1:-}" ] && [ -n "${2:-}" ] || { echo "take_lock: usage: take_lock <dir> <owner>" >&2; return 2; }
  lock_owner_ok "$2" || return 2
  _lane_seen_holder=
  while ! try_take_lock "$1" "$2"; do
    lane_wait_begin "$1" "$2"
    # Named once per holder, not every poll.
    if [ "$(cat "$1/owner" 2>/dev/null)" != "$_lane_seen_holder" ]; then
      _lane_seen_holder=$(cat "$1/owner" 2>/dev/null)
      echo "take_lock: $1 busy: $(lock_describe "$1"), waiting" >&2
    fi
    sleep "$LANE_LOCK_POLL_SECONDS"
  done
}

# ONE attempt at <dir> (no wait): 0 = it is ours now. Reclaims a dead
# holder's lock and a stale ownerless dir exactly as take_lock always did,
# and hands over a heavy slot whose holder is past its max hold (#EXP-1844).
# #EXP-2055: only when it is our turn in <queue dir>'s waiter queue (default
# <dir>; lane.sh passes the lane's slot 1 for every slot).
try_take_lock() {
  lane_my_turn "${3:-$1}" "$2" || return 1
  while ! { mkdir "$1" 2>/dev/null && (set -C; echo "$2 $(date +%s) ${LANE_LOCK_PID:--} $(lane_lock_host) $(lane_session)" > "$1/owner") 2>/dev/null; }; do
    if lock_holder_dead "$1" || lock_overdue "$1"; then
      lock_take_over "$1" "$2" && continue
    fi
    if [ -d "$1" ] && [ ! -e "$1/owner" ]; then
      # GNU stat first: its `-f` is filesystem mode, not BSD's format flag.
      # No mtime = not stale: a failed stat never reclaims.
      mtime=$(stat -c %Y "$1" 2>/dev/null || stat -f %m "$1" 2>/dev/null) || mtime=
      if [ -n "$mtime" ] && [ $(( $(date +%s) - mtime )) -gt "$LANE_LOCK_STALE_SECONDS" ]; then
        rmdir "$1" 2>/dev/null && continue
      fi
    fi
    return 1
  done
  _lane_now=$(date +%s)
  lane_log "$1" "take owner=$2 session=$(lane_session) pid=${LANE_LOCK_PID:--} waited=$(( _lane_now - ${_lane_wait_since:-$_lane_now} ))s"
  lane_wait_end
  _lane_wait_since=
  _lane_wait_ticket=
}

# How many holders <lane> admits on THIS machine (lines `heavy=2`), else the
# lane's default: 3 for light (#EXP-2570), 1 for every other lane:
# the machine's config `${XDG_CONFIG_HOME:-$HOME/.config}/exponential/lane-slots`
# (survives a reboot), then `${EXP_LANE_LOCK_ROOT:-/tmp}/exp-lane-slots`
# (a one-off override; the later line wins).
# Slot 1 is the lane's classic dir (lane_lock_dir); slot k appends `-k`'s
# number in place of the trailing 1 (exp-perf-heavy-2, …).
lane_slots() {
  n=$(cat "${XDG_CONFIG_HOME:-$HOME/.config}/exponential/lane-slots" "${EXP_LANE_LOCK_ROOT:-/tmp}/exp-lane-slots" 2>/dev/null \
    | sed -n "s/^$1=\([0-9][0-9]*\)[[:space:]]*$/\1/p" | tail -n 1)
  case "$n" in
    '' | 0) if [ "$1" = light ]; then echo 3; else echo 1; fi ;;
    *) echo "$n" ;;
  esac
}

lane_slot_dir() {
  base=$(lane_lock_dir "$1") || return 2
  echo "${base%-1}-$2"
}

lane_lock_host() {
  hostname 2>/dev/null | cut -d. -f1
}

# True when <dir>'s owner file names a pid on this host and no such process
# exists. No pid, another host or an unreadable file = alive (never taken).
lock_holder_dead() {
  # cut, not `set -- $line`: zsh does not word-split an unquoted variable.
  [ -r "$1/owner" ] || return 1
  _lane_pid=$(cut -d' ' -f3 "$1/owner" 2>/dev/null)
  _lane_host=$(cut -d' ' -f4 "$1/owner" 2>/dev/null)
  case "$_lane_pid" in '' | *[!0-9]*) return 1 ;; esac
  [ -n "$_lane_host" ] && [ "$_lane_host" = "$(lane_lock_host)" ] || return 1
  ! ps -p "$_lane_pid" >/dev/null 2>&1
}

# Removes a dead or overdue holder's <dir> under a short takeover mutex,
# re-checking inside it so two waiters never both remove (one could remove
# the other's fresh lock). A mutex older than 60 s (its taker died inside) is
# reclaimed. <taker> (optional) names who takes it, for the log.
lock_take_over() {
  _lane_seen=$(cat "$1/owner" 2>/dev/null) || return 1
  if ! mkdir "$1.takeover" 2>/dev/null; then
    mtime=$(stat -c %Y "$1.takeover" 2>/dev/null || stat -f %m "$1.takeover" 2>/dev/null) || mtime=
    [ -n "$mtime" ] && [ $(( $(date +%s) - mtime )) -gt 60 ] && rmdir "$1.takeover" 2>/dev/null
    return 1
  fi
  # #FEED-306: 0 only when the dir went (a refused handover must not make
  # try_take_lock retry at once, for ever).
  _lane_took=1
  if [ "$(cat "$1/owner" 2>/dev/null)" = "$_lane_seen" ]; then
    _lane_desc=$(lock_describe "$1")
    _lane_held=$(lock_held_seconds "$1") || _lane_held=-
    if lock_holder_dead "$1"; then
      echo "take_lock: taking over $1 from '$(echo "$_lane_seen" | cut -d' ' -f1)' (pid $(echo "$_lane_seen" | cut -d' ' -f3) is gone)" >&2
      lane_log "$1" "takeover owner=$(lock_owner "$1") session=$(lock_field "$1" 5) pid=$(lock_field "$1" 3) held=${_lane_held}s reason=dead to=${2:-?}"
      rm -rf "$1"
      _lane_took=0
    elif lock_overdue "$1"; then
      # #FEED-306: never two heavy jobs: the overrun holder's lane.sh and
      # its build go first (before, the build ran on: on 2026-11-24 a cargo
      # build held mint's expbg.slice over its memory.high for 4 hours
      # after its slot was handed on). A holder that is no lane.sh of this
      # host, or that survives, keeps the slot.
      _lane_hpid=$(lock_field "$1" 3)
      _lane_hhost=$(lock_field "$1" 4)
      _lane_line="owner=$(lock_owner "$1") session=$(lock_field "$1" 5) pid=$_lane_hpid held=${_lane_held}s"
      if [ -n "$_lane_hhost" ] && [ "$_lane_hhost" != "$(lane_lock_host)" ]; then
        lane_log "$1" "handover-refused $_lane_line reason=overdue to=${2:-?} why=another-host"
      elif ! lane_pid_is_lane "$_lane_hpid"; then
        # #EXP-2570: taken by hand (take_lock without lane.sh). Before, such a
        # holder kept the slot for ever (103 holds past 45 min in 21 days on
        # mint, one of 25 h). Its LANE_LOCK_PID may be a person's shell or a
        # keeper process: only what runs under it is ended, then the lock is
        # revoked. Never when this waiter itself runs under it.
        case "$_lane_hpid" in
          '' | *[!0-9]*)
            echo "take_lock: $1 $_lane_desc, taken by hand without a pid, past the lane's max hold of $(lane_age "$(lane_max_hold "$1")"): revoking it" >&2
            lane_log "$1" "revoke $_lane_line reason=overdue to=${2:-?} why=no-pid"
            rm -rf "$1"
            _lane_took=0
            ;;
          *)
            if [ "$_lane_hpid" -le 1 ] || lane_tree_pids "$_lane_hpid" | grep -qx -e "$$" -e "${LANE_LOCK_PID:-$$}"; then
              lane_log "$1" "handover-refused $_lane_line reason=overdue to=${2:-?} why=waiter-inside"
            else
              echo "take_lock: $1 $_lane_desc, taken by hand, past the lane's max hold of $(lane_age "$(lane_max_hold "$1")"): ending what runs under pid $_lane_hpid, then revoking it" >&2
              lane_log "$1" "end $_lane_line reason=overdue to=${2:-?} scope=children"
              if lane_end_tree "$_lane_hpid" "$LANE_KILL_GRACE_SECONDS" children; then
                lane_log "$1" "revoke $_lane_line reason=overdue to=${2:-?} why=hand-held"
                rm -rf "$1"
                _lane_took=0
              else
                echo "take_lock: $1: the overdue hand-held job under pid $_lane_hpid did not end; the slot stays with it" >&2
                lane_log "$1" "handover-refused $_lane_line reason=overdue to=${2:-?} why=still-running"
              fi
            fi
            ;;
        esac
      else
        echo "take_lock: $1 $_lane_desc, past the lane's max hold of $(lane_age "$(lane_max_hold "$1")"): ending its job, then taking the slot over" >&2
        lane_log "$1" "end $_lane_line reason=overdue to=${2:-?}"
        if lane_end_tree "$_lane_hpid" "$LANE_KILL_GRACE_SECONDS"; then
          lane_log "$1" "handover $_lane_line reason=overdue to=${2:-?}"
          rm -rf "$1"
          _lane_took=0
        else
          echo "take_lock: $1: the overdue job of pid $_lane_hpid did not end; the slot stays with it" >&2
          lane_log "$1" "handover-refused $_lane_line reason=overdue to=${2:-?} why=still-running"
        fi
      fi
    fi
  else
    # Changed hands meanwhile: look again.
    _lane_took=0
  fi
  rmdir "$1.takeover"
  return "$_lane_took"
}

# An owner is one word: lock_owner reads the first word back.
lock_owner_ok() {
  case "$1" in
    *" "* | *"	"*) echo "lane lock: owner '$1' must be one word" >&2; return 2 ;;
  esac
}

# Removes <dir> only when its owner file names <owner> (and, when both sides
# know one, LANE_LOCK_PID: a holder whose slot was handed over to a waiter
# of the same owner name never frees the new holder's lock). Nothing there =
# done.
release_lock() {
  [ -n "${1:-}" ] && [ -n "${2:-}" ] || { echo "release_lock: usage: release_lock <dir> <owner>" >&2; return 2; }
  lock_owner_ok "$2" || return 2
  [ -e "$1" ] || return 0
  holder=$(lock_owner "$1")
  if [ "$holder" != "$2" ]; then
    echo "release_lock: refusing to remove $1: owned by '${holder:-nobody}', not '$2'" >&2
    return 1
  fi
  _lane_pid=$(lock_field "$1" 3)
  case "$_lane_pid" in
    '' | *[!0-9]*) ;;
    *)
      if [ -n "${LANE_LOCK_PID:-}" ] && [ "$_lane_pid" != "$LANE_LOCK_PID" ]; then
        echo "release_lock: refusing to remove $1: held by pid $_lane_pid now, not $LANE_LOCK_PID (handed over)" >&2
        return 1
      fi
      ;;
  esac
  _lane_held=$(lock_held_seconds "$1") || _lane_held=-
  rm -rf "$1"
  lane_log "$1" "release owner=$2 session=$(lane_session) pid=${LANE_LOCK_PID:--} held=${_lane_held}s"
}
