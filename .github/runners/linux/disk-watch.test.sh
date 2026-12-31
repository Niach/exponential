#!/bin/bash
# #EXP-3018: the disk watch, on a stand-in disk, cgroup tree and /proc
# (`bun run test:lanes`).
set -u
here="$(cd "$(dirname "$0")" && pwd)"
[ "$(uname -s)" = Linux ] || { echo "disk-watch: Linux only, skipped"; exit 0; }
root="$(mktemp -d)"
trap 'rm -rf "$root"' EXIT
fails=0
ok() { echo "ok - $1"; }
no() { echo "not ok - $1"; fails=$((fails + 1)); }
gb=1048576

mkdir -p "$root/bin"
printf '#!/bin/sh\nexit 0\n' > "$root/bin/notify-send"
printf '#!/bin/sh\necho /mydb\n' > "$root/bin/docker"
echo 'echo "$*" >> "$KEEPER_CALLS"' > "$root/keeper.sh"
# Each look takes the next number of free GB; `w <cgroup> <GB>` steps write.
# The first read of /proc runs into its limit when STUCK is set.
real_timeout="$(command -v timeout)"
printf '#!/bin/bash\nif [ -n "${STUCK:-}" ] && [ "$2" = grep ] && [ ! -e "$ROOT/stuck" ]; then touch "$ROOT/stuck"; exit 124; fi\nexec %s "$@"\n' "$real_timeout" > "$root/bin/timeout"
cat > "$root/bin/free" <<'EOF'
#!/bin/bash
n=$(cat "$ROOT/look" 2>/dev/null || echo 0)
echo $((n + 1)) > "$ROOT/look"
read -ra all < "$ROOT/frees"
i=$n; [ "$i" -lt "${#all[@]}" ] || i=$((${#all[@]} - 1))
# From the second look on, the session writes 9 GB and a container 3.
[ "$n" -ge 1 ] && { echo "252:0 rbytes=1 wbytes=$((10 * 1073741824)) rios=1
259:0 rbytes=1 wbytes=$((10 * 1073741824)) rios=1" > "$SESSION/io.stat"; echo "259:0 rbytes=1 wbytes=$((4 * 1073741824))" > "$DOCKER/io.stat"
echo "259:0 rbytes=1 wbytes=$((${SLICE_GB:-13} * 1073741824))" > "$SLICE/io.stat"; }
# A CI step without an io.stat writes 5 GB and is gone by the third look.
if [ -n "${STEP:-}" ]; then
  [ "$n" -eq 0 ] && { mkdir -p "$STEP" "$PROCS/90"; echo 90 > "$STEP/cgroup.procs"; echo 'write_bytes: 0' > "$PROCS/90/io"; printf 'A=1\0EXP_CI_JOB=%s\0' 0a0a0a0a-1111-4222-8333-444444444444 > "$PROCS/90/environ"; }
  [ "$n" -eq 1 ] && echo "write_bytes: $((5 * 1073741824))" > "$PROCS/90/io"
  [ "$n" -ge 2 ] && rm -rf "$STEP" "$PROCS/90"
fi
echo $((all[i] * 1048576))
EOF
chmod +x "$root/bin"/*
id=11111111-2222-4333-8444-555555555555
slice="$root/cg/bg.slice"; session="$slice/run-exp-$id-1x2.scope"; docker="$slice/docker-abc.scope"; idle="$slice/idle.service"
reset() {
  rm -rf "$root/cg" "$root/proc" "$root/state" "$root/look" "$root/calls" "$root/starts"
  mkdir -p "$session" "$docker" "$idle" "$root/proc/77/fd" "$root/proc/77/fdinfo" "$root/proc/78"
  for d in "$slice" "$session" "$docker" "$idle"; do echo "259:0 rbytes=1 wbytes=1073741824 rios=1" > "$d/io.stat"; done
  printf '77\n78\n' > "$session/cgroup.procs"; : > "$docker/cgroup.procs"
  echo 'write_bytes: 9000' > "$root/proc/77/io"; echo 'write_bytes: 10' > "$root/proc/78/io"
  echo rustc > "$root/proc/77/comm"; printf 'rustc\0--token=hunter2\0' > "$root/proc/77/cmdline"
  ln -s /work/dir "$root/proc/77/cwd"
  ln -s /home/x/big-target/out.rlib "$root/proc/77/fd/3"; printf 'pos:\t0\nflags:\t02100001\n' > "$root/proc/77/fdinfo/3"
  ln -s /home/x/read-only/in "$root/proc/77/fd/4"; printf 'pos:\t0\nflags:\t02100000\n' > "$root/proc/77/fdinfo/4"
}
watch() { # <free GB per look…>
  reset
  echo "$*" > "$root/frees"
  env PATH="$root/bin:$PATH" HOME="$root/home" XDG_STATE_HOME="$root/state" ROOT="$root" SESSION="$session" DOCKER="$docker" SLICE="$slice" \
    STEP="${step:-}" PROCS="$root/proc" KEEPER_CALLS="$root/calls" DISK_WATCH_FREE_CMD=free DISK_WATCH_CGROUPS="$root/cg" DISK_WATCH_PROC="$root/proc" \
    DISK_WATCH_KEEPER="$root/keeper.sh" DISK_WATCH_START_CMD="touch $root/starts" DISK_WATCH_EVERY_S=0.05 DISK_WATCH_LOOKS=$# \
    DISK_WATCH_AGAIN_S="${again:-0}" bash "$here/disk-watch.sh"
  log="$(cat "$root/state/exponential/disk-keeper.log" 2>/dev/null)"
  calls="$(cat "$root/calls" 2>/dev/null | wc -l)"
}

watch 200 160 155 152
[ "$calls" = 0 ] && [ -z "$log" ] && ok "a fall with plenty left is nobody's business" || no "a fall with plenty left is nobody's business ($log)"
watch 90 88 86 84 83
[ "$calls" = 0 ] && ok "a slow fall is left to the timer" || no "a slow fall is left to the timer ($log)"

watch 90 79 79
[ "$calls" = 1 ] && [ "$(cat "$root/calls")" = --urgent ] && [ -e "$root/starts" ] && ok "a fast fall runs the quick clean-up, then the keeper" || no "a fast fall runs the quick clean-up, then the keeper ($calls: $log)"
grep -q "the disk fell by 11[.,]0 GB" <<<"$log" && ok "and says how much" || no "and says how much ($log)"
first="$(grep 'written in the last' <<<"$log" | head -n 1)"
grep -q "9[.,]0 GB by session $id: most by rustc (pid 77, in /work/dir), writing in /home/x/big-target$" <<<"$first" && ok "the top writer is named: session, process, folder" || no "the top writer is named ($first)"
grep -q "3[.,]0 GB by container mydb: its processes are gone" <<<"$log" && ok "a container's writes are named too" || no "a container's writes are named too ($log)"
grep -q "bg.slice\|idle.service" <<<"$log" && no "a parent or an idle cgroup is no writer ($log)" || ok "a parent or an idle cgroup is no writer"
grep -q "hunter2\|read-only" <<<"$log" && no "no command line and no folder it only reads" || ok "no command line and no folder it only reads"

step="$slice/run-ci-1-2.scope" SLICE_GB=18 watch 90 86 79 79
grep -q "5[.,]0 GB by CI job 0a0a0a0a-1111-4222-8333-444444444444: its processes are gone" <<<"$log" && ok "a CI step that ended is named, without a kernel count of its own" || no "a CI step that ended is named, without a kernel count of its own ($log)"
SLICE_GB=25 watch 90 79 79
grep -q "12[.,]0 GB by something in bg.slice" <<<"$log" && ok "what no scope explains is said of their slice" || no "what no scope explains is said of their slice ($log)"
STUCK=1 watch 90 79 79
[ "$calls" = 1 ] && grep -q "no single writer yet" <<<"$log" && ok "a first look that got stuck blames nobody" || no "a first look that got stuck blames nobody ($log)"

watch 42 39 39 38 37
[ "$calls" = 1 ] && ok "going below the floor reacts once" || no "going below the floor reacts once ($calls: $log)"
watch 42 39 37 33 31
[ "$calls" = 2 ] && ok "and again for every 5 GB lost below it" || no "and again for every 5 GB lost below it ($calls: $log)"
watch 42 39 46 46 39
[ "$calls" = 2 ] && ok "a disk that recovered counts anew" || no "a disk that recovered counts anew ($calls: $log)"
again=600 watch 90 79 60 40 20
[ "$calls" = 1 ] && ok "reactions keep their distance" || no "reactions keep their distance ($calls)"

[ "$fails" -eq 0 ] && echo "all disk watch checks passed" || { echo "$fails disk watch check(s) failed"; exit 1; }
