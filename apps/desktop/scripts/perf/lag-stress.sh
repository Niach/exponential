#!/bin/sh
# #EXP-2555: the headless lag bench (crates/ui/src/lag_bench.rs), idle and
# with every core busy, rounds interleaved (mint's numbers swing between
# runs: compare inside one invocation), as one table of medians.
#
#   cargo test -p ui --release --lib --no-run      # (in the heavy lane, --own-target)
#   apps/desktop/scripts/perf/lag-stress.sh <ui test binary> [rounds] [out dir]
#   LAG_MODES=idle lag-stress.sh …   # one mode only (stressed arms wait for
#                                    # a free machine; default: idle stressed)
#
# Every run is ONE capped scope (MemoryMax, no swap, CPUQuota = all cores)
# holding the bench AND its load (EXP_LAG_STRESS=all: a busy thread per
# core in the bench's own process), killed by scope. A Steam game starting
# kills the running scope and stops the script.
set -eu
bin=${1:?usage: lag-stress.sh <ui test binary> [rounds] [out dir]}
rounds=${2:-3}
out=${3:-${XDG_CACHE_HOME:-$HOME/.cache}/exp-lag-stress/$(date +%Y%m%d-%H%M%S)}
mkdir -p "$out"
cores=$(nproc)
slice=${LAG_SLICE:-expbg.slice}

gaming() { systemctl --user list-units 'app-steam*' --no-legend --plain 2>/dev/null | grep -q .; }
if gaming; then echo "lag-stress: a game is running, not stressing the machine" >&2; exit 3; fi

run() { # <mode> <round>
  unit="exp-lag-$1-$2-$$"
  stress=0; [ "$1" = stressed ] && stress=all
  (
    while sleep 2; do
      systemctl --user is-active -q "$unit.scope" 2>/dev/null || { [ -f "$out/.started-$unit" ] && exit 0; continue; }
      touch "$out/.started-$unit"
      if gaming; then echo "lag-stress: a game started, killing $unit" >&2; systemctl --user kill --signal=KILL "$unit.scope"; touch "$out/.gaming"; exit 0; fi
    done
  ) &
  watch=$!
  systemd-run --user --scope --quiet --unit="$unit" --slice="$slice" \
    -p MemoryMax=12G -p MemorySwapMax=0 -p CPUQuota="$((cores * 100))%" \
    env EXP_LAG_STRESS=$stress EXP_SKIP_ONBOARDING=1 "$bin" lag_bench::lag_bench --exact --ignored --nocapture --test-threads=1 \
    > "$out/$1-$2.log" 2>&1 || echo "lag-stress: $1 round $2 failed (see $out/$1-$2.log)" >&2
  kill "$watch" 2>/dev/null || true
  wait "$watch" 2>/dev/null || true
  rm -f "$out/.started-$unit"
  [ ! -f "$out/.gaming" ] || exit 4
}

r=1
while [ "$r" -le "$rounds" ]; do
  for mode in ${LAG_MODES:-idle stressed}; do
    run "$mode" "$r"
  done
  r=$((r + 1))
done

python3 -I - "$out" <<'PY'
import glob, os, statistics, sys
out = sys.argv[1]
rows = {}
order = []
for path in sorted(glob.glob(os.path.join(out, "*.log"))):
    mode = os.path.basename(path).split("-")[0]
    for line in open(path, errors="replace"):
        # #EXP-2569: frames the app drew per input (one value per run).
        if line.startswith("[lag-frames] "):
            name, val = line[len("[lag-frames] "):].rstrip("\n").split("\t")
            name = f"frames per input: {name}"
            if name not in order:
                order.append(name)
            rows.setdefault((name, mode), []).append([float(val)] * 4)
            continue
        if not line.startswith("[lag-summary] "):
            continue
        name, *vals = line[len("[lag-summary] "):].rstrip("\n").split("\t")
        if name not in order:
            order.append(name)
        rows.setdefault((name, mode), []).append([float(v) for v in vals])
def cell(name, mode):
    runs = rows.get((name, mode))
    if not runs:
        return "–"
    if name.startswith("frames per input"):
        return f"{statistics.median(r[0] for r in runs):.2f}"
    return " / ".join(f"{statistics.median(r[i] for r in runs):.1f}" for i in range(4))
table = ["| scenario | idle p50 / p95 / p99 / max (ms) | stressed p50 / p95 / p99 / max (ms) |", "|---|---|---|"]
table += [f"| {n} | {cell(n, 'idle')} | {cell(n, 'stressed')} |" for n in order]
text = "\n".join(table)
open(os.path.join(out, "table.md"), "w").write(text + "\n")
print(text)
print(f"\n(medians of {max((len(v) for v in rows.values()), default=0)} rounds; logs in {out})")
PY
