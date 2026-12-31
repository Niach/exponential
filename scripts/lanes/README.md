# Lanes

One machine, many agent sessions: the lanes keep them from fighting over the
simulator, the emulator and the CPU. `lock.sh` is the one implementation;
`lane.sh` runs one command inside a lane and always releases what it took.

```sh
scripts/lanes/lane.sh <ios|android|heavy|light> <owner> [--own-target] -- <command...>
```

**Call it in the background** (#EXP-2570): an agent runs every lane call with
`run_in_background` and `timeout 7200000` and ends its turn; the end wakes it.
Never a foreground wait, a `sleep` or an `until` loop around a lane.

- **ios / android:** the simulator and the emulator, one holder each.
- **heavy:** cargo, gradle, xcodebuild, captures, perf runs. One holder by
  default; a machine with the cores and disk for more says so in its config
  `~/.config/exponential/lane-slots` (`heavy=2`; survives a reboot, unlike
  `/tmp`), and `lane.sh` takes any free slot. A
  `${EXP_LANE_LOCK_ROOT:-/tmp}/exp-lane-slots` file overrides it for one boot.
  Mint runs `heavy=1` (a second slot was ruled out, #EXP-1844); the MacBook
  has no file (1).
- **light (#EXP-2570):** short, small jobs: `tsc`/`bun run typecheck`, bun and
  vitest tests, small scripts. 3 slots by default (`light=N` in the same
  file), each job in a scope capped at `LANE_LIGHT_MEMORY_MAX` (4G on Linux;
  it waits while less than `LANE_LIGHT_MIN_AVAILABLE_GB`, 4, is available).
  A command naming a heavy tool (cargo, gradlew, xcodebuild, xcrun, fastlane,
  tuist, emulator, capture.sh, or the scripts `android`, `ios`, `shots`,
  `capture:views`, `*:desktop`…) is refused with exit 2: use `heavy`. On
  mint the heavy lane was 52% busy while agents waited ~190 h a week, 93% of
  the jobs under 5 min (2026-11-16..12-07): those now pass each other on
  the light lane instead of queueing behind a 40-minute cargo build.
- **Poll:** a waiter looks every `LANE_LOCK_POLL_SECONDS` (5; was 30).
- **Locks** record owner, start time, pid, host and session. A waiter on the
  same host takes over a lock whose pid is gone. Release only your own
  (`release_lock <dir> <owner>`); never `rm` a lock.
- **Max hold (heavy and light, #EXP-1844):** `LANE_MAX_HOLD_SECONDS` (default 2700
  = 45 min, `0` = none). At the deadline the holder's `lane.sh` warns on its
  stderr and logs `overrun`; the next waiter then ENDS the holder's lane.sh
  and its whole process tree (TERM, KILL after `LANE_KILL_GRACE_SECONDS`,
  default 20; logged `end`) and takes the slot over (`handover`).
  **Taken by hand (#EXP-2570):** a `take_lock` holder that is no lane.sh is
  held to the same cap (before, it kept the slot: 103 holds past 45 min in
  21 days, one of 25 h). The waiter ends everything running UNDER its
  `LANE_LOCK_PID` (never that process itself, which may be a person's shell;
  logged `end … scope=children`) and revokes the lock (`revoke … why=hand-held`);
  a lock taken without a pid has nothing to end and is revoked past the cap
  (`why=no-pid`). A waiter that itself runs under the holder's pid never
  touches it (`why=waiter-inside`). A holder it cannot end (another host's,
  or a survivor) keeps the slot
  (`handover-refused`): a lane never runs two heavy jobs (#FEED-306: on
  2026-11-24 an overrun cargo build kept running after its handover and held
  mint's `expbg.slice` over its memory.high for four hours). The simulator and
  emulator lanes have no limit.
- **Memory scope (#EXP-2351, #EXP-2510):** on Linux a heavy or android job
  runs in `systemd-run --user --scope -p MemoryMax=$LANE_MEMORY_MAX` (16G), a
  light one at `LANE_LIGHT_MEMORY_MAX` (4G); `0` = none. A caller already in
  a session's run scope (`/proc/self/cgroup` under
  `expbg.slice/run-exp-*.scope`) gets no scope of its own: the job stays in
  the run, under the run's cap, and ends with the session (logged `in-run`).
  A sibling scope was flagged by the device as an escape.
- **A lane job goes with its lane.sh and its session (#FEED-306):** lane.sh
  runs the command in the background and ends its whole tree on any exit (a
  signal, Ctrl-C, the command's own end). When its caller is gone (a stopped
  turn's shell: lane.sh reparented to pid 1) it ends the job and itself
  within `LANE_ORPHAN_POLL_SECONDS` (5; logged `orphaned`), and stops waiting
  for a slot. It lists itself in the session manifest (`lane <pid>`, removed
  at its end), so the daemon ends the tree when the session ends, on macOS
  too.
- **First come, first served (#EXP-2055):** a free or handed-over slot goes
  only to the oldest live waiter in the queue (`exp-lane-waiters`, one file per
  waiting pid; all of a lane's slots share slot 1's queue), whatever its poll
  interval. A dead waiter's entry is pruned; one that stopped polling (no touch
  for 2 polls + 60 s) is skipped. An owner that already holds a slot of the
  lane queues behind everyone else.
- **Who holds what:** `scripts/lanes/lane.sh status` prints each slot's holder
  (owner, session, pid, held for) and the waiters; a waiting run names the
  holder the same way. Every take, wait, release, handover and overrun is
  appended to `~/.local/state/exponential/lanes.log` (`LANE_LOG` overrides it),
  with wait and hold times.

- **Disk:** once it holds a slot, `lane.sh` runs `exponential sweep-target
  --if-low "$CARGO_TARGET_DIR"` before the command: while the target's disk is
  under `cargoSweep.freeDiskGb` (settings.json, default 20) it deletes stale
  build output from the shared target (#EXP-1865, the daemon's rule), else
  nothing.
  It takes the first CLI that knows `sweep-target`: `$LANE_SWEEP_CLI`, each
  `exponential` on `PATH`, then the target's own `release/` or `debug/`
  build (`sweep.sh`, #EXP-1996). With none, the lane says
  `lane.sh: NOT sweeping …` and names the binary that is too old: install a
  current CLI (`curl -fsSL https://exponential.at/install.sh | sh`).

- **A running job's target is never trimmed (#EXP-2995):** a lane job on a
  shared target holds `<target>.lane-guard.lock` for its whole run. Mint's disk
  keeper, the sweep above and the app's own keeper take that lock before they
  delete and leave a held target alone. What mint's keeper left (`<target>.trim-wanted`),
  the next lane job trims before its command, so the size cap holds with jobs
  back to back. A build outside the lanes has only cargo's locks.

- **Full disk (#EXP-2150):** after that sweep (the light lane skips it) a job
  on any lane is refused (exit 75, logged `refused-disk`) with less than `LANE_MIN_FREE_GB`
  free: 30 on Linux and macOS, 0 = never elsewhere. A cold debug target is
  15-20 GB.
- **A private target goes with its session (#EXP-2150):** a `CARGO_TARGET_DIR`
  (or `--own-target`'s, which is also swept: "Own target" below) that does not exist yet, under `~/.cache/exp-*/`, a temp
  dir or a checkout's `apps/*/target`, is listed in the session manifest. Name
  it `~/.cache/exp-<first 8 of the session id>/target`.

## Screen captures: `capture.sh` only (#EXP-2022)

A Linux screen capture goes through `capture.sh`, never a bare `import`,
`xwd`, `scrot`, `grim` or `gnome-screenshot`: on 2026-11-19 an
`import -window root` with the inherited `DISPLAY=:0` photographed the
person's live desktop.

```sh
Xvfb :77 -screen 0 1280x800x24 -nolisten tcp &   # your own display
scripts/lanes/capture.sh :77 /tmp/s/shot.png [1280x800]
scripts/lanes/capture.sh --window "$W" :77 /tmp/s/win.png
```

It refuses (exit 2, writes nothing) an empty display, `:0`, `wayland-*`, a
`host:N`, the caller's inherited `$DISPLAY`/`$WAYLAND_DISPLAY`, and any display
not served by an Xvfb (its `/tmp/.X<N>-lock` pid). It captures with the
inherited variables unset and compares the picture with the expected geometry
(the argument, else the Xvfb's or the window's own); a mismatch deletes it
unviewed (exit 3). Inside `xvfb-run`, pass `"$DISPLAY"` with the variables
unset: `D=$DISPLAY; env -u DISPLAY -u WAYLAND_DISPLAY capture.sh "$D" out.png`.
A headless Wayland compositor uses its own capture (`arcos-ctl
capture`); grim only with an explicit socket that is neither `wayland-0` nor
the inherited one (the check is in the script's header). iOS `simctl` and
Android `adb` captures can't see the desktop and stay as they are.

## Own target for anything that must be YOUR code

Dev machines export one shared `CARGO_TARGET_DIR` so worktrees share a build
cache. That is fine for `cargo check` and plain tests, but NOT for pixel
benches, captures or perf runs:

- Cargo leaves a path crate's directory out of its artifact hash, so two
  worktrees' `ui` crates compile to the same artifact name. A build from your
  worktree can find the other worktree's artifact and count it as fresh,
  because its recorded sources (the other checkout's files) haven't changed.
- The final binaries (`target/<profile>/<bin>`) are overwritten by whichever
  worktree linked last.

So a bench binary may not be your code. A Board detail bench once reported an
impossible 0 px this way. The same goes for tests: on 2026-12-17 two lane
jobs built against other checkouts' `uicore-model` and `ede-protocol`, and
only a failed build showed it; a run that still compiles passes against the
wrong code (#EXP-2883).

**The shared-target guard** (`target-guard.sh`, #EXP-2883): every lane job
but light and `--own-target` that has a `CARGO_TARGET_DIR` takes
`<target>.lane-guard.lock` (flock, for the whole job; a lane job inside a
guarded one runs under its parent's) and reads the marker
`<target>.lane-worktree`. When another worktree's lane job built there last,
there is no marker, or anything wrote a fingerprint since (a build outside
the lanes), it touches this checkout's tracked files first, so cargo rebuilds
the workspace crates from THIS checkout (registry crates stay built; the
first run after another worktree's costs that rebuild). `LANE_TARGET_GUARD=0`
turns it off. `target-guard.test.sh` builds one crate in two worktrees on one
target and fails when the second one gets the first one's build.

**Builds outside the lanes** inherit the same `CARGO_TARGET_DIR` and have no
guard: a session's own `cargo check`/`cargo test` on the shared target can
build against another worktree's crates. A result you report runs in a lane
(guarded), with `--own-target`, or right after
`git ls-files -z | xargs -0 touch -c -h --` in the same command.

Benches, captures and perf runs still use `--own-target`: the final
binaries are overwritten by whichever worktree linked last, and the guard
covers only lane jobs. `--own-target` sets `CARGO_TARGET_DIR` to a target of
this checkout's own for the command alone.

```sh
scripts/lanes/lane.sh heavy my-session --own-target -- cargo test -p ui settings_bench
scripts/lanes/own-target.sh dir     # where this checkout's own target lives
```

**Where it lives:** outside the checkout, under one sweepable root,
`${XDG_CACHE_HOME:-~/.cache}/exp-targets/<first 16 hex of sha256(worktree path)>/`
(`EXP_OWN_TARGET_ROOT` overrides). Until 2026-12-15 it was the checkout's
`apps/desktop/target`: 6-30 GB per worktree that nobody removed, until mint
fell under the 30 GB floor and the floor refused the sessions that would have
cleaned up. Its marker `exp-target` holds `worktree`, `owner`, `session`
(the env's, else an owner that names one; `session_from` says which),
`last_use` and `lane_pid` (the lane.sh using it, `-` after its run).

**It is swept** (`own-target.sh sweep [--dry-run]`): mint's disk keeper runs
it every 15 minutes (step 0b, whatever the free space), and lane.sh runs it
before it waits for a slot and again before its floor check whenever the disk
is under `LANE_MIN_FREE_GB`. A target goes once its session has ENDED (its
worktree is gone, or an env session has neither a manifest nor a running
process) OR it sat idle for `EXP_OWN_TARGET_IDLE_HOURS` (4). The session rows
live on the server, so offline "ended" is only that evidence; idle time plus
the lock rule carry the rest. It never goes while its lane.sh runs, while a
live lane lock holder works in that worktree, or while any process has its cwd
or a file open in it; nothing outside the root is ever removed. A new target is
also listed in the session's manifest, so the daemon removes it at the
session's end.

**Below the floor:** the sweep is cleanup only: it takes no lane slot, asks no
queue and starts no session, so the 30 GB floor (lane.sh, the device queue, the
daemon's session pickup) never refuses it (`own-target.test.sh` pins it).

The first own-target build is a full one. The desktop capture
(`packages/shots`) reads `CARGO_TARGET_DIR` and already refuses a binary that
another checkout linked (EXP-1558).

## No lane job reaches the person's session (`session-env.sh`)

On 2026-12-18, a session's `cargo test` started a development build of the daemon with the inherited display variables, and an "Allow" prompt appeared on Danny's screen. Other sessions' test binaries reached his compositor and were refused. The rule is no test prompts in the person's session, so `lane.sh` now starts EVERY job (every lane) without:

- `DISPLAY`, `XAUTHORITY`, `WAYLAND_DISPLAY`, `WAYLAND_SOCKET`;
- `DBUS_SESSION_BUS_ADDRESS`, `AT_SPI_BUS_ADDRESS`;
- PipeWire/Pulse;
- the desktop-session names;
- eDE's `EDE_*` and Computer Use's `EXP_COMPUTER_*`.
- the person's agents: `SSH_AUTH_SOCK`, `SSH_AGENT_PID`, `GPG_AGENT_INFO`. A confirm-on-use key or pinentry asks on the person's screen, and a job could sign as them. `LANE_KEEP_AGENTS=1` keeps them for a job that really needs them.

On Linux the job also gets a private, empty `XDG_RUNTIME_DIR` (Wayland and D-Bus fall back to sockets in it), which `lane.sh` removes afterwards. The list lives in `session-env.sh`, and `session-env.test.sh` checks that a job in every lane sees none of it.

A job that needs a display starts its own nested or headless compositor or Xvfb and sets the variables itself (`capture.sh`, `packages/shots/src/desktop-xvfb.ts`). This guards against accidents and is no sandbox: a job runs as the same user, so code that wants to can still open `/run/user/$UID/wayland-0` or `…/bus` by absolute path. Outside the lanes nothing strips them: run tests that may open a window or ask for consent in a lane.

## eDE's udev backend without the -dev packages: `ede-udev.sh` (#EDE-327)

Mint has no `libseat-dev`, `libinput-dev`, `libgbm-dev` or `libdrm-dev`, so
`--features ede-compositor/udev`, which CI's `ede` job checks, failed there.
Put the script before the cargo command:

```sh
scripts/lanes/lane.sh heavy my-session -- scripts/lanes/ede-udev.sh \
  cargo check --manifest-path apps/ede/Cargo.toml --workspace --all-targets --locked --features ede-compositor/udev
```

It points pkg-config at the installed runtime libraries, under their own
versions (`~/.cache/exponential-ede-udev/<versions>`, one for all sessions;
never delete it while a build runs). Builds link too. It brings no headers: a
crate that compiles C against one of the four needs the real package. Where
the packages are installed it adds nothing.

## Session manifest: what a session leaves outside its cgroup

When a session ends, the daemon stops its cgroup scope, which takes every
process it started (#EXP-1868). Things a session creates **outside** that scope
survive it unless they are listed: iOS simulators (~30 GB each), Android AVDs,
DerivedData and `/tmp` build dirs, compose projects and their volumes. Whoever
creates one lists it in the session's manifest:

```sh
scripts/lanes/session-manifest.sh add sim "$(xcrun simctl create exp-s339 …)"
scripts/lanes/session-manifest.sh add avd exp_s339_pixel
scripts/lanes/session-manifest.sh add dir /tmp/s339-dd
scripts/lanes/session-manifest.sh add compose cap9122
```

The manifest lives at `~/.local/state/exponential/session-manifests/<session>`.
When the session ends, the daemon deletes exactly what it lists and nothing
else. That covers `simctl delete`, `avdmanager delete avd`, `rm -rf`, and
`docker compose -p … down --volumes`. A `dir` must sit under a temp dir,
Xcode's DerivedData, fastlane's caches, the session's worktree or
`~/.cache/exp-*` (#EXP-2150: refused until then, so every private target there
outlived its session), and never hold a path another session lists. If the daemon
crashed, its sweep reaps the manifest the same way. This works the same on
macOS and Linux.

These already list what they create:
- the Fastfile: a non-`store` lane tag's simulators and caches, and a
  `SNAPSHOT_DERIVED_DATA` override
- `apps/runner/ios` checks: their simulators
- the desktop capture: its temp dirs

Outside a session (your own shell, CI) `add` records nothing.
