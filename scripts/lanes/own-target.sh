#!/bin/sh
# Per-worktree cargo targets for `lane.sh --own-target`, under ONE sweepable
# root, and their sweep. Sourced by lane.sh; run by the disk keepers and by
# hand (`sweep` is the cleanup-only path: no lane slot, no queue, no session).
#
#   scripts/lanes/own-target.sh dir [<worktree>]   # where that worktree's own target lives
#   scripts/lanes/own-target.sh list               # every own target and its marker
#   scripts/lanes/own-target.sh sweep [--dry-run]  # remove the ended and idle ones
#
# Why: the shared CARGO_TARGET_DIR mixes worktrees (cargo leaves a path
# crate's directory out of its artifact hash, README.md "Own target"), so
# benches, captures and perf runs build into a target of their own. Those
# used to sit in each checkout's apps/desktop/target (6-30 GB each) and
# nobody removed them: on 2026-12-15 mint fell to 28 GB free, under the
# lanes' 30 GB floor, and the floor refused the very sessions that would
# have cleaned up.
#
# Layout: $EXP_OWN_TARGET_ROOT (default ${XDG_CACHE_HOME:-~/.cache}/exp-targets)
# /<first 16 hex of sha256(worktree path)>/, holding cargo's output and the
# marker `exp-target`, key=value lines:
#   worktree=<absolute path>  owner=<lane owner>  session=<session id or ->
#   session_from=<env|owner|->  last_use=<epoch>  lane_pid=<pid of the lane.sh using it, or ->
# lane.sh writes it when a run starts (lane_pid = its own pid) and again at its
# end (last_use = then, lane_pid = -).
#
# The sweep removes a target (nothing outside the root, ever) when
#   - its session has ENDED: the worktree is gone, or the session is known
#     from the env (session_from=env, 8+ chars) and has neither a manifest
#     (EXP_SESSION_MANIFEST_DIR) nor a running process carrying it
#     (EXP_MCP_SESSION_ID in /proc/*/environ; no /proc = unknown = not ended),
#   - OR it is IDLE: last_use older than EXP_OWN_TARGET_IDLE_HOURS (4; a
#     value that is no number = 4, never under 10 minutes).
# The session rows live on the server; offline, "ended" is only that
# evidence, so the idle rule plus the lock rule carry the rest.
# It NEVER removes one
#   - whose marker's lane_pid still runs,
#   - while a live lane lock holder (any slot under EXP_LANE_LOCK_ROOT, by the
#     pid in its owner file) works in that worktree (cwd inside it), or when
#     that cannot be read (no /proc: fail closed),
#   - while any process has its cwd or an open file inside the target,
#   - without a marker (not ours) or with a name that is not 16 hex.
# A removal renames the dir to <root>/.gone-<name>-<pid> first (atomic: a
# build that starts meanwhile gets a fresh dir), then reads the marker there
# again: a lane.sh that marked it between the verdict and the move (lane_pid
# alive, last_use changed) or a process in it moves it back, kept. Only then
# is it deleted. A .gone-* dir is deleted later only once nothing runs in it.

own_target_root() {
  echo "${EXP_OWN_TARGET_ROOT:-${XDG_CACHE_HOME:-$HOME/.cache}/exp-targets}"
}

own_target_hash() {
  if command -v sha256sum >/dev/null 2>&1; then
    printf '%s' "$1" | sha256sum | cut -c1-16
  else
    printf '%s' "$1" | shasum -a 256 | cut -c1-16
  fi
}

# own_target_dir <worktree>
own_target_dir() {
  echo "$(own_target_root)/$(own_target_hash "$1")"
}

# The session for the marker, "<id> <from>": the env's (`env`), else an owner
# that is one (a uuid or 8+ hex, optionally `exp-session-`/`session-` first;
# `owner`), else `- -`. Only an `env` session can be found ENDED: an owner
# name is no proof that a session's processes would carry it.
own_target_session() {
  _ot_s=${EXP_MCP_SESSION_ID:-${EXP_SESSION_ID:-}}
  _ot_from=env
  if [ -z "$_ot_s" ]; then
    _ot_from=owner
    _ot_o=${1#exp-session-}
    _ot_o=${_ot_o#session-}
    if printf '%s\n' "$_ot_o" | grep -Eqx '[0-9a-f]{8}([0-9a-f-]*)'; then _ot_s=$_ot_o; fi
  fi
  case "$_ot_s" in '' | *[!A-Za-z0-9-]*) echo "- -" ;; *) echo "$_ot_s $_ot_from" ;; esac
}

# own_target_field <marker> <key>
own_target_field() {
  sed -n "s/^$2=//p" "$1" 2>/dev/null | head -n 1
}

# own_target_mark <dir> <worktree> <owner> <lane_pid or ->
own_target_mark() {
  mkdir -p "$1" || return 1
  _ot_sess=$(own_target_session "$3")
  printf 'worktree=%s\nowner=%s\nsession=%s\nsession_from=%s\nlast_use=%s\nlane_pid=%s\n' \
    "$2" "$3" "${_ot_sess% *}" "${_ot_sess#* }" "$(date +%s)" "$4" > "$1/exp-target.$$" \
    && mv -f "$1/exp-target.$$" "$1/exp-target"
}

own_target_pid_alive() {
  case "$1" in '' | - | *[!0-9]*) return 1 ;; esac
  _ot_st=$(ps -o stat= -p "$1" 2>/dev/null)
  case "$_ot_st" in '' | Z*) return 1 ;; *) return 0 ;; esac
}

# Is <path> or anything under it some process's cwd or open file? (Linux
# /proc; elsewhere lsof; neither = assume yes.)
own_target_in_use() {
  if [ -d /proc/self/fd ]; then
    for _ot_p in /proc/[0-9]*; do
      case "$(readlink "$_ot_p/cwd" 2>/dev/null)/" in "$1"/*) return 0 ;; esac
      ls -l "$_ot_p/fd" 2>/dev/null | grep -qF -- " -> $1/" && return 0
    done
    return 1
  fi
  command -v lsof >/dev/null 2>&1 || return 0
  lsof +D "$1" >/dev/null 2>&1
}

# Does a live lane lock holder work in <worktree>? (cwd from /proc, else
# lsof.) Fails closed: a live holder whose cwd cannot be read counts as
# working there.
own_target_lane_holds() {
  for _ot_l in "${EXP_LANE_LOCK_ROOT:-/tmp}"/exp-ios-sim-[0-9]* "${EXP_LANE_LOCK_ROOT:-/tmp}"/exp-android-emu-[0-9]* \
    "${EXP_LANE_LOCK_ROOT:-/tmp}"/exp-perf-heavy-[0-9]* "${EXP_LANE_LOCK_ROOT:-/tmp}"/exp-light-[0-9]*; do
    [ -d "$_ot_l" ] || continue
    _ot_pid=$(cut -d' ' -f3 "$_ot_l/owner" 2>/dev/null)
    own_target_pid_alive "$_ot_pid" || continue
    if [ -d /proc/self ]; then
      _ot_cwd=$(readlink "/proc/$_ot_pid/cwd" 2>/dev/null)
    else
      _ot_cwd=$(lsof -a -p "$_ot_pid" -d cwd -Fn 2>/dev/null | sed -n 's/^n//p' | head -n 1)
    fi
    [ -n "$_ot_cwd" ] || return 0
    case "$_ot_cwd/" in "$1"/*) return 0 ;; esac
  done
  return 1
}

# Has session <id> ended, by what this machine can see? 0 = ended.
own_target_session_ended() {
  case "$1" in '' | - | *[!A-Za-z0-9-]*) return 1 ;; esac
  [ "${#1}" -ge 8 ] || return 1
  [ -d /proc/self ] || return 1
  _ot_id8=$(printf '%s' "$1" | cut -c1-8)
  _ot_man=${EXP_SESSION_MANIFEST_DIR:-${XDG_STATE_HOME:-$HOME/.local/state}/exponential/session-manifests}
  ls "$_ot_man" 2>/dev/null | cut -c1-8 | grep -qx "$_ot_id8" && return 1
  for _ot_p in /proc/[0-9]*; do
    { tr '\0' '\n' < "$_ot_p/environ"; } 2>/dev/null | grep -q "^EXP_MCP_SESSION_ID=$_ot_id8" && return 1
  done
  return 0
}

# Prints why <dir> goes (0) or why it stays (1).
own_target_verdict() {
  _ot_m="$1/exp-target"
  [ -f "$_ot_m" ] || { echo "no marker"; return 1; }
  _ot_wt=$(own_target_field "$_ot_m" worktree)
  _ot_lp=$(own_target_field "$_ot_m" lane_pid)
  _ot_sid=$(own_target_field "$_ot_m" session)
  _ot_from=$(own_target_field "$_ot_m" session_from)
  _ot_last=$(own_target_field "$_ot_m" last_use)
  if own_target_pid_alive "$_ot_lp"; then echo "its lane.sh (pid $_ot_lp) runs"; return 1; fi
  if [ -n "$_ot_wt" ] && own_target_lane_holds "$_ot_wt"; then echo "a lane lock holder works in $_ot_wt"; return 1; fi
  if own_target_in_use "$1"; then echo "a process works in it"; return 1; fi
  if [ -z "$_ot_wt" ] || [ ! -d "$_ot_wt" ]; then echo "worktree gone (${_ot_wt:-none})"; return 0; fi
  if [ "$_ot_from" = env ] && own_target_session_ended "$_ot_sid"; then echo "session $_ot_sid ended"; return 0; fi
  _ot_h=${EXP_OWN_TARGET_IDLE_HOURS:-4}
  printf '%s\n' "$_ot_h" | grep -Eqx '[0-9]+(\.[0-9]+)?' || _ot_h=4
  _ot_idle_s=$(awk -v h="$_ot_h" 'BEGIN { s = h * 3600; if (s < 600) s = 600; printf "%d", s }')
  case "$_ot_last" in '' | *[!0-9]*) _ot_last=0 ;; esac
  _ot_age=$(( $(date +%s) - _ot_last ))
  if [ "$_ot_age" -ge "$_ot_idle_s" ]; then echo "idle for $((_ot_age / 60)) min"; return 0; fi
  echo "used $((_ot_age / 60)) min ago"
  return 1
}

# own_target_sweep [--dry-run]: one line per target on stdout. Always 0.
own_target_sweep() {
  _ot_dry=
  [ "${1:-}" = --dry-run ] && _ot_dry=1
  _ot_root=$(own_target_root)
  [ -d "$_ot_root" ] || return 0
  # Leftovers of an interrupted removal, or of a move back that found the
  # path taken: only once no lane.sh of theirs runs and nothing works in them.
  for _ot_d in "$_ot_root"/.gone-*; do
    [ -d "$_ot_d" ] || continue
    own_target_pid_alive "$(own_target_field "$_ot_d/exp-target" lane_pid)" && continue
    own_target_in_use "$_ot_d" && continue
    [ -n "$_ot_dry" ] || rm -rf "$_ot_d"
  done
  for _ot_d in "$_ot_root"/*; do
    [ -d "$_ot_d" ] || continue
    _ot_n=${_ot_d##*/}
    printf '%s\n' "$_ot_n" | grep -Eqx '[0-9a-f]{16}' || continue
    _ot_seen=$(own_target_field "$_ot_d/exp-target" last_use)
    if _ot_why=$(own_target_verdict "$_ot_d"); then
      _ot_kb=$(du -sk "$_ot_d" 2>/dev/null | cut -f1)
      _ot_size=$(awk -v k="${_ot_kb:-0}" 'BEGIN { if (k >= 1048576) printf "%.1f GB", k / 1048576; else printf "%d MB", k / 1024 }')
      if [ -n "$_ot_dry" ]; then
        echo "own-target: would remove $_ot_size $_ot_d ($_ot_why)"
      else
        _ot_g="$_ot_root/.gone-$_ot_n-$$"
        mv "$_ot_d" "$_ot_g" 2>/dev/null || continue
        # The race: a lane.sh may have marked it between the verdict and the
        # move. Read the marker again where it now is: its lane_pid alive, its
        # last_use moved or a process in it = move it back and keep it.
        [ -n "${EXP_OWN_TARGET_TEST_AFTER_MOVE:-}" ] && sh -c "$EXP_OWN_TARGET_TEST_AFTER_MOVE" own-target "$_ot_g"
        _ot_back=
        own_target_pid_alive "$(own_target_field "$_ot_g/exp-target" lane_pid)" && _ot_back="its lane.sh started"
        [ "$(own_target_field "$_ot_g/exp-target" last_use)" = "$_ot_seen" ] || _ot_back="it was used meanwhile"
        [ -z "$_ot_back" ] && own_target_in_use "$_ot_g" && _ot_back="a process works in it"
        if [ -n "$_ot_back" ]; then
          if [ ! -e "$_ot_d" ] && mv "$_ot_g" "$_ot_d" 2>/dev/null; then
            echo "own-target: keeps $_ot_d ($_ot_back)"
          else
            # Its path was taken meanwhile: left as .gone-* until its run ends.
            echo "own-target: keeps $_ot_g ($_ot_back; $_ot_d was recreated)"
          fi
          continue
        fi
        rm -rf "$_ot_g"
        echo "own-target: removed $_ot_size $_ot_d ($_ot_why)"
      fi
    else
      echo "own-target: keeps $_ot_d ($_ot_why)"
    fi
  done
  return 0
}

# Run as a command (not sourced).
case "${0##*/}" in
  own-target.sh)
    case "${1:-}" in
      dir) own_target_dir "$(cd "${2:-.}" && git rev-parse --show-toplevel)" ;;
      list)
        for d in "$(own_target_root)"/*/exp-target; do
          [ -f "$d" ] || continue
          echo "${d%/exp-target}: $(tr '\n' ' ' < "$d")"
        done ;;
      sweep) shift; own_target_sweep "$@" ;;
      *) echo "usage: $0 dir [<worktree>] | list | sweep [--dry-run]" >&2; exit 2 ;;
    esac
    ;;
esac
