#!/bin/bash
# The MacBook disk keeper's size caps (step 0c; `bun run test:lanes`). Everything
# lives in a private root: HOME, the repos, the own targets, the lane locks.
# bash 3.2 and BSD touch/stat, like the keeper.
set -u
here="$(cd "$(dirname "$0")" && pwd)"
[ "$(uname -s)" = Darwin ] || { echo "disk-keeper (mac): macOS only, skipped"; exit 0; }
root="$(cd "$(mktemp -d)" && pwd -P)"
pids=()
trap 'kill ${pids[@]+"${pids[@]}"} 2>/dev/null; rm -rf "$root"' EXIT
fails=0
ok() { echo "ok - $1"; }
no() { echo "not ok - $1"; fails=$((fails + 1)); }

h="$root/home"; r="$root/repos"; ot="$root/own-targets"
mkdir -p "$h/.cache" "$r/Org" "$root/bin" "$root/locks"
# A stand-in cargo and rustc: a tiny compiled sleep, so `ps` names them
# cargo/rustc and shows their environment (`ps -E` shows none for a platform
# binary such as /bin/sleep, and a copy of one is killed on launch).
printf '#include <stdlib.h>\n#include <unistd.h>\nint main(int c, char **v) { sleep(c > 1 ? atoi(v[1]) : 300); return 0; }\n' > "$root/sleep.c"
cc -o "$root/bin/cargo" "$root/sleep.c" || { echo "not ok - cc builds the stand-in cargo"; exit 1; }
ln "$root/bin/cargo" "$root/bin/rustc"
# blob <file> <KB> <age for date -v, e.g. 4d, 1H, 5M>
blob() {
  mkdir -p "$(dirname "$1")"; head -c $(($2 * 1024)) /dev/urandom > "$1"
  touch -t "$(date -v-"$3" +%Y%m%d%H%M.%S)" "$1"
}
gb() { awk -v k="$1" 'BEGIN { printf "%.9f", k / 1048576 }'; }
caps() {
  env -u CARGO_TARGET_DIR PATH="$root/bin:$PATH" HOME="$h" DISK_KEEPER_REPOS="$r" \
    DISK_KEEPER_TARGET_GB=0 DISK_KEEPER_PRESSURE_GB=0 \
    EXP_OWN_TARGET_ROOT="$ot" EXP_OWN_TARGET_IDLE_HOURS=100000 EXP_LANE_LOCK_ROOT="$root/locks" \
    EXP_SESSION_MANIFEST_DIR="$root/manifests" "$@" bash "$here/disk-keeper.sh" ${DRY:+--dry-run}
}
log="$h/Library/Logs/exponential/disk-keeper.log"

# The shared target: ~12.3 MB; release is held (a build has its .cargo-lock open).
st="$r/Org/app.cargo-target"
blob "$st/debug/build/foo/aaaaaaaaaaaaaaaa/out/lib.a" 1024 4d
blob "$st/debug/deps/liba.rlib" 2048 3d
blob "$st/debug/deps/libb.rlib" 2048 2d
blob "$st/debug/deps/libc.rlib" 2048 1d
blob "$st/debug/deps/libd.rlib" 2048 1H
blob "$st/debug/deps/libe.rlib" 1024 5M
blob "$st/release/deps/libold.rlib" 2048 9d
: > "$st/release/.cargo-lock"
(exec 9<"$st/release/.cargo-lock"; exec sleep 300) & pids+=($!)
blob "$r/Org/app/src/main.rs" 4 9d
sleep 0.5

# A 7.1 MB cap: the 4-day build unit, then a, b, c (oldest first); d is under
# the cap by then, e is too young, release is held.
out="$(DRY=1 caps DISK_KEEPER_SHARED_CAP_GB="$(gb 7100)" 2>&1)"
[ -f "$st/debug/deps/liba.rlib" ] && ok "a dry run deletes nothing" || no "a dry run deletes nothing"
order="$(sed -n '/cap: .* over /,/cap: .* would free /p' <<<"$out" | grep -o "would delete .* $st/[^ ]*" | sed "s#.*$st/##" | tr '\n' ' ')"
[ "$order" = "debug/build/foo/aaaaaaaaaaaaaaaa debug/deps/liba.rlib debug/deps/libb.rlib debug/deps/libc.rlib " ] \
  && ok "the shared cap names the oldest output first, and only what it needs" || no "the shared cap names the oldest output first ($order / $out)"
grep -q "cap: skipped $st/release: a build holds its lock" <<<"$out" && ok "a held profile is skipped and said" || no "a held profile is skipped and said ($out)"
caps DISK_KEEPER_SHARED_CAP_GB="$(gb 7100)"
left="$(cd "$st" && find . -type f \( -name '*.rlib' -o -name '*.a' \) | sort | tr '\n' ' ')"
[ "$left" = "./debug/deps/libd.rlib ./debug/deps/libe.rlib ./release/deps/libold.rlib " ] \
  && ok "it stops once under the cap; held and fresh output stays" || no "it stops once under the cap ($left)"
grep -q "cap: $st .* over .*: oldest output first" "$log" && grep -q "cap: $st freed .* in 4 artifacts" "$log" \
  && ok "the cap pass is logged" || no "the cap pass is logged ($(cat "$log"))"
[ -f "$r/Org/app/src/main.rs" ] && ok "source beside the target stays" || no "source beside the target stays"

# CARGO_TARGET_DIR naming the same target through a symlink: capped once.
ln -s "$st" "$root/link"
n="$(DRY=1 caps CARGO_TARGET_DIR="$root/link" DISK_KEEPER_SHARED_CAP_GB="$(gb 1)" 2>&1 | grep -c "cap: .* over .*: oldest output first")"
[ "$n" = 1 ] && ok "a target CARGO_TARGET_DIR also names is capped once" || no "a target CARGO_TARGET_DIR also names is capped once ($n)"

# A running cargo whose CARGO_TARGET_DIR is the target, a rustc running in it: skipped whole.
env CARGO_TARGET_DIR="$st" "$root/bin/cargo" 300 & cpid=$!
sleep 0.5
out="$(DRY=1 caps DISK_KEEPER_SHARED_CAP_GB="$(gb 1)" 2>&1)"
grep -q "cap: skipped $st: a running cargo/rustc names it" <<<"$out" && ! grep -q "would delete" <<<"$out" \
  && ok "a target a running cargo builds into is skipped" || no "a target a running cargo builds into is skipped ($out)"
kill "$cpid"; wait "$cpid" 2>/dev/null
(cd "$st/debug" && exec "$root/bin/rustc" 300) & cpid=$!
sleep 0.5
out="$(DRY=1 caps DISK_KEEPER_SHARED_CAP_GB="$(gb 1)" 2>&1)"
grep -q "cap: skipped $st: a running cargo/rustc" <<<"$out" && ok "a target a rustc runs in is skipped" || no "a target a rustc runs in is skipped ($out)"
kill "$cpid"; wait "$cpid" 2>/dev/null
# A file open in a profile (a test binary running, say): that profile is skipped.
(exec 8<"$st/debug/deps/libd.rlib"; exec sleep 300) & cpid=$!
sleep 0.5
out="$(DRY=1 caps DISK_KEEPER_SHARED_CAP_GB="$(gb 1)" 2>&1)"
grep -q "cap: skipped $st/debug: a process has a file open in it" <<<"$out" && ok "a profile with an open file is skipped" || no "a profile with an open file is skipped ($out)"
kill "$cpid"; wait "$cpid" 2>/dev/null

# Pressure: under DISK_KEEPER_PRESSURE_GB free the smaller cap applies and the
# min age drops to 10 minutes: d (1 h) goes, e (5 min) still stays.
caps DISK_KEEPER_SHARED_CAP_GB="$(gb 7100)" DISK_KEEPER_PRESSURE_GB=100000000 DISK_KEEPER_SHARED_PRESSURE_CAP_GB="$(gb 1500)" DISK_KEEPER_OWN_PRESSURE_CAP_GB=100
[ ! -e "$st/debug/deps/libd.rlib" ] && [ -e "$st/debug/deps/libe.rlib" ] && [ -e "$st/release/deps/libold.rlib" ] \
  && ok "under pressure the smaller cap applies; fresh and held output still stays" || no "under pressure the smaller cap applies"
grep -q "cap: .* GB free, under 100000000 GB: pressure caps, min age 10 min" "$log" && ok "the pressure tier is logged" || no "the pressure tier is logged"
blob "$st/debug/deps/libf.rlib" 1024 20M
caps DISK_KEEPER_SHARED_CAP_GB=100 DISK_KEEPER_PRESSURE_GB=100000000 DISK_KEEPER_SHARED_PRESSURE_CAP_GB="$(gb 1)" DISK_KEEPER_OWN_PRESSURE_CAP_GB=100
[ ! -e "$st/debug/deps/libf.rlib" ] && [ -e "$st/debug/deps/libe.rlib" ] && ok "under pressure 20-minute-old output goes, 5-minute-old stays" || no "under pressure 20-minute-old output goes"
kill ${pids[@]+"${pids[@]}"} 2>/dev/null; wait 2>/dev/null; pids=()

# The own targets: one pool, oldest first, incremental included; a target whose
# lane_pid runs is held whole.
blob "$ot/aaaaaaaaaaaaaaaa/debug/incremental/arc-1abc/s-old/dep-graph.bin" 2048 3d
blob "$ot/aaaaaaaaaaaaaaaa/debug/deps/libx.rlib" 2048 2d
blob "$ot/aaaaaaaaaaaaaaaa/debug/deps/liby.rlib" 2048 1H
blob "$ot/bbbbbbbbbbbbbbbb/debug/deps/libheld.rlib" 2048 9d
sleep 300 & pids+=($!)
printf 'worktree=%s\nlane_pid=%s\nlast_use=%s\n' "$root" "$!" "$(date +%s)" > "$ot/bbbbbbbbbbbbbbbb/exp-target"
printf 'worktree=%s\nlane_pid=-\nlast_use=%s\n' "$root" "$(date +%s)" > "$ot/aaaaaaaaaaaaaaaa/exp-target"
caps DISK_KEEPER_OWN_CAP_GB="$(gb 4200)" DISK_KEEPER_SHARED_CAP_GB=100
[ ! -e "$ot/aaaaaaaaaaaaaaaa/debug/incremental/arc-1abc" ] && [ ! -e "$ot/aaaaaaaaaaaaaaaa/debug/deps/libx.rlib" ] \
  && ok "the own-target cap removes the oldest artifacts first, incremental included" || no "the own-target cap removes the oldest artifacts first"
[ -e "$ot/aaaaaaaaaaaaaaaa/debug/deps/liby.rlib" ] && ok "and stops once under the cap" || no "and stops once under the cap"
[ -e "$ot/bbbbbbbbbbbbbbbb/debug/deps/libheld.rlib" ] && ok "a target whose lane run works in it is held, however old" || no "a target whose lane run works in it is held"
grep -q "cap: skipped $ot/bbbbbbbbbbbbbbbb: its lane run" "$log" && ok "the held own target is said" || no "the held own target is said"
caps DISK_KEEPER_PRESSURE_GB=100000000 DISK_KEEPER_SHARED_PRESSURE_CAP_GB=100 DISK_KEEPER_OWN_PRESSURE_CAP_GB="$(gb 2100)"
[ ! -e "$ot/aaaaaaaaaaaaaaaa/debug/deps/liby.rlib" ] && [ -e "$ot/bbbbbbbbbbbbbbbb/debug/deps/libheld.rlib" ] \
  && ok "under pressure the smaller own-target cap applies; the held one still stays" || no "under pressure the smaller own-target cap applies"
kill ${pids[@]+"${pids[@]}"} 2>/dev/null; wait 2>/dev/null; pids=()

# Step 0d: a dead fetch's temp pack and a stale tmp_pack go; a live fetch's
# pack, a fresh tmp_pack, one held open and the repo's real packs stay.
tmp="$root/tmp"; pk="$r/Org/app/.git/objects/pack"
sleep 300 & pids+=($!); live=$!
sh -c 'exit 0' & dead=$!; wait "$dead"
blob "$tmp/ecode-$dead-0-fetch.pack" 64 5M
blob "$tmp/ecode-$live-0-fetch.pack" 64 5M
blob "$tmp/other.pack" 64 9d
blob "$pk/tmp_pack_old" 64 3H
blob "$pk/tmp_pack_new" 64 5M
blob "$pk/tmp_pack_held" 64 3H
blob "$pk/pack-1.pack" 64 9d
(exec 9<"$pk/tmp_pack_held"; exec sleep 300) & pids+=($!)
sleep 0.5
caps DISK_KEEPER_TMPDIR="$tmp" DISK_KEEPER_SHARED_CAP_GB=100 DISK_KEEPER_OWN_CAP_GB=100
[ ! -e "$tmp/ecode-$dead-0-fetch.pack" ] && [ ! -e "$pk/tmp_pack_old" ] \
  && ok "a dead fetch's temp pack and a stale tmp_pack go" || no "a dead fetch's temp pack and a stale tmp_pack go"
[ -e "$tmp/ecode-$live-0-fetch.pack" ] && [ -e "$tmp/other.pack" ] && [ -e "$pk/tmp_pack_new" ] && [ -e "$pk/tmp_pack_held" ] && [ -e "$pk/pack-1.pack" ] \
  && ok "a running fetch's pack, a fresh or held tmp_pack and real packs stay" || no "a running fetch's pack, a fresh or held tmp_pack and real packs stay"
kill ${pids[@]+"${pids[@]}"} 2>/dev/null; wait 2>/dev/null; pids=()

[ "$fails" -eq 0 ] && echo "all mac disk keeper checks passed" || { echo "$fails mac disk keeper check(s) failed"; exit 1; }
