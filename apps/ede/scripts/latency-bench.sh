#!/usr/bin/env bash
# eDE input latency + frame pacing bench (#EXP-2560, epic #EXP-2555): a
# PRIVATE headless compositor (never a person's session), the bench client
# (crates/ede-bench) and, with --stress, CPU hogs on the same cores.
#
#   apps/ede/scripts/latency-bench.sh --out DIR [--backend pixman|gles]
#     [--stress none|same|nice19] [--cpus 8-15] [--hogs 16]
#     [--samples 300] [--seconds 10] [--modes "pace motion scroll key"]
#     [--shell] [--label TEXT] [--settle MS]
#
# Binaries: EDE_BENCH_COMPOSITOR (default /usr/bin/exponential-compositor,
# the installed one; or apps/ede/target/release/exponential-compositor),
# EDE_BENCH_BIN (default the release ede-latency-bench of this checkout's
# target), EDE_BENCH_SHELL / EDE_BENCH_UI (the installed shell + supervisor).
#
# - `--backend gles` draws the person's output on the Intel iGPU's render
#   node (EDE_HEADLESS_GLES, the udev-like render path: GLES + a wait for
#   the GPU per frame) and offers dmabuf; `pixman` draws in software.
# - `--stress same` = hogs at the rig's weight (a build in the person's own
#   session), `nice19` = the hogs niced (an agent's build). `--hogs` busy
#   loops on `--cpus`, the rig pinned to the same cores: 100 % stress there,
#   the rest of the machine untouched.
# - `--settle MS` = a fixed pause before each sample's random one (#EXP-2567:
#   20 = every sample starts on an idle output, the "type after a pause"
#   case; 0 = back-to-back input, half the samples behind a frame still
#   waiting for its vblank).
# - Everything runs as plain processes of the caller (run it inside your own
#   capped scope or session; no systemd-run of its own), the compositor and
#   the hogs each in a process group of their own (job control), killed by their
#   recorded group id on exit, never by a process name. Note: an agent
#   session's expbg.slice has idle CPU weight against the rest of the machine.
# - `--shell` starts the shell (EDE_SHELL_DEMO=1, a fixed clock) on the
#   compositor and runs the probe modes against it instead (`--modes`
#   default "probe-motion probe-key"; hover points via EDE_BENCH_HOVER="x1,y1 x2,y2",
#   keys via EDE_BENCH_KEYS="30 14" (evdev, cycled), and EDE_BENCH_PRE="key 125
#   --pressed --bindings; key 125 --released --bindings" = exponential-ctl
#   commands run before each probe mode (e.g. the launcher open for typing).
# - `--app "COMMAND"` starts COMMAND (sh -c, $SCRATCH = the rig's scratch
#   dir) on the compositor instead, probe modes as with --shell;
#   `--xwayland` lets the compositor start Xwayland (Chromium on X11).
#   EDE_BENCH_HOVER=window = two points either side of the first window's centre.
# - `--xvfb` = the reference without eDE: a private Xvfb (:93, never :0),
#   `--app` on it, input by XTest and a pixel poll (latency-xprobe.py),
#   modes motion/key/scroll.
#
# Results: DIR/results.jsonl (one line per run), DIR/<tag>.log (the
# compositor's log, its `frame stats` lines with EXP_FRAME_STATS=1).
set -euo pipefail
# Job control: every background job is a process group of its own ($! = its id).
set -m
here="$(cd "$(dirname "$0")/.." && pwd)"
comp="${EDE_BENCH_COMPOSITOR:-/usr/bin/exponential-compositor}"
bench="${EDE_BENCH_BIN:-${CARGO_TARGET_DIR:-$here/target}/release/ede-latency-bench}"
shell_bin="${EDE_BENCH_SHELL:-/usr/bin/exponential-shell}"
ui_bin="${EDE_BENCH_UI:-/usr/bin/exponential-ui}"
ctl="${EDE_BENCH_CTL:-/usr/bin/exponential-ctl}"
factory="${EDE_BENCH_FACTORY:-/usr/share/exponential-desktop/ui}"
backend=pixman; stress=none; cpus=8-15; hogs=16; samples=300; seconds=10; out=""; settle=0; shell=0; modes=""; label=""; size=1920x1080; app=""; xwayland=0; xvfb=0
while [ $# -gt 0 ]; do
  case "$1" in
    --out) out="$2"; shift 2 ;;
    --backend) backend="$2"; shift 2 ;;
    --stress) stress="$2"; shift 2 ;;
    --cpus) cpus="$2"; shift 2 ;;
    --hogs) hogs="$2"; shift 2 ;;
    --samples) samples="$2"; shift 2 ;;
    --seconds) seconds="$2"; shift 2 ;;
    --modes) modes="$2"; shift 2 ;;
    --label) label="$2"; shift 2 ;;
    --settle) settle="$2"; shift 2 ;;
    --size) size="$2"; shift 2 ;;
    --shell) shell=1; shift ;;
    --app) app="$2"; shift 2 ;;
    --xwayland) xwayland=1; shift ;;
    --xvfb) xvfb=1; shift ;;
    -h|--help) sed -n '2,32p' "$0"; exit 0 ;;
    *) echo "unknown argument $1" >&2; exit 2 ;;
  esac
done
[ -n "$out" ] || { echo "--out DIR is required" >&2; exit 2; }
[ -x "$bench" ] || { echo "no bench at $bench: (cd apps/ede && cargo build --release -p ede-bench)" >&2; exit 2; }
probes=0; { [ "$shell" = 1 ] || [ -n "$app" ]; } && probes=1
[ -n "$modes" ] || { [ "$probes" = 1 ] && modes="probe-motion probe-key" || modes="pace motion scroll key"; }
[ -n "$label" ] || label="$backend/$stress"
mkdir -p "$out"; out="$(cd "$out" && pwd)"

# Never beside a game (mint's rule): the Steam client alone is not one.
game_running() {
  pgrep -x 'reaper|wineserver|wine|wine64' >/dev/null || pgrep -f '[S]teamLaunch|[A]ppId=[0-9]|/[P]roton[^/]*/proton' >/dev/null
}
if game_running; then echo "a game is running: no bench now" >&2; exit 3; fi

if [ "$xvfb" = 1 ]; then
  [ -n "$app" ] || { echo "--xvfb needs --app" >&2; exit 2; }
  [ -n "$modes" ] && [ "$modes" != "probe-motion probe-key" ] || modes="motion key scroll"
fi
tag="$(date +%s)-$$"
scratch="/tmp/exp-ede-bench-$tag"
run="$scratch/run"
mkdir -p "$run" "$scratch/home"; chmod 700 "$run"
log="$out/$tag.log"

envs=(PATH=/usr/bin:/bin HOME="$scratch/home" XDG_RUNTIME_DIR="$run" RUST_LOG="${RUST_LOG:-warn,ede_compositor=info}" EXP_FRAME_STATS=1)
case "$backend" in
  gles) envs+=(EDE_HEADLESS_GLES=/dev/dri/renderD128 VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/intel_icd.json) ;;
  pixman) envs+=(VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json) ;;
  *) echo "--backend pixman|gles" >&2; exit 2 ;;
esac
if [ "$shell" = 1 ]; then
  printf '<?xml version="1.0"?>\n<fontconfig><dir>/usr/share/fonts/truetype/dejavu</dir><cachedir>%s</cachedir></fontconfig>\n' "$scratch/fontcache" > "$scratch/fonts.conf"
  envs+=(EDE_SHELL_DEMO=1 EDE_SHELL_CLOCK=12:00 EDE_SHELL_DATE=2026-11-08 EDE_FACTORY_DIR="$factory" FONTCONFIG_FILE="$scratch/fonts.conf")
fi

groups=()
cleanup() {
  for g in "${groups[@]}"; do kill -KILL -- "-$g" 2>/dev/null || true; done
  for g in "${groups[@]}"; do while kill -0 -- "-$g" 2>/dev/null; do sleep 0.1; done; done
  findmnt "$run/doc" >/dev/null 2>&1 && fusermount3 -u "$run/doc"
  rm -rf "$scratch"
}
trap cleanup EXIT

if [ "$xvfb" = 1 ]; then
  display="${EDE_BENCH_XVFB:-:93}"
  case "$display" in :0|:0.*|"") echo "refusing DISPLAY $display" >&2; exit 1 ;; esac
  taskset -c "$cpus" Xvfb "$display" -screen 0 "${size}x24" -nolisten tcp > "$out/$tag.xvfb.log" 2>&1 &
  groups+=("$!")
  sleep 1
  taskset -c "$cpus" env -i "${envs[@]}" SCRATCH="$scratch" DISPLAY="$display" sh -c "$app" > "$log" 2>&1 &
  groups+=("$!")
  sleep "${EDE_BENCH_APP_SETTLE:-8}"
  if [ "$stress" != none ]; then
    nice_cmd=(); [ "$stress" = nice19 ] && nice_cmd=(nice -n 19)
    taskset -c "$cpus" "${nice_cmd[@]}" sh -c "i=0; while [ \$i -lt $hogs ]; do (while :; do :; done) & i=\$((i+1)); done; wait" &
    groups+=("$!")
    sleep 2
  fi
  for mode in $modes; do
    game_running && { echo "a game started: stopping" >&2; exit 3; }
    taskset -c "$cpus" env DISPLAY="$display" python3 "$here/scripts/latency-xprobe.py" "$mode" --samples "$samples" --at "${EDE_BENCH_XAT:-400,300}" --label "$label" --json "$out/results.jsonl" || echo "mode $mode failed" >&2
  done
  exit 0
fi
# A session bus of the rig's own without service activation: no portal
# (the document portal would leave a FUSE mount in the runtime dir), no a11y.
cat > "$scratch/bus.conf" <<BUS
<busconfig><type>session</type><listen>unix:dir=$scratch</listen><auth>EXTERNAL</auth>
<policy context="default"><allow send_destination="*" eavesdrop="true"/><allow eavesdrop="true"/><allow own="*"/></policy></busconfig>
BUS
xw=(--no-xwayland)
[ "$xwayland" = 1 ] && xw=()
envs+=(SCRATCH="$scratch")
if [ "$shell" = 1 ]; then
  cmd=(dbus-run-session --config-file="$scratch/bus.conf" -- "$comp" --headless "$size" "${xw[@]}" -- "$ui_bin" --dir "$scratch/ui" --factory "$factory" supervise -- "$shell_bin")
elif [ -n "$app" ]; then
  cmd=(dbus-run-session --config-file="$scratch/bus.conf" -- "$comp" --headless "$size" "${xw[@]}" -- sh -c "$app")
else
  cmd=("$comp" --headless "$size" "${xw[@]}")
fi
taskset -c "$cpus" env -i "${envs[@]}" "${cmd[@]}" > "$log" 2>&1 &
groups+=("$!")

sock=""
for _ in $(seq 1 100); do
  sock="$(cd "$run" && ls -1 wayland-[0-9]* 2>/dev/null | grep -v '\.lock$' | head -1 || true)"
  [ -n "$sock" ] && break
  sleep 0.2
done
[ -n "$sock" ] || { echo "the compositor did not come up:" >&2; tail -20 "$log" >&2; exit 1; }
case "$sock" in wayland-0) echo "refusing $sock: not this rig's display" >&2; exit 1 ;; esac
[ -S "$run/$sock" ] || { echo "$sock is not in the rig's runtime dir" >&2; exit 1; }

if [ "$shell" = 1 ]; then
  # Until the shell drew its surfaces (shots.sh's rule), then a settle.
  for _ in $(seq 1 300); do
    sed 's/\x1b\[[0-9;]*m//g' "$log" | grep -q 'drawn document=' && break
    sleep 0.2
  done
  sleep 3
fi
[ -n "$app" ] && sleep "${EDE_BENCH_APP_SETTLE:-8}"

if [ "$stress" != none ]; then
  nice_cmd=()
  [ "$stress" = nice19 ] && nice_cmd=(nice -n 19)
  taskset -c "$cpus" "${nice_cmd[@]}" sh -c "i=0; while [ \$i -lt $hogs ]; do (while :; do :; done) & i=\$((i+1)); done; wait" &
  groups+=("$!")
  sleep 2
fi

for mode in $modes; do
  if game_running; then echo "a game started: stopping" >&2; exit 3; fi
  args=("$mode" --samples "$samples" --seconds "$seconds" --settle "$settle" --label "$label" --json "$out/results.jsonl")
  if [ "$probes" = 1 ] && [ "${EDE_BENCH_HOVER:-}" = window ]; then
    hover="$(env -i "${envs[@]}" WAYLAND_DISPLAY="$sock" "$ctl" windows | python3 -c 'import json,sys; w=json.loads(sys.stdin.readline()); x=w["x"]+w["width"]//2; y=w["y"]+w["height"]//2; print(f"{x-20},{y} {x+20},{y+5}")')"
  else
    hover="${EDE_BENCH_HOVER:-}"
  fi
  if [ "$probes" = 1 ]; then
    [ "$mode" = probe-motion ] && for p in $hover; do args+=(--at "$p"); done
    for k in ${EDE_BENCH_KEYS:-}; do args+=(--key "$k"); done
    if [ -n "${EDE_BENCH_PRE:-}" ]; then
      IFS=';' read -ra pre <<<"$EDE_BENCH_PRE"
      for c in "${pre[@]}"; do env -i "${envs[@]}" WAYLAND_DISPLAY="$sock" "$ctl" $c; done
      sleep 1
    fi
  fi
  taskset -c "$cpus" env -i "${envs[@]}" WAYLAND_DISPLAY="$sock" "$bench" "${args[@]}" || echo "mode $mode failed" >&2
done
sed 's/\x1b\[[0-9;]*m//g' "$log" | grep -E 'frame stats|main loop|hang' | tail -5 || true
