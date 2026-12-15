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
    DISK_KEEPER_TARGET_GB=100000000 DISK_KEEPER_MIN_GB=0 EXP_SESSION_MANIFEST_DIR="$root/manifests" \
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
  "$cache/arc-ci/target/debug" "$cache/web-ci/target/debug"
echo x > "$ci/mirrors/stale.git/objects/pack"; touch -d '5 days ago' "$ci/mirrors/stale.git/objects/pack" "$ci/mirrors/stale.git/objects" "$ci/mirrors/stale.git"
echo x > "$ci/mirrors/fresh.git/objects/pack"
touch -d '5 days ago' "$ci/ecode/busy.git"
for t in arc-ci web-ci; do
  printf 'Signature: 8a477f597d28d172789f06886806bc55\n# This file is a cache directory tag created by cargo.\n' > "$cache/$t/target/CACHEDIR.TAG"
  head -c 2048 /dev/zero > "$cache/$t/target/debug/blob"
done
(cd "$ci/ecode/busy.git" && exec sleep 300) & pids+=($!)
(cd "$cache/web-ci/target/debug" && exec sleep 300) & pids+=($!)
sleep 0.3
capped() {
  env -u CARGO_TARGET_DIR PATH="$root/bin:$PATH" HOME="$root/home" XDG_STATE_HOME="$root/state" \
    DISK_KEEPER_REPOS="$root/repos" DISK_KEEPER_RUNNERS="" DISK_KEEPER_TMP="$root/tmp" \
    DISK_KEEPER_TARGET_GB=0 DISK_KEEPER_CI_TARGET_GB=0 EXP_SESSION_MANIFEST_DIR="$root/manifests" \
    EXP_OWN_TARGET_ROOT="$root/own-targets" EXP_LANE_LOCK_ROOT="$root/locks" \
    bash "$here/disk-keeper.sh" "$@"
}
capped
[ ! -e "$ci/mirrors/stale.git" ] && ok "a CI git cache nobody fetched into for 3 days goes, with plenty free" || no "a CI git cache nobody fetched into for 3 days goes"
[ -e "$ci/mirrors/fresh.git" ] && ok "a CI git cache fetched into today stays" || no "a CI git cache fetched into today stays"
[ -e "$ci/ecode/busy.git" ] && ok "a CI git cache a process works in stays" || no "a CI git cache a process works in stays"
[ ! -e "$cache/arc-ci/target" ] && ok "a CI cargo target over its cap goes" || no "a CI cargo target over its cap goes"
[ -e "$cache/web-ci/target" ] && ok "a CI cargo target a job works in stays" || no "a CI cargo target a job works in stays"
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

[ "$fails" -eq 0 ] && echo "all disk keeper checks passed" || { echo "$fails disk keeper check(s) failed"; exit 1; }
