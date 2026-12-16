# shots/ — the committed screenshot store (EXP-566)

Every product view, photographed on every platform, committed as optimized webp:
`shots/<view-id>/<platform>.webp` plus a generated `shots/index.json`. The view
inventory lives in `packages/view-catalog/views.json`; exponential.at (apps/site)
embeds it directly and `bun run shots:check` keeps the two in step. **This directory deliberately supersedes EXP-348** ("screenshots stay
out of git") — the writer only rewrites a file when the image visibly changed
(pixel-diff tolerance per view), so a run over an unchanged product leaves
`git status shots/` empty.

## The one command

```bash
bun run shots                       # capture every platform (web, web-mobile, desktop, ios, android)
bun run shots -- --platform web,web-mobile,desktop   # what the automation runs unattended
bun run shots -- --views board,issue-detail          # subset of views
bun run shots -- --since auto        # only the views the diff since the last refresh can have moved
bun run shots -- --since origin/master~5   # …or since any ref
bun run shots -- --skip-seed --skip-relay            # reuse an already-seeded stack
bun run shots -- --force            # rewrite even visually-unchanged files
bun run shots -- --dry-run          # decide + report, touch nothing
bun run shots -- --write-only       # re-encode .shots-raw/ into the store; drive nothing
bun run shots -- --repos-root /Users/Shared/Exponential/repos   # where the desktop lane finds clones
bun run shots -- --prune            # delete store files the catalog no longer claims
bun run shots -- --up               # docker compose --profile steer up -d first
bun run shots -- --jobs 2           # at most two lanes at once (default: unlimited)
bun run shots -- --serial           # one lane at a time (= --jobs 1)
bun run shots:plan                  # print the lane schedule and exit
```

The orchestrator (`packages/shots/src/capture-all.ts`) preflights everything it
needs, seeds the demo team, starts the steer-relay stub, then runs the capture
LANES IN PARALLEL (`lanes.ts`): a lane waits only on a resource it shares
(the screen, one emulator, the device fleet a desktop run joins), each wait
named in `shots:plan`. The iOS store and `sg_*` lanes share one simulator
and DerivedData (one after the other), after ONE `tuist generate`. It imports the native outputs, writes
the store + index, and exits non-zero if any in-scope view failed, after
finishing everything else; the summary ends with one rerun line per platform
for just the failed views.

Native lanes fail FAST (a missing element costs 8–15s, never the old 30–120s;
one retry; `-collect-test-diagnostics never`) and REUSE the demo sign-in: no
simulator erase / app reinstall, a cached session token validated with one
`get-session` and re-minted after a reseed; the typed login runs only as the
fallback.

## Only what the diff touched

`--since <ref>` (or `--since auto`, meaning "the last commit that CAPTURED the
store" — the last `chore(shots): refresh app screenshots`, not merely the last
commit to touch `shots/`, because a feature PR that deletes a retired lane's
webps or lands one new view photographs nothing else, EXP-667) narrows the run to the `<view, platform>` pairs the changed files can
actually have moved, and skips a whole lane whose set comes out empty — a
web-only PR never launches the desktop app. When nothing is in scope the run
prints "Nothing to capture" and exits before preflight, in seconds.

The mapping lives in `packages/shots/src/affected.ts` and is deliberately
FAIL-SAFE: a path narrows to specific views only when the repo proves the
connection, and anything else widens to every view of every platform it could
belong to. Web is precise (route → `routeTree.gen.ts` → transitive import graph
of `apps/web/src`, type-only imports erased); desktop matches `crates/ui/src`
module names against view ids and drive values and widens on anything else; the
native lanes match a Swift/Kotlin file's basename minus its role suffix
(`IssueDetailView` → `issue-detail`) against view ids and shot names, then its
DIRECTORY against a view family (`UI/Settings` → the settings views), and widen
the whole platform for shared code (ExpCore/ExpUI, themes, icons, the fastlane
lanes). A changed `views.json` entry and a view with no stored image yet are always in
scope.

The one carve-out inside that shared-code rule is the native DATA layer —
shape polling, socket reconnect, replay staging, follow-pin policy (EXP-670).
It cannot draw, because every capture photographs a freshly synced client, so
`IGNORED` drops it instead of widening two simulator lanes. Presence
RENDERING (`SessionDevicePresentation`, `DeviceRows`) and the three files that
keep rendered copy beside the socket lifecycle are deliberately excluded from
that carve-out and still widen; the list in `affected.ts` says which and why.

Ask without capturing anything:

```bash
bun run shots:affected -- --since auto --platform web,web-mobile,desktop
bun run shots:affected -- --since HEAD~3 --json
```

It prints the per-lane view lists plus every path that widened a lane and why —
which is also how you find a rule that needs teaching (`IGNORED`, `BROAD`).

## Prerequisites

- Backend stack: `docker compose --profile steer up -d` (postgres, electric,
  garage, caddy, steer-relay). **Caddy is load-bearing** — captures go through
  `https://localhost:3000` (h2), because Electric's long-polls starve Chromium's
  HTTP/1.1 connection limit. An isolated stack (`SHOTS_PROXY_URL`) skips the
  compose checks; the preflight probes its proxy, dev server and relay
  (`SHOTS_RELAY_URL` + `/healthz`, wherever it runs) instead.
- The web app serving on `:5173`. Run it as `cd apps/web && bun run dev:capture`
  (EXP-1558): plain `bun dev` dies under capture load, first on 431 (the lanes'
  cookies + shape headers outgrow node's 16 KB header cap), then on an
  unhandled "Response body disturbed" rejection that takes the whole server
  down mid-run; `dev:capture` raises the cap and makes unhandled rejections
  non-fatal. On machines where dev mode doesn't work, build once (`cd apps/web
  && bun run build`) and run `PORT=5173 bun .output/server/index.mjs` with the
  `.env` vars exported.
- `apps/web/.env` as a REAL file (dotenvx injects nothing through a symlink)
  with at least `DATABASE_URL`, `BETTER_AUTH_*`, `ELECTRIC_URL`,
  `STEER_RELAY_URL=ws://localhost:4002`, `STEER_RELAY_SECRET` matching the
  compose relay (`dev-steer-secret` by default).
- The `sign-in` view is the CLOUD card — Google and Apple above the password
  form — so the instance has to advertise them. Placeholder values are enough
  (nothing signs in through them; the lanes use the password form):

  ```sh
  GOOGLE_CLIENT_ID=placeholder GOOGLE_CLIENT_SECRET=placeholder GOOGLE_LOGIN_ENABLED=true
  APPLE_CLIENT_ID=placeholder  APPLE_CLIENT_SECRET=placeholder  APPLE_LOGIN_ENABLED=true
  ```

  Without them the run DROPS `sign-in` from the web/web-mobile/desktop lanes and
  says so, rather than committing a bare password box under that name.
- The `sign-in` view also needs the BUILT server, not `bun dev` (EXP-812). Auth
  posture is derived from the BUILD (`lib/production-build.ts`), so a dev server
  advertises public signup and the card grows a "Don't have an account? Create
  one" line that moves it ~26px — 2.2% of `sign-in/web` and 6.6% of
  `sign-in/web-mobile`, written every run and reverted every run. The run checks
  `signupEnabled` from `/api/auth-config` and drops the view with the build
  command when it is on; `AUTH_SIGNUP_ENABLED=false` on the server you already
  have satisfies it too. The native `sg_sign-in` shot is unaffected — since
  EXP-642 that name is the cloud CHOOSER, photographed before any instance is
  picked.
- `GITHUB_TOKEN` for the `review-diff` and `run-changes` views. Their diffs
  are fetched live from GitHub, and the anonymous limit is 60 requests an hour
  for the whole machine — once the web lane has spent it the desktop lane
  photographs a 403. Any token with public-repo read makes the lane
  deterministic.
- The steering views' feed (`steering`, `session`, `work-card`, `script-card`,
  `comment-call-card`) is served over P2P since VAPP-43: the stub
  (`screenshots:desktop`) builds and runs `cargo run -p steer --example
  enet_feed_stub`, a real P2P node registered as the demo machine's install,
  so it needs `cargo` and a route to `relay.exponential.at` (VAPP-168).
- The native STYLEGUIDE lanes need the relay stub running too
  (`cd apps/web && bun run screenshots:desktop`, or let `bun run shots` start
  it): `sg_machine-settings` and the `sg_start-coding-*` shots render off the
  demo user's OWN registered device, which the stub announces — the seed does
  not plant it.
- iOS: Xcode + the Snapfile's simulators (iPhone 17 Pro Max, iPad Pro 13-inch)
  and `bundle install` under `apps/ios`. Run lanes with `LC_ALL=en_US.UTF-8`.
- Android: an English-locale phone emulator booted, exactly one device attached.
  The emulator cannot resolve the host's `localhost`, and the relay URL is
  MINTED BY THE SERVER — so since EXP-812 the store suite rewrites the authority
  of that dial URL to `ws://10.0.2.2:4002` on the device side (`SteerTestHooks`,
  fed by the `steerRelayUrl` launch argument, capture-only and debug-only).
  Nothing about the server changes for this lane: it keeps
  `STEER_RELAY_URL=ws://localhost:4002` like every other lane, so all five run in
  one pass. Override with `SCREENGRAB_STEER_RELAY_URL` for a relay elsewhere.
  The run also disables the device's `autofill_service` for the duration and
  restores it afterwards (EXP-665): Android's "Save password to Google Password
  Manager?" dialog is a SYSTEM window that steals focus the moment the lane
  signs in, and Espresso's next interaction then dies somewhere unrelated to the
  cause. It puts SystemUI into demo mode for the duration too, and leaves it
  afterwards: that pins the status bar to 9:41 with a full battery and no
  notification icons, which is what iOS has had from `override_status_bar` all
  along. Without it the device's own clock is inside every android frame, and a
  lane run at a different hour rewrites the whole platform for nothing.
- Android `package` views (the 84 `exponential-ui-*` specimens, from the
  Compose KitchenSink in `packages/exponential-ui-compose/example`) need no
  backend, but two things the app lane does not (EXP-1264):
  - **The mobile FFI.** The example's apk bundles `libexponential_ui_ffi.so`
    from `apps/desktop/crates/exponential-ui-ffi/out/jniLibs/<abi>`
    (gitignored); without it the app dies in `dlopen` on start. The lane runs
    `build-android.sh` itself with `ABIS=<the device's ABI>` (`arm64-v8a` on an
    Apple-silicon emulator) and `SKIP_BINDINGS=1` (the committed Kotlin binding
    stays), into `$CARGO_TARGET_DIR`, then checks the `.so` landed and that
    the built apk carries `lib/<abi>/libexponential_ui_ffi.so`. Needs `cargo`,
    `cargo-ndk` (auto-installed) and an NDK under the SDK (or
    `ANDROID_NDK_HOME`).
  - **The SDK.** The example project has no `local.properties`, so the lane
    resolves the SDK like the app lane's gradle does
    (`apps/android/local.properties` `sdk.dir`, else `ANDROID_HOME` /
    `ANDROID_SDK_ROOT`, else `~/Library/Android/sdk`) and exports it as
    `ANDROID_HOME` for the FFI build and `./gradlew`. Preflight prints which.

  Before every screenshot the lane requires the app on screen: it clears
  logcat, launches `--es shot <view-id>`, waits (≤20s) for the example's
  first-layout line (`ExponentialUI: exponential-ui: surface=… phase=cold`),
  then checks `adb shell pidof` and that `dumpsys window`'s `mCurrentFocus` is
  the example app, before AND after `screencap`. A dead app, the launcher, a
  crash dialog or an unknown specimen = that view FAILS (the store table's
  `failed` column, the `dlopen` cause from the crash buffer in the log) and no
  raw PNG is left behind, so nothing reaches the store. The fastlane app lane
  needs no such gate: its shots are taken by instrumentation, which fails on a
  dead app by itself.
- The native libraries the APPS link are built by their lanes too, so a fresh
  clone needs no manual step (EXP-1839, EXP-1842). #PERF-11 put genUI, the
  Engine and P2P into ONE library, `exponential-mobile-ffi`: the android app
  lane builds `libexponential_mobile_ffi.so` for the device's ABI (and runs
  fastlane with the same `ABIS`), then checks the app apk carries it; the iOS
  lanes build the `ExponentialMobileFFI.xcframework` simulator slice and its
  `ExponentialUIFFI` / `ExponentialEngineFFI` link stubs whenever one is
  missing, sliceless or replaced by a facade's standalone build, then run
  `tuist clean manifests && tuist install && tuist generate` (the Engine
  package resolves only once its xcframework exists). The iOS package example
  links the STANDALONE genUI library at the same path, so it and the app
  lanes never overlap and each rebuilds the one it links. The web lanes build
  `apps/web/public/enet` (`scripts/build-enet-wasm.sh`; without it every
  session page reads "No live transcript"); a failed build fails the lane
  with the command to run.
- Desktop: for the repo-backed views (`files`, `source-control`, `terminal`,
  `start-coding`, `settings-worktrees`) the machine needs the demo board's
  repository actually cloned, plus `git` and a signed-in agent CLI on PATH —
  the launcher gates its Start button on the doctor, so without one the shot
  carries a red "claude not found on PATH" footer. The app reads clones straight
  off disk at `<repos_root>/<owner>/<name>`, so nothing has to talk to GitHub:
  point `--repos-root` at a directory holding `acme/mobile-app`. Two panes
  (Tools, Worktrees) render that path verbatim — keep it username-free
  (`/Users/Shared/Exponential/repos`) so the committed store carries no
  developer's home directory.
- Desktop: a release binary of THIS checkout (`$CARGO_TARGET_DIR/release/exp-desktop`
  or the workspace target dir); a missing, foreign or stale one is rebuilt by
  the lane (`cargo build --release -p app`), `--app-binary` names one that is
  never rebuilt. Plus a one-time macOS **Screen Recording** grant for the
  terminal running the capture (the preflight probes it and prints
  instructions when missing). The lane photographs the WINDOW alone
  (`screencapture -o -l<id>`, corners flattened onto black), so a macOS alert
  over it stays out of the shot; `SHOTS_DESKTOP_CAPTURE=rect` photographs the
  screen rect instead.
- Desktop on Linux (#EXP-2825): the lane starts a hidden Xvfb of its own
  (`packages/shots/src/desktop-xvfb.ts`) and runs the app there at 2x, with its
  own HOME, no Wayland socket, no D-Bus and Mesa's software Vulkan; nothing
  opens on, or is read from, the session you work in. Needs `xvfb`, `xdotool`,
  `x11-utils`, `imagemagick` and `mesa-vulkan-drivers` (the preflight names
  what is missing). No agent CLI is signed in under that HOME, so a composer
  shows "Claude Code · Signed out"; `--manual` stays macOS-only. Build into an
  own target:
  `scripts/lanes/lane.sh heavy <owner> --own-target -- bun run shots -- --platform desktop --views <id> --skip-seed`.

## A throwaway capture stack

The helpers the orchestrator calls (`seed:screenshots`, `screenshots:ids`,
`screenshots:prune-devices`) run as `bun run` in `apps/web`, where bun loads
`apps/web/.env`, the SHARED dev database. Against your own stack (a server on
`SHOTS_DEV_URL` / `CAPTURE_BASE_URL` other than :5173/:3000, with its own
database), export that database first:

```bash
SHOTS_DEV_URL=http://localhost:5181 SHOTS_DATABASE_URL=postgres://…/exp_capture_tmp \
  bun run shots -- --platform desktop --views settings-voice --skip-seed
```

The capture DB (`SHOTS_DATABASE_URL`, else an exported `DATABASE_URL`, never
the .env file) is handed to every helper explicitly. With a throwaway stack
configured, a missing capture DB or one that IS the shared dev DB from `.env`
is refused before anything is seeded, looked up or pruned
(`packages/shots/src/capture-db.ts`; twice on 2026-10-28 a capture pruned the
shared DB's device rows).

A fully isolated stack (its own compose project on other ports, VAPP-170)
needs no local patches: `SHOTS_PROXY_URL` (default `https://localhost:3000`)
and `SHOTS_RELAY_URL` (default `ws://localhost:4002`) name its Caddy and steer
relay, and `SHOTS_PRIVATE_DOTENV=1` says this worktree's `.env` files are that
stack's own, so their `DATABASE_URL` may be the capture DB (the compose default
`localhost:54321/exponential` stays refused).

### Parallel lanes on one isolated stack (EXP-1558)

The recipe the full ×5 refresh runs with, every lane against ONE stack:

```bash
# once: own compose project (postgres wal_level=logical, electric, garage,
# caddy with `max_conns_per_host 512`, steer-relay), migrate + custom triggers,
# both .env files pointed at it (BETTER_AUTH_TRUSTED_ORIGINS must list the
# emulator's http://10.0.2.2:<vite port> too: else every Android sign-in is a
# 403 and the walks time out on `agent-home`/`tab-board`), then
cd apps/web && bun run dev:capture --port 5174 --strictPort   # nohup it
bun run seed:screenshots                 # from apps/web, against the stack
bun scripts/screenshot-desktop.ts        # from apps/web, nohup; the relay + P2P stub

export SHOTS_PRIVATE_DOTENV=1 SHOTS_DATABASE_URL=$DATABASE_URL \
  SHOTS_DEV_URL=http://localhost:5174 SHOTS_PROXY_URL=https://localhost:3001 \
  CAPTURE_BASE_URL=https://localhost:3001 SHOTS_RELAY_URL=ws://localhost:4003 \
  SNAPSHOT_INSTANCE_URL=http://localhost:5174 SCREENGRAB_INSTANCE_URL=http://10.0.2.2:5174 \
  EXP_UPDATE_API=http://127.0.0.1:9      # a dead address: no desktop update banner
bun run shots -- --platform web --skip-seed          # one platform per run,
bun run shots -- --platform web-mobile --skip-seed   # several at once
scripts/lanes/lane.sh ios <owner> -- bun run shots -- --platform ios --skip-seed
scripts/lanes/lane.sh android <owner> -- bun run shots -- --platform android --skip-seed
scripts/lanes/lane.sh heavy <owner> -- sh -c 'CARGO_TARGET_DIR=/tmp/<x> bun run shots -- --platform desktop --skip-seed'
```

- **One stub.** A `--skip-seed` run REUSES the `screenshots:desktop` stub this
  checkout already runs (its record: `$TMPDIR/exp-screenshot-stub-<key>.json`);
  a seeding run stops it and starts a fresh one (the seed wipes its rows). Two
  stubs on one relay used to register the demo machine twice. The stub answers
  EVERY session of the demo machine (the scripted one live, the rest as stored
  replays), so no viewer sits in a `no_such_session` redial loop.
- **iOS** builds the missing `ExponentialUIFFI` / `ExponentialNetFFI`
  simulator slices itself, re-generates the project (`tuist clean manifests`)
  and FAILS when `ENET_NODE` or the genUI link is still off: never "Preview"
  boxes or "No live transcript".
- **Android**: a failed walk step is retried once and recorded; the shots it
  already took are kept, and the lane fails only on a shot it owed.
- **Desktop**: the binary must come from this checkout (`capture-desktop.ts`
  refuses another worktree's build or one older than the newest desktop
  source); copy it out of the shared cargo target before the run. The
  repo-backed views (`source-control`, `files`) read a fixture repo the run
  builds at `/Users/Shared/Exponential/shots` (Linux:
  `/var/tmp/Exponential/shots`) unless `--repos-root` is given.
- **Linux captures** (eUI conformance pixels, eDE under Xvfb, any by-hand
  shot): only `scripts/lanes/capture.sh <display> <out> [<WxH>]` (#EXP-2022),
  which refuses `:0`, `wayland-*` and the inherited display, captures a
  private Xvfb only and deletes a picture of the wrong size unviewed.

## Per-platform lanes

| platform   | lane                                                                 |
| ---------- | -------------------------------------------------------------------- |
| web        | `cd apps/web && bun run capture:views -- --form-factor web`          |
| web-mobile | same, `--form-factor web-mobile` (440×956@3x, the iOS device)            |
| desktop    | `packages/shots/src/capture-desktop.ts` — launches the gpui app per view via the `EXP_DEV_*` overrides and `screencapture`s the window (Linux: `capture.sh` on a hidden Xvfb); views marked `manual` in the catalog are skipped (six states inside a running app's surface, each view's `notes.desktop` holds the recipe: fill one with `--manual <view-id>` while the wanted state is on screen), and `--skip-relay` additionally skips the steering-dependent views rather than photographing a Reconnecting tab |
| ios        | `cd apps/ios && bundle exec fastlane screenshots && bundle exec fastlane styleguide_screenshots` |
| android    | `cd apps/android && bundle exec fastlane screenshots && bundle exec fastlane styleguide_screenshots` |
| ios `package` | `packages/exponential-ui-swift/Example` KitchenSink: `xcodebuild` once, then `simctl launch … -shot <view-id>` + `simctl io screenshot` per view |
| ede        | `apps/ede/scripts/shots.sh --out <raw> [--popup]` per view: the headless `exponential-compositor` with `exponential-ui supervise` and `exponential-shell` drawing the factory documents, `exponential-ctl capture` (#EDE-11); no backend, no display |
| android `package` | `build-android.sh` (device ABI) → `./gradlew :example:assembleRelease` in `packages/exponential-ui-compose` → per view `am start --es shot <view-id>`, the on-screen gate above, `adb exec-out screencap -p` |

Both native lanes take a `shots:<id,id,…>` option (`bundle exec fastlane
styleguide_screenshots shots:sg_board,sg_reviews`). Navigation still runs; a
snapshot outside the list is simply not taken. `bun run shots` computes that list
from the catalog whenever the run is scoped, and skips a lane whose list came out
empty.

Raw PNGs land in the gitignored `.shots-raw/<platform>/<view-id>.png`; only the
encoded webp store is committed.

## How a view is driven

**Web** views are a route plus an anchor, optionally preceded by a named recipe
from `apps/web/scripts/lib/view-recipes.ts` (open a popover, a dialog, a tab).
`web.auth` picks the identity: `demo` (the seeded team owner, the default),
`anonymous` for `/auth/*`, or `newcomer` — a second seeded account that is
verified but owns nothing, which is the only way `/onboarding` and
`/invite/$token` render instead of redirecting.

**Desktop** views are driven entirely through the app's DEV-ONLY `EXP_DEV_*`
family, one `drive` per view:

| drive | env | opens |
| ----- | --- | ----- |
| `tool`     | `EXP_DEV_TOOL`                      | a rail tool window (board, inbox, reviews, files, source-control) |
| `screen`   | `EXP_DEV_SCREEN`                    | a centre screen (`settings`, `devices`, `actions`, `action:<id>`, `chat[?<seed>]`, `issue:<id>`, `issue:<id>?face=changes\|results`, `session:<coding-session-id>`) |
| `settings` | `EXP_DEV_SCREEN` + `EXP_DEV_SETTINGS` | one settings section |
| `dialog`   | `EXP_DEV_DIALOG`                    | one dialog, fired once from the render path after the state it needs resolves |
| `login`    | — (no session injected)             | the pre-login card, on its own throwaway data dir |
| `onboarding` | `EXP_DEV_ONBOARDING`              | the first-run wizard, signed in as the team-less NEWCOMER on its own data dir, WITHOUT `EXP_SKIP_ONBOARDING` |
| `manual`   | —                                   | nothing: capture it by hand with `--manual <view-id>` |

A view may add `desktop.env` on top for the cases that are a drive PLUS a flag —
`EXP_DEV_BOARD_ID` to point
the rail at a board other than the last-visited one, `EXP_DEV_SELECT` to
pre-select the rows the bulk bar needs, `EXP_DEV_SEARCH_QUERY` to open the
palette with a query already typed, `EXP_DEV_OPEN_SHELL=1` for a docked
terminal, `EXP_DEV_LOGIN`
for which state the login card starts in. Every one of them is documented in
`packages/shots/src/desktop-env.md`.

The desktop app tells the capturer when it is photographable (EXP-633): with
`EXP_DEV_READY_FILE` set it writes a marker once a window exists, the session is
synced, every Electric shape is past its first `up-to-date` and any requested
dialog has opened, and logs what it is still blocked on every five seconds until
then. `anchorDelayMs` is therefore a POST-ready settle — the last frame or two of
layout — not a sync wait, which is why the values in the catalog are a few
hundred milliseconds rather than seconds.

Values may carry `$placeholders` — in the drive value AND in `desktop.env` —
resolved against the seeded database by `bun run screenshots:ids` (which is a
thin printer over `apps/web/scripts/lib/demo-ids.ts`): `$APP-5` and friends are
issue identifiers, and `$action`, `$device`, `$board`, `$emptyBoard`, `$team`
and `$steeredSession` (the seeded showcase coding session, the `steering`
shot's subject) name one well-known seeded row each. `web.route` adds
`$supportToken`, the reporter magic link for the seeded widget issue — a
CREDENTIAL, resolved lazily and never printed. An
unresolvable placeholder SKIPS the view rather than photographing whatever the
app fell back to.

## How the diff-skip works

The candidate is encoded to webp first, then compared against the committed
webp (encoded-vs-encoded, so encoder noise never counts): decode both to RGBA,
`pixelmatch` with a loose per-pixel threshold, and keep the existing file when
the changed fraction is within the view's `diffTolerance` (default 0.005 —
absorbs the seed's relative timestamps). `index.json` is re-derived from disk
with sorted keys and no timestamps, so it only changes when an image does.

The tolerance cannot tell a re-rendered "22 hr. ago" from a redesigned chip of
the same size, so a small real change CAN land as `kept` (EXP-658: it did, on
`issue-comments/ios`). Two guards: every kept shot that differed at all is
listed after the summary table with its fraction against the tolerance
(`0.0041 of 0.0050 (82%)  ← near miss` at 50% and above), and views whose
subject is a small element carry a tighter per-view `diffTolerance` in
`views.json` (`issue-comments` is 0.001, `search` 0.0005). Read that block in
the run log before trusting a `kept`; `--force` rewrites a shot the tolerance
swallowed.

**eDE's goldens are held tighter** (#EDE-140). Their clock, date, data and
fonts are fixed (`apps/ede/scripts/shots.sh`: the shell's embedded fonts plus
DejaVu, never the machine's), so one commit draws one picture: your machine and
the Mint's runner byte for byte, the GitHub-hosted fallback within a level or
two at glyph edges (all 21 views of one commit: at most 4 pixels at the loose
pass, at most 0.43 % at a colour distance of about 6 grey levels). So an eDE
shot changed when more than one pixel in 10,000 moved at the loose pass
(`EDE_TOLERANCE`: a taskbar icon, a renamed label), or more than 2 % moved
faintly (`EDE_FAINT_CHECK`: a colour token). Under the store's 0.5 % a surface
token that moved by 14 levels changed up to half of nine goldens and every one
was `kept`. Re-record with `bun run shots -- --platform ede --skip-seed`, or
take the pictures the failed job drew: unzip its `ede-goldens` /
`ede-goldens-lite` artifact into the repo root and run
`bun run shots -- --platform ede --skip-seed --write-only`.

**A `--views` run writes every shot that differs at all** (EXP-670). The share
of a tolerance is a weak signal and must not be read as one: in a single run a
reviews-queue reorder read 95% of its tolerance, a whole new "Pending invites"
section read 50%, and a page of nothing but drifting timestamps read 74%.
Bounding box and pixel density were measured as tie-breakers and rejected —
they overlap just as badly. So when you name the views yourself the tolerance
stops deciding: anything that moved a pixel is written, written shots under
tolerance are marked `← under tolerance, eyeball it`, and YOU revert what the
diff cannot explain. That is the trade the narrowed path wants — one extra
`git checkout` beats a stale screenshot nobody notices. `--since` alone does
NOT do this (it routinely resolves to forty views, and writing every timestamp
flicker across all of them is the 200-file diff this writer exists to prevent),
and `--force` differs too: it rewrites even byte-identical shots.

`SCREENSHOT_FREEZE_NOW` (epoch ms or an ISO timestamp) pins the seed's clock so
absolute dates and ordering stop moving between runs. It is opt-in and `bun run
shots` never sets it: it does nothing for the relative labels each CLIENT renders
against the real clock, and a stale frozen instant reddens every due date and
takes every device offline.

## Store slides and their pop-out rects

The App Store / Play listing images are a separate product from this store: the
compositor in `packages/store-shots/scripts/store/` takes the eight raw `store`-lane
captures, bezels them, adds a headline, and lifts one element out of the screen
as a floating card. That last part needs a RECT, and it resolves in three tiers
(`store-crops.ts`):

1. a `pop-<shot>.json` sidecar next to the raw capture — form-keyed
   (`ios-phone` / `ios-tablet` / `android-phone`),
2. the committed `HAND_RECTS` fallback, measured by eye and prone to going stale,
3. nothing — the slide still renders, just flat.

Sidecars are the accurate tier, because the UI test knows exactly where the
element it just photographed was. `PopRects.swift` / `PopRects.kt` record it as
they run, and

```bash
bun run screenshots:pop-sidecars -- --platform ios      # or android
```

merges those recordings into the form-keyed files the compositor reads, keeping
any form this run did not measure and deleting the inputs it consumed. Both
Fastfiles call it after their capture lane, non-fatally.

To tune a rect by hand instead, run the compositor with `--debug-crops`: it
writes each raw with every candidate rect stroked and labelled, so a number can
be nudged and re-checked in one pass. Sidecars are NOT committed (EXP-348 keeps
store screenshots out of git) — only `HAND_RECTS` is.

## The automation

The team action **“Refresh app screenshots”** (trigger: `pr_merged`) runs on its
bound device and pushes a `shots/`-only commit straight to master.

What makes it affordable is that it asks first. `bun run shots:affected --since
auto` maps the merged diff to `<view, platform>` pairs; a lane whose list comes
out empty is never started, and a diff that moved nothing at all ends the run in
seconds. All FIVE lanes are in play — web, web-mobile, desktop, ios and android
— not just the browser ones: the native suites take `shots:<ids>` subsets, so an
iOS-only PR costs the two or three simulator shots it actually moved instead of
forty. There is no tablet lane: the iPad frames the App Store wants come out of
the iOS `screenshots` lane and go straight to the ASO compositor, never here.

A lane whose DEVICE is not available is skipped, not failed: no booted emulator
means no android lane, no Xcode means no ios lane, and the run still refreshes
everything else and says what it left behind. The same goes for the redeploy —
a missing or unreachable `coolify` CLI is reported, never fatal.

The action may narrow further with `--views` when a BROAD rule widened a lane
more than the change warrants (a tRPC router touched by a one-line fix widens
every web view), and it states its reasoning when it does. Narrowing is a
judgement call about a fail-safe default, so it is written down rather than
silently applied. Because it narrowed by hand, that run also writes every shot
that differs at all rather than trusting the tolerance — see the diff-skip
section.

**The action files no issues.** It runs on every merge, so anything it filed
per-run arrived at merge cadence and outran what anyone could fix; a rule that
belongs in `affected.ts` or a tolerance that needs tuning is a PR, not a
ticket. When a run hits something it cannot decide, it says so in its summary
and stops — a human reading that summary can open an issue if it deserves one.

If `bun run test:shots` fails after a merge, the just-merged PR added a
route/view the catalog does not know: add the `views.json` entry (or an
`excludedRoutes` row) first. And every capture is eyeballed before it is
committed — a wrong screen under the right filename passes every gate there is,
so "no skeleton rows, no empty states that should have data" is part of the
review, not of the tooling.

## Troubleshooting

- **502 from https://localhost:3000** — nothing on `:5173`; start the web app.
- **Steering shows “Couldn't get a viewer ticket” / “Disconnected”** — the web
  server is advertising a `ws://<LAN-IP>` relay while captures load the page
  over `https://localhost:3000`. Browsers treat that as mixed content and block
  the socket; `ws://localhost` is exempt because localhost counts as a
  trustworthy origin. Set `STEER_RELAY_URL=ws://localhost:4002` and leave it
  there — no lane wants anything else any more, the android emulator included
  (EXP-812 moved that rewrite onto the device).
- **Steering views show “Reconnecting…”** — the relay stub isn't running or its
  banner never appeared; check `STEER_RELAY_URL`/`SECRET` against the compose
  relay.
- **401s from capture login** — re-run `cd apps/web && bun run seed:screenshots`
  (it tears down and rebuilds the demo team; also confirm
  `BETTER_AUTH_TRUSTED_ORIGINS` includes `https://localhost:3000`).
- **`never signalled ready within 90s`** — the desktop app came up but never
  reached a photographable state, so the capturer refused to press the shutter
  (EXP-633). Almost always the stack, not the app: a stopped `electric`
  container, an instance that was never seeded, or a dev server serving shapes
  without their control headers (see the Node bullet below). Reproduce it with
  the exact env the failure printed plus `EXP_DEV_READY_FILE=/tmp/ready.json` —
  the app logs `waiting: …` every five seconds and names the shapes that never
  went live.
- **`shape proxy` preflight fails / every desktop shot is skeletons and empty
  states** — you are on the wrong Node. On **Node 26**, `fetch` over a unix
  socket returns the right status and body with ZERO headers (TCP is fine — an
  undici regression), and nitro's dev worker is reached over exactly such a
  socket. So `bun dev` serves every TanStack Start route with its headers
  stripped: no `content-type` (Start throws `expected content-type header to be
  set` in the browser), no `set-cookie` (the web lane cannot log in), and no
  `electric-handle`/`electric-offset` — the shape cursor, without which no
  client ever syncs. The JSON is correct, so the app looks alive and just stays
  empty. Use the Node pinned in `.tool-versions`:
  `PATH="/opt/homebrew/opt/node@24/bin:$PATH" bun dev` — `vite.config.ts` now
  refuses to start dev on a known-broken major. The built app is unaffected
  (it runs under Bun) and is always a valid fallback:
  `cd apps/web && bun run build && PORT=5173 bun --env-file=.env .output/server/index.mjs`.
  The run also checks this in one request before opening a window, rather than
  photographing forty empty shells and exiting 0.
- **Every android `exponential-ui-*` shot is the home screen / `failed` with
  "the app died on start: dlopen failed"** — the example apk was built
  without `libexponential_ui_ffi.so`. The lane builds it now; if that step
  fails, run `ABIS=arm64-v8a SKIP_BINDINGS=1 bash
  apps/desktop/crates/exponential-ui-ffi/build-android.sh` by hand to see why
  (usually no NDK). "SDK location not found" from the example's gradle = no
  SDK resolved (see Prerequisites).
- **`screencapture` permission errors** — grant Screen Recording to the
  terminal app in System Settings → Privacy & Security, then rerun.
- **iOS "database is locked" with both lanes running** — `SNAPSHOT_DERIVED_DATA`
  copied from an older stack env made the parallel store and styleguide lanes
  build into ONE DerivedData. Leave it unset (each lane builds into
  `apps/ios/build/shots-dd-<tag>`); a set value is now suffixed `-<tag>`
  (#EXP-1654).
- **The iPad store pass fails on GRDB "Copy Module Map"** while the iPhone
  shots land — read-only products left in the lane's DerivedData by an
  earlier build. The lane `chmod -R u+w`s `Build/Products` before every build;
  if it still fails, delete `apps/ios/build/shots-dd-store` and rerun.
- **Desktop `session`/`script-card`/`work-card`/`comment-call-card` read "No
  live transcript"** — the viewer joins the demo machine over P2P seconds
  after the shapes go Live. A `session:` drive's ready file now also waits for
  the steer feed's first painted replay (`dev_ready.rs`), so a run that times
  out here means the `screenshots:desktop` stub is not serving: check its log
  for `JOIN`/`SYNCED` lines (#EXP-1654).
- **A small leftover never leaves the store** (e.g. Android genUI specimens kept
  a `host:` line after the app stopped drawing it) — the change sits under the
  view's pixel-diff tolerance, so the writer keeps the old file. Retake those
  views with `--force`.
