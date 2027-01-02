#!/bin/bash
# #EXP-2570: the Mint disk keeper's anonymous-volume and ended-session steps
# (`bun run test:lanes`). Everything lives in a private root: HOME, the
# repos, /tmp, the manifests, and a stand-in `docker` on PATH. Nothing of
# the machine is read but /proc.
set -u
here="$(cd "$(dirname "$0")" && pwd)"
[ "$(uname -s)" = Linux ] || { echo "disk-keeper: Linux only, skipped"; exit 0; }
root="$(mktemp -d)"
pids=()
trap 'kill "${pids[@]}" 2>/dev/null; rm -rf "$root"' EXIT
fails=0
ok() { echo "ok - $1"; }
no() { echo "not ok - $1"; fails=$((fails + 1)); }

mkdir -p "$root/bin" "$root/home/.cache" "$root/repos/Org/app.worktrees" "$root/tmp" "$root/manifests" "$root/state"
old_anon=$(printf 'a%.0s' $(seq 64))
new_anon=$(printf 'b%.0s' $(seq 64))
# The stand-in docker: three dangling volumes (an old anonymous one, a fresh
# anonymous one, a named one); every `volume rm` is recorded.
cat > "$root/bin/docker" <<EOF
#!/bin/bash
case "\$1 \$2" in
  "info "*) exit 0 ;;
  "builder prune"|"image prune") echo "Total reclaimed space: 0B" ;;
  "volume ls") printf '%s\n' "$old_anon" "$new_anon" mystack_pgdata ;;
  "volume inspect")
    case "\${@: -1}" in
      $old_anon) date -d '3 days ago' --iso-8601=seconds ;;
      $new_anon) date --iso-8601=seconds ;;
      *) date -d '3 days ago' --iso-8601=seconds ;;
    esac ;;
  "volume rm") echo "\$3" >> "$root/docker.rm" ;;
  *) exit 1 ;;
esac
EOF
printf '#!/bin/sh\nexit 0\n' > "$root/bin/notify-send"
chmod +x "$root/bin/docker" "$root/bin/notify-send"

cache="$root/home/.cache"
setup() {
  rm -rf "${cache:?}"/* "$root/docker.rm"
  # exp-aaaaaaaa: ended (quiet for 10 days, nobody left) -> goes.
  # exp-bbbbbbbb-rig: has a manifest -> stays. exp-cccccccc: written today.
  # exp-dddddddd: a running process carries the session. exp-eeeeeeee: its
  # worktree is still there. exp-ffffffff: a process works in it.
  # exp-2069: not a session name. exp-99999999: a file, not a dir.
  for d in exp-aaaaaaaa exp-bbbbbbbb-rig exp-cccccccc exp-dddddddd exp-eeeeeeee exp-ffffffff exp-2069; do
    mkdir -p "$cache/$d/sub"
    echo x > "$cache/$d/sub/file"
    touch -d '10 days ago' "$cache/$d/sub/file" "$cache/$d/sub" "$cache/$d"
  done
  echo x > "$cache/exp-cccccccc/fresh"
  touch -d '10 days ago' "$cache/exp-cccccccc"
  echo x > "$cache/exp-99999999"
  touch -d '10 days ago' "$cache/exp-99999999"
}
: > "$root/manifests/bbbbbbbb-0000-4000-8000-000000000000"
mkdir -p "$root/repos/Org/app.worktrees/exp-session-eeeeeeee"
setup
EXP_MCP_SESSION_ID=dddddddd-0000-4000-8000-000000000000 sleep 300 & pids+=($!)
(cd "$cache/exp-ffffffff" && exec sleep 300) & pids+=($!)
sleep 0.3

keeper() {
  env -u CARGO_TARGET_DIR PATH="$root/bin:$PATH" HOME="$root/home" XDG_STATE_HOME="$root/state" \
    DISK_KEEPER_REPOS="$root/repos" DISK_KEEPER_RUNNERS="" DISK_KEEPER_TMP="$root/tmp" \
    DISK_KEEPER_PRESSURE_SWEEP_GB=0 DISK_KEEPER_TARGET_GB=100000000 DISK_KEEPER_MIN_GB=0 EXP_SESSION_MANIFEST_DIR="$root/manifests" \
    EXP_OWN_TARGET_ROOT="$root/own-targets" EXP_LANE_LOCK_ROOT="$root/locks" \
    bash "$here/disk-keeper.sh" "$@"
}

out="$(keeper --dry-run)"
[ -d "$cache/exp-aaaaaaaa" ] && [ ! -e "$root/docker.rm" ] && ok "a dry run deletes nothing" || no "a dry run deletes nothing"
grep -q "would delete .* $cache/exp-aaaaaaaa$" <<<"$out" && ok "a dry run names the ended session's dir" || no "a dry run names the ended session's dir ($out)"
grep -q "would remove anonymous volume $old_anon" <<<"$out" && ok "a dry run names the old anonymous volume" || no "a dry run names the old anonymous volume"

keeper
log="$root/state/exponential/disk-keeper.log"
[ ! -e "$cache/exp-aaaaaaaa" ] && ok "an ended session's dir goes" || no "an ended session's dir goes"
grep -q "deleted .* $cache/exp-aaaaaaaa$" "$log" && ok "its removal is logged" || no "its removal is logged"
for d in exp-bbbbbbbb-rig exp-cccccccc exp-dddddddd exp-eeeeeeee exp-ffffffff exp-2069 exp-99999999; do
  [ -e "$cache/$d" ] && ok "$d stays" || no "$d stays"
done
rm_list="$(cat "$root/docker.rm" 2>/dev/null)"
[ "$rm_list" = "$old_anon" ] && ok "only the old anonymous volume is removed" || no "only the old anonymous volume is removed (got '$rm_list')"

# Ended processes: once the session's process and the one inside are gone,
# their dirs go too.
kill "${pids[@]}" 2>/dev/null; wait 2>/dev/null; pids=()
keeper
[ ! -e "$cache/exp-dddddddd" ] && ok "a session whose last process ended goes" || no "a session whose last process ended goes"
[ ! -e "$cache/exp-ffffffff" ] && ok "a dir nobody works in any more goes" || no "a dir nobody works in any more goes"
[ -e "$cache/exp-bbbbbbbb-rig" ] && [ -e "$cache/exp-eeeeeeee" ] && ok "manifest and worktree still keep theirs" || no "manifest and worktree still keep theirs"

# 0. The CI caps run on every pass, whatever the free space.
ci="$cache/exponential-ci"
mkdir -p "$ci/mirrors/stale.git/objects" "$ci/mirrors/fresh.git/objects" "$ci/ecode/busy.git" \
  "$cache/arc-ci/target/debug" "$cache/web-ci/target/debug" "$cache/lock-ci/target/debug" "$cache/exe-ci/target/debug"
echo x > "$ci/mirrors/stale.git/objects/pack"; touch -d '5 days ago' "$ci/mirrors/stale.git/objects/pack" "$ci/mirrors/stale.git/objects" "$ci/mirrors/stale.git"
echo x > "$ci/mirrors/fresh.git/objects/pack"
touch -d '5 days ago' "$ci/ecode/busy.git"
for t in arc-ci web-ci lock-ci exe-ci; do
  printf 'Signature: 8a477f597d28d172789f06886806bc55\n# This file is a cache directory tag created by cargo.\n' > "$cache/$t/target/CACHEDIR.TAG"
  head -c 2048 /dev/zero > "$cache/$t/target/debug/blob"
done
(cd "$ci/ecode/busy.git" && exec sleep 300) & pids+=($!)
(cd "$cache/web-ci/target/debug" && exec sleep 300) & pids+=($!)
# #EXP-2377: a job between its test binaries holds only its `<target>.lock`;
# a test binary runs from the target with its cwd elsewhere.
(exec 9>"$cache/lock-ci/target.lock"; flock 9; cd / && exec sleep 300) & pids+=($!)
# The test binary: a copy of bash blocked in a builtin `read` on a FIFO (bash
# runs under any name; Ubuntu 26.04's `sleep` is uutils' multicall binary,
# which picks its tool by argv[0] and exited at once as `a-test`, #EXP-2835).
cp "$BASH" "$cache/exe-ci/target/debug/a-test"
mkfifo "$root/a-test.fifo"
(cd / && exec "$cache/exe-ci/target/debug/a-test" -c "read -r -t 300 _ <> '$root/a-test.fifo'") & exe_pid=$!; pids+=($exe_pid)
for _ in $(seq 50); do
  case "$(readlink "/proc/$exe_pid/exe" 2>/dev/null)" in "$cache/exe-ci/target/"*) break ;; esac
  sleep 0.1
done
case "$(readlink "/proc/$exe_pid/exe" 2>/dev/null)" in "$cache/exe-ci/target/"*) ;; *) no "the stand-in test binary runs from its target (exe: $(readlink "/proc/$exe_pid/exe" 2>&1))" ;; esac
sleep 0.3
capped() {
  env -u CARGO_TARGET_DIR PATH="$root/bin:$PATH" HOME="$root/home" XDG_STATE_HOME="$root/state" \
    DISK_KEEPER_REPOS="$root/repos" DISK_KEEPER_RUNNERS="" DISK_KEEPER_TMP="$root/tmp" \
    DISK_KEEPER_PRESSURE_SWEEP_GB=0 DISK_KEEPER_TARGET_GB=0 DISK_KEEPER_CI_TARGET_GB=0 EXP_SESSION_MANIFEST_DIR="$root/manifests" \
    EXP_OWN_TARGET_ROOT="$root/own-targets" EXP_LANE_LOCK_ROOT="$root/locks" \
    bash "$here/disk-keeper.sh" "$@"
}
capped
[ ! -e "$ci/mirrors/stale.git" ] && ok "a CI git cache nobody fetched into for 3 days goes, with plenty free" || no "a CI git cache nobody fetched into for 3 days goes"
[ -e "$ci/mirrors/fresh.git" ] && ok "a CI git cache fetched into today stays" || no "a CI git cache fetched into today stays"
[ -e "$ci/ecode/busy.git" ] && ok "a CI git cache a process works in stays" || no "a CI git cache a process works in stays"
[ ! -e "$cache/arc-ci/target" ] && ok "a CI cargo target over its cap goes" || no "a CI cargo target over its cap goes"
[ -e "$cache/web-ci/target" ] && ok "a CI cargo target a job works in stays" || no "a CI cargo target a job works in stays"
[ -e "$cache/lock-ci/target" ] && ok "a CI cargo target whose job holds its .lock stays" || no "a CI cargo target whose job holds its .lock stays"
[ -e "$cache/exe-ci/target" ] && ok "a CI cargo target a test binary runs from stays" || no "a CI cargo target a test binary runs from stays"
kill "${pids[@]}" 2>/dev/null; wait 2>/dev/null; pids=()

# 3. A repo's shared target in cargo's per-unit layout (build/<crate>/<hash>/):
# per crate the newest two hash dirs stay, older ones untouched for 2 h go.
st="$root/repos/Org/app.cargo-target/debug"
mkdir -p "$st/build/ffi" "$st/build/tiny"
: > "$st/.cargo-lock"
i=0
for h in aaaaaaaaaaaaaaa1 aaaaaaaaaaaaaaa2 aaaaaaaaaaaaaaa3 aaaaaaaaaaaaaaa4; do
  i=$((i + 1))
  mkdir -p "$st/build/ffi/$h"; echo x > "$st/build/ffi/$h/out"
  touch -d "$((10 - i)) hours ago" "$st/build/ffi/$h/out" "$st/build/ffi/$h"
done
mkdir -p "$st/build/ffi/bbbbbbbbbbbbbbb5"; echo x > "$st/build/ffi/bbbbbbbbbbbbbbb5/out"
touch -d '30 minutes ago' "$st/build/ffi/bbbbbbbbbbbbbbb5/out" "$st/build/ffi/bbbbbbbbbbbbbbb5"
mkdir -p "$st/build/tiny/ccccccccccccccc1"; touch -d '2 days ago' "$st/build/tiny/ccccccccccccccc1"
keeper
left="$(ls "$st/build/ffi" | tr '\n' ' ')"
[ "$left" = "aaaaaaaaaaaaaaa4 bbbbbbbbbbbbbbb5 " ] && ok "a crate keeps its two newest hash dirs, older ones go" || no "a crate keeps its two newest hash dirs, older ones go (left: $left)"
[ -e "$st/build/tiny/ccccccccccccccc1" ] && ok "a crate's only hash dir stays, however old" || no "a crate's only hash dir stays"

# 0b. The lanes' own targets go every run, with plenty free: an idle one goes,
# a fresh one stays (own-target.test.sh has the sweep's own rules).
mkdir -p "$root/own-targets/aaaaaaaaaaaaaaaa" "$root/own-targets/bbbbbbbbbbbbbbbb" "$root/locks" "$root/wt-own"
printf 'worktree=%s\nsession=-\nsession_from=-\nlast_use=%s\nlane_pid=-\n' "$root/wt-own" $(( $(date +%s) - 5 * 3600 )) > "$root/own-targets/aaaaaaaaaaaaaaaa/exp-target"
printf 'worktree=%s\nsession=-\nsession_from=-\nlast_use=%s\nlane_pid=-\n' "$root/wt-own" "$(date +%s)" > "$root/own-targets/bbbbbbbbbbbbbbbb/exp-target"
out="$(capped --dry-run)"
grep -q "would remove .* $root/own-targets/aaaaaaaaaaaaaaaa (idle" <<<"$out" && [ -d "$root/own-targets/aaaaaaaaaaaaaaaa" ] && ok "a dry run names an idle own target and keeps it" || no "a dry run names an idle own target and keeps it ($out)"
capped
[ ! -e "$root/own-targets/aaaaaaaaaaaaaaaa" ] && ok "an idle own target goes, with plenty free" || no "an idle own target goes, with plenty free"
[ -d "$root/own-targets/bbbbbbbbbbbbbbbb" ] && ok "a fresh own target stays" || no "a fresh own target stays"
grep -q "own-target: removed .* $root/own-targets/aaaaaaaaaaaaaaaa" "$log" && ok "its removal is logged" || no "its removal is logged"

# 0c. The size caps: oldest output first, a held profile skipped. A fresh
# HOME and repos; caps in GB (KB / 1048576); plenty free, so only the caps run.
h2="$root/home2"; r2="$root/repos2"
mkdir -p "$h2/.cache" "$r2/Org"
blob() { mkdir -p "$(dirname "$1")"; head -c $(($2 * 1024)) /dev/urandom > "$1"; touch -d "$3" "$1"; }
st2="$r2/Org/caps.cargo-target"
blob "$st2/debug/build/foo/aaaaaaaaaaaaaaaa/out/lib.a" 1024 '4 days ago'
blob "$st2/debug/deps/liba.rlib" 2048 '3 days ago'
blob "$st2/debug/deps/libb.rlib" 2048 '2 days ago'
blob "$st2/debug/deps/libc.rlib" 2048 '1 day ago'
blob "$st2/debug/deps/libd.rlib" 2048 '1 hour ago'
blob "$st2/debug/deps/libe.rlib" 1024 '5 minutes ago'
blob "$st2/release/deps/libold.rlib" 2048 '9 days ago'
: > "$st2/release/.cargo-lock"
(exec 9<"$st2/release/.cargo-lock"; exec sleep 300) & pids+=($!)
sleep 0.3
# caps with CARGO_TARGET_DIR kept from the caller's env.
caps_cargo() { CAPS_KEEP_TARGET=1 caps "$@"; }
caps() {
  local -a vars=() flags=()
  for a in "$@"; do case "$a" in --trim-target=*) flags+=(--trim-target "${a#*=}") ;; *=*) vars+=("$a") ;; *) flags+=("$a") ;; esac; done
  env $([ -n "${CAPS_KEEP_TARGET:-}" ] || echo -u CARGO_TARGET_DIR) PATH="$root/bin:$PATH" HOME="$h2" XDG_STATE_HOME="$root/state2" \
    DISK_KEEPER_REPOS="$r2" DISK_KEEPER_RUNNERS="" DISK_KEEPER_TMP="$root/tmp" \
    DISK_KEEPER_PRESSURE_SWEEP_GB=0 DISK_KEEPER_TARGET_GB=0 DISK_KEEPER_PRESSURE_GB=0 EXP_SESSION_MANIFEST_DIR="$root/manifests" \
    EXP_OWN_TARGET_ROOT="$root/own-targets2" EXP_LANE_LOCK_ROOT="$root/locks" "${vars[@]}" \
    bash "$here/disk-keeper.sh" ${flags[@]+"${flags[@]}"}
}
gb() { awk -v k="$1" 'BEGIN { printf "%.9f", k / 1048576 }'; }
# ~12.3 MB in all; a 7.1 MB cap: the 4-day build unit, then a, b, c go (oldest
# first); d (1 h) and e (5 min, too young) stay; release is held, its 9-day file stays.
out="$(caps DISK_KEEPER_SHARED_CAP_GB="$(gb 7100)" --dry-run 2>&1)"
[ -f "$st2/debug/deps/liba.rlib" ] && ok "a dry run of the cap deletes nothing" || no "a dry run of the cap deletes nothing"
order="$(sed -n '/cap: .* over /,/cap: .* free /p' <<<"$out" | grep -o "would delete .* $st2/[^ ]*" | sed "s#.*$st2/##" | tr '\n' ' ')"
[ "$order" = "debug/build/foo/aaaaaaaaaaaaaaaa debug/deps/liba.rlib debug/deps/libb.rlib debug/deps/libc.rlib " ] && ok "the shared cap names the oldest output first, and only what it needs" || no "the shared cap names the oldest output first ($order / $out)"
grep -q "cap: skipped $st2/release: a build holds its lock" <<<"$out" && ok "a held profile is skipped and said" || no "a held profile is skipped and said ($out)"
caps DISK_KEEPER_SHARED_CAP_GB="$(gb 7100)"
left="$(cd "$st2" && find . -type f -name '*.rlib' -o -type f -name '*.a' | sort | tr '\n' ' ')"
[ "$left" = "./debug/deps/libd.rlib ./debug/deps/libe.rlib ./release/deps/libold.rlib " ] && ok "the shared cap removes the oldest until under the cap; held and fresh output stays" || no "the shared cap removes the oldest until under the cap ($left)"
grep -q "cap: $st2 .* over " "$root/state2/exponential/disk-keeper.log" && ok "the cap is logged" || no "the cap is logged"
# #EXP-2995: a lane job holds the target's .lane-guard.lock but none of cargo's
# (its tests run, or it is between two cargo commands): nothing goes, on the cap
# and on low disk, and the next lane job is asked to trim.
blob "$st2/debug/deps/liba.rlib" 2048 '3 days ago'
blob "$st2/debug/deps/libb.rlib" 2048 '2 days ago'
: > "$st2.lane-guard.lock"
(exec 9<"$st2.lane-guard.lock"; flock 9; exec sleep 300) & guard=$!; pids+=($guard)
sleep 0.3
caps DISK_KEEPER_SHARED_CAP_GB="$(gb 7100)" DISK_KEEPER_TARGET_GB=100000000 DISK_KEEPER_MIN_GB=0
[ -e "$st2/debug/deps/liba.rlib" ] && [ -e "$st2/debug/deps/libb.rlib" ] && ok "a shared target a lane job works in is left alone" || no "a shared target a lane job works in is left alone"
[ -e "$st2.trim-wanted" ] && ok "and the next lane job is asked to trim it" || no "and the next lane job is asked to trim it"
grep -q "cap: skipped $st2: a lane job works in it" "$root/state2/exponential/disk-keeper.log" && ok "and said" || no "and said"
# That job holds the lock itself: only its target, by the cap, down to it.
caps DISK_KEEPER_SHARED_CAP_GB="$(gb 7400)" --trim-target="$st2"
[ ! -e "$st2/debug/deps/liba.rlib" ] && [ -e "$st2/debug/deps/libb.rlib" ] && ok "--trim-target trims to the cap while its caller holds the lock" || no "--trim-target trims to the cap while its caller holds the lock"
[ ! -e "$st2.trim-wanted" ] && ok "and the request is done" || no "and the request is done"
kill "$guard"; wait "$guard" 2>/dev/null
rm -f "$st2/debug/deps/libb.rlib"
# CARGO_TARGET_DIR naming one of the repo targets (via a symlink, too) is capped once.
ln -s "$st2" "$root/caps-link"
CARGO_TARGET_DIR="$root/caps-link" caps_cargo DISK_KEEPER_SHARED_CAP_GB="$(gb 1)" --dry-run >"$root/caps-once.out" 2>&1
n="$(grep -c "cap: .*caps.*\(cargo-target\|link\) .* over .*: oldest output first" "$root/caps-once.out")"
[ "$n" = 1 ] && ok "a shared target that CARGO_TARGET_DIR also names is capped once" || no "a shared target that CARGO_TARGET_DIR also names is capped once ($n)"
# Pressure: under DISK_KEEPER_PRESSURE_GB free, the smaller cap: d goes too.
caps DISK_KEEPER_SHARED_CAP_GB="$(gb 7100)" DISK_KEEPER_PRESSURE_GB=100000000 DISK_KEEPER_SHARED_PRESSURE_CAP_GB="$(gb 3500)"
[ ! -e "$st2/debug/deps/libd.rlib" ] && [ -e "$st2/debug/deps/libe.rlib" ] && [ -e "$st2/release/deps/libold.rlib" ] && ok "under pressure the smaller cap applies; fresh and held output still stays" || no "under pressure the smaller cap applies"

# The own targets (exp-targets): one pool, oldest first, incremental sessions
# included; a target whose lane_pid runs is held whole.
ot2="$root/own-targets2"
blob "$ot2/aaaaaaaaaaaaaaaa/debug/incremental/arc-1abc/s-old/dep-graph.bin" 2048 '3 days ago'
blob "$ot2/aaaaaaaaaaaaaaaa/debug/deps/libx.rlib" 2048 '2 days ago'
blob "$ot2/aaaaaaaaaaaaaaaa/debug/deps/liby.rlib" 2048 '1 hour ago'
blob "$ot2/bbbbbbbbbbbbbbbb/debug/deps/libheld.rlib" 2048 '9 days ago'
sleep 300 & pids+=($!)
printf 'worktree=%s\nlane_pid=%s\n' "$root" "${pids[-1]}" > "$ot2/bbbbbbbbbbbbbbbb/exp-target"
printf 'worktree=%s\nlane_pid=-\nlast_use=%s\n' "$root" "$(date +%s)" > "$ot2/aaaaaaaaaaaaaaaa/exp-target"
# ~8 MB, a 4.1 MB cap: the 3-day incremental session, then libx; liby and the held target stay.
caps DISK_KEEPER_OWN_CAP_GB="$(gb 4200)"
[ ! -e "$ot2/aaaaaaaaaaaaaaaa/debug/incremental/arc-1abc" ] && [ ! -e "$ot2/aaaaaaaaaaaaaaaa/debug/deps/libx.rlib" ] && ok "the own-target cap removes the oldest artifacts first, incremental included" || no "the own-target cap removes the oldest artifacts first, incremental included"
[ -e "$ot2/aaaaaaaaaaaaaaaa/debug/deps/liby.rlib" ] && ok "and stops once under the cap" || no "and stops once under the cap"
[ -e "$ot2/bbbbbbbbbbbbbbbb/debug/deps/libheld.rlib" ] && ok "a target whose lane run works in it is held, however old" || no "a target whose lane run works in it is held"
grep -q "cap: skipped $ot2/bbbbbbbbbbbbbbbb: its lane run" "$root/state2/exponential/disk-keeper.log" && ok "the held own target is said" || no "the held own target is said"
# Pressure: DISK_KEEPER_OWN_PRESSURE_CAP_GB.
caps DISK_KEEPER_PRESSURE_GB=100000000 DISK_KEEPER_SHARED_PRESSURE_CAP_GB=100 DISK_KEEPER_OWN_PRESSURE_CAP_GB="$(gb 2100)"
[ ! -e "$ot2/aaaaaaaaaaaaaaaa/debug/deps/liby.rlib" ] && [ -e "$ot2/bbbbbbbbbbbbbbbb/debug/deps/libheld.rlib" ] && ok "under pressure the smaller own-target cap applies; the held one still stays" || no "under pressure the smaller own-target cap applies"

# The CI caches: one pool across the git caches and every CI cargo target, an
# untagged one (exp-ci's desktop-touched-target) included.
c2="$h2/.cache"
blob "$c2/exponential-ci/mirrors/old.git/objects/pack/p.pack" 2048 '2 days ago'; touch -d '2 days ago' "$c2/exponential-ci/mirrors/old.git/objects/pack" "$c2/exponential-ci/mirrors/old.git/objects" "$c2/exponential-ci/mirrors/old.git"
blob "$c2/exponential-ci/ecode/new.git/objects/pack/p.pack" 2048 '1 hour ago'; touch -d '1 hour ago' "$c2/exponential-ci/ecode/new.git/objects/pack" "$c2/exponential-ci/ecode/new.git/objects" "$c2/exponential-ci/ecode/new.git"
blob "$c2/exponential-ci/ecode/held.git/objects/pack/p.pack" 2048 '5 days ago'; touch -d '4 days ago' "$c2/exponential-ci/ecode/held.git/objects/pack" "$c2/exponential-ci/ecode/held.git/objects" "$c2/exponential-ci/ecode/held.git"
touch -d '1 hour ago' "$c2/exponential-ci/ecode/held.git/FETCH_HEAD"
: > "$c2/exponential-ci/ecode/held.git.lock"
(exec 9<"$c2/exponential-ci/ecode/held.git.lock"; exec sleep 300) & pids+=($!)
dt="$c2/exp-ci/desktop-touched-target"
mkdir -p "$dt"; echo '{}' > "$dt/.rustc_info.json"
blob "$dt/debug/deps/libci.rlib" 2048 '1 day ago'
sleep 0.3
# ~6+2 MB in the pool, a 4.5 MB cap: only the CI target's artifact goes; every
# git cache stays (old.git, fetched 2 days ago, is within CI_CACHE_DAYS), and
# the pool says it is still over because of them.
caps DISK_KEEPER_CI_CAP_GB="$(gb 4600)" DISK_KEEPER_CI_CACHE_DAYS=30
[ -e "$c2/exponential-ci/mirrors/old.git/objects/pack/p.pack" ] && ok "a git cache fetched within CI_CACHE_DAYS is never removed by size" || no "a git cache fetched within CI_CACHE_DAYS is never removed by size"
grep -q "cap: CI caches still over cap: .* in git caches in use" "$root/state2/exponential/disk-keeper.log" && ok "still over with only git caches left: said, not deleted" || no "still over with only git caches left: said, not deleted"
[ ! -e "$dt/debug/deps/libci.rlib" ] && ok "the CI pool includes the untagged desktop-touched-target" || no "the CI pool includes the untagged desktop-touched-target"
[ -e "$c2/exponential-ci/ecode/new.git" ] && ok "a recently fetched git cache stays" || no "a recently fetched git cache stays"
[ -e "$c2/exponential-ci/ecode/held.git" ] && ok "a git cache whose .git.lock is held stays" || no "a git cache whose .git.lock is held stays"
# A fresh git cache over the cap on its own stays.
blob "$c2/exponential-ci/ecode/big.git/objects/pack/p.pack" 4096 '10 minutes ago'
caps DISK_KEEPER_CI_CAP_GB="$(gb 1024)" DISK_KEEPER_CI_CACHE_DAYS=30
[ -e "$c2/exponential-ci/ecode/big.git/objects/pack/p.pack" ] && ok "a fresh git cache over the cap stays" || no "a fresh git cache over the cap stays"
# The whole-target rule now sees the untagged CI target too.
blob "$dt/debug/deps/libci2.rlib" 64 '1 day ago'
caps DISK_KEEPER_CI_TARGET_GB=0 DISK_KEEPER_CI_CACHE_DAYS=30
[ ! -e "$dt" ] && ok "DISK_KEEPER_CI_TARGET_GB now finds ~/.cache/exp-ci/desktop-touched-target" || no "DISK_KEEPER_CI_TARGET_GB now finds ~/.cache/exp-ci/desktop-touched-target"
# #EXP-3037: a CI target nobody wrote to for CI_TARGET_DAYS goes, whatever its
# size, once its job's lock is free; one written to since stays, and so does one
# whose folder alone is new (a warm run with nothing to compile).
for n in gone held warm used unread; do
  mkdir -p "$c2/exp-ci/$n-target/debug/deps"; echo '{}' > "$c2/exp-ci/$n-target/.rustc_info.json"; : > "$c2/exp-ci/$n-target.lock"
  blob "$c2/exp-ci/$n-target/debug/deps/liba.rlib" 64 '8 days ago'
  find "$c2/exp-ci/$n-target" -exec touch -d '8 days ago' {} +
done
touch "$c2/exp-ci/used-target/debug/deps/liba.rlib" "$c2/exp-ci/warm-target"
chmod 000 "$c2/exp-ci/unread-target/debug/deps"
(exec 9<"$c2/exp-ci/held-target.lock"; flock 9; cd / && exec sleep 300) & job=$!; pids+=($job)
for _ in $(seq 50); do flock -n "$c2/exp-ci/held-target.lock" true || break; sleep 0.1; done
caps DISK_KEEPER_CI_CACHE_DAYS=30
[ ! -e "$c2/exp-ci/gone-target" ] && ok "a CI target unused for a week goes" || no "a CI target unused for a week goes"
[ -e "$c2/exp-ci/held-target/debug/deps/liba.rlib" ] && ok "not while a job holds its lock" || no "not while a job holds its lock"
[ -e "$c2/exp-ci/used-target/debug/deps/liba.rlib" ] && [ -e "$c2/exp-ci/warm-target/debug/deps/liba.rlib" ] && ok "a CI target in use stays" || no "a CI target in use stays"
kill "$job" 2>/dev/null; wait "$job" 2>/dev/null
[ -e "$c2/exp-ci/unread-target" ] && ok "a CI target the search could not read stays" || no "a CI target the search could not read stays"
chmod 700 "$c2/exp-ci/unread-target/debug/deps"
rm -rf "$c2"/exp-ci/{held,warm,used,unread}-target

# #ARC-57: the size cap keeps out of a CI target while its job holds
# `<target>.lock`, also between two cargo commands (cargo's own lock is free
# then), trims the others, and says what it left.
lt="$c2/arc-ci/target-2"; ft="$c2/exp-ci/ffi-bindings-target"
log2="$root/state2/exponential/disk-keeper.log"
job_target() { mkdir -p "$1/debug"; echo '{}' > "$1/.rustc_info.json"; echo '# created by cargo' > "$1/CACHEDIR.TAG"; : > "$1/debug/.cargo-lock"; : > "$1.lock"; blob "$1/debug/deps/$2" 2048 "$3"; }
job_target "$lt" libone.rlib '5 days ago'
blob "$lt/debug/build/arc-core/aaaaaaaaaaaaaaaa/out/arc_core" 2048 '4 days ago'
job_target "$ft" libfree.rlib '2 days ago'
(exec 9>"$lt.lock"; flock 9; cd / && exec sleep 300) & job=$!; pids+=($job)
for _ in $(seq 50); do flock -n "$lt.lock" true || break; sleep 0.1; done
: > "$log2"
caps DISK_KEEPER_CI_CAP_GB="$(gb 1)" DISK_KEEPER_CI_CACHE_DAYS=30
[ -e "$lt/debug/deps/libone.rlib" ] && [ -e "$lt/debug/build/arc-core/aaaaaaaaaaaaaaaa/out/arc_core" ] && ok "the CI cap leaves a target whose job holds its .lock" || no "the CI cap leaves a target whose job holds its .lock"
[ ! -e "$ft/debug/deps/libfree.rlib" ] && ok "and still trims the CI target nobody works in" || no "and still trims the CI target nobody works in"
grep -q "cap: skipped CI target $lt: a job works in it" "$log2" && ok "the skipped CI target is said" || no "the skipped CI target is said"
grep -q "cap: CI caches still over cap: .*targets in use, left for the next run: $lt$" "$log2" && ok "a cap out of reach names the targets in use" || no "a cap out of reach names the targets in use ($(grep 'still over' "$log2"))"
# Low disk (step 3, stale cargo output) keeps out of it too. (caps' own
# DISK_KEEPER_TARGET_GB=0 comes first; the later one wins.)
job_target "$lt" libone.rlib '5 days ago'
caps DISK_KEEPER_TARGET_GB=100000000 DISK_KEEPER_MIN_GB=0 DISK_KEEPER_CI_CACHE_DAYS=30
[ -e "$lt/debug/deps/libone.rlib" ] && ok "the low-disk cleanup leaves a target whose job holds its .lock" || no "the low-disk cleanup leaves a target whose job holds its .lock"
kill "$job" 2>/dev/null; wait "$job" 2>/dev/null
# A job that starts after the list was made: a stand-in `sort` takes the lock
# when the cap sorts its finished list (`sort -n`), before the first removal.
job_target "$lt" libone.rlib '5 days ago'
blob "$lt/debug/build/arc-core/aaaaaaaaaaaaaaaa/out/arc_core" 2048 '4 days ago'
real_sort="$(command -v sort)"
cat > "$root/bin/sort" <<EOF
#!/bin/bash
if [ "\$*" = -n ]; then
  exec 9>"$lt.lock"; flock 9
  sleep 300 </dev/null >/dev/null 2>&1 & echo \$! > "$root/late-job.pid"
  exec 9>&-
fi
exec "$real_sort" "\$@"
EOF
chmod +x "$root/bin/sort"
: > "$log2"
caps DISK_KEEPER_CI_CAP_GB="$(gb 1)" DISK_KEEPER_CI_CACHE_DAYS=30
rm -f "$root/bin/sort"
late="$(cat "$root/late-job.pid" 2>/dev/null)"; [ -n "$late" ] && pids+=("$late")
[ -n "$late" ] && ! flock -n "$lt.lock" true && ok "the late job holds its .lock" || no "the late job holds its .lock"
[ -e "$lt/debug/deps/libone.rlib" ] && [ -e "$lt/debug/build/arc-core/aaaaaaaaaaaaaaaa/out/arc_core" ] && ok "a job that starts after the list was made keeps its output" || no "a job that starts after the list was made keeps its output"
grep -q "still over cap: .*targets in use, left for the next run: $lt$" "$log2" && ok "and its target is said too" || no "and its target is said too"
# The job is done: the next run takes it.
kill "$late" 2>/dev/null
for _ in $(seq 50); do flock -n "$lt.lock" true && break; sleep 0.1; done
caps DISK_KEEPER_CI_CAP_GB="$(gb 1)" DISK_KEEPER_CI_CACHE_DAYS=30
[ ! -e "$lt/debug/deps/libone.rlib" ] && [ ! -e "$lt/debug/build/arc-core/aaaaaaaaaaaaaaaa" ] && ok "the run after the job trims its target" || no "the run after the job trims its target"
# The whole-target rule (DISK_KEEPER_CI_TARGET_GB) too: a stand-in `fuser`
# finds the lock free, then a job takes it, before the target is removed.
job_target "$lt" libwhole.rlib '5 days ago'
real_fuser="$(command -v fuser)"
rm -f "$root/late-job.pid"
cat > "$root/bin/fuser" <<EOF
#!/bin/bash
"$real_fuser" "\$@"; rc=\$?
if [ "\$rc" -ne 0 ] && [ "\${@: -1}" = "$lt.lock" ]; then
  exec 9>"$lt.lock"; flock 9
  sleep 300 </dev/null >/dev/null 2>&1 & echo \$! > "$root/late-job.pid"
fi
exit "\$rc"
EOF
chmod +x "$root/bin/fuser"
: > "$log2"
caps DISK_KEEPER_CI_TARGET_GB=0 DISK_KEEPER_CI_CACHE_DAYS=30
rm -f "$root/bin/fuser"
late="$(cat "$root/late-job.pid" 2>/dev/null)"; [ -n "$late" ] && pids+=("$late")
[ -n "$late" ] && [ -e "$lt/debug/deps/libwhole.rlib" ] && ok "a job that starts right before its whole target would go keeps it" || no "a job that starts right before its whole target would go keeps it"
grep -q "skipped CI target $lt (.*): a job works in it" "$log2" && ok "and that is said" || no "and that is said"
kill "$late" 2>/dev/null
kill "${pids[@]}" 2>/dev/null; wait 2>/dev/null; pids=()

# 0d. The pressure sweep: whole targets, oldest first, until UNTIL is free; a
# live one by each rule stays. Its own HOME and repos; free disk faked at 0 KB
# (DISK_KEEPER_TEST_FREE_KB) so the sweep runs and counts what it frees.
h3="$root/home3"; r3="$root/repos3"; ot3="$h3/.cache/exp-targets"
wts="$r3/Org/app.worktrees"
mkdir -p "$h3/.cache" "$wts"
cargo_t() { mkdir -p "$1"; echo '{}' > "$1/.rustc_info.json"; blob "$1/debug/deps/lib.rlib" "$2" "$3"; touch -d "$3" "$1/.rustc_info.json"; }
# Idle: A (own, 3 days), B (worktree apps/desktop/target, 2 days), C (session rig, 1 day).
cargo_t "$ot3/aaaaaaaaaaaaaaaa" 2048 '3 days ago'
printf 'worktree=%s\nowner=sa\nsession=-\nsession_from=-\nlast_use=%s\nlane_pid=-\n' "$wts" "$(date +%s)" > "$ot3/aaaaaaaaaaaaaaaa/exp-target"
touch -d '3 days ago' "$ot3/aaaaaaaaaaaaaaaa/exp-target"
cargo_t "$wts/wt-b/apps/desktop/target" 2048 '2 days ago'
cargo_t "$h3/.cache/exp-cccccccc/target" 2048 '1 day ago'
# Live, all older than the idle ones: by lane_pid, cwd, CARGO_TARGET_DIR, a held lock, a fresh write.
cargo_t "$ot3/1111111111111111" 1024 '9 days ago'
sleep 300 & pids+=($!)
printf 'worktree=%s\nlane_pid=%s\n' "$wts" "${pids[-1]}" > "$ot3/1111111111111111/exp-target"; touch -d '9 days ago' "$ot3/1111111111111111/exp-target"
cargo_t "$wts/wt-cwd/target" 1024 '9 days ago'
(cd "$wts/wt-cwd/target/debug" && exec sleep 300) & pids+=($!)
cargo_t "$h3/.cache/exp-dddddddd/target" 1024 '9 days ago'
env CARGO_TARGET_DIR="$h3/.cache/exp-dddddddd/target" sleep 300 & pids+=($!)
cargo_t "$wts/wt-lock/apps/desktop/target" 1024 '9 days ago'
: > "$wts/wt-lock/apps/desktop/target/debug/.cargo-lock"; touch -d '9 days ago' "$wts/wt-lock/apps/desktop/target/debug/.cargo-lock"
(exec 9<"$wts/wt-lock/apps/desktop/target/debug/.cargo-lock"; exec sleep 300) & pids+=($!)
cargo_t "$wts/wt-fresh/target" 1024 '9 days ago'
blob "$wts/wt-fresh/target/debug/deps/new.rlib" 8 '5 minutes ago'
# Never candidates: a shared target, a non-cargo `target`, source, exp-ci's target.
cargo_t "$r3/Org/app.cargo-target" 1024 '9 days ago'
blob "$wts/wt-src/target/notes.txt" 8 '9 days ago'
blob "$wts/wt-b/src/main.rs" 8 '9 days ago'
cargo_t "$h3/.cache/exp-ci/target" 1024 '9 days ago'
sleep 0.3
sweep() {
  env -u CARGO_TARGET_DIR PATH="$root/bin:$PATH" HOME="$h3" XDG_STATE_HOME="$root/state3" \
    DISK_KEEPER_REPOS="$r3" DISK_KEEPER_RUNNERS="" DISK_KEEPER_TMP="$root/tmp" \
    DISK_KEEPER_TARGET_GB=0 DISK_KEEPER_PRESSURE_GB=0 EXP_SESSION_MANIFEST_DIR="$root/manifests" \
    EXP_OWN_TARGET_ROOT="$ot3" EXP_OWN_TARGET_IDLE_HOURS=100000 EXP_LANE_LOCK_ROOT="$root/locks" \
    DISK_KEEPER_TEST_FREE_KB=0 DISK_KEEPER_PRESSURE_SWEEP_GB=1 "$@" bash "$here/disk-keeper.sh"
}
log3="$root/state3/exponential/disk-keeper.log"
# UNTIL = 3000 KB: A (2 MB) then B (4 MB freed) and it stops; C stays.
sweep DISK_KEEPER_PRESSURE_SWEEP_UNTIL_GB="$(gb 3000)"
[ ! -e "$ot3/aaaaaaaaaaaaaaaa" ] && [ ! -e "$wts/wt-b/apps/desktop/target" ] && ok "the pressure sweep removes idle targets, oldest first" || no "the pressure sweep removes idle targets, oldest first ($(cat "$log3"))"
[ -e "$h3/.cache/exp-cccccccc/target" ] && ok "it stops once UNTIL is free" || no "it stops once UNTIL is free"
order="$(grep -o 'pressure sweep: removed .*' "$log3" | sed 's/.* MB //; s/ (.*//' | tr '\n' ' ')"
[ "$order" = "$ot3/aaaaaaaaaaaaaaaa $wts/wt-b/apps/desktop/target " ] && ok "oldest first, in order" || no "oldest first, in order ($order)"
grep -q "removed .* $ot3/aaaaaaaaaaaaaaaa (own target of $wts (owner sa" "$log3" && grep -q "removed .* $wts/wt-b/apps/desktop/target (worktree wt-b)" "$log3" && ok "each removal is logged with its size and owner" || no "each removal is logged with its size and owner"
[ -f "$wts/wt-b/src/main.rs" ] && ok "the worktree's source stays" || no "the worktree's source stays"
[ -z "$(find "$ot3" "$wts" -name '.gone-*' 2>/dev/null)" ] && ok "no .gone-* is left" || no "no .gone-* is left"
# UNTIL far away: every idle target goes; every live one and every non-candidate stays.
sweep DISK_KEEPER_PRESSURE_SWEEP_UNTIL_GB=100000
[ ! -e "$h3/.cache/exp-cccccccc/target" ] && ok "with UNTIL far away the last idle target goes too" || no "with UNTIL far away the last idle target goes too"
for t in "$ot3/1111111111111111:its lane run" "$wts/wt-cwd/target:cwd" "$h3/.cache/exp-dddddddd/target:CARGO_TARGET_DIR" \
  "$wts/wt-lock/apps/desktop/target:lock" "$wts/wt-fresh/target:fresh write"; do
  d="${t%%:*}"; why="${t#*:}"
  [ -e "$d/debug/deps/lib.rlib" ] && ok "a live target stays ($why)" || no "a live target stays ($d $why)"
done
for d in "$r3/Org/app.cargo-target" "$wts/wt-src/target" "$h3/.cache/exp-ci/target"; do
  [ -e "$d" ] && ok "never a candidate: $d" || no "never a candidate: $d"
done
grep -q "live, kept $h3/.cache/exp-dddddddd/target (a process's CARGO_TARGET_DIR names it)" "$log3" && ok "a live target is said with its reason" || no "a live target is said with its reason"
kill "${pids[@]}" 2>/dev/null; wait 2>/dev/null; pids=()

# #EXP-3018: a rig's targets go by what they are, not by their name, up to four
# levels down; a live one stays whole, its <triple> with a tag of its own too.
h4="$root/home4"; tmp4="$root/tmp4"; rig="$h4/.cache/exp-abcdef01"
mkdir -p "$h4/.cache" "$tmp4" "$root/repos4"
tagged() { cargo_t "$1" "$2" "$3"; printf '# This file is a cache directory tag created by cargo.\n' > "$1/CACHEDIR.TAG"; touch -d "$3" "$1/CACHEDIR.TAG"; }
tagged "$rig/pic-target" 1024 '2 days ago'
tagged "$rig-old/run/deep/out" 1024 '2 days ago'
tagged "$rig/live" 1024 '2 days ago'
tagged "$rig/live/x86_64-pc-windows-msvc" 1024 '2 days ago'
tagged "$rig/live-b" 1024 '2 days ago'
(cd "$rig/live/debug" && exec sleep 300) & pids+=($!)
tagged "$rig/checkout" 1024 '2 days ago'; echo '[package]' > "$rig/checkout/Cargo.toml"
tagged "$rig/held" 1024 '2 days ago'
(exec 9>"$rig/held.lane-guard.lock"; flock 9; exec sleep 300) & pids+=($!)
blob "$rig/logs/run.log" 1024 '2 days ago'
# A run's own dir that a build was pointed at: work beside cargo's output.
cargo_t "$rig/run" 1024 '2 days ago'; mkdir -p "$rig/run/checkout/.git"
tagged "$rig/tagged-run" 1024 '2 days ago'; mkdir -p "$rig/tagged-run/checkout/.git"
tagged "$rig/notes" 1024 '2 days ago'; echo x > "$rig/notes/notes.md"; touch -d '2 days ago' "$rig/notes/notes.md"
# One that stays keeps its triple; a crate a test unpacked is build output.
tagged "$rig/mixed" 1024 '2 days ago'; tagged "$rig/mixed/aarch64-apple-darwin" 1024 '2 days ago'; mkdir -p "$rig/mixed/src"; echo '[package]' > "$rig/mixed/src/Cargo.toml"
(exec 9>"$rig/mixed.lane-guard.lock"; flock 9; exec sleep 300) & pids+=($!)
tagged "$rig/words" 1024 '2 days ago'; mkdir -p "$rig/words/etalk-wakeword-fixtures/unpacked"; echo '[package]' > "$rig/words/etalk-wakeword-fixtures/unpacked/Cargo.toml"; touch -d '2 days ago' "$rig/words/etalk-wakeword-fixtures/unpacked/Cargo.toml"
# A program that runs out of its target, from somewhere else.
tagged "$rig/runs" 1024 '2 days ago'; cp "$BASH" "$rig/runs/debug/app"; touch -d '2 days ago' "$rig/runs/debug/app"
mkfifo "$root/app.fifo" # bash, not sleep: see a-test above
(cd / && exec "$rig/runs/debug/app" -c "read -r -t 300 _ <> '$root/app.fifo'") & app_pid=$!; pids+=($app_pid)
for _ in $(seq 50); do
  case "$(readlink "/proc/$app_pid/exe" 2>/dev/null)" in "$rig/runs/"*) break ;; esac
  sleep 0.1
done
tagged "$h4/.cache/other-tool/target" 1024 '2 days ago'
# What ended CI jobs left: entries of a dead process, quiet for 10 minutes.
(exit 0) & dead=$!; wait "$dead"
mkdir -p "$tmp4/exp-ci-$dead-1/x" "$tmp4/exp-ci-$$-1" "$h4/.cache/exponential-ci/jobs/old" "$h4/.cache/exponential-ci/jobs/new" "$h4/.cache/exponential-ci/jobs/used"
for f in "ecode-$dead-2-push.pack" "ecode-$dead-3-fresh.pack" "ecode-$$-2-push.pack" "ecode-notes" "exp-ci-memory-$dead-a"; do echo x > "$tmp4/$f"; done
find "$tmp4" "$h4/.cache/exponential-ci" -exec touch -d '3 hours ago' {} +
touch "$tmp4/ecode-$dead-3-fresh.pack"; echo x > "$h4/.cache/exponential-ci/jobs/new/file"
(cd "$h4/.cache/exponential-ci/jobs/used" && exec sleep 300) & pids+=($!)
sleep 0.3
urgent() {
  env -u CARGO_TARGET_DIR PATH="$root/bin:$PATH" HOME="$h4" XDG_STATE_HOME="$root/state4" \
    DISK_KEEPER_REPOS="$root/repos4" DISK_KEEPER_RUNNERS="" DISK_KEEPER_TMP="$tmp4" EXP_SESSION_MANIFEST_DIR="$root/manifests" \
    EXP_OWN_TARGET_ROOT="$h4/.cache/exp-targets" EXP_LANE_LOCK_ROOT="$root/locks" DISK_KEEPER_TEST_FREE_KB=0 \
    DISK_KEEPER_PRESSURE_SWEEP_GB=1 DISK_KEEPER_PRESSURE_SWEEP_UNTIL_GB=100000 bash "$here/disk-keeper.sh" --urgent
}
# The timer's keeper is in the middle of its run.
mkdir -p "$root/state4/exponential/disk-keeper.lock"
urgent
[ ! -e "$rig/pic-target" ] && [ ! -e "$rig-old/run/deep/out" ] && [ ! -e "$rig/live-b" ] && ok "a session's cargo targets go whatever their name, beside a running keeper" || no "a session's cargo targets go whatever their name ($(cat "$root/state4/exponential/disk-keeper.log"))"
[ -e "$rig/live/debug/deps/lib.rlib" ] && [ -e "$rig/live/x86_64-pc-windows-msvc/debug/deps/lib.rlib" ] && ok "a live one stays whole, its triple too" || no "a live one stays whole, its triple too"
[ -e "$rig/run/checkout/.git" ] && [ -e "$rig/tagged-run/checkout/.git" ] && [ -e "$rig/notes/notes.md" ] && ok "a dir that holds more than build output stays" || no "a dir that holds more than build output stays"
[ -e "$rig/mixed/aarch64-apple-darwin/debug/deps/lib.rlib" ] && ok "a target that stays keeps its triple" || no "a target that stays keeps its triple"
[ ! -e "$rig/words" ] && ok "a crate our tests unpacked holds nothing up" || no "a crate our tests unpacked holds nothing up"
[ -e "$rig/runs/debug/app" ] && ok "a target whose program runs stays" || no "a target whose program runs stays"
[ -e "$rig/held" ] && ok "one a lane job holds stays" || no "one a lane job holds stays"
[ -e "$rig/checkout/CACHEDIR.TAG" ] && [ -e "$rig/logs/run.log" ] && [ -e "$h4/.cache/other-tool/target" ] && ok "a checkout, logs and other tools' targets are no candidates" || no "a checkout, logs and other tools' targets are no candidates"
[ ! -e "$tmp4/exp-ci-$dead-1" ] && [ ! -e "$tmp4/ecode-$dead-2-push.pack" ] && ok "a dead runner's temp entries go" || no "a dead runner's temp entries go"
[ -e "$tmp4/exp-ci-$$-1" ] && [ -e "$tmp4/ecode-$$-2-push.pack" ] && [ -e "$tmp4/ecode-$dead-3-fresh.pack" ] && [ -e "$tmp4/ecode-notes" ] && [ -e "$tmp4/exp-ci-memory-$dead-a" ] && ok "a running one's, fresh ones and other names stay" || no "a running one's, fresh ones and other names stay"
[ ! -e "$h4/.cache/exponential-ci/jobs/old" ] && [ -e "$h4/.cache/exponential-ci/jobs/new" ] && [ -e "$h4/.cache/exponential-ci/jobs/used" ] && ok "only an ended job's checkout goes" || no "only an ended job's checkout goes"
[ -d "$root/state4/exponential/disk-keeper.lock" ] && [ ! -e "$root/state4/exponential/disk-keeper-urgent.lock" ] && ok "an urgent run leaves the keeper's lock alone" || no "an urgent run leaves the keeper's lock alone"
kill "${pids[@]}" 2>/dev/null; wait 2>/dev/null; pids=()

[ "$fails" -eq 0 ] && echo "all disk keeper checks passed" || { echo "$fails disk keeper check(s) failed"; exit 1; }
