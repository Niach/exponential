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

[ "$fails" -eq 0 ] && echo "all disk keeper checks passed" || { echo "$fails disk keeper check(s) failed"; exit 1; }
