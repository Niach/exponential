# Lag under load: the IDE vs Chrome (#EXP-2561, epic #EXP-2555)

Three rigs measure input-to-paint (scroll, type, hover, click) on the desktop IDE, idle and with every core busy, on the bench's account size (~820 roots, ~4,100 sessions, ~410 PRs, 1,600 CI runs with 41,600 jobs; `crates/ui/src/lag_bench.rs`).

| rig | what it measures | misses |
|---|---|---|
| `lag-stress.sh` (headless `lag_bench`) | the main thread: input dispatch + the frame it asks for, with per-span self time (where the frame goes) | the GPU raster, present, X/Wayland, the frame clock |
| `lag-window.sh` (real window) | XTEST input → the first X DAMAGE that changed the target's pixels, on a private Xvfb; the release IDE next to Chromium on `chrome-page.html` | a real GPU: both apps render in software here (Mesa lavapipe/llvmpipe for the IDE, Chrome's own software path), so use it as a comparison, not as absolute numbers |
| `lag-gpu.sh` (real window, real GPU) | input through eDE's person path → the first presented output frame whose pixels changed in the target's region; the release IDE as a Wayland client of a private headless eDE that draws with GLES on the iGPU (the IDE on Vulkan, Chromium on GL, same GPU) | eDE's headless frame clock (no vblank); the detecting capture adds up to one readback (≈ 7–9 ms) of jitter |

## Machine rules (mint)

- Build and run only through the heavy lane: `scripts/lanes/lane.sh heavy <owner> [--own-target] -- …`, with one job at a time.
- Use `--own-target`, because the shared target can serve another worktree's `ui`. It builds under `~/.cache/exp-targets/<hash>` (`scripts/lanes/own-target.sh dir`), which the disk keeper sweeps once idle for 4 h.
- Every run is one capped scope: MemoryMax, no swap, and CPUQuota set to all cores. The scope holds the measured app and its load, and the run ends with a scope kill. Never use pkill.
- Both scripts refuse to start while a Steam game runs (`app-steam*` scope), and they kill the running scope if one starts.
- The display is private (`:153` by default). `:0`, `:1` and `:2` are refused. Everything lives under `~/.cache` (`$RIG`).
- mint's numbers swing up to 2× with the host load. Compare inside one invocation, where idle and stressed are interleaved per round, and old against new binaries back to back.

## Commands

```sh
cd apps/desktop
# build (once per change)
BINDGEN_EXTRA_CLANG_ARGS="-I/usr/lib/gcc/x86_64-linux-gnu/13/include" \
  ../../scripts/lanes/lane.sh heavy <owner> --own-target -- sh -c \
  'nice -n 19 cargo test -p ui --release --lib --no-run && nice -n 19 cargo build -p app --release'
T=$(../../scripts/lanes/own-target.sh dir)   # the own target, outside the checkout
BIN=$(ls -t "$T"/release/deps/ui-* | grep -v '\.d$' | head -1)

# 1. headless, idle vs stressed (EXP_LAG_STRESS=all), 3 rounds → table.md
../../scripts/lanes/lane.sh heavy <owner> -- scripts/perf/lag-stress.sh "$BIN" 3

# 2. + 3. real window: the IDE and Chromium, idle vs stressed, 2 rounds → table.md
../../scripts/lanes/lane.sh heavy <owner> -- scripts/perf/lag-window.sh "$T"/release/exp-desktop "$BIN" :153 2
```

You can also run the headless bench alone: `EXP_LAG_STRESS=<threads|all> cargo test -p ui --release --lib lag_bench -- --ignored --nocapture`. It prints `[lag-summary]` lines with p50/p95/p99/max per scenario. `EXP_LAG_BUDGET=1` makes the session-delta p95 budget (16.7 ms) fail the run.

`lag-window.sh` seeds an isolated data dir with `lag_seed_db`, which writes the bench's account into `accounts/<id>/sync-v2.sqlite`. The IDE opens that account offline, because its server `127.0.0.1:9` refuses connections; the app shows "Can't reach the server, showing cached data". The script then starts `Xvfb -nocursor` at 1600x1000 and runs `x_input_latency.py` per scenario. A sample ends at the first damage that changed the scenario's region (the sidebar, or the composer). The `noise` row counts paints with no input, so it should show all timeouts.

## GPU real window: `lag-gpu.sh` (#EXP-2611)

On Xvfb every IDE frame is a ~45 ms software redraw of the whole window, so `lag-window.sh` can't tell one frame from two. `lag-gpu.sh` runs one arm per call: one app, idle or stressed. It needs the bench client `ede-latency-bench` (`apps/ede`, `cargo build --release -p ede-bench`) and an `exponential-compositor` built from the same commit as the IDE under test (`EDE_BENCH_COMPOSITOR`, required).

- **Compositor:** a PRIVATE headless one at 1920x1200 with `EDE_HEADLESS_GLES=/dev/dri/renderD128`, so the Intel iGPU draws it. It has its own `XDG_RUNTIME_DIR`, HOME and session bus, and no `DISPLAY`.
- **Apps:** the IDE runs on Vulkan (`intel_icd.json`), on a fresh copy of a `lag_seed_db` data dir (`--seed`), offline. Chromium runs with `--ozone-platform=wayland` and its GPU process on the same render node. Each arm records the render node per process (`<tag>.gpu.txt`) and a picture (`<tag>.png`).
- **Input:** `ede-latency-bench probe-*` injects through ede-protocol `Input { bindings: true }`, the path a real mouse or keyboard takes. It then polls `Capture { since }`. A sample ends at the first presented frame whose pixels changed inside `--region`, so the IDE's offline spinners don't count; `skipped_frames` counts the frames that didn't change it. `net` is input → that frame minus one capture (a lower bound); `to_paint` keeps the capture (an upper bound).
- **Scenarios:** the same points as `lag-window.sh`, relative to the window. Hover and click alternate Board 0 and Board 1 of Team 0. Wheel ticks ±30 on the rail. Type alternates `a` and backspace in the Home composer, because the Assistant widget doesn't open on Wayland. Each sample waits 150 ms + a random 0..1 refresh first.
- **Isolation:** each arm is ONE `systemd-run --user --wait` unit (app.slice, MemoryMax 6G, no swap, CPUQuota 100 % per CPU) pinned to `--cpus` (default 8-15). Stressed adds one same-weight busy loop per CPU. The unit ends with the arm, and processes are killed by their recorded group only. The script refuses to start while a game runs.

**Compositor = the commit under test (from 2026-12-10, #EXP-2555).** The script refuses the installed `/usr/bin/exponential-compositor` unless `LAG_INSTALLED_COMPOSITOR=1`, and warns loudly when it is allowed; each arm writes the compositor it ran into `<tag>.compositor.txt`. On mint the installed one is eDE 0.2.46, older than #4199 (an idle output renders as soon as damage arrives), #4232 (the compositor's own nice −10) and #54 (wp_presentation). **Every stressed table of this rig before 2026-12-10 ran on 0.2.46**, including the tables below and the IDE ~43 / ~33 / ~64 ms (hover / type / click). On a compositor built from master 483a50fc the IDE's frame is on screen ~3 ms after its commit (fence ~2 ms + render ~1.2 ms, rendered at once); see the #EXP-2555 sub-issue for the tables.

```sh
cd apps/ede && CARGO_TARGET_DIR=~/.cache/exp-<session>/target-ede \
  ../../scripts/lanes/lane.sh heavy <owner> -- cargo build --release -p ede-bench -p ede-compositor --features ede-compositor/udev
export EDE_BENCH_BIN=~/.cache/exp-<session>/target-ede/release/ede-latency-bench
export EDE_BENCH_COMPOSITOR=~/.cache/exp-<session>/target-ede/release/exponential-compositor
P=apps/desktop/scripts/perf/lag-gpu.sh
../../scripts/lanes/lane.sh heavy <owner> -- $P --app ide --bin target/release/exp-desktop --seed <data dir> --mode idle|stressed --out runs --label master/idle/r1
../../scripts/lanes/lane.sh heavy <owner> -- $P --app chrome --mode idle|stressed --out runs --label chrome/idle/r1
$P --table runs   # net p50 / p95 per scenario × arm (labels <arm>/r<N>, medians over rounds)
```

**X11 and idle counts (from 2026-12-12, DESKTOP-2, #EXP-2731).** `--x11` starts the private compositor with Xwayland and runs the IDE as an X11 client of it (still Vulkan on the iGPU, so a real GPU present path, but Mesa on Xwayland, not NVIDIA on Xorg). `--idle-stats SECONDS` holds a no-input window after the warmup and writes the CPU ms/s of every process of the arm plus the IDE's `[frame-stats]` frames/s into `<tag>.idle-stats.json` and `idle-stats.jsonl`.

**Compositor priority (from 2026-12-09, #EXP-2555).** Stressed arms run the private compositor's threads at nice −10 through rtkit (`LAG_COMP_NICE`, default on for `--mode stressed`), which is what a shipped eDE asks for itself since #4232. The installed compositor on mint (0.2.46) predates that, and at nice 0 beside the busy loops it was starved: on master, stressed hover went from 46.2 to 40.2 ms, key from 47.1 to 34.8 and wheel from 12.2 to 5.6 with only the compositor reniced. **Every stressed table before 2026-12-09 ran with the starved compositor, Chrome's included.** With it at −10, Chrome's stressed hover, key and click are ~19 ms.

**Every click row before 2026-12-10 timed a skeleton board (#EXP-2698).** The bench seed (`lag_seed_db`, `seed_shapes_of`) wrote its issues without a `priority`. In the store that column is NULL, and hydrate drops a row whose `priority` is null (`dropping unhydratable row`). So the IDE on this rig had no issues: every board showed the loading skeleton, and a click switched between two skeletons. The seed now writes `priority: none`, and the boards show their rows, as on a real account. A click on a real board costs more: master's idle click went from ~17-24 to ~44 ms. Older click rows (#EXP-2569, #EXP-2617, #EXP-2693) compare skeleton boards only. Hover, key and wheel happen on Home and are unaffected.

### Row chips mount their Selects on press (#EXP-2698), 2026-12-11, mint

The IDE was built from master 8fdb9eeb (with #72), and the compositor from the same commit. Every issue row used to mount two invisible genUI Selects under its Priority and Status chips. A board switch shows new rows, so it built ~48 surfaces (~150 `eui.layout` calls) in the click frame. Now a press arms the Select first. Net p50 / p95 in ms, 8 interleaved rounds in alternating order (480 hover and wheel, 320 key and 240 click samples per arm), master run twice, seed with priorities (real boards):

| scenario | branch stressed | master stressed (×2) | branch idle | master idle (×2) |
|---|---|---|---|---|
| hover | 12.3 / 17.8 | 12.1 / 17.9 · 12.4 / 18.0 | 19.0 / 25.2 * | 12.0 / 24.7 · 11.0 / 24.8 |
| wheel | 4.4 / 15.7 | 4.9 / 15.7 · 4.0 / 15.7 | 8.6 / 15.6 | 8.5 / 18.3 · 8.8 / 18.2 |
| key | 10.1 / 20.2 | 10.4 / 19.9 · 9.7 / 19.7 | 9.7 / 18.6 | 8.0 / 18.2 · 8.3 / 18.0 |
| click | **34.0 / 55.5** | 57.7 / 86.9 · 59.6 / 86.2 | **25.6 / 38.0** | 45.4 / 52.1 · 40.2 / 51.8 |

\* Idle hover is bimodal per arm: each run settles at ~9 or ~20 ms. With 10 more idle rounds (18 in all, 1,080 samples per arm), the branch is 10.0 / 24.8 against master's 9.8 / 24.5 and 10.1 / 24.4. On the same rig before #72 (fcde46e4, 8 rounds, Chrome alongside), click went 75 / 103 → 45 / 61 stressed and 40 / 50 → 25 / 29 idle. Chrome was 16 / 25 and 10 / 25. The gate is `lag_bench::board_switch_mounts_no_row_selects`: at most 32 genUI surface layouts per board switch (master: ~146).

### Whole frames under load removed (#EXP-2693), 2026-12-10, mint

Compositor and IDE built from master 483a50fc; the branch drops the
whole-frames-under-load switch (gpui-pre-wgpu `LoadSwitch`) and lets the early
input frame (#EXP-2619) draw under load too. to_paint p50 / p95 in ms, 8
interleaved rounds in alternating order (480 hover and wheel, 320 key and 240
click samples per arm), master run twice; idle rows from 6 more rounds at 2×
samples.

| scenario | branch stressed | master stressed (×2) | Chrome stressed | branch idle | master idle (×2) |
|---|---|---|---|---|---|
| hover | 22.4 / 28.1 | 22.3–22.6 / 29.9–33.2 | 21.4 / 30.8 | 14.6 / 16.1 | 14.6–14.7 / 16.1–25.8 |
| wheel | 13.8 / 25.2 | 18.3–18.5 / 33.2–34.1 | 46.4 / 60.1 | 14.9 / 25.2 | 15.0 / 25.4–25.5 |
| type | 16.4 / 31.3 | 16.4–16.7 / 33.8–34.2 | 18.5 / 31.8 | 11.4 / 16.6 | 11.5 / 16.6–21.8 |
| click | 33.3 / 53.8 | 41.0–42.0 / 52.7–54.6 | 24.8 / 34.8 | 22.9 / 32.6 | 21.8–26.1 / 32.4–32.6 |

Traced, a stressed click landed while the previous animation frame's whole
redraw (~13 ms of iGPU) was still in flight in about half the samples, and the
IDE could not start the click's frame before that frame's callback. Commit →
on screen is ~3 ms for the IDE on this compositor (fence ~2 ms, render ~1.2 ms);
the click's remaining gap to Chrome is its own ~16 ms of CPU.

**Clicks are timed from the release (from 2026-12-11, #EDE-290).** The bench used to send the press and the release back to back and start the clock at the press. Under load it was preempted between the two calls, so the release reached the compositor 1-11 ms after the press. By then the IDE had started a frame for the press alone. That frame changes nothing in the rail, and the IDE committed it before it read the release (`WAYLAND_DEBUG` on the IDE: `button(…, 1)`, `wl_surface.commit` at ~16 ms, then `button(…, 0)`). The compositor showed it correctly: the IDE's implicit fence was on the buffer at every commit and the commit waited for it, and the IDE uses drm-syncobj when the rig offers it. So the dumped region of that frame matched the baseline, and the click landed with the IDE's next frame. Not a compositor bug: every click row before this date carries that frame in 17-43 % of stressed samples (`skipped_frames`), mostly in p95. Now `probe-click` presses, waits `--hold` ms (default 80, a person's click), and times the release; `--hold 0` is the old way. Master IDE 8e7d4e9f (#79), compositor from the same commit, 2 interleaved rounds per arm of 30 clicks each, net p50 / p95 in ms:

| click | stressed | idle |
|---|---|---|
| timed from the release (`--hold 80`) | 35.0 / 42.9 · 36.1 / 42.3 (1 + 0 skipped) | 24.9 / 25.7 · 24.0 / 29.5 (0 + 1 skipped) |
| press + release, timed from the press (`--hold 0`) | 36.0 / 63.0 · 38.6 / 63.5 (13 + 6 skipped) | 24.3 / 30.4 · 34.4 / 48.8 (0 + 1 skipped) |

### Master vs #4221 (#EXP-2569), 2026-12-08, mint

Net p50 / p95 in ms, medians of 3 interleaved rounds per mode, all on the Intel iGPU, pinned to CPUs 8-15 (stressed: 8 same-weight busy loops there). Chrome stressed has 2 rounds, because the game guard stopped one arm.

| scenario | master idle | #4221 idle | Chrome idle | master stressed | #4221 stressed | Chrome stressed |
|---|---|---|---|---|---|---|
| hover (Board 0 ↔ 1) | 43.0 / 50.1 | 42.6 / 46.8 | 19.4 / 22.0 | 49.7 / 67.5 | 47.3 / 70.8 | 29.3 / 37.0 |
| wheel tick (rail) | 43.4 / 50.4 | **8.4 / 23.6** | 39.6 / 56.1 | 41.2 / 59.4 | **6.6 / 20.0** | 41.9 / 72.7 |
| type (Home composer) | 34.7 / 48.6 | 32.8 / 58.0 | 4.2 / 20.5 | 47.1 / 60.7 | 48.0 / 60.6 | 28.2 / 34.5 |
| click (row → board) | 45.9 / 59.1 | 43.8 / 61.0 | 18.3 / 24.1 | 58.2 / 87.9 | 59.1 / 81.1 | 27.0 / 37.5 |

No sample was lost. On master, hover, wheel and click each skip exactly one presented frame per sample: the IDE's first frame after the input leaves the region unchanged, and the change lands one frame later, at about 2.5 refreshes. #4221 removes that frame for the wheel only (`skipped_frames` drops from ≈ 60 to 1–4 per 60). Chrome's wheel is slow here because of its smooth-scroll animation on Wayland; on Xvfb it takes 14 ms.


## Baseline (2026-12-07, mint, 32 cores, host load ~17–23 from other sessions)

### Headless `lag_bench` (ms, p50 / p95 / p99 / max, medians of 3 rounds)

| scenario | idle | stressed (32 busy threads) |
|---|---|---|
| idle tick | 2.6 / 3.4 / 3.6 / 3.8 | 4.3 / 11.9 / 14.3 / 20.4 |
| whole redraw | 9.6 / 11.1 / 11.1 / 11.1 | 19.4 / 31.4 / 31.4 / 31.4 |
| typing (keystroke to frame, 40 ms apart) | 5.2 / 8.1 / 13.6 / 13.6 | 10.0 / 23.7 / 29.0 / 29.0 |
| typing pause (debounced change + frame; spans incl. the keystrokes) | 2.5 / 2.8 / 3.2 / 3.2 | 6.0 / 8.9 / 11.1 / 11.1 |
| session delta (write + frame) | 18.9 / 21.6 / 40.1 / 40.1 | 29.9 / 55.5 / 112.3 / 112.3 |
| sidebar hover | 2.9 / 12.4 / 13.8 / 18.2 | 7.1 / 25.1 / 26.4 / 44.2 |
| between wheel ticks (Home) | 2.8 / 5.6 / 6.3 / 9.6 | 5.4 / 18.3 / 26.4 / 35.3 |
| sidebar scroll (Home, widget open) | 19.4 / 22.4 / 23.8 / 24.7 | 37.0 / 79.5 / 99.3 / 116.1 |
| CI page hover | 1.2 / 6.4 / 8.7 / 12.7 | 1.8 / 10.7 / 29.6 / 77.1 |
| between wheel ticks (CI page) | 1.2 / 2.4 / 2.5 / 2.7 | 2.2 / 7.4 / 9.3 / 11.1 |
| sidebar scroll (CI page) | 14.7 / 17.0 / 17.7 / 25.1 | 25.6 / 38.6 / 70.3 / 93.0 |

### Real window, the IDE vs Chromium (ms, p50 / p95 / max)

Medians of 2 interleaved rounds (2026-12-08, host load ~35 from other sessions):

| scenario | IDE idle | IDE stressed | Chrome idle | Chrome stressed |
|---|---|---|---|---|
| hover (sidebar row ↔ row) | 17.4 / 48.2 / 73.0 | 101.2 / 321.3 / 427.3 (2/60 no paint) | 4.3 / 6.0 / 7.9 | 10.5 / 34.7 / 113.0 |
| wheel tick (sidebar) | 19.6 / 56.0 / 66.1 | 85.4 / 280.3 / 338.8 | 14.0 / 15.7 / 21.2 | 16.8 / 33.3 / 198.2 |
| type (Assistant composer / textarea) | 33.3 / 75.2 / 94.8 | 202.2 / 362.7 / 452.4 | 2.1 / 3.4 / 16.0 | 7.6 / 18.0 / 25.4 |
| click (row → board / select) | 35.9 / 78.7 / 85.2 | 49.8 / 204.7 / 266.7 | 3.8 / 11.3 / 15.5 | 18.1 / 92.1 / 110.2 |
| noise (no input) | 30/30 no paint | 30/30 | 30/30 | 30/30 |

An earlier run (2026-12-07, one round with both modes) agrees: IDE idle hover 16.1, wheel 17.1 and click 60.1 ms p50; stressed 98.5, 97.3 and 150 ms p50. That run stopped in round 2 when a Steam game started, by design.

Without a region, the idle IDE damages the whole window about every 130–150 ms with no input: the offline "Syncing…" / "Retrying…" spinners repaint everything.

Chrome's own Event Timing (`chrome-*.event-timing.txt`, the 2026-12-07 run) gives these p50/p95 values: idle keydown 16/16 and pointerover 16/32; stressed keydown 56/120, pointerover 32/136 and click 32/144. Entries start at 16 ms and have 8 ms granularity.

On this rig, both apps rasterise on the CPU, so under stress the IDE's llvmpipe threads compete with the hogs as well. That penalty is real on a GPU-less machine but larger than on a machine with a real GPU. Still, the ordering holds: Chrome stays at 2–14 ms idle where the IDE needs 17–36 ms, and under stress the IDE's p50 is 3–27× Chrome's. Typing is the worst case: 202 ms against 7.6 ms.

## Where the frame goes (headless spans, idle round)

Wheel tick on the sidebar (Home, Assistant widget open), self time over 60 ticks (255 frames), idle round:

| # | where | file | share |
|---|---|---|---|
| 1 | gpui `frame.prepaint`: the whole element tree is prepainted every frame (≈ 2.1 ms/frame) | `vendor/gpui-pre-*` window draw | ~51 % |
| 2 | `eui.layout`: ≈ 17 layout passes per tick (the rail List's window move is O(rows)) | `crates/eui-gpui/src/view/mod.rs:1228`, `crates/eui-core/src/list.rs` (visible_range) | ~17 % |
| 3 | gpui `frame.paint` (≈ 0.63 ms/frame) | gpui | ~15 % |
| 4 | The Assistant widget renders on EVERY frame although only the rail moved: SteerSessionView, ChatScreenView, the dock composer, `chat.queues`, `composer.plus`/`element` (≈ 1 ms/frame). A cached view (`AnyView::cached`) would skip it | `ui/src/steer_viewer/render.rs:95`, `render_dock.rs:869`, `session_chat.rs:4920`, `chat_tab_composer.rs:769` | ~10 % |
| 5 | gpui `frame.layout` | gpui | ~5 % |

Session delta (one working session's row changes, 18.9 ms p50 idle):
- `rail.derive` costs 3.5 ms each (`ui/src/sidebar.rs:1057`). That covers `rail.gather` at 1.9 ms (`shell_regions.rs:875`), `rail.set_data` at 0.85 ms (`:1147`), `rail.live_roots` (`:362`) and `rail.teams` (`:411`).
- `steer.sync_list` → `steer.conversation_cards` (`steer_viewer/list_sync.rs:558/612`) and `cards.memo` (`steer_viewer/composer.rs:77`) each cost ≈ 0.7 ms × 3 frames per delta. That is the Assistant widget re-deriving per write (#PERF-32).

Also:
- The CI page's first hover pays `ci_page.build` (`ui/src/ci_page.rs:1142`): 35 ms idle, 66 ms stressed.
- An idle offline IDE repaints the whole window about every 150 ms (spinners).
- The headless idle tick costs 2.6 ms per frame, because the whole tree renders.

## Where a keystroke goes (#EXP-2636, 2026-12-09)

`probe-key` types into the Home composer with the widget closed. `lag_bench::home_typing_probe` does the same headless (`--ignored --nocapture`); `widget_typing_probe` types into the widget's composer.

- **Main thread, headless, idle:** 1.5 ms per key (dispatch, model update, shaping, render, layout, prepaint, paint), or 2.9 ms with the bench's forced frame. Self time per key: `frame.prepaint` 0.6 ms, `frame.paint` 0.3 ms, `frame.layout` 0.1 ms, `render(ChatScreenView)` 0.1 ms. Shaping is not a stage of its own.
- **Main thread, real window on the rig:** `EXP_FRAME_STATS=1` shows ≈1.4 ms per frame (p95 2.0 ms) at a steady ≈30 frames/s. The offline "Syncing…"/"Retrying…" spinners keep the frame loop running even with no working sessions.
- **Frames:** each key draws exactly ONE frame, which already holds the change. The draft's 150 ms debounced save draws none. The caret's blink-off draws one 300 ms after the last key, a real animation that never falls inside `probe-key`'s 150–167 ms spacing. Popups open only on `/` or `@`.
- **Views:** a key renders Shell → ScreensPanel → ChatScreenView → the input. The rail, tab band and dock regions are cached and reused. A key typed into the widget's composer also re-renders the Home dock behind it (#EXP-2638).
- **Rig, master, idle, one arm each:** `key` net 52.2 / 59.3 ms with 79 of 80 keys skipping a frame. A seed with no working sessions or running CI gives 32.5 / 60.3 ms with the same 30 frames/s.

On the rig, the key path is ≤2 ms of a 23–52 ms input-to-paint. The rest is the wait for the next frame callback behind the running animation, plus GPU and present: the frame loop (#EXP-2619, #EXP-2629). Typing only beats it once that loop draws an input's frame without waiting. `home_typing_draws_one_frame` (in the gate) locks the key path: one frame per Home keystroke, none in the 250 ms after it, and no cached region re-rendered.

## CI budget (proposal)

Part 1 has started: `lag_bench::one_frame_per_input` (#EXP-2569) runs in the gate's ui tests on a small account and asserts one frame per pointer move, per wheel tick (and none between ticks) and per keystroke. `lag-stress.sh` adds `frames per input` rows (the frames the app asked for, the bench's forced ones aside). A timing gate on hosted runners would flake: the headless numbers swing 2× with host load, and the bench needs a release `ui` test build (≈ 4–6 min). The proposal comes in two parts:

1. **A count gate, in the PR `gate` when `crates/ui` is touched.** It is machine-independent and does not flake. Run `lag_bench` in a cheap mode with fewer CI runs, and assert:
   - frames per input stay at 1 (wheel, hover, keystroke): done, `one_frame_per_input`;
   - a sidebar wheel tick renders the Assistant widget 0 times, which today is 1 per frame and becomes enforceable once item 4 above is fixed;
   - a session delta derives the rail once, as the existing `rail_renders` assert already checks;
   - the CI page builds once.

   Each assert lands with the fix that makes it true.
2. **A timing budget, in `release-suite.yml` on the mint self-hosted runner (`EXP_REQUIRE_GPU=1` class), release build.** `EXP_LAG_BUDGET=1` extends to: idle p95 wheel ≤ 25 ms, typing ≤ 16.7 ms, session delta ≤ 25 ms, hover ≤ 16.7 ms. That is today + ~15 %, so it catches a 1.5× regression. Tighten it with each fix toward the epic's 8 ms. Stressed numbers stay report-only (`lag-stress.sh`), because they depend on the host.

## Thread priorities (#EXP-2609, workstream 3)

Every thread of the IDE used to run at the main thread's nice. That covered 32 gpui `Worker-N`, ~30 `sync-<shape>` threads, the engine/steer tokio runtimes and 16 reqwest threads. So the app's own background work, and a build in the same session scope, competed with the thread that paints. Now:

- **Background threads, nice 10** (`crates/thread-priority` `background()`; macOS QoS utility, Windows below normal):
  - the vendored gpui-pre-linux `Worker-N` threads (gpui-pre-windows: the pool callbacks);
  - the sync shape threads;
  - every engine/steer runtime thread (`eagent::engine::runtime::configure`).

  The `Timer` thread keeps normal priority, because its wake-ups resume foreground tasks.
- **The UI thread, nice -10, via RealtimeKit** (`thread_priority::ui()`, the IDE's and eDE shell's main threads; Windows above normal; macOS is already user-interactive). rtkit sets SCHED_RESET_ON_FORK, so threads the main thread spawns later start at 0. `EXP_UI_PRIORITY=0` turns it off. Checked in the rig (`/proc/<pid>/task/*/stat`): the main thread is at -10, `Worker-N`/`steer-ws`/`sync-*` are at 10, and llvmpipe is at 0.

`lag-window.sh` knobs:
- `LAG_MODES="idle own"`: `own` = the app's own background busy (`EXP_LAG_BG_STRESS`, `ui/src/lag_load.rs`).
- `LAG_APP_B=<binary>`: old and new back to back, per round and mode.
- `LAG_CPUS=8-15`, `LAG_MEM=6G`, `LAG_CHROME=0`.
- `LAG_UNIT=service`: a foreground transient service, so the app and its hogs start at nice 0 like a launched app. A scope keeps the caller's nice, which is 19 inside the heavy lane, so a scope measures 19 against 19.

2026-12-08, mint, app.slice, pinned to CPUs 8-15 with 16 hogs, release builds, software rendering (lavapipe). Medians of 3 rounds, p50 / p95 / max in ms, input to damage:

**The app's own background busy** (16 busy gpui tasks). Old = master, new = workers at nice 10. The Timer thread was still at 10 in this build; the PR keeps it at 0.

| scenario | old idle | new idle | old own-busy | new own-busy |
|---|---|---|---|---|
| hover | 16.7 / 38.5 / 63.8 | 16.2 / 19.9 / 43.8 | 57.5 / 105.2 / 180.6 | **35.7** / 96.7 / 155.4 |
| wheel tick | 16.9 / 61.7 / 66.5 | 16.8 / 61.1 / 67.1 | 76.0 / 213.4 / 276.1 | **51.4** / 146.6 / 153.3 |
| type | 31.7 / 61.9 / 62.9 | 35.2 / 65.9 / 68.7 | 97.5 / 148.2 / 168.4 | **42.8** / 77.8 / 139.7 |
| click | 57.1 / 75.3 / 76.4 | 46.2 / 73.9 / 77.4 | 50.1 / 111.0 / 136.1 | **37.3** / 108.9 / 124.1 |

**16 same-weight hogs in the app's cgroup** (a build in the session scope). Same binary, UI-thread raise off vs on:

| scenario | off idle | on idle | off stressed | on stressed |
|---|---|---|---|---|
| hover | 16.0 / 39.7 / 64.0 | 16.7 / 34.4 / 63.8 | 60.8 / 119.0 / 177.0 | 64.8 / 131.2 / 168.4 |
| wheel tick | 17.1 / 62.1 / 66.0 | 17.6 / 63.4 / 66.3 | 60.1 / 205.6 / 234.4 | 55.6 / **156.3** / 207.9 |
| type | 33.6 / 65.5 / 69.0 | 30.7 / 63.4 / 64.5 | 143.6 / 199.2 / 247.1 | **126.1** / 192.8 / 214.5 |
| click | 40.3 / 75.8 / 78.3 | 55.7 / 73.9 / 77.8 | 41.8 / 87.2 / 185.8 | **32.9** / 112.1 / 145.8 |

Against outside hogs, the raise helps only a little on this rig. The frame is rasterised by 8 llvmpipe threads at nice 0, level with the hogs, and only the main thread is raised. On a real GPU the main thread is most of the frame. eDE's shell is the same gpui app, and there the raise shows clearly (apps/ede/README.md, #EDE-282).

The rounds ran at nice 19 at first (a scope in the lane): 19 against 19 showed nothing, and rtkit's -10 against 19 overstated the gain. Those rounds are discarded; the tables above are the nice-0 rounds.

Host side (root, Danny runs it): `scripts/host/mint-ui-priority.sh` (`--status`, `--revert`).
