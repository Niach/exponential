/**
 * "Which views did this diff actually touch?" (EXP-566).
 *
 * A full `bun run shots` run photographs ~45 web views twice and relaunches the
 * desktop app once per view — half an hour of wall clock to discover that a PR
 * which renamed a tRPC field moved nothing. The unattended refresh automation
 * runs after EVERY merge, so it needs the cheap answer first: given the files
 * that landed, which `<view, platform>` pairs can possibly look different?
 *
 * The rule that makes this safe to trust is FAIL-SAFE ATTRIBUTION: a changed
 * path is only narrowed to specific views when something in the repo actually
 * proves the connection. Anything the rules cannot explain widens to every view
 * of every platform it could belong to. Over-capturing costs minutes; a missed
 * view commits a stale screenshot and nobody notices, so the asymmetry is
 * resolved in one direction, always.
 *
 * How each platform is attributed:
 *
 *   web / web-mobile  PRECISE. Every view names a router path; `routeTree.gen.ts`
 *                     maps that path to a route file and its layout ancestors;
 *                     a regex import scan over `apps/web/src` turns those into a
 *                     transitive module set (workspace packages collapse to one
 *                     `pkg:<name>` node). A changed file inside a view's module
 *                     set touches that view — and a changed `apps/web` file
 *                     inside NO view's set (a tRPC router, a shape proxy, a
 *                     server lib) widens to every web view, because data changes
 *                     are exactly as visible as markup changes.
 *   desktop           COARSE. Rust has no import graph here, so a file under
 *                     `crates/ui/src` is matched by NAME against each view's id
 *                     and drive value (`issue_detail.rs` → `issue-detail`,
 *                     `settings/general.rs` → `settings-general`), and its
 *                     wrapper-stripped path as a family prefix
 *                     (`chat_screen.rs` → the three Agent composer views).
 *                     Everything else under `apps/desktop` — shell, theme, sync,
 *                     an unmatched ui module — widens to every desktop view. The
 *                     win that matters is a web-only PR skipping the desktop
 *                     lane entirely.
 *   ios / android     BY NAME, like desktop. A Swift/Kotlin file's basename
 *                     minus its role suffix (`IssueDetailView` → `issue-detail`)
 *                     is matched against view ids and shot names, and its
 *                     DIRECTORY against a view family (`UI/Settings` → the
 *                     settings views). `NATIVE_FAMILIES` names the shared code
 *                     whose pixels all land in one family (the markdown editor
 *                     and renderer → the views that host a body), and
 *                     `NATIVE_SHARED` what can never narrow — ExpCore/ExpUI,
 *                     themes, icons, the fastlane lanes — and widens the
 *                     platform.
 *
 * Two inputs are read directly rather than inferred: `views.json` is diffed
 * ENTRY BY ENTRY against the base revision (an added or edited view is in scope
 * on every platform), and a view with no stored image yet is always in scope —
 * unless its capture is `drive: manual`, which no automated run can satisfy
 * (EXP-647), so listing it would only be noise on every run forever.
 *
 * Two more rules read diff CONTENT rather than paths (`contentDropsSince`): a
 * release bump that only moves version literals (EXP-649) and a Rust file whose
 * every changed line sits inside its trailing `#[cfg(test)] mod tests` block
 * (EXP-654) draw nothing and are dropped before the path rules run.
 */
import { existsSync, readFileSync, readdirSync, statSync } from "node:fs"
import { dirname, join } from "node:path"
import {
  PLATFORMS,
  VIEWS,
  viewsFor,
  type Platform,
  type View,
} from "@exp/view-catalog"
import { run } from "./lib/proc.ts"
import { repoRoot, storeShotPath } from "./paths.ts"

/** Repo-relative, forward-slashed — the shape `git diff --name-only` prints. */
type RepoPath = string

/** Paths that cannot move a pixel in any shot, on any platform. */
const IGNORED: RegExp[] = [
  /(^|\/)[^/]*\.(test|spec)\.[a-z]+$/,
  /^apps\/web\/(tests|e2e)\//,
  /^apps\/web\/src\/test\//,
  /(^|\/)__tests__\//,
  // Native unit tests. They carry no `.test.` infix — the convention is a
  // `Tests` suffix (`SteerReconnectPolicyTests.swift`) or a test source set
  // (`app/src/test/`) — so the rule above misses them and an ExpCore test file
  // widened both iOS lanes. A test renders nothing, on any platform.
  /(^|\/)[A-Za-z0-9_]+Tests?\.(swift|kt)$/,
  /^apps\/android\/app\/src\/test\//,
  /^apps\/ios\/[^/]+\/Tests\//,
  // Rust integration tests. `crates/<name>/tests/` is cargo's own convention,
  // so no `.test.` infix reaches the generic rule above and this merge's
  // `crates/terminal/tests/headless.rs` widened all 48 desktop views.
  /^apps\/desktop\/crates\/[^/]+\/tests\//,
  // Cargo example binaries (`crates/steer/examples/exp611_plan_approval.rs`):
  // standalone targets, never linked into the app (EXP-664).
  /^apps\/desktop\/crates\/[^/]+\/examples\//,
  // Pure plumbing in the ui crate (EXP-645): `lib.rs` is the module list plus
  // re-exports and the `init` that registers panels, `window_hooks.rs` holds
  // the host callbacks the app installs (open a window, notify it opened).
  // Neither draws. `crates/app/src/main.rs` is deliberately NOT here — it loads
  // the embedded fonts and runs `theme::init`, so a change there can move every
  // pixel, and it keeps widening the lane.
  /^apps\/desktop\/crates\/ui\/src\/(lib|window_hooks)\.rs$/,
  // The CLI is gpui-free by construction; the site READS the store.
  /^apps\/desktop\/crates\/cli\//,
  // Spikes (`spikes/talk`, NEW-52) are scratch crates outside the cargo
  // workspace: measurement harnesses the app never links, so one must never
  // widen the desktop lane (NEW-61).
  /^apps\/desktop\/spikes\//,
  // The scrubbed activity feed and the relay publisher: the PUBLISHING half of
  // steering. The desktop's own `steering` shot is captured as a VIEWER
  // (EXP-732) — it renders what the relay stub publishes, not what these files
  // build — so a change here can only move pixels on the clients that read the
  // feed, never in this frame. Named file by file on purpose: the rest of
  // `crates/steer/src/` DOES draw the session screen's feed (see
  // DESKTOP_FAMILIES), and `lib.rs` owns `persistent_device_id`, which decides
  // which synced `devices` row the machine-settings view calls "this machine".
  /^apps\/desktop\/crates\/steer\/src\/(activity|codex_activity|publisher)\.rs$/,
  // An OS-level surface, not in-app pixels: notification banners are drawn by
  // the notification centre, and the in-app toggle that gates them lives in
  // `settings/notifications.rs`. It sits under `crates/ui/src` and names no
  // view, so it widened the whole lane for a doc-comment-only diff.
  /^apps\/desktop\/crates\/ui\/src\/os_notifications\.rs$/,
  // The desktop's licence notices: same reasoning as `packages/licenses/`
  // below — no catalog view photographs a licence surface.
  /^apps\/desktop\/assets\/licenses\//,
  // The lockfile alone is not a signal. Every dependency this workspace draws
  // through is pinned in `Cargo.toml` (gpui/gpui-component by git rev, the
  // emulator by exact version), so a deliberate UI-affecting bump always edits
  // the manifest too — and that still widens. A lockfile-only churn does not.
  /^apps\/desktop\/Cargo\.lock$/,
  /^apps\/(site|push-relay|steer-relay)\//,
  // Generated drizzle output: migration DDL and its meta snapshots (EXP-664).
  // The schema change it comes from arrives separately via
  // `packages/db-schema/src/schema.ts`, which stays a shared-package widen.
  /^apps\/web\/src\/db\/out\//,
  // The capture pipeline itself, and packages no client renders.
  /^packages\/(shots|store-shots|tsconfig|steer-ticket|electric-protocol|widget)\//,
  // Licence bookkeeping: the generated inventories, the curated overrides and
  // the notice texts. NO catalog view photographs a licence surface — `/about`
  // is an excludedRoute, `NOTICES.txt` is ignored above, and the desktop's
  // settings/about.rs has no view either. Without this rule an Android
  // dependency bump rewrites `inventory/android.json`, which matches no
  // SOURCE_ROOT and therefore widened EVERY lane on EVERY platform — the single
  // biggest source of pointless captures the automation ever hit.
  /^packages\/licenses\//,
  /^packages\/view-catalog\/(src|package\.json|tsconfig\.json)/,
  /^(docs|selfhost|shots)\//,
  /^\.github\//,
  /\.md$/,
  // Store LISTING text and artwork: release notes, descriptions, keywords.
  // fastlane's lane files are not here — those drive the capture (NATIVE_SHARED).
  /^apps\/(ios|android)\/fastlane\/metadata\//,
  // The changelog and its "What's new" card: every capture context pre-seeds
  // `exp.changelogSeenId` (capture-web.ts) precisely so the card never opens
  // over a shot, so a released entry cannot reach the store.
  /^apps\/web\/src\/lib\/changelog(-seen)?\.ts$/,
  /^apps\/web\/src\/components\/whats-new\.tsx$/,
  // Pure reconnect POLICY: a decision table over a phase plus two booleans,
  // returning an enum. Every string in it is a comment. It lives in ExpCore, so
  // NATIVE_SHARED widened both iOS lanes — two simulator lanes — for a file
  // that cannot draw. The phase → banner text it decides FOR lives in
  // `AgentSessionModel`/the session views, which keep widening.
  //
  // Its Android and web counterparts (`data/steer/SteerConnection.kt`,
  // `lib/steer-session-store.ts`) are deliberately NOT here: those hold the
  // user-visible phase `detail` strings ("Live steering is unavailable on this
  // instance.") alongside the socket lifecycle, so a change there really can
  // move pixels. That judgement stays manual until the two are separated.
  /^apps\/ios\/ExpCore\/Sources\/SteerReconnectPolicy\.swift$/,
  // The native DATA layer: how and when we poll a shape, reconnect a socket,
  // stage a replay, or decide the reader is still pinned to the bottom. It
  // lives under ExpCore / `data/`, so NATIVE_SHARED widened BOTH simulator
  // lanes — 66 shots — for EXP-656, which moved no pixel on either (verified:
  // the two iOS views that render a device presence badge, `agents` and
  // `recent-runs` (since retired, EXP-676), were captured against it and came back 0.0000 and 0.0001 of
  // a 0.0050 tolerance).
  //
  // The reason it cannot draw is structural, not incidental: every capture
  // photographs a FRESHLY SYNCED client, so the cursor is always current and
  // the freshness/reconnect branches resolve the same way they did before.
  // What these files decide is WHEN a value arrives, never what it says.
  //
  // Named file by file on the Android side rather than by directory, because
  // `data/` there is NOT uniformly plumbing: `data/api/` is a folder of real
  // API clients (`ActionsApi` builds the two builtin actions' rendered names,
  // `UpdateGate` raises the blocking update screen), and `data/push/` carries
  // the deep-link routing that decides which screen opens. Only the files
  // below were read and confirmed to hold no rendered copy. Three neighbours
  // are deliberately NOT here, each holding copy beside the lifecycle:
  //   `data/electric/SyncStats.kt`         → "Syncing…"
  //   `data/steer/SteerConnectionStore.kt` → "Connecting…"
  //   `data/steer/SteerConnection.kt`      → "Connection lost", and more
  // Splitting the copy out of those three would let them join this list.
  // `SyncHealth.kt` (EXP-533) IS here: it is the pure offline/ok decision, and
  // the banner sentence it drives lives in `navigation/AppNavHost.kt`.
  //
  // iOS `ExpCore/Sources/Electric/` IS taken wholesale: every string in all
  // six files is an HTTP header, a shape path, SQL or a comment.
  /^apps\/ios\/ExpCore\/Sources\/Electric\//,
  /^apps\/ios\/ExpCore\/Sources\/(FeedFollowPolicy|SteerReplayStaging)\.swift$/,
  /^apps\/android\/app\/src\/main\/java\/com\/exponential\/app\/data\/electric\/(ShapeClient|SyncHealth|SyncManager)\.kt$/,
  /^apps\/android\/app\/src\/main\/java\/com\/exponential\/app\/data\/api\/HttpClientProvider\.kt$/,
  /^apps\/android\/app\/src\/main\/java\/com\/exponential\/app\/data\/push\/FcmService\.kt$/,
  // Static assets no photographed screen renders: the service worker, the PWA
  // manifest, the licence dump, and the icons that live in a browser chrome the
  // capture crops away. (`logo-*.svg` is NOT here — the sidebar draws it.)
  /^apps\/web\/public\/(sw\.js|manifest\.json|NOTICES\.txt|og-card\.png|favicon\.ico|apple-touch-icon\.png|favicon\.svg|icon-(maskable-)?\d+\.(png|jpg))$/,
  // Server surfaces with no photographed screen behind them: the MCP endpoint
  // and its scope machinery, the admin-only metrics, the GitHub/SES webhooks,
  // the unsubscribe link and the marketing contact form. None of them can move
  // a pixel on a SEEDED instance — the seed writes the state they would.
  /^apps\/web\/src\/routes\/api\/(mcp\.ts|contact\.ts|webhooks\/|email\/)/,
  /^apps\/web\/src\/lib\/(mcp|metrics)\//,
  // One-off operator scripts. Named individually rather than by a `scripts/`
  // prefix, because the capture pipeline itself lives in that directory and
  // absolutely does widen (see BROAD).
  /^apps\/web\/scripts\/(backfill-[a-z-]+|fix-server-trace|capture-social-shots)\.ts$/,
]

/** The catalog file, diffed entry by entry instead of matched by rule. */
const CATALOG_FILE: RepoPath = `packages/view-catalog/views.json`

/** The web recipe registry: a change there re-drives every recipe-driven view. */
const RECIPES_FILE: RepoPath = `apps/web/scripts/lib/view-recipes.ts`

/** Changed paths that widen to whole platforms, in match order. */
const BROAD: { test: RegExp; platforms: readonly Platform[]; why: string }[] = [
  {
    test: /^apps\/web\/scripts\/seed-screenshots\.ts$/,
    platforms: PLATFORMS,
    why: `the seeded demo data every platform photographs`,
  },
  {
    test: /^apps\/web\/scripts\/(screenshot-demo|lib\/demo-ids)\.ts$/,
    platforms: PLATFORMS,
    why: `the demo identity and ids every lane resolves against`,
  },
  {
    test: /^apps\/web\/scripts\/(capture-views\.ts|lib\/capture-web\.ts|screenshot-ids\.ts)$/,
    platforms: [`web`, `web-mobile`],
    why: `the browser capturer itself`,
  },
  {
    // The relay stub is what puts a device online: without it the desktop app,
    // the browser and the natives ALL photograph "no desktop online" states.
    // It used to widen the web lane only, which was a fail-safe bug.
    // #EXP-1732: so are the stored replays it holds (the Chat tabs' journals).
    test: /^apps\/web\/scripts\/(screenshot-(desktop|prune-devices)|lib\/demo-stored-journals)\.ts$/,
    platforms: [`web`, `web-mobile`, `desktop`],
    why: `the stand-in desktop every steering and launcher view needs online`,
  },
]

/**
 * The views that render a markdown body or host the editor — the blast radius
 * of the markdown editor/renderer family on every client (EXP-657). A generous
 * superset on purpose: `board`/`board-*`/`search` are in because issue rows
 * strip markdown for their preview line through the same helpers, `steering`
 * and `session` because the agent's question renders as markdown, `chat-screen` and
 * `agent-channel` (EXP-1293) because their message rows are GFM, and the action editor
 * because the web renders GFM there even where the natives do not yet. Being too tight here silently commits a stale shot; being too
 * wide costs a handful of extra captures.
 */
const MARKDOWN_VIEWS = /^(issue-|board$|board-|search$|steering$|session$|chat-screen$|agent-channel$|action-editor$)/

/**
 * Desktop PATHS that narrow to a view family, in match order.
 *
 * [`desktopMatches`] reads module names under `crates/ui/src` — the only crate
 * that names screens. Everything else in `apps/desktop/` falls through to
 * SOURCE_ROOTS and widens all 48 desktop views, which is why a 13-file rewrite
 * inside one crate re-shot the entire lane. These are the crates and modules
 * whose pixels all land in the same small set of views.
 *
 * Generous supersets, like [`NATIVE_DIRS`]: over-capturing inside a family
 * costs one extra app launch, a family that is too tight silently commits a
 * stale shot.
 */
const DESKTOP_FAMILIES: { test: RegExp; views: RegExp; why: string }[] = [
  {
    // The emulator, its gpui element, the PTY, keys/mouse/selection and the
    // tab plumbing: every pixel this crate draws is inside a terminal grid.
    // The CHROME around the grid — dock strip, tab bar, open/close slide —
    // is `crates/ui/src/terminal_dock.rs` and keeps its own attribution.
    // `steering` LEFT this family with EXP-732: the shot is the ACP session
    // SCREEN, drawn by `session_screen.rs` off the relay feed, and no terminal
    // grid is in the frame — it has its own family below.
    test: /^apps\/desktop\/crates\/terminal\//,
    views: /^terminal$/,
    why: `the terminal grid`,
  },
  {
    // The session screen and what fills it: the ACP engine and its adapters,
    // the steer crate's viewer/feed/wire types, and the two ui modules that
    // draw the tab (`session_screen.rs` renders it, `steer_viewer.rs` is the
    // relay-fed feed behind it when this process hosts no engine — which is
    // exactly how the shot is captured, EXP-732). EXP-1259: `work-card`,
    // `script-card` and `comment-call-card` are the same session's feed,
    // their cards built off it; EXP-1293's `session` is that same raw view.
    test: /^apps\/desktop\/crates\/(engine\/src\/|steer\/src\/(viewer|feed|frames|journal)\.rs)/,
    views: /^(steering|session|work-card|script-card|comment-call-card)$/,
    why: `the coding-session screen and its feed`,
  },
  {
    // The two ui modules that draw the session tab (`session_screen.rs`
    // renders it, `steer_viewer/` feeds it). EXP-1259: the feed's cards are
    // drawn by the same two modules; EXP-1293's `session` is that raw view.
    test: /^apps\/desktop\/crates\/ui\/src\/(session_screen\.rs|steer_viewer\/)/,
    views: /^(steering|session|work-card|script-card|comment-call-card)$/,
    why: `the coding-session screen and its cards`,
  },
  {
    // The rest of the steer crate that DRAWS: the grid pickers (permission,
    // plan, question, login, codex approval), the hook sidecar and the control
    // channel behind them. They render into the PTY grid AND ride the feed the
    // session screen shows, so they claim both — never the whole lane.
    //
    // `crates/steer/src/lib.rs` stays out of both families: it owns
    // `persistent_device_id`, which decides which synced `devices` row
    // machine-settings calls "this machine". So do the Cargo manifests — a
    // dependency bump in either crate can move pixels anywhere.
    test: /^apps\/desktop\/crates\/steer\/src\/(?!lib\.rs)/,
    views: /^(steering|terminal)$/,
    why: `the session pickers the agent draws into the grid`,
  },
  {
    // The markdown parser/serializer, the WYSIWYG editor, its toolbar and
    // image handling, and the vendored editor crate underneath them. Every
    // pixel lands in a view that shows a description, a comment or a body —
    // never in settings or the machines list (EXP-657: two consecutive PRs
    // lived entirely in these directories and each re-shot all 48 views).
    test: /^apps\/desktop\/crates\/(ui\/src\/(markdown|wysiwyg)\/|gpui-markdown-editor\/)/,
    views: MARKDOWN_VIEWS,
    why: `the markdown editor and renderer`,
  },
]

/**
 * Native shared code whose pixels all land in ONE view family, consulted before
 * [`NATIVE_SHARED`] widens the platform. The name-based attribution cannot see
 * these: `MarkdownEditor.swift` names no view, and the ExpUI editor model and
 * ref/chip helpers sit directly in `ExpUI/Sources` with no `markdown` path
 * segment for [`NATIVE_DIRS`] to catch.
 */
const NATIVE_FAMILIES: { test: RegExp; platforms: readonly Platform[]; views: RegExp; why: string }[] = [
  {
    test: /^apps\/ios\/(Exponential\/UI\/Markdown\/|ExpUI\/Sources\/(Markdown[A-Za-z]*|IssueRefs|IssueEditorModel|MentionRefs)\.swift$)/,
    platforms: [`ios`],
    views: MARKDOWN_VIEWS,
    why: `the markdown editor and renderer`,
  },
  {
    test: /^apps\/android\/app\/src\/main\/java\/com\/exponential\/app\/ui\/markdown\//,
    platforms: [`android`],
    views: MARKDOWN_VIEWS,
    why: `the markdown editor and renderer`,
  },
]

/**
 * Native paths that can never narrow to a view, in match order.
 *
 * The name-based attribution below only works on a file that IS a screen. A
 * shared component, a colour token, an icon set or the fastlane lane itself
 * feeds every shot on its platform, so it widens — the same bargain the desktop
 * lane strikes with "an unmatched ui module widens the whole lane".
 */
const NATIVE_SHARED: { test: RegExp; platforms: readonly Platform[]; why: string }[] = [
  {
    test: /^apps\/ios\/(ExpCore|ExpUI|Tuist|Project\.swift|Exponential\/(Data|Notifications|Assets\.xcassets|Resources)\/|Exponential\/UI\/(Components|Navigation)\/|ExponentialUITests\/|fastlane\/|scripts\/)/,
    platforms: [`ios`],
    why: `shared iOS code the whole app renders through`,
  },
  {
    test: /^apps\/android\/(gradle|build\.gradle|settings\.gradle|fastlane\/|app\/src\/androidTest\/|app\/src\/main\/res\/|app\/src\/main\/java\/com\/exponential\/app\/(data|domain|navigation|App[A-Za-z]*\.kt|MainActivity\.kt)|app\/src\/main\/java\/com\/exponential\/app\/ui\/(components|theme|icons|emoji)\/)/,
    platforms: [`android`],
    why: `shared Android code the whole app renders through`,
  },
]

/**
 * Exponential UI SDK packages (VAPP-88/89), in match order. On `narrow`
 * platforms their pixels land ONLY in the `exponential-ui*` groups (VAPP-93: + the
 * core-catalog specimens): the iOS and
 * android shots are taken from the SwiftUI / Compose painters' example apps (a
 * `package` capture), and neither Exponential mobile app links a painter until
 * VAPP-91 — that run must move `ios`/`android` out of `narrow` here.
 * `widenOthers` = every other platform still widens (the core's catalog +
 * themes reach the desktop IDE's controls through the gpui painter, so
 * narrowing them would commit stale shots). `widen` = platforms that widen
 * outright: the primitives ARE linked by the apps (Android
 * `:ui-compose-primitives`, SLOP-18 convergence; iOS `ExponentialUIPrimitives`,
 * which every GlassPill, segmented control, avatar, UsageTrack and ContextRing
 * draws through), so they feed every shot on that platform, not just the
 * kitchen sink. The rest of each package keeps the narrow scope.
 */
const SDK_PACKAGES: {
  test: RegExp
  narrow: readonly Platform[]
  widenOthers: boolean
  widen?: readonly Platform[]
  why: string
}[] = [
  {
    test: /^packages\/exponential-ui-swift\/Sources\/ExponentialUIPrimitives\//,
    narrow: [`ios`],
    widenOthers: false,
    widen: [`ios`],
    why: `the SwiftUI primitives the iOS app links`,
  },
  {
    test: /^packages\/exponential-ui-swift\//,
    narrow: [`ios`],
    widenOthers: false,
    why: `the SwiftUI painter (example app only)`,
  },
  {
    test: /^packages\/exponential-ui-compose\/primitives\//,
    narrow: [`android`],
    widenOthers: false,
    widen: [`android`],
    why: `the Compose primitives the Android app links`,
  },
  {
    test: /^packages\/exponential-ui-compose\//,
    narrow: [`android`],
    widenOthers: false,
    why: `the Compose painter (example app only)`,
  },
  {
    test: /^packages\/exponential-ui\//,
    narrow: [`ios`, `android`],
    widenOthers: true,
    why: `the Exponential UI core`,
  },
]

/** Where a changed path lands when nothing narrowed it — its platform roots. */
const SOURCE_ROOTS: { test: RegExp; platforms: readonly Platform[] }[] = [
  { test: /^apps\/web\//, platforms: [`web`, `web-mobile`] },
  { test: /^apps\/desktop\//, platforms: [`desktop`] },
  { test: /^apps\/ios\//, platforms: [`ios`, `ipad`] },
  { test: /^apps\/android\//, platforms: [`android`] },
  // eDE's shell draws the factory documents with eui-gpui; the compositor composes them.
  { test: /^apps\/ede\//, platforms: [`ede`] },
]

/** A changed path whose DIFF proved it draws nothing — see `contentDropsSince`. */
export interface ContentDrop {
  path: RepoPath
  why: string
}

export interface AffectedScope {
  /** View ids per platform, in catalog order. An empty array = skip the lane. */
  byPlatform: Map<Platform, string[]>
  /** Why each view is in scope, for the run log. */
  reasons: Map<string, string[]>
  /** Changed paths that widened to whole platforms. */
  broad: { path: RepoPath; platforms: Platform[]; why: string }[]
  /** Changed paths the rules deliberately dropped (content drops included). */
  ignored: RepoPath[]
  /** The subset of `ignored` that a content check dropped, with its reason. */
  contentIgnored: ContentDrop[]
  /** Every changed path considered. */
  changed: RepoPath[]
}

export interface AffectedOptions {
  changedFiles: RepoPath[]
  /** Platforms the run covers. Defaults to all of them. */
  platforms?: readonly Platform[]
  /** View ids whose `views.json` entry was added or edited. */
  catalogChanges?: string[]
  /** Also pull in views with no stored image yet. Default true. */
  includeMissing?: boolean
  /**
   * Paths a content-level check (`contentDropsSince`) proved draw nothing.
   * They are reported as ignored instead of running through the path rules.
   */
  contentIgnored?: ContentDrop[]
}

/* ------------------------------------------------------------------- the map */

/**
 * Decide the scope of a run from a list of changed files.
 *
 * Pure apart from reading the repo it is run in (the web import graph, the
 * route tree, the store) — the git plumbing lives in `changedSince` so tests
 * can hand this function a file list directly.
 */
export function affectedScope(options: AffectedOptions): AffectedScope {
  const platforms = [...(options.platforms ?? PLATFORMS)]
  const includeMissing = options.includeMissing ?? true

  const hits = new Map<Platform, Set<string>>(platforms.map((p) => [p, new Set()]))
  const reasons = new Map<string, string[]>()
  const broad: AffectedScope[`broad`] = []
  const ignored: RepoPath[] = []
  const contentIgnored: ContentDrop[] = []
  const contentDrops = new Map((options.contentIgnored ?? []).map((drop) => [drop.path, drop]))

  const note = (viewId: string, why: string): void => {
    const list = reasons.get(viewId) ?? []
    if (!list.includes(why)) list.push(why)
    reasons.set(viewId, list)
  }
  const add = (viewId: string, platform: Platform, why: string): void => {
    const set = hits.get(platform)
    if (!set) return
    if (!captured(viewId, platform)) return
    set.add(viewId)
    note(viewId, why)
  }
  const widen = (path: RepoPath, to: readonly Platform[], why: string): void => {
    const applied = to.filter((platform) => hits.has(platform))
    if (applied.length === 0) return
    broad.push({ path, platforms: applied, why })
    for (const platform of applied) {
      for (const view of viewsFor(platform)) add(view.id, platform, `${path}: ${why}`)
    }
  }

  for (const viewId of options.catalogChanges ?? []) {
    for (const platform of platforms) add(viewId, platform, `${CATALOG_FILE}: catalog entry changed`)
  }

  const wantsWeb = platforms.some((platform) => platform === `web` || platform === `web-mobile`)
  const web = wantsWeb ? webAttribution() : undefined
  const graph = web?.views

  for (const path of options.changedFiles) {
    if (path === CATALOG_FILE) continue // handled entry by entry above
    const drop = contentDrops.get(path)
    if (drop) {
      ignored.push(path)
      contentIgnored.push(drop)
      continue
    }
    if (IGNORED.some((rule) => rule.test(path))) {
      ignored.push(path)
      continue
    }

    if (path === RECIPES_FILE) {
      for (const view of VIEWS) {
        if (!recipeOf(view)) continue
        add(view.id, `web`, `${path}: drives this view's recipe`)
        add(view.id, `web-mobile`, `${path}: drives this view's recipe`)
      }
      continue
    }

    const broadRule = BROAD.find((rule) => rule.test.test(path))
    if (broadRule) {
      widen(path, broadRule.platforms, broadRule.why)
      continue
    }

    let attributed = false

    if (web && web.pageRoutes.has(path) && !web.views.has(path)) {
      // A page route no view photographs — `/about`, the admin console, the
      // password-recovery forms. `views.json` says so explicitly (its
      // `excludedRoutes`), so this is a decision, not a gap: drop it rather
      // than widen the lane over a screen the store does not hold.
      ignored.push(path)
      continue
    }

    if (graph && path.startsWith(`apps/web/`)) {
      const viewIds = graph.get(path)
      if (viewIds && viewIds.length > 0) {
        for (const viewId of viewIds) {
          add(viewId, `web`, `${path}: in this view's module graph`)
          add(viewId, `web-mobile`, `${path}: in this view's module graph`)
        }
        attributed = true
      }
    }

    if (!attributed && hits.has(`desktop`)) {
      const viewIds = desktopMatches(path)
      if (viewIds.length > 0) {
        for (const viewId of viewIds) add(viewId, `desktop`, `${path}: names this view's module`)
        attributed = true
      }
    }

    if (!attributed && hits.has(`desktop`)) {
      const family = DESKTOP_FAMILIES.find((rule) => rule.test.test(path))
      if (family) {
        for (const view of viewsFor(`desktop`)) {
          if (family.views.test(view.id)) add(view.id, `desktop`, `${path}: draws ${family.why}`)
        }
        attributed = true
      }
    }

    if (!attributed && /^apps\/(ios|android)\//.test(path)) {
      const family = NATIVE_FAMILIES.find((rule) => rule.test.test(path))
      if (family) {
        for (const platform of family.platforms) {
          if (!hits.has(platform)) continue
          for (const view of viewsFor(platform)) {
            if (family.views.test(view.id)) add(view.id, platform, `${path}: draws ${family.why}`)
          }
        }
        continue
      }
      const shared = NATIVE_SHARED.find((rule) => rule.test.test(path))
      if (shared) {
        widen(path, shared.platforms, shared.why)
        continue
      }
      // #NEW-12: `ipad` rides `ios` (one lane, the same Swift sources).
      const natives: Platform[] = path.startsWith(`apps/ios/`) ? [`ios`, `ipad`] : [`android`]
      for (const platform of natives) {
        if (!hits.has(platform)) continue
        const viewIds = nativeMatches(path, platform)
        if (viewIds.length === 0) continue
        for (const viewId of viewIds) add(viewId, platform, `${path}: names this view's screen`)
        attributed = true
      }
      if (attributed) continue
    }

    const sdk = SDK_PACKAGES.find((rule) => rule.test.test(path))
    if (sdk) {
      for (const platform of sdk.narrow) {
        if (!hits.has(platform)) continue
        for (const view of viewsFor(platform)) {
          if (view.group.startsWith(`exponential-ui`)) add(view.id, platform, `${path}: draws ${sdk.why}`)
        }
      }
      const rest = platforms.filter((platform) => !sdk.narrow.includes(platform))
      if (sdk.widenOthers && rest.length > 0) widen(path, rest, `${sdk.why}, embedded by the other clients`)
      if (sdk.widen) widen(path, sdk.widen, sdk.why)
      continue
    }

    if (!attributed && graph && path.startsWith(`packages/`)) {
      // A workspace package the web app imports (`@exp/icons`, `@exp/db-schema`):
      // the graph carries it as a single `pkg:<name>` node, so it narrows to the
      // views that pull it in. The compiled clients embed the same package with
      // no graph to narrow them down, so they widen.
      const viewIds = graph.get(packageNode(path) ?? ``)
      if (viewIds && viewIds.length > 0) {
        for (const viewId of viewIds) {
          add(viewId, `web`, `${path}: imported by this view`)
          add(viewId, `web-mobile`, `${path}: imported by this view`)
        }
        // Only the WEB side is explained; other platforms still widen.
        const rest = platforms.filter((platform) => platform !== `web` && platform !== `web-mobile`)
        if (rest.length > 0) {
          widen(path, rest, `a shared package the compiled clients embed`)
        }
        attributed = true
      }
    }

    if (attributed) continue

    const root = SOURCE_ROOTS.find((rule) => rule.test.test(path))
    widen(
      path,
      root ? root.platforms : platforms,
      root ? `unmapped source file` : `a repo-wide path with no per-view mapping`
    )
  }

  if (includeMissing) {
    for (const platform of platforms) {
      for (const view of viewsFor(platform)) {
        if (!automatable(view, platform)) continue
        if (existsSync(storeShotPath(view.id, platform))) continue
        add(view.id, platform, `no stored shot yet`)
      }
    }
  }

  const byPlatform = new Map<Platform, string[]>()
  for (const platform of platforms) {
    const set = hits.get(platform)!
    byPlatform.set(
      platform,
      viewsFor(platform)
        .map((view) => view.id)
        .filter((id) => set.has(id))
    )
  }
  return {
    byPlatform,
    reasons,
    broad,
    ignored,
    contentIgnored,
    changed: [...options.changedFiles],
  }
}

/** Does the catalog claim a shot for this pair? */
function captured(viewId: string, platform: Platform): boolean {
  return viewsFor(platform).some((view) => view.id === viewId)
}

/**
 * Can an unattended run produce this pair at all? A `drive: manual` desktop
 * view (`steering` was one until EXP-732 automated it, `chat` until EXP-825
 * gave the Agent page a dev screen) is captured by hand with `--manual`, so the
 * missing-image rule must not keep listing it (EXP-647): it would sit in every
 * scope forever and cost the same "drop it" judgement on every run. A diff
 * that names it still attributes to it — the log then says so. Nothing in the
 * catalog is manual today; the rule stays for the next view that has to be.
 */
function automatable(view: View, platform: Platform): boolean {
  if (platform === `desktop`) return view.desktop?.drive.kind !== `manual`
  return true
}

function recipeOf(view: View): string | undefined {
  const web = view.web ?? (view.webMobile === `inherit` ? undefined : view.webMobile)
  return web?.recipe
}

/** `packages/icons/src/x.ts` → the `pkg:icons` graph node. */
function packageNode(path: RepoPath): string | undefined {
  const match = path.match(/^packages\/([^/]+)\//)
  return match ? `pkg:${match[1]}` : undefined
}

/* ------------------------------------------------------------ desktop by name */

/**
 * Module names one desktop view answers to: its id and the drive that opens it,
 * both in `snake_case`. Runtime placeholders (`issue:$APP-5`) contribute only
 * their literal half.
 */
function desktopTokens(view: View): string[] {
  const tokens = new Set<string>([view.id.replace(/-/g, `_`)])
  const drive = view.desktop?.drive
  if (drive && `value` in drive) {
    // A screen may carry a query (`chat?issues=$issueA,$issueB`, EXP-825): the
    // module is named after the screen, never after what it was opened with.
    for (const part of drive.value.split(`?`)[0]!.split(`:`)) {
      if (!part || part.startsWith(`$`)) continue
      tokens.add(part.replace(/-/g, `_`).toLowerCase())
    }
  }
  return [...tokens]
}

/**
 * WRAPPER suffixes a desktop module carries on top of the thing it draws —
 * `notifications_prefs` is the notifications pane, `chat_screen` is the Agent
 * composer, `session_screen` a coding session. Stripping one yields the view
 * family the file belongs to.
 *
 * `_list`, `_row`, `_card` and `_view` are deliberately NOT here: they name
 * distinct components reused across screens, not wrappers. `issue_list.rs` is
 * pulled in by `board.rs`, `search_sheet.rs` and `sidebar.rs`, so narrowing it
 * to the issue views would silently commit a stale board shot — exactly the
 * asymmetry this module refuses to trade away.
 */
const DESKTOP_WRAPPER = /_(prefs|pane|section|dialog|popover|sheet|screen)$/

/**
 * Modules whose NAME lies about what they draw, matched before anything else
 * and always widened.
 *
 * `session.rs` is the AUTH session — the login/bootstrap/sign-out glue every
 * window goes through — and it collided with `steering` the moment that view's
 * drive became `session:$steeredSession` (EXP-732), which would have narrowed a
 * change in the sign-in path to one screenshot of a coding session. The name
 * match is a heuristic; this is where a name it gets wrong is written down.
 */
const DESKTOP_NAME_LIES = new Set([`apps/desktop/crates/ui/src/session.rs`])

/** Views a `crates/ui/src/**.rs` path names. Empty = widen to the whole lane. */
function desktopMatches(path: RepoPath): string[] {
  if (DESKTOP_NAME_LIES.has(path)) return []
  const match = path.match(/^apps\/desktop\/crates\/ui\/src\/(.+)\.rs$/)
  if (!match) return []
  const segments = match[1]!.split(`/`).filter((segment) => segment !== `mod`)
  // The FILE and the joined path name a view; a directory alone never does:
  // `repo-ci`'s drive `repo:engine:settings` (a tab) would otherwise claim
  // every `settings/*.rs` (#EXP-1617's view made `settings/general.rs` widen).
  const candidates = new Set([segments[segments.length - 1]!, segments.join(`_`)])
  // The wrapper-stripped FULL path, matched as a family PREFIX so a file that
  // draws one surface in several states claims every state: `chat_screen.rs`
  // renders chat and chat-issues (one composer, several subjects), and
  // matching only the exact stem would drop the others. Bare segments
  // never get the prefix treatment — that would turn `settings/account.rs`
  // into all thirteen settings views.
  const stem = segments
    .map((segment) => segment.replace(DESKTOP_WRAPPER, ``))
    .filter(Boolean)
    .join(`_`)
  return VIEWS.filter((view) => {
    if (!view.desktop) return false
    const tokens = desktopTokens(view)
    if (tokens.some((token) => candidates.has(token))) return true
    return stem !== `` && tokens.some((token) => token === stem || token.startsWith(`${stem}_`))
  }).map((view) => view.id)
}

/* ------------------------------------------------------------- native by name */

/**
 * Directory → the view FAMILY it draws, for the native files whose name matches
 * nothing. `UI/Onboarding/OnboardingStep.swift` is not a view id, but
 * everything in that folder feeds the onboarding views and nothing else.
 *
 * Families are deliberately GENEROUS supersets: over-capturing inside a family
 * costs one extra simulator shot, while a family that is too tight silently
 * commits a stale one. A directory nobody claims here widens the platform.
 */
const NATIVE_DIRS: { dir: string; views: RegExp }[] = [
  { dir: `auth`, views: /^sign-in$/ },
  { dir: `onboarding`, views: /^onboarding/ },
  { dir: `invite`, views: /^invite-accept$/ },
  { dir: `search`, views: /^search$/ },
  { dir: `inbox`, views: /^inbox$/ },
  { dir: `myissues`, views: /^my-issues$/ },
  { dir: `mywork`, views: /^my-issues$/ },
  { dir: `personal`, views: /^(inbox|my-issues)$/ },
  { dir: `settings`, views: /^settings-/ },
  { dir: `actions`, views: /^(agents|actions-mobile|action-|trigger-)/ },
  // The coding family: the Agent composer, the agents surface, the machine
  // dialogs and the steering screen all live in one folder on both platforms
  // and share their view models. EXP-1259: the Agent home and the session
  // feed's cards (Work, Script, Comment) draw from the same folder; EXP-1293:
  // so do the raw session view and a team agent's channel.
  { dir: `session`, views: /^(steering|session$|chat|agents|agent-channel|machine-settings|add-server|agent-home|work-card|script-card|comment-call-card)/ },
  { dir: `steer`, views: /^(steering|session$|chat)/ },
  // EXP-1284/1293: the native chat screens (ui/chat, UI/Chat) and the
  // Chats list.
  { dir: `chat`, views: /^(chats$|chat-screen$|chat-replies$|chat-results$)/ },
  { dir: `chats`, views: /^(chats$|chat-screen$|chat-replies$|chat-results$)/ },
]

/** Role suffixes a screen's filename carries on one platform or the other. */
const NATIVE_SUFFIX = /(View|Screen|Content|Sheet|Test|Row|List)$/

/** `IssueDetailView.swift` → `issue-detail`; `OnboardingScreen.kt` → `onboarding`. */
export function nativeStem(path: RepoPath): string | undefined {
  const match = path.match(/\/([A-Za-z0-9_]+)\.(swift|kt)$/)
  if (!match) return undefined
  const base = match[1]!.replace(NATIVE_SUFFIX, ``)
  if (base === ``) return undefined
  return base
    .replace(/([a-z0-9])([A-Z])/g, `$1-$2`)
    .replace(/_/g, `-`)
    .toLowerCase()
}

/**
 * Names one native view answers to: its id plus its shot names with the lane
 * prefix stripped (`sg_sign-in` → `sign-in`, `01_board` → `board`).
 */
function nativeTokens(view: View): string[] {
  const tokens = new Set<string>([view.id])
  for (const capture of [view.ios, view.android]) {
    if (!capture) continue
    tokens.add(capture.shot.replace(/^(sg_|\d+_)/, ``))
  }
  return [...tokens]
}

/**
 * Views a Swift/Kotlin path names — the native mirror of `desktopMatches`.
 * Empty = nothing proved a connection, so the caller widens the platform.
 */
export function nativeMatches(path: RepoPath, platform: Platform): string[] {
  const stem = nativeStem(path)
  const segments = path.toLowerCase().split(`/`)
  const family = NATIVE_DIRS.find((entry) => segments.includes(entry.dir))
  const ids = new Set<string>()
  for (const view of viewsFor(platform)) {
    if (stem && nativeTokens(view).includes(stem)) ids.add(view.id)
    else if (family && family.views.test(view.id)) ids.add(view.id)
  }
  return [...ids]
}

/* ------------------------------------------------------------------ web graph */

const WEB_SRC = `apps/web/src`
const RESOLVE_SUFFIXES = [``, `.ts`, `.tsx`, `.css`, `/index.ts`, `/index.tsx`]

interface WebAttribution {
  /** `module path → the view ids that render it`. */
  views: Map<string, string[]>
  /** Page route files (API handlers excluded) — a route photographed or not. */
  pageRoutes: Set<string>
}

let cachedAttribution: WebAttribution | undefined

/**
 * `module path → the view ids that render it`.
 *
 * Built once per process: walk `apps/web/src`, extract every import specifier,
 * resolve the ones that stay inside the repo, then flood outward from each
 * view's route file (plus its layout ancestors, which draw the sidebar that is
 * in every shot).
 */
function webAttribution(): WebAttribution {
  if (cachedAttribution) return cachedAttribution

  const deps = moduleGraph()
  const routes = routeFiles()
  const attribution = new Map<string, string[]>()
  const pageRoutes = new Set(
    [...routes.values()].map((entry) => entry.file).filter((file) => !file.includes(`/routes/api/`))
  )

  for (const view of VIEWS) {
    const web = view.web ?? (view.webMobile === `inherit` ? undefined : view.webMobile)
    if (!web) continue
    const entries = routeChain(web.route, routes)
    if (entries.length === 0) continue
    for (const module of reachable(entries, deps)) {
      const list = attribution.get(module) ?? []
      list.push(view.id)
      attribution.set(module, list)
    }
  }
  cachedAttribution = { views: attribution, pageRoutes }
  return cachedAttribution
}

/** Only for tests: drop the memoised graph so a fixture repo is re-read. */
export function resetWebAttribution(): void {
  cachedAttribution = undefined
}

function reachable(entries: string[], deps: Map<string, string[]>): Set<string> {
  const seen = new Set<string>()
  const stack = [...entries]
  while (stack.length > 0) {
    const current = stack.pop()!
    if (seen.has(current)) continue
    seen.add(current)
    for (const next of deps.get(current) ?? []) stack.push(next)
  }
  return seen
}

function moduleGraph(): Map<string, string[]> {
  const root = repoRoot()
  const graph = new Map<string, string[]>()
  for (const file of walk(join(root, WEB_SRC))) {
    const rel = file.slice(root.length + 1)
    if (!/\.(ts|tsx)$/.test(rel)) continue
    const edges: string[] = []
    for (const spec of importSpecifiers(readFileSync(file, `utf8`))) {
      const resolved = resolveSpec(spec, rel, root)
      if (resolved) edges.push(resolved)
    }
    graph.set(rel, edges)
  }
  return graph
}

function walk(dir: string): string[] {
  const out: string[] = []
  let entries: string[]
  try {
    entries = readdirSync(dir)
  } catch {
    return out
  }
  for (const name of entries) {
    if (name === `node_modules` || name.startsWith(`.`)) continue
    const full = join(dir, name)
    if (statSync(full).isDirectory()) out.push(...walk(full))
    else out.push(full)
  }
  return out
}

const IMPORT_RE =
  /\bimport\s+["'`]([^"'`]+)["'`]|\bfrom\s+["'`]([^"'`]+)["'`]|\bimport\s*\(\s*["'`]([^"'`]+)["'`]/g

/**
 * Type-only imports, erased before the graph is built.
 *
 * They are not an edge: a type cannot render. And one of them is load-bearing
 * here — `trpc-client.ts` imports the router TYPE from `routes/api/trpc/$.ts`,
 * which would otherwise put every server router, every db helper and every
 * auth lib inside the module set of every page that can call tRPC, i.e. all of
 * them. Erasing type imports keeps a server change honestly reported as "this
 * widened the whole lane" instead of dressing it up as per-view attribution.
 */
const TYPE_IMPORT_RE =
  /\b(?:import|export)\s+type\s+(?:\{[^}]*\}|[A-Za-z_$][\w$]*|\*\s+as\s+[A-Za-z_$][\w$]*)\s+from\s*["'`][^"'`]+["'`]/g

function importSpecifiers(source: string): string[] {
  const out: string[] = []
  for (const match of source.replace(TYPE_IMPORT_RE, ``).matchAll(IMPORT_RE)) {
    const spec = match[1] ?? match[2] ?? match[3]
    if (spec) out.push(spec)
  }
  return out
}

/**
 * A specifier as a graph node: a repo-relative file, `pkg:<name>` for a
 * workspace package, or `undefined` for node_modules and builtins (nothing in
 * the repo can change them, so they are not worth an edge).
 */
function resolveSpec(spec: string, fromRel: RepoPath, root: string): string | undefined {
  const clean = spec.split(`?`)[0]!
  if (clean.startsWith(`@exp/`)) return `pkg:${clean.slice(`@exp/`.length).split(`/`)[0]}`
  let base: string
  if (clean.startsWith(`@/`)) base = `${WEB_SRC}/${clean.slice(2)}`
  else if (clean.startsWith(`.`)) base = normalize(`${dirname(fromRel)}/${clean}`)
  else return undefined
  for (const suffix of RESOLVE_SUFFIXES) {
    const candidate = `${base}${suffix}`
    if (existsSync(join(root, candidate)) && statSync(join(root, candidate)).isFile()) {
      return candidate
    }
  }
  return undefined
}

function normalize(path: string): string {
  const out: string[] = []
  for (const segment of path.split(`/`)) {
    if (segment === `.` || segment === ``) continue
    if (segment === `..`) out.pop()
    else out.push(segment)
  }
  return out.join(`/`)
}

interface RouteEntry {
  file: RepoPath
  parent?: string
}

/**
 * `fullPath → route file + parent`, read out of the generated route tree —
 * the only place that mapping exists, and it is regenerated by the router
 * plugin, so it never drifts from the filesystem.
 */
function routeFiles(): Map<string, RouteEntry> {
  const root = repoRoot()
  const source = readFileSync(join(root, WEB_SRC, `routeTree.gen.ts`), `utf8`)
  const files = new Map<string, string>()
  for (const match of source.matchAll(
    /^import \{ Route as (\w+) \} from ['"]\.\/(routes\/[^'"]+)['"]/gm
  )) {
    const rel = `${WEB_SRC}/${match[2]!}`
    for (const suffix of [`.tsx`, `.ts`]) {
      if (existsSync(join(root, `${rel}${suffix}`))) {
        files.set(match[1]!, `${rel}${suffix}`)
        break
      }
    }
  }

  const byName = new Map<string, RouteEntry>()
  const byPath = new Map<string, RouteEntry>()
  for (const match of source.matchAll(
    /fullPath: '([^']*)'\s*\n\s*preLoaderRoute: typeof (\w+)\s*\n\s*parentRoute: typeof (\w+)/g
  )) {
    const file = files.get(match[2]!)
    if (!file) continue
    const entry: RouteEntry = { file, parent: match[3]! }
    byName.set(match[2]!, entry)
    byPath.set(trimSlash(match[1]!), entry)
  }
  // Parents are named by their import symbol, not their path — keep both keyed
  // in one map so `routeChain` can walk up without a second lookup table.
  for (const [name, entry] of byName) byPath.set(`@${name}`, entry)
  for (const [name, file] of files) {
    if (!byName.has(name)) byPath.set(`@${name}`, { file })
  }
  return byPath
}

function trimSlash(path: string): string {
  return path.length > 1 ? path.replace(/\/+$/, ``) : path
}

/** The route file for a view's URL plus every layout it renders inside. */
function routeChain(route: string, routes: Map<string, RouteEntry>): string[] {
  const wanted = trimSlash(route.split(/[?#]/)[0]!)
  let entry: RouteEntry | undefined
  for (const [key, candidate] of routes) {
    if (key.startsWith(`@`)) continue
    if (routeMatches(key, wanted)) {
      entry = candidate
      break
    }
  }
  if (!entry) return []
  const chain: string[] = []
  let current: RouteEntry | undefined = entry
  const guard = new Set<string>()
  while (current && !guard.has(current.file)) {
    guard.add(current.file)
    chain.push(current.file)
    // A block names its own file by the IMPORT symbol (`FooRouteImport`) but
    // its parent by the ROUTE constant (`FooRoute`) — the same symbol minus the
    // suffix. Try both, or every chain stops at its first layout.
    current = current.parent
      ? (routes.get(`@${current.parent}`) ?? routes.get(`@${current.parent}Import`))
      : undefined
  }
  return chain
}

/** Segment-wise match where a `$param` in the route tree eats any one
 *  segment and a trailing splat (`$`) one or more. */
function routeMatches(pattern: string, route: string): boolean {
  const a = pattern.split(`/`)
  const b = route.split(`/`)
  if (a[a.length - 1] === `$` && b.length >= a.length) {
    return a.slice(0, -1).every((segment, index) => segment.startsWith(`$`) || segment === b[index])
  }
  if (a.length !== b.length) return false
  return a.every((segment, index) => segment.startsWith(`$`) || segment === b[index])
}

/* ------------------------------------------------------------ diff content */

/**
 * The release-bump files and the ONLY lines a bump may move in them (EXP-649).
 *
 * Every release lands the same four files, and each one widened a whole native
 * lane: `build.gradle.kts` carries dependency versions, `Project.swift` targets
 * and resources, `Cargo.toml` gpui itself — so none of them can be IGNORED by
 * path. They are diffed by CONTENT instead: when every changed line on both
 * sides matches one of these patterns the path is dropped, otherwise it widens
 * exactly as before. No catalog view photographs a version string (the only
 * surface that renders one is iOS `AboutView`, which has no catalog entry).
 * `Cargo.lock` is not here — EXP-652 ignores it outright, because every
 * dependency the desktop draws through is pinned in the manifest.
 */
const VERSION_LITERALS: { path: RepoPath; lines: RegExp[] }[] = [
  {
    path: `apps/android/app/build.gradle.kts`,
    lines: [/^\s*versionCode = \d+$/, /^\s*versionName = "[^"]*"$/],
  },
  {
    path: `apps/ios/Project.swift`,
    lines: [/^let appMarketingVersion = "[^"]*"$/, /^let appBuildVersion = "\d+"$/],
  },
  {
    // The `[workspace.package]` line; every dependency in that manifest is
    // written as `name = { version = … }` or `name = "…"`, never bare.
    path: `apps/desktop/Cargo.toml`,
    lines: [/^version = "[^"]*"$/],
  },
]

/**
 * Did `path` change ONLY in its version literals between `before` and `after`?
 * A bump never adds or removes a line, so a line-count change is an instant no.
 */
export function versionOnlyChange(path: RepoPath, before: string, after: string): boolean {
  const rule = VERSION_LITERALS.find((entry) => entry.path === path)
  if (!rule) return false
  const a = before.split(`\n`)
  const b = after.split(`\n`)
  if (a.length !== b.length) return false
  let changed = 0
  for (let i = 0; i < a.length; i++) {
    if (a[i] === b[i]) continue
    changed++
    const literal = rule.lines.some((line) => line.test(a[i]!) && line.test(b[i]!))
    if (!literal) return false
  }
  return changed > 0
}

/** One `@@ -a,b +c,d @@` header of a unified diff. */
export interface Hunk {
  oldStart: number
  oldCount: number
  newStart: number
  newCount: number
}

/** The hunk headers of a unified diff (`-U0` or otherwise). */
export function parseUnifiedHunks(diff: string): Hunk[] {
  const hunks: Hunk[] = []
  for (const match of diff.matchAll(/^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@/gm)) {
    hunks.push({
      oldStart: Number(match[1]),
      oldCount: match[2] === undefined ? 1 : Number(match[2]),
      newStart: Number(match[3]),
      newCount: match[4] === undefined ? 1 : Number(match[4]),
    })
  }
  return hunks
}

const CFG_TEST_RE = /^\s*#\[cfg\(test\)\]\s*$/
const MOD_OPEN_RE = /^\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+\w+\s*\{/
const ATTRIBUTE_RE = /^\s*#\[/

/**
 * The 1-based line where a Rust file's trailing `#[cfg(test)] mod tests { … }`
 * begins, or `undefined` when the file has no such tail or the shape is at all
 * ambiguous (EXP-654).
 *
 * Conservative by construction: the LAST `#[cfg(test)]` must be followed (past
 * blank lines and further attributes) by a `mod … {` line, and a brace count
 * from that line — string and char literals and `//` comments stripped — must
 * reach zero exactly on the file's last non-blank line, so the module really is
 * the tail and nothing that renders sits after it. Anything else keeps the path.
 */
export function inlineTestRegion(source: string): number | undefined {
  const lines = source.split(`\n`)
  let marker = -1
  for (let i = 0; i < lines.length; i++) {
    if (CFG_TEST_RE.test(lines[i]!)) marker = i
  }
  if (marker === -1) return undefined
  let open = marker + 1
  while (open < lines.length && (lines[open]!.trim() === `` || ATTRIBUTE_RE.test(lines[open]!))) {
    open++
  }
  if (open >= lines.length || !MOD_OPEN_RE.test(lines[open]!)) return undefined
  let last = lines.length - 1
  while (last >= 0 && lines[last]!.trim() === ``) last--
  let depth = 0
  for (let i = open; i <= last; i++) {
    const code = lines[i]!
      .replace(/"(?:\\.|[^"\\])*"/g, `""`)
      .replace(/'(?:\\.|[^'\\])'/g, `''`)
      .replace(/\/\/.*$/, ``)
    for (const char of code) {
      if (char === `{`) depth++
      else if (char === `}`) depth--
    }
    if (depth === 0 && i < last) return undefined // the module closed early
    if (depth < 0) return undefined
  }
  if (depth !== 0) return undefined
  return marker + 1
}

/**
 * Does every hunk fall inside the inline test module on the side it touches?
 * The marker line itself counts as inside — editing the attribute is still a
 * test-only change. A side with changed lines but no region keeps the path.
 */
export function rustInlineTestOnly(before: string, after: string, hunks: Hunk[]): boolean {
  if (hunks.length === 0) return false
  const oldRegion = inlineTestRegion(before)
  const newRegion = inlineTestRegion(after)
  for (const hunk of hunks) {
    if (hunk.newCount > 0 && (newRegion === undefined || hunk.newStart < newRegion)) return false
    if (hunk.oldCount > 0 && (oldRegion === undefined || hunk.oldStart < oldRegion)) return false
  }
  return true
}

/* ---------------------------------------------------------------------- git */

/**
 * The subject every refresh run commits under. It is the ONLY marker that says
 * "the whole in-scope store was re-photographed at this tree".
 */
export const CAPTURE_COMMIT_SUBJECT = `chore(shots): refresh app screenshots`

/** What `--since auto` resolved to, and whether anything newer touched the store. */
export interface StoreBaseline {
  /** The commit the scope is computed against. */
  ref: string
  /** Set when a NEWER commit touched `shots/` without being a capture. */
  skipped?: { ref: string; subject: string }
}

/**
 * The baseline `--since auto` computes against: the last commit that CAPTURED
 * the store, not merely the last one that touched it.
 *
 * The difference is load-bearing (EXP-667). A code PR edits `shots/` for plenty
 * of reasons that photograph nothing — deleting a retired lane's webps, landing
 * one new view's shots alongside the feature — and taking such a commit as the
 * baseline reports "0 changed files" for every lane while the rest of the store
 * is stale. That happened: `6a6d3fe26` dropped the ipad webps and added
 * `recent-runs/*`, so `--since auto` skipped all five lanes even though the same
 * commit carried the iOS create-sheet fix whose shot was visibly wrong.
 *
 * Only the refresh automation captures everything in scope, and it commits under
 * `CAPTURE_COMMIT_SUBJECT`, so that subject is the marker. Fail-safe in the same
 * direction as the rest of this module: a partial capture bundled into a feature
 * PR is re-photographed next run and diff-skips to `kept`, which costs seconds —
 * whereas trusting it silently ships a stale image.
 */
export async function storeBaseline(): Promise<StoreBaseline | undefined> {
  const result = await run({
    cmd: [`git`, `log`, `--format=%H%x00%s`, `--`, `shots/`],
    cwd: repoRoot(),
    timeoutMs: 60_000,
  })
  const commits = result.stdout
    .split(`\n`)
    .map((line) => line.trim())
    .filter(Boolean)
    .map((line) => {
      const [ref, ...rest] = line.split(`\0`)
      return { ref: ref!, subject: rest.join(`\0`) }
    })
  return pickStoreBaseline(commits)
}

/**
 * The baseline-picking rule, split out from the git call so it can be tested on
 * a history rather than on whatever this repo happens to look like today.
 *
 * `commits` is newest-first, as `git log` emits it.
 */
export function pickStoreBaseline(
  commits: readonly { ref: string; subject: string }[]
): StoreBaseline | undefined {
  if (commits.length === 0) return undefined

  const index = commits.findIndex((commit) => commit.subject === CAPTURE_COMMIT_SUBJECT)
  // No capture commit in history at all (a fresh store): fall back to the last
  // touch rather than refusing to scope, and say so by reporting no skip.
  if (index === -1) return { ref: commits[0]!.ref }
  return {
    ref: commits[index]!.ref,
    skipped: index === 0 ? undefined : { ref: commits[0]!.ref, subject: commits[0]!.subject },
  }
}

/**
 * The one-line warning both entry points print when `--since auto` stepped OVER
 * a newer `shots/` commit. Without it the baseline is invisible and a scope that
 * came out empty for the wrong reason reads exactly like a quiet product.
 */
export function baselineSkipNote(skipped: { ref: string; subject: string }): string {
  return (
    `baseline is the last capture; ${skipped.ref.slice(0, 8)} touched shots/ more ` +
    `recently without capturing it (${skipped.subject})`
  )
}

/** The baseline's sha alone, for callers that do not report the skip. */
export async function lastStoreCommit(): Promise<string | undefined> {
  return (await storeBaseline())?.ref
}

/**
 * Files that changed since `ref`, working tree included. `--no-renames` on
 * purpose: a rename must list BOTH paths, or the view that rendered the old
 * file is silently dropped from the scope.
 */
export async function changedSince(ref: string): Promise<RepoPath[]> {
  const result = await run({
    cmd: [`git`, `diff`, `--name-only`, `--no-renames`, ref],
    cwd: repoRoot(),
    timeoutMs: 120_000,
  })
  if (result.code !== 0) {
    throw new Error(`git diff against ${ref} failed: ${result.stderr.trim() || `exit ${result.code}`}`)
  }
  return result.stdout
    .split(`\n`)
    .map((line) => line.trim())
    .filter(Boolean)
}

/**
 * View ids whose catalog entry differs from `ref`. A view the base revision
 * never had counts as changed, which is how a merged PR's new view gets its
 * first shot.
 */
export async function catalogChangesSince(ref: string): Promise<string[]> {
  const result = await run({
    cmd: [`git`, `show`, `${ref}:${CATALOG_FILE}`],
    cwd: repoRoot(),
    timeoutMs: 60_000,
  })
  const current = VIEWS
  if (result.code !== 0) return current.map((view) => view.id) // no baseline: take all
  let before: View[]
  try {
    before = (JSON.parse(result.stdout) as { views: View[] }).views ?? []
  } catch {
    return current.map((view) => view.id)
  }
  const previous = new Map(before.map((view) => [view.id, JSON.stringify(view)]))
  return current
    .filter((view) => previous.get(view.id) !== JSON.stringify(view))
    .map((view) => view.id)
}

/** `git show ref:path`, or undefined when the base revision has no such file. */
async function blobAt(ref: string, path: RepoPath): Promise<string | undefined> {
  const result = await run({
    cmd: [`git`, `show`, `${ref}:${path}`],
    cwd: repoRoot(),
    timeoutMs: 60_000,
  })
  return result.code === 0 ? result.stdout : undefined
}

/** The working-tree text, or undefined when the path was deleted. */
function workingText(path: RepoPath): string | undefined {
  try {
    return readFileSync(join(repoRoot(), path), `utf8`)
  } catch {
    return undefined
  }
}

/**
 * The paths among `changedFiles` whose diff since `ref` proves they draw
 * nothing: a version-only release bump (EXP-649) or a Rust file changed only
 * inside its trailing `#[cfg(test)]` module (EXP-654). Every check fails
 * CLOSED — a missing base blob, a deleted file, an odd shape — because the
 * fallback for anything unexplained is the widen, never the drop.
 */
export async function contentDropsSince(
  ref: string,
  changedFiles: RepoPath[]
): Promise<ContentDrop[]> {
  const drops: ContentDrop[] = []
  for (const path of changedFiles) {
    if (IGNORED.some((rule) => rule.test(path))) continue // already dropped by path
    const versioned = VERSION_LITERALS.some((entry) => entry.path === path)
    const rust = /^apps\/desktop\/.*\.rs$/.test(path)
    if (!versioned && !rust) continue
    const [before, after] = [await blobAt(ref, path), workingText(path)]
    if (before === undefined || after === undefined) continue
    if (versioned) {
      if (versionOnlyChange(path, before, after)) drops.push({ path, why: `version-only bump` })
      continue
    }
    const diff = await run({
      cmd: [`git`, `diff`, `-U0`, `--no-renames`, ref, `--`, path],
      cwd: repoRoot(),
      timeoutMs: 60_000,
    })
    if (diff.code !== 0) continue
    if (rustInlineTestOnly(before, after, parseUnifiedHunks(diff.stdout))) {
      drops.push({ path, why: `only its inline #[cfg(test)] module changed` })
    }
  }
  return drops
}

/** Everything the CLI does, so `capture-all` can reuse it in-process. */
export async function scopeSince(
  ref: string,
  platforms: readonly Platform[]
): Promise<AffectedScope> {
  const [changedFiles, catalogChanges] = await Promise.all([
    changedSince(ref),
    catalogChangesSince(ref),
  ])
  const contentIgnored = await contentDropsSince(ref, changedFiles)
  return affectedScope({ changedFiles, platforms, catalogChanges, contentIgnored })
}

/* ---------------------------------------------------------------------- main */

async function main(): Promise<number> {
  const argv = process.argv.slice(2)
  const flag = (name: string): string | undefined => {
    const index = argv.indexOf(`--${name}`)
    return index === -1 ? undefined : argv[index + 1]
  }
  const requested = flag(`platform`)
    ?.split(`,`)
    .map((value) => value.trim())
    .filter(Boolean) as Platform[] | undefined
  const platforms = requested ?? [...PLATFORMS]
  const unknown = platforms.filter((platform) => !PLATFORMS.includes(platform))
  if (unknown.length > 0) throw new Error(`unknown platform(s): ${unknown.join(`, `)}`)

  const sinceFlag = flag(`since`)
  const explicit = sinceFlag && sinceFlag !== `auto` ? sinceFlag : undefined
  const baseline = explicit ? undefined : await storeBaseline()
  const ref = explicit ?? baseline?.ref
  if (!ref) {
    throw new Error(`no --since given and nothing has ever been committed under shots/`)
  }
  const scope = await scopeSince(ref, platforms)

  if (argv.includes(`--json`)) {
    console.log(
      JSON.stringify(
        {
          since: ref,
          skippedStoreCommit: baseline?.skipped,
          platforms: Object.fromEntries(scope.byPlatform),
          views: [...new Set([...scope.byPlatform.values()].flat())].sort(),
          changed: scope.changed.length,
          broad: scope.broad.map((entry) => ({
            path: entry.path,
            platforms: entry.platforms,
            why: entry.why,
          })),
          contentIgnored: scope.contentIgnored,
        },
        undefined,
        2
      )
    )
    return 0
  }

  console.log(
    `shots: ${scope.changed.length} changed file(s) since ${ref.slice(0, 8)}` +
      ` (${scope.ignored.length} ignored)`
  )
  if (baseline?.skipped) console.log(`  ${baselineSkipNote(baseline.skipped)}`)
  for (const [platform, views] of scope.byPlatform) {
    console.log(
      `  ${platform.padEnd(12)}${views.length === 0 ? `(nothing — skip this lane)` : `${views.length}/${viewsFor(platform).length}: ${views.join(`, `)}`}`
    )
  }
  const widened = dedupeBroad(scope.broad)
  if (widened.length > 0) {
    console.log(`\nwidened to whole lanes:`)
    for (const entry of widened) {
      console.log(`  ${entry.path} → ${entry.platforms.join(`, `)} (${entry.why})`)
    }
  }
  if (scope.contentIgnored.length > 0) {
    console.log(`\ndropped by content:`)
    for (const drop of scope.contentIgnored) console.log(`  ${drop.path} — ${drop.why}`)
  }
  return 0
}

function dedupeBroad(broad: AffectedScope[`broad`]): AffectedScope[`broad`] {
  const seen = new Set<string>()
  return broad.filter((entry) => {
    const key = `${entry.path}|${entry.platforms.join(`,`)}`
    if (seen.has(key)) return false
    seen.add(key)
    return true
  })
}

if (import.meta.main) {
  try {
    process.exit(await main())
  } catch (error) {
    console.error(`shots:affected: ${error instanceof Error ? error.message : String(error)}`)
    process.exit(1)
  }
}
