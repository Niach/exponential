#!/bin/sh
# #EXP-2555: input-to-paint in a REAL window, the desktop IDE next to
# Chromium, idle and with every core busy, on a private Xvfb.
#
#   apps/desktop/scripts/perf/lag-window.sh <exp-desktop> <ui test binary> [display] [rounds]
#
# <exp-desktop>: a release `cargo build -p app --release` of this checkout;
# <ui test binary>: `cargo test -p ui --release --lib --no-run`'s, it writes
# the lag bench's account (lag_bench.rs `lag_seed_db`) into an isolated data
# dir the app opens offline (its server is 127.0.0.1:9, refused).
# CHROME=<chrome binary> (default: Playwright's newest chromium).
#
# Each (app, mode) is ONE capped scope (MemoryMax, no swap, CPUQuota = all
# cores) holding the app AND, stressed, a busy loop per core; it ends by
# scope kill. Input goes in through XTEST and the clock stops at the next
# DAMAGE on the root window (x_input_latency.py), the same for both apps.
# Everything lives under $RIG (default ~/.cache/exp-lag-window); the display
# is refused when it is :0/:1/:2 or unset, and a Steam game stops the run.
#
# #EXP-2555 (workstream 3) knobs:
#   LAG_MODES   modes per round (default "idle stressed"); `own` = no outside
#               hogs, the app's OWN background busy instead (EXP_LAG_BG_STRESS
#               = one busy gpui background task per hog, `lag_load.rs`).
#   LAG_APP_B   a second IDE binary measured right after the first in every
#               (round, mode): old vs new back to back, labels `app` / `appb`.
#   LAG_CHROME  0 = skip Chromium.
#   LAG_CPUS    pin the scope (app + hogs) to these CPUs (e.g. 8-15):
#               hogs = 2 per CPU, CPUQuota = 100 % per CPU.
#   LAG_MEM     the scope's MemoryMax (default 12G).
#   LAG_UNIT    `service` = each (app, mode) a transient user SERVICE instead
#               of a scope: started by the user manager, so the app and its
#               hogs run at nice 0 like a person's launched app. A scope
#               keeps the caller's nice: inside the heavy lane that is 19
#               for everything, and a thread's nice +10 or rtkit's -10 then
#               measures 19 against 19 or -10 against 19.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
app=${1:?usage: lag-window.sh <exp-desktop> <ui test binary> [display] [rounds]}
seeder=${2:?usage: lag-window.sh <exp-desktop> <ui test binary> [display] [rounds]}
D=${3:-:153}
rounds=${4:-1}
case "$D" in ""|:0|:1|:2|:0.0|:1.0) echo "lag-window: refusing display '$D'" >&2; exit 2 ;; esac
RIG=${RIG:-${XDG_CACHE_HOME:-$HOME/.cache}/exp-lag-window}
CHROME=${CHROME:-$(ls -d "$HOME"/.cache/ms-playwright/chromium-*/chrome-linux*/chrome 2>/dev/null | sort -V | tail -1)}
cores=$(nproc)
cpus=${LAG_CPUS:-}
pin=
quota_cpus=$cores
hogs_n=$cores
if [ -n "$cpus" ]; then
  pin="taskset -c $cpus"
  quota_cpus=$(python3 -I -c 'import sys; n=0
for p in sys.argv[1].split(","):
    a, _, b = p.partition("-"); n += int(b or a) - int(a) + 1
print(n)' "$cpus")
  hogs_n=$((quota_cpus * 2))
fi
slice=${LAG_SLICE:-expbg.slice}
kind=${LAG_UNIT:-scope}
out="$RIG/results/$(date +%Y%m%d-%H%M%S)"
mkdir -p "$RIG/home" "$RIG/run" "$out"
chmod 700 "$RIG/run"

gaming() { systemctl --user list-units 'app-steam*' --no-legend --plain 2>/dev/null | grep -q .; }
if gaming; then echo "lag-window: a game is running" >&2; exit 3; fi

# The account, offline: accounts.json + a token + the bench's store.
acct="127.0.0.1-9--u1"
data="$RIG/appdata"
if [ ! -f "$data/accounts/$acct/sync-v2.sqlite" ]; then
  mkdir -p "$data/accounts/$acct"
  printf '{"accounts":[{"id":"%s","instanceUrl":"http://127.0.0.1:9","userId":"u1","email":"me@example.test","name":"Me","onboardingCompletedAt":"2026-01-01T00:00:00.000Z"}],"activeAccountId":"%s"}\n' "$acct" "$acct" > "$data/accounts.json"
  printf 'lag-bench-offline' > "$data/accounts/$acct/token"
  chmod 600 "$data/accounts/$acct/token"
  EXP_LAG_SEED_DB="$data/accounts/$acct/sync-v2.sqlite" "$seeder" lag_bench::lag_seed_db --exact --ignored --nocapture --test-threads=1 > "$out/seed.log" 2>&1
fi

xvfb_pid=
cleanup() {
  for u in $(systemctl --user list-units 'exp-lagwin-*' --no-legend --plain 2>/dev/null | awk '{print $1}'); do
    case "$u" in *-$$*) systemctl --user kill --signal=KILL "$u" 2>/dev/null || true ;; esac
  done
  [ -z "$xvfb_pid" ] || kill "$xvfb_pid" 2>/dev/null || true
}
trap cleanup EXIT INT TERM
env -u DISPLAY -u WAYLAND_DISPLAY Xvfb "$D" -screen 0 1600x1000x24 -nocursor -nolisten tcp > "$out/xvfb.log" 2>&1 &
xvfb_pid=$!
sleep 1

start() { # <unit> <stress 0|1> <command...>: the scope (or service), in the background
  unit=$1 stress=$2
  shift 2
  hogs=0
  [ "$stress" = 1 ] && hogs=$hogs_n
  if [ "$kind" = service ]; then
    # Foreground (`--wait --pipe`): this script's systemd-run waits on it
    # for the whole measurement; `stop` kills it by name and waits until
    # it is gone.
    systemd-run --user --quiet --wait --pipe --collect --expand-environment=no --unit="$unit" --slice="$slice" \
      -p MemoryMax="${LAG_MEM:-12G}" -p MemorySwapMax=0 -p CPUQuota="$((quota_cpus * 100))%" \
      $pin sh -c 'n=$1; shift; i=0; while [ "$i" -lt "$n" ]; do sh -c "while :; do :; done" & i=$((i + 1)); done; exec "$@"' hogs "$hogs" "$@" \
      > "$out/$unit.log" 2>&1 < /dev/null &
    return
  fi
  systemd-run --user --scope --quiet --unit="$unit" --slice="$slice" \
    -p MemoryMax="${LAG_MEM:-12G}" -p MemorySwapMax=0 -p CPUQuota="$((quota_cpus * 100))%" \
    $pin sh -c 'n=$1; shift; i=0; while [ "$i" -lt "$n" ]; do sh -c "while :; do :; done" & i=$((i + 1)); done; exec "$@"' hogs "$hogs" "$@" \
    > "$out/$unit.log" 2>&1 &
}

stop() { # <unit>
  systemctl --user kill --signal=KILL "$1.$kind" 2>/dev/null || true
  i=0
  while systemctl --user is-active -q "$1.$kind" 2>/dev/null && [ "$i" -lt 30 ]; do sleep 0.5; i=$((i + 1)); done
  systemctl --user is-active -q "$1.$kind" 2>/dev/null && echo "lag-window: $1.$kind is still there" >&2
  sleep 1
}

window() { # <name pattern>: the first visible window
  i=0
  while [ "$i" -lt 120 ]; do
    w=$(DISPLAY=$D xdotool search --onlyvisible --name "$1" 2>/dev/null | head -1 || true)
    [ -n "$w" ] && { echo "$w"; return 0; }
    sleep 0.5
    i=$((i + 1))
  done
  return 1
}

lat() { python3 -I "$here/x_input_latency.py" --display "$D" "$@" | tee -a "$out/lat.tsv"; }

guard() { if gaming; then echo "lag-window: a game started, stopping" >&2; exit 4; fi; }

# The scenarios, at the IDE's layout (1600x1000, scale 1, the Assistant
# widget open bottom right; hover/click = Board 0 and Board 1 of Team 0,
# click navigates to the board, so it runs last) and the page's (scripts/perf/chrome-page.html).
# A sample ends at the first damage that changed the region's pixels.
measure_app() { # <label>
  side="--region 0 280 270 610"
  lat --label "$1" $side noise 30
  lat --label "$1" $side hover 130 332 130 360 60
  lat --label "$1" $side scroll 130 520 60
  lat --label "$1" --region 1000 830 580 80 type 1300 866 40
  lat --label "$1" $side click 130 332 130 360 30
}
measure_chrome() { # <label>
  side="--region 0 60 260 880"
  lat --label "$1" $side noise 30
  lat --label "$1" $side hover 130 117 130 151 60
  lat --label "$1" $side scroll 130 500 60
  lat --label "$1" --region 1156 886 420 90 type 1350 930 40
  lat --label "$1" $side click 130 117 130 151 30
}

r=1
while [ "$r" -le "$rounds" ]; do
  for mode in ${LAG_MODES:-idle stressed}; do
    stress=0 own=0
    [ "$mode" = stressed ] && stress=1
    [ "$mode" = own ] && own=$hogs_n
    for which in app${LAG_APP_B:+ appb}; do
      bin=$app
      [ "$which" = appb ] && bin=$LAG_APP_B
      guard
      unit="exp-lagwin-$which-$mode-$r-$$"
      start "$unit" "$stress" "$here/lag-window-env.sh" "$RIG" "$D" \
        EXP_DATA_DIR="$data" EXP_WINDOW_SIZE=1600x1000 GPUI_X11_SCALE_FACTOR=1 EXP_SKIP_ONBOARDING=1 EXP_DEV_ASSISTANT_OPEN=1 RUST_LOG=warn \
        EXP_LAG_BG_STRESS="$own" dbus-run-session -- "$bin"
      window "Exponential" > /dev/null || { echo "lag-window: no IDE window" >&2; stop "$unit"; exit 5; }
      sleep "${LAG_WARMUP:-15}"
      [ -z "${LAG_SHOT:-}" ] || DISPLAY=$D import -window root "$out/$which-$mode-$r.png"
      guard
      measure_app "$which-$mode"
      stop "$unit"
    done
    [ "${LAG_CHROME:-1}" = 1 ] || continue

    guard
    unit="exp-lagwin-chrome-$mode-$r-$$"
    start "$unit" "$stress" "$here/lag-window-env.sh" "$RIG" "$D" \
      "$CHROME" --user-data-dir="$RIG/chrome-profile" --no-first-run --no-default-browser-check \
      --window-position=0,0 --window-size=1600,1000 --app="file://$here/chrome-page.html"
    w=$(window "lag page") || { echo "lag-window: no Chrome window" >&2; stop "$unit"; exit 5; }
    sleep 5
    guard
    measure_chrome "chrome-$mode"
    lat --label "chrome-$mode" publish > /dev/null
    sleep 1
    DISPLAY=$D xprop -id "$w" _NET_WM_NAME > "$out/chrome-$mode-$r.event-timing.txt" 2>&1 || true
    stop "$unit"
  done
  r=$((r + 1))
done

python3 -I - "$out" <<'PY'
import os, statistics, sys
out = sys.argv[1]
rows, order = {}, []
for line in open(os.path.join(out, "lat.tsv")):
    if not line.startswith("[x-lat] "):
        continue
    head, *vals = line[len("[x-lat] "):].rstrip("\n").split("\t")
    label, scenario = head.split(" ")
    app, mode = label.rsplit("-", 1)
    if scenario not in order:
        order.append(scenario)
    rows.setdefault((scenario, app, mode), []).append([float(v) for v in vals])
def cell(key):
    runs = rows.get(key)
    if not runs:
        return "–"
    med = [statistics.median(r[i] for r in runs) for i in range(6)]
    return f"{med[0]:.1f} / {med[1]:.1f} / {med[3]:.1f}" + (f" ({med[4]:.0f}/{med[5]:.0f} no paint)" if med[4] else "")
cols = [(a, m) for a in ("app", "appb", "chrome") for m in ("idle", "stressed", "own") if any(k[1:] == (a, m) for k in rows)]
names = {"app": "IDE", "appb": "IDE B", "chrome": "Chrome"}
head = "| scenario | " + " | ".join(f"{names[a]} {m}" for a, m in cols) + " |"
lines = [head, "|---" * (len(cols) + 1) + "|"]
for s in order:
    lines.append(f"| {s} | " + " | ".join(cell((s, a, m)) for a, m in cols) + " |")
text = "\n".join(lines) + "\n\np50 / p95 / max ms, input (XTEST) to the next damage on the screen; `noise` = spontaneous paints with no input (a paint there is a false positive)."
open(os.path.join(out, "table.md"), "w").write(text + "\n")
print(text)
print(f"\nlogs: {out}")
PY
