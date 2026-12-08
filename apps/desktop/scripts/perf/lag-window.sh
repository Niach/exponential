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
slice=${LAG_SLICE:-expbg.slice}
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

start() { # <unit> <stress 0|1> <command...>: the scope, in the background
  unit=$1 stress=$2
  shift 2
  hogs=0
  [ "$stress" = 1 ] && hogs=$cores
  systemd-run --user --scope --quiet --unit="$unit" --slice="$slice" \
    -p MemoryMax=12G -p MemorySwapMax=0 -p CPUQuota="$((cores * 100))%" \
    sh -c 'n=$1; shift; i=0; while [ "$i" -lt "$n" ]; do sh -c "while :; do :; done" & i=$((i + 1)); done; exec "$@"' hogs "$hogs" "$@" \
    > "$out/$unit.log" 2>&1 &
}

stop() { # <unit>
  systemctl --user kill --signal=KILL "$1.scope" 2>/dev/null || true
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
  for mode in idle stressed; do
    stress=0
    [ "$mode" = stressed ] && stress=1
    guard
    unit="exp-lagwin-app-$mode-$r-$$"
    start "$unit" "$stress" "$here/lag-window-env.sh" "$RIG" "$D" \
      EXP_DATA_DIR="$data" EXP_WINDOW_SIZE=1600x1000 GPUI_X11_SCALE_FACTOR=1 EXP_SKIP_ONBOARDING=1 EXP_DEV_ASSISTANT_OPEN=1 RUST_LOG=warn \
      dbus-run-session -- "$app"
    window "Exponential" > /dev/null || { echo "lag-window: no IDE window" >&2; stop "$unit"; exit 5; }
    sleep "${LAG_WARMUP:-15}"
    [ -z "${LAG_SHOT:-}" ] || DISPLAY=$D import -window root "$out/app-$mode-$r.png"
    guard
    measure_app "app-$mode"
    stop "$unit"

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
head = "| scenario | IDE idle | IDE stressed | Chrome idle | Chrome stressed |"
lines = [head, "|---|---|---|---|---|"]
for s in order:
    lines.append(f"| {s} | " + " | ".join(cell((s, a, m)) for a in ("app", "chrome") for m in ("idle", "stressed")) + " |")
text = "\n".join(lines) + "\n\np50 / p95 / max ms, input (XTEST) to the next damage on the screen; `noise` = spontaneous paints with no input (a paint there is a false positive)."
open(os.path.join(out, "table.md"), "w").write(text + "\n")
print(text)
print(f"\nlogs: {out}")
PY
