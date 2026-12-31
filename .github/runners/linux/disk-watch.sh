#!/bin/bash
# The Mint's disk watch (#EXP-3018): a systemd user service (installed by
# install-disk-keeper.sh) that looks at the free space every few seconds. The
# keeper's timer comes every 15 minutes; on 2026-12-30 mint fell from 39 GB free to
# 0 in six, and nobody could say who had written it.
#
# It reacts when the disk
#   - fell by DISK_WATCH_FALL_GB (8) within DISK_WATCH_WINDOW_S (60) and less than
#     DISK_WATCH_CARE_GB (150) is left, or
#   - goes below DISK_WATCH_FLOOR_GB (40), and again for every 5 GB it loses below it,
# at most once in DISK_WATCH_AGAIN_S (60). A reaction
#   1. runs `disk-keeper.sh --urgent` (what ended CI jobs left, then whole idle build
#      targets, oldest first), then starts the keeper's normal run;
#   2. meanwhile logs who wrote the most since the start of the window: the session, CI job,
#      container or service (its cgroup's written bytes, so ended processes and root's
#      containers count too), its busiest process and the folders it writes to.
#      Names and folders only, never a command line: those can hold secrets.
# It never stops anything: a CI job that fills the disk is stopped by its runner
# (apps/desktop/crates/ci-runner/src/disk.rs); a session is never stopped.
#
#   disk-watch.sh         run until stopped
#   disk-watch.sh --who   print who writes the most over the next 10 s
# Log: ~/.local/state/exponential/disk-keeper.log (the keeper's own).
# Env: the DISK_WATCH_* above (GB, decimals allowed), DISK_WATCH_EVERY_S (5). For the
# test: DISK_WATCH_FREE_CMD (prints free KB), DISK_WATCH_CGROUPS, DISK_WATCH_PROC,
# DISK_WATCH_KEEPER, DISK_WATCH_START_CMD, DISK_WATCH_LOOKS (stop after that many).
set -uo pipefail

EVERY="${DISK_WATCH_EVERY_S:-5}"
WINDOW="${DISK_WATCH_WINDOW_S:-60}"
AGAIN="${DISK_WATCH_AGAIN_S:-60}"
CGROUPS="${DISK_WATCH_CGROUPS:-/sys/fs/cgroup}"
PROC="${DISK_WATCH_PROC:-/proc}"
KEEPER="${DISK_WATCH_KEEPER:-$(cd "$(dirname "$0")" && pwd)/disk-keeper.sh}"
START_CMD="${DISK_WATCH_START_CMD:-systemctl --user start --no-block exp-disk-keeper.service}"
LOOKS="${DISK_WATCH_LOOKS:-0}"
LOG_DIR="${XDG_STATE_HOME:-$HOME/.local/state}/exponential"
LOG="$LOG_DIR/disk-keeper.log"

gb_kb() { awk -v g="$1" 'BEGIN { printf "%d", g * 1048576 }'; }
human() { awk -v k="$1" 'BEGIN { printf "%.1f GB", k / 1048576 }'; }
FALL_KB="$(gb_kb "${DISK_WATCH_FALL_GB:-8}")"
CARE_KB="$(gb_kb "${DISK_WATCH_CARE_GB:-150}")"
FLOOR_KB="$(gb_kb "${DISK_WATCH_FLOOR_GB:-40}")"
STEP_KB="$(gb_kb 5)"

case "${1:-}" in
  "") ;;
  --who) ;;
  *) echo "usage: $0 [--who]" >&2; exit 2 ;;
esac

log() { echo "$(date '+%Y-%m-%d %H:%M:%S') watch: $*" >> "$LOG"; }
free_kb() {
  if [ -n "${DISK_WATCH_FREE_CMD:-}" ]; then $DISK_WATCH_FREE_CMD; else df -Pk "$HOME" | awk 'NR == 2 { print $4 }'; fi
}

# "<cgroup dir>\t<written KB>\t<S|P>" for every cgroup. S, with an io.stat: a write shows once
# per device it passes (LVM, then the disk), the largest line is the amount. P, a
# session's or CI step's scope mostly has none (systemd turns the io controller on
# only where a unit asks for it): there its processes' own counts, each with its
# ended children's. (A scope a session starts itself with systemd-run and waits
# for counts in both.) Time limits: a read in /proc can wait for a stuck process.
# A read that ran into its limit = no sample (1): half of one would blame whoever it
# left out before.
written() {
  local io procs stat
  io="$(timeout 3 grep -sH '^write_bytes' "$PROC"/[0-9]*/io 2>/dev/null)"
  [ $? -ne 124 ] || return 1
  procs="$(find "$CGROUPS" -name cgroup.procs -type f 2>/dev/null | while IFS= read -r f; do
    [ -e "${f%/*}/io.stat" ] || printf '%s\0' "$f"
  done | timeout 3 xargs -0 -r grep -sH . 2>/dev/null)"
  [ $? -ne 124 ] || return 1
  stat="$(find "$CGROUPS" -name io.stat -type f -print0 2>/dev/null | timeout 3 xargs -0 -r grep -sH wbytes= 2>/dev/null)"
  [ $? -ne 124 ] || return 1
  printf '%s\n' "$io" "$procs" | awk '
    match($0, /\/[0-9]+\/io:write_bytes: /) { pid = substr($0, RSTART + 1); sub(/\/.*/, "", pid); kb[pid] = $NF / 1024; next }
    { i = index($0, "/cgroup.procs:"); if (i) { d = substr($0, 1, i - 1); w[d] += kb[substr($0, i + 14)] } }
    END { for (d in w) printf "%s\t%d\tP\n", d, w[d] }'
  printf '%s\n' "$stat" | awk '
    { i = index($0, "/io.stat:"); dir = substr($0, 1, i - 1)
      if (i && match($0, /wbytes=[0-9]+/)) { v = substr($0, RSTART + 7, RLENGTH - 7) / 1024; if (v > w[dir]) w[dir] = v } }
    END { for (d in w) printf "%s\t%d\tS\n", d, w[d] }'
}
# The three cgroups that wrote the most from the first sample to the later ones,
# "<KB>\t<dir>\t<rest?>". A cgroup newer than the first sample counts from 0, one
# that ended since by the last sample that saw it. The kernel's count of a parent
# holds its children's: it is named only for what they don't explain ("rest": a
# process that ended took its P count along).
top_writers() {
  local first="$1"
  shift
  [ -n "$first" ] || return 0
  awk -F'\t' '
    NR == FNR { old[$1] = $2; next }
    $1 != "" { if ($2 >= new[$1]) new[$1] = $2; kind[$1] = $3; len[$1] = length($1); if (len[$1] > longest) longest = len[$1] }
    END {
      # The longest paths first: a child before its parent.
      for (l = longest; l > 0; l--) for (d in new) if (len[d] == l) {
        v = new[d] - old[d]; if (v < 0) v = 0
        if (kind[d] == "S") { own = v - below[d]; all = v > below[d] ? v : below[d] } else { own = v; all = v + below[d] }
        if (own >= 102400) printf "%d\t%s\t%s\n", own, d, (kind[d] == "S" && below[d] > 0) ? "rest" : "-"
        p = d
        while (match(p, /\/[^\/]*$/)) { p = substr(p, 1, RSTART - 1); if (p in new) { below[p] += all; break } }
      }
    }' <(printf '%s\n' "$first") <(printf '%s\n' "$@") | sort -rn | head -n 3
}
# The CI job of each step's scope, asked while it runs.
declare -A JOB_OF=()
job_of() {
  local pid job
  for pid in $(head -n 5 "$1/cgroup.procs" 2>/dev/null); do
    job="$(timeout 1 cat "$PROC/$pid/environ" 2>/dev/null | tr '\0' '\n' | grep -aoE '^EXP_CI_JOB=[0-9a-f-]{36}$' | head -n 1)"
    [ -n "$job" ] && { printf '%s' "${job#*=}"; return; }
  done
}
remember_jobs() {
  local dir
  while IFS= read -r dir; do
    [ -n "$dir" ] && [ -z "${JOB_OF[$dir]:-}" ] && JOB_OF[$dir]="$(job_of "$dir")"
  done < <(printf '%s\n' "$1" | sed -n 's#^\(.*/run-ci-[^/\t]*\)\t.*#\1#p')
}
# Who a cgroup is, in words.
who() {
  local dir="$1" n="${1##*/}"
  case "$n" in
    run-exp-*) n="${n#run-exp-}"; printf 'session %s' "${n:0:36}" ;;
    run-ci-*) printf 'CI job %s' "${JOB_OF[$dir]:-($n)}" ;;
    docker-*.scope)
      n="${n#docker-}"; n="${n%.scope}"
      printf 'container %s' "$(timeout 3 docker inspect -f '{{.Name}}' "$n" 2>/dev/null | sed 's#^/##' | grep . || echo "${n:0:12}")" ;;
    *) printf '%s' "$n" ;;
  esac
}
# Its busiest live process and the folders it has files open for writing in.
where() {
  local pid best="" most=0 kb fd link flags dirs=""
  for pid in $(cat "$1/cgroup.procs" 2>/dev/null); do
    kb="$(sed -n 's/^write_bytes: //p' "$PROC/$pid/io" 2>/dev/null)"
    [ "${kb:-0}" -gt "$most" ] 2>/dev/null && { most="$kb"; best="$pid"; }
  done
  [ -n "$best" ] || { printf 'its processes are gone or not ours to read'; return; }
  for fd in "$PROC/$best"/fd/*; do
    link="$(readlink "$fd" 2>/dev/null)"
    case "$link" in /dev/* | /proc/* | /sys/* | /memfd:* | "") continue ;; /*) ;; *) continue ;; esac
    flags="$(sed -n 's/^flags:[[:space:]]*//p' "$PROC/$best/fdinfo/${fd##*/}" 2>/dev/null)"
    # O_WRONLY or O_RDWR: the last octal digit's low two bits.
    case "$flags" in *[1256]) dirs="$dirs$(dirname "${link% (deleted)}")"$'\n' ;; esac
  done
  printf 'most by %s (pid %s, in %s)' "$(cat "$PROC/$best/comm" 2>/dev/null)" "$best" "$(readlink "$PROC/$best/cwd" 2>/dev/null || echo '?')"
  dirs="$(printf '%s' "$dirs" | sort | uniq -c | sort -rn | head -n 3 | sed 's/^ *[0-9]* //' | paste -sd ' ')"
  [ -n "$dirs" ] && printf ', writing in %s' "$dirs"
}
# One line per top writer, from the first sample to the later ones.
report() {
  local kb dir rest any=""
  while IFS=$'\t' read -r kb dir rest; do
    [ -n "$dir" ] || continue
    any=1
    if [ "$rest" = rest ]; then
      printf '%s by something in %s that ended or hides\n' "$(human "$kb")" "${dir##*/}"
      continue
    fi
    printf '%s by %s: %s\n' "$(human "$kb")" "$(who "$dir")" "$(where "$dir")"
  done < <(top_writers "$@")
  # The kernel writes a file's bytes out up to half a minute after the program did.
  [ -n "$any" ] || echo "no single writer yet (nobody wrote 100 MB out to the disk)"
}

if [ "${1:-}" = --who ]; then
  a="$(written)"; sleep 10; b="$(written)"; remember_jobs "$b"; report "$a" "$b"
  exit 0
fi

mkdir -p "$LOG_DIR"
stamps=(); frees=(); writes=()
last=-1; last_free=0; below=""; looks=0
seen="" # the last whole sample
react() {
  local why="$1" lines line
  log "$why"
  # At once: finding the writer must not hold up the clean-up.
  bash "$KEEPER" --urgent </dev/null >/dev/null 2>&1 &
  local keeper=$!
  lines="$(report "${writes[@]}")"
  while IFS= read -r line; do log "written in the last $((stamps[-1] - stamps[0])) s: $line"; done <<<"$lines"
  timeout 3 notify-send -u critical "Disk space is running out" "$why. $(head -n 1 <<<"$lines")" >/dev/null 2>&1 || true
  wait "$keeper"
  $START_CMD >/dev/null 2>&1
  log "$(human "$(free_kb)") free after the quick clean-up"
}
while :; do
  now=$SECONDS; free="$(free_kb)"
  if [ -n "$free" ]; then
    stamps+=("$now"); frees+=("$free"); w="$(written)" && seen="$w"
    writes+=("$seen")
    remember_jobs "${writes[-1]}"
    while [ "${#stamps[@]}" -gt 2 ] && [ $((now - stamps[0])) -gt "$WINDOW" ]; do
      stamps=("${stamps[@]:1}"); frees=("${frees[@]:1}"); writes=("${writes[@]:1}")
    done
    most=0; for f in "${frees[@]}"; do [ "$f" -gt "$most" ] && most="$f"; done
    why=""
    if [ $((most - free)) -ge "$FALL_KB" ] && [ "$free" -lt "$CARE_KB" ]; then
      why="the disk fell by $(human $((most - free))) within $((now - stamps[0])) s: $(human "$free") free"
    elif [ "$free" -lt "$FLOOR_KB" ] && { [ -z "$below" ] || [ $((last_free - free)) -ge "$STEP_KB" ]; }; then
      why="$(human "$free") free, below $(human "$FLOOR_KB")"
    fi
    if [ -n "$why" ] && { [ "$last" -lt 0 ] || [ $((now - last)) -ge "$AGAIN" ]; }; then
      react "$why"
      last=$SECONDS; last_free="$free"
      [ "$free" -lt "$FLOOR_KB" ] && below=1
      # The next fall counts from here.
      stamps=("${stamps[-1]}"); frees=("$free"); writes=("${writes[-1]}")
    fi
    [ "$free" -ge $((FLOOR_KB + STEP_KB)) ] && below=""
  fi
  looks=$((looks + 1))
  [ "$LOOKS" -gt 0 ] && [ "$looks" -ge "$LOOKS" ] && exit 0
  sleep "$EVERY"
done
