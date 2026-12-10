#!/usr/bin/env bash
# #EXP-2555: input-to-paint of the release IDE in a REAL window on a REAL
# GPU: a Wayland client of a PRIVATE headless eDE compositor that draws its
# output with GLES on the Intel iGPU (EDE_HEADLESS_GLES), the IDE on Vulkan
# on the same GPU, Chromium (--ozone-platform=wayland, GPU on) as the
# comparison. One invocation = one arm (one app, idle or stressed).
#
#   apps/desktop/scripts/perf/lag-gpu.sh --app ide|chrome --out DIR
#     [--bin EXP_DESKTOP] [--mode idle|stressed] [--label L] [--seed DIR]
#     [--cpus 8-15] [--samples-scale 1]
#   apps/desktop/scripts/perf/lag-gpu.sh --table DIR   # medians per label
#
# - Input goes in through the compositor's person path (ede-protocol
#   `Input { bindings: true }`, apps/ede/crates/ede-bench `probe-*` modes);
#   the clock stops at the first PRESENTED output frame whose pixels in the
#   scenario's region changed (`--region`: a spinner, caret or cursor
#   elsewhere never ends a sample). `net` takes the detecting capture's cost
#   off (a lower bound), `to_paint` keeps it (an upper bound).
# - --seed DIR = a data dir with the lag bench's account (lag_bench.rs
#   `lag_seed_db`: accounts.json + accounts/<id>/{token,sync-v2.sqlite}, see
#   lag-window.sh); every arm opens a fresh copy, offline (127.0.0.1:9).
# - The arm is ONE systemd unit (app.slice, MemoryMax 6G, no swap, CPUQuota
#   100 % per CPU of --cpus, everything pinned to --cpus): the compositor, the
#   app and, stressed, one busy loop per CPU at the same weight. It ends
#   with the unit. Never beside a game; never a person's display (its own
#   XDG_RUNTIME_DIR, HOME and session bus; no DISPLAY).
# - Stressed arms run the compositor's threads at nice -10 (rtkit), as a
#   shipped eDE asks for itself since #4232; the installed compositor may
#   predate that, and at nice 0 beside the busy loops it was starved
#   (`LAG_COMP_NICE=0` keeps nice 0; `1` also applies it idle).
# Binaries: EDE_BENCH_COMPOSITOR (required: a compositor built from the
# same commit as the IDE under test, `cargo build --release -p
# ede-compositor --features ede-compositor/udev` in apps/ede; the installed
# /usr/bin one only with LAG_INSTALLED_COMPOSITOR=1: on mint it is 0.2.46,
# older than #4199/#4232/#54, and its numbers are not today's eDE),
# EDE_BENCH_BIN (ede-latency-bench), CHROME (default Playwright's newest
# chromium). Each arm records the compositor it ran (<tag>.compositor.txt).
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"

if [ "${1:-}" = --table ]; then
  exec python3 -I - "${2:?--table DIR}" <<'PY'
import json, os, statistics, sys
rows, order, cols = {}, [], []
for line in open(os.path.join(sys.argv[1], "results.jsonl")):
    r = json.loads(line)
    arm = r["label"].rsplit("/", 1)[0]  # <arm>/r<N>
    scen = r["mode"].removeprefix("probe-")
    if scen not in order: order.append(scen)
    if arm not in cols: cols.append(arm)
    rows.setdefault((scen, arm), []).append(r)
def cell(k):
    runs = rows.get(k)
    if not runs: return "–"
    m = lambda f, q: statistics.median(x[f][q] for x in runs if x[f]["n"])
    lost = statistics.median(x["extra"]["lost"] for x in runs)
    return f"{m('net_paint_ms','p50'):.1f} / {m('net_paint_ms','p95'):.1f}" + (f" ({lost:.0f} lost)" if lost else "")
print("| scenario | " + " | ".join(cols) + " |")
print("|---|" + "---|" * len(cols))
for s in order:
    print(f"| {s} | " + " | ".join(cell((s, c)) for c in cols) + " |")
print(f"\nnet p50 / p95 ms (input → first presented frame changing the region), median of {max(len(v) for v in rows.values())} rounds")
PY
fi

app=""; bin=""; mode=idle; out=""; label=""; seed=""; cpus=8-15; scale=1
while [ $# -gt 0 ]; do
  case "$1" in
    --app) app="$2"; shift 2 ;;
    --bin) bin="$2"; shift 2 ;;
    --mode) mode="$2"; shift 2 ;;
    --out) out="$2"; shift 2 ;;
    --label) label="$2"; shift 2 ;;
    --seed) seed="$2"; shift 2 ;;
    --cpus) cpus="$2"; shift 2 ;;
    --samples-scale) scale="$2"; shift 2 ;;
    -h|--help) sed -n '2,/^set -euo/{/^set -euo/!p}' "$0"; exit 0 ;;
    *) echo "lag-gpu: unknown argument $1" >&2; exit 2 ;;
  esac
done
case "$app" in ide) [ -x "$bin" ] && [ -d "$seed" ] || { echo "lag-gpu: --app ide needs --bin and --seed" >&2; exit 2; } ;; chrome) ;; *) echo "lag-gpu: --app ide|chrome" >&2; exit 2 ;; esac
case "$mode" in idle|stressed) ;; *) echo "lag-gpu: --mode idle|stressed" >&2; exit 2 ;; esac
[ -n "$out" ] || { echo "lag-gpu: --out DIR" >&2; exit 2; }
mkdir -p "$out"; out="$(cd "$out" && pwd)"
[ -n "$label" ] || label="$app/$mode"
comp="${EDE_BENCH_COMPOSITOR:?EDE_BENCH_COMPOSITOR = an exponential-compositor built from the commit under test (cd apps/ede && cargo build --release -p ede-compositor --features ede-compositor/udev); the installed one needs LAG_INSTALLED_COMPOSITOR=1}"
# #EXP-2555: the installed compositor is whatever eDE release mint has (0.2.46
# on 2026-12-10, before #4199/#4232/#54), not the code under test.
if [ "$(readlink -f "$comp")" = /usr/bin/exponential-compositor ]; then
  [ "${LAG_INSTALLED_COMPOSITOR:-}" = 1 ] || { echo "lag-gpu: refusing the installed /usr/bin/exponential-compositor (an old release, not the code under test); build one from the same commit, or set LAG_INSTALLED_COMPOSITOR=1" >&2; exit 2; }
  echo "lag-gpu: WARNING: the INSTALLED compositor ($(dpkg-query -W -f='${Version}' exponential-desktop 2>/dev/null || echo '?')), not one built from the commit under test" >&2
fi
ctl="${EDE_BENCH_CTL:-/usr/bin/exponential-ctl}"
bench="${EDE_BENCH_BIN:?EDE_BENCH_BIN = ede-latency-bench (cd apps/ede && cargo build --release -p ede-bench)}"
CHROME="${CHROME:-$(ls -d "$HOME"/.cache/ms-playwright/chromium-*/chrome-linux*/chrome 2>/dev/null | sort -V | tail -1)}"
ncpu=$(taskset -c "$cpus" nproc)

game_running() {
  systemctl --user list-units 'app-steam*' --no-legend --plain 2>/dev/null | grep -q . && return 0
  pgrep -x 'reaper|wineserver|wine|wine64' >/dev/null || pgrep -f '[S]teamLaunch|[A]ppId=[0-9]|/[P]roton[^/]*/proton' >/dev/null
}
if game_running; then echo "lag-gpu: a game is running" >&2; exit 3; fi

# Outside the unit: start it and wait (the whole arm lives and dies in it).
if [ -z "${LAG_GPU_UNIT:-}" ]; then
  unit="exp-d4ef-lag-gpu-$(date +%s)-$$"
  args=(--app "$app" --mode "$mode" --out "$out" --label "$label" --cpus "$cpus" --samples-scale "$scale")
  [ -n "$bin" ] && args+=(--bin "$bin")
  [ -n "$seed" ] && args+=(--seed "$seed")
  set +e
  systemd-run --user --wait --pipe --collect --quiet --unit="$unit" --slice=app.slice \
    -p MemoryMax=6G -p MemorySwapMax=0 -p CPUQuota="$((ncpu * 100))%" \
    --setenv=LAG_GPU_UNIT="$unit" --setenv=EDE_BENCH_BIN="$bench" --setenv=EDE_BENCH_COMPOSITOR="$comp" \
    --setenv=EDE_BENCH_CTL="$ctl" --setenv=LAG_INSTALLED_COMPOSITOR="${LAG_INSTALLED_COMPOSITOR:-}" --setenv=LAG_COMP_NICE="${LAG_COMP_NICE:-}" --setenv=CHROME="$CHROME" --setenv=HOME="$HOME" \
    taskset -c "$cpus" "$here/$(basename "$0")" "${args[@]}"
  rc=$?
  set -e
  systemctl --user is-active --quiet "$unit" 2>/dev/null && { echo "lag-gpu: $unit still there, killing it" >&2; systemctl --user kill --signal=KILL "$unit" || true; }
  exit $rc
fi

RIG="${XDG_CACHE_HOME:-$HOME/.cache}/exp-lag-gpu"
tag="$(date +%s)-$$"
scratch="$RIG/$tag"
run="$scratch/run"
mkdir -p "$run" "$scratch/home"; chmod 700 "$run"
log="/dev/shm/exp-lag-gpu-$tag.log"  # tmpfs: a log write never blocks on the disk
set -m
groups=()
cleanup() {
  for g in "${groups[@]}"; do kill -KILL -- "-$g" 2>/dev/null || true; done
  for g in "${groups[@]}"; do while kill -0 -- "-$g" 2>/dev/null; do sleep 0.1; done; done
  for m in "$run/doc" "$run/gvfs"; do findmnt "$m" >/dev/null 2>&1 && fusermount3 -u "$m" || true; done
  [ -f "$log" ] && mv "$log" "$out/$tag.log"
  rm -rf "$scratch"
}
trap cleanup EXIT

envs=(PATH=/usr/local/bin:/usr/bin:/bin HOME="$scratch/home" XDG_RUNTIME_DIR="$run" XDG_CONFIG_HOME="$scratch/home/.config"
  XDG_DATA_HOME="$scratch/home/.local/share" XDG_CACHE_HOME="$scratch/home/.cache" RUST_LOG=warn,ede_compositor=info EXP_FRAME_STATS=1
  EDE_HEADLESS_GLES=/dev/dri/renderD128 VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/intel_icd.json
  __EGL_VENDOR_LIBRARY_FILENAMES=/usr/share/glvnd/egl_vendor.d/50_mesa.json CUDA_VISIBLE_DEVICES=)
if [ "$app" = ide ]; then
  cp -r "$seed" "$scratch/data"
  cmd="EXP_DATA_DIR='$scratch/data' EXP_WINDOW_SIZE=1600x1000 EXP_SKIP_ONBOARDING=1 EXP_DEV_ASSISTANT_OPEN=1 exec '$bin'"
else
  cmd="exec '$CHROME' --ozone-platform=wayland --user-data-dir='$scratch/chrome' --no-first-run --no-default-browser-check --password-store=basic --test-type --window-size=1600,1000 --app=file://$here/chrome-page.html"
fi
cat > "$scratch/bus.conf" <<BUS
<busconfig><type>session</type><listen>unix:dir=$scratch</listen><auth>EXTERNAL</auth>
<policy context="default"><allow send_destination="*" eavesdrop="true"/><allow eavesdrop="true"/><allow own="*"/></policy></busconfig>
BUS
env -i "${envs[@]}" dbus-run-session --config-file="$scratch/bus.conf" -- "$comp" --headless 1920x1200 --no-xwayland -- sh -c "$cmd" > "$log" 2>&1 &
groups+=("$!")

sock=""
for _ in $(seq 1 100); do
  sock="$(cd "$run" && ls -1 wayland-[0-9]* 2>/dev/null | grep -v '\.lock$' | head -1 || true)"
  [ -n "$sock" ] && break
  sleep 0.2
done
[ -n "$sock" ] && [ "$sock" != wayland-0 ] && [ -S "$run/$sock" ] || { echo "lag-gpu: no private compositor socket" >&2; tail -20 "$log" >&2; exit 1; }
c() { env -i "${envs[@]}" WAYLAND_DISPLAY="$sock" "$@"; }
for _ in $(seq 1 120); do c "$ctl" windows 2>/dev/null | grep -q . && break; sleep 0.5; done
c "$ctl" windows > "$out/$tag.windows.json" 2>&1 || true
echo "$label $(readlink -f "$comp") $(sha256sum < "$comp" | cut -c1-16)" > "$out/$tag.compositor.txt"
# #EXP-2555: the compositor's threads at nice -10 through rtkit (stressed
# arms by default), recorded in <tag>.compositor-nice.txt.
if [ "${LAG_COMP_NICE:-$([ "$mode" = stressed ] && echo 1 || echo 0)}" = 1 ]; then
  for p in $(ps -eo pid=,pgid=,comm= | awk -v g="${groups[0]}" '$2 == g && $3 ~ /^exponential-com/ {print $1}'); do
    for t in /proc/"$p"/task/*; do
      busctl --system call org.freedesktop.RealtimeKit1 /org/freedesktop/RealtimeKit1 org.freedesktop.RealtimeKit1 \
        MakeThreadHighPriorityWithPID tti -- "$p" "${t##*/}" -10 >/dev/null 2>&1 || echo "lag-gpu: rtkit refused thread ${t##*/}" >&2
    done
    echo "compositor $p nice: $(awk '{print $19}' /proc/"$p"/stat)" >> "$out/$tag.compositor-nice.txt"
  done
fi
sleep "$([ "$app" = ide ] && echo "${LAG_WARMUP:-15}" || echo 5)"
# Which GPU each process holds (a render node fd = drawing on it).
for p in $(pgrep -g "${groups[0]}" 2>/dev/null); do
  n=$(ls -l /proc/"$p"/fd 2>/dev/null | grep -o 'renderD[0-9]*' | sort -u | tr '\n' ' ')
  [ -n "$n" ] && echo "$(tr '\0' ' ' < /proc/"$p"/cmdline | cut -c1-120) :: $n"
done > "$out/$tag.gpu.txt" || true
c "$ctl" capture --png "$out/$tag.png" > /dev/null 2>&1 || true

if [ "$mode" = stressed ]; then
  sh -c "i=0; while [ \$i -lt $ncpu ]; do (while :; do :; done) & i=\$((i+1)); done; wait" &
  groups+=("$!")
  sleep 2
fi

# The scenarios at each app's 1600x1000 layout (lag-window.sh's points),
# relative to the window's content (the compositor places it, its title bar
# above): the IDE's rail rows + the Assistant composer; chrome-page.html's
# sidebar + textarea. Hover and click alternate two rows; type = a, backspace.
read -r wx wy < <(python3 -c 'import json,sys; w=json.loads(sys.stdin.readline()); print(w["x"], w["y"])' < "$out/$tag.windows.json")
if [ "$app" = ide ]; then
  # Type = the Home composer: the Assistant widget stays closed on Wayland.
  side=0,280,270,610 h1=130,332 h2=130,360 wheel=130,520 comp_region=617,545,640,80 comp_at=935,571
else
  # Chrome for Testing's 57 px "only for automated testing" bar tops the page.
  side=0,57,260,943 h1=130,74 h2=130,108 wheel=130,500 comp_region=1156,886,420,90 comp_at=1350,930
fi
at() { echo "$(( ${1%,*} + wx )),$(( ${1#*,} + wy ))"; }
rect() { IFS=, read -r x y w h <<<"$1"; echo "$((x + wx)),$((y + wy)),$w,$h"; }
side=$(rect "$side") comp_region=$(rect "$comp_region") h1=$(at "$h1") h2=$(at "$h2") wheel=$(at "$wheel") comp_at=$(at "$comp_at")
n() { echo $(( $1 * scale )); }
probe() { # <mode> <samples> <args...>
  game_running && { echo "lag-gpu: a game started, stopping" >&2; exit 4; }
  c "$bench" "$1" --samples "$(n "$2")" --settle 150 --label "$label" --json "$out/results.jsonl" "${@:3}" || echo "lag-gpu: $1 failed" >&2
}
probe probe-motion 60 --region "$side" --at "$h1" --at "$h2"
probe probe-scroll 60 --region "$side" --at "$wheel"
probe probe-key 40 --region "$comp_region" --at "$comp_at" --key 30 --key 14
probe probe-click 30 --region "$side" --at "$h1" --at "$h2"
sed 's/\x1b\[[0-9;]*m//g' "$log" | grep -E 'frame stats|main loop|hang' | tail -3 || true
