/**
 * The desktop IDE capture lane (EXP-566): macOS, and Linux in a hidden Xvfb
 * (#EXP-2825, `desktop-xvfb.ts`; the same steps with X tools for macOS' own).
 *
 * The other three clients photograph themselves: Playwright drives the browser,
 * XCTest and Espresso drive the natives. The gpui desktop app has no UI-test
 * harness, and synthesising clicks into it is exactly the kind of flaky
 * machinery this store exists to avoid. So the app is driven the way it already
 * supports being driven — the DEV env vars in `src/desktop-env.md` — and the
 * screenshot is taken from OUTSIDE, by macOS:
 *
 *   1. mint a session token from the demo credentials (`EXP_DEV_TOKEN`),
 *   2. per view: the run's throwaway `EXP_DATA_DIR`, the drive vars, a pinned
 *      window size, a fresh `EXP_DEV_READY_FILE`, spawn the release binary,
 *   3. poll System Events (by pid) until the app has a window (its rect: the
 *      Accessibility query is the stable one),
 *   4. wait for the app to WRITE its ready file (EXP-633): every shape Live,
 *      the session synced, the requested dialog settled. This replaced a fixed
 *      six-second sleep that was simultaneously too long for a settings pane
 *      and too short for a cold Electric — the app now says when it is ready,
 *      and `anchorDelayMs` is only the last frame of layout on top,
 *   5. raise the window and photograph THE WINDOW (`screencapture -o -l<id>`,
 *      the id from CGWindowList by pid, flattened onto black like the store's
 *      corners): a macOS alert or dialog sitting over it stays out of the
 *      shot. `SHOTS_DESKTOP_CAPTURE=rect` (or no window id) falls back to the
 *      screen rect, `-R<x,y,w,h>`,
 *   6. gate on luminance variance: a flat dark rectangle means the window was
 *      caught before first paint, so retry once with more settle time,
 *   7. kill the app; the data dir is wiped once per RUN, not per view.
 *
 * The throwaway `EXP_DATA_DIR` is not paranoia — the docs are explicit that
 * `EXP_DEV_SERVER`+`EXP_DEV_TOKEN` PERSIST the injected account, so a run
 * without it rewrites the developer's real signed-in state and remembered
 * window size. ONE dir per run (not per view) keeps the app's device identity
 * stable, so a full lane registers a single synced `devices` row instead of
 * twenty ghost machines named after the host.
 *
 * The app is built only when this checkout has no binary of its own (a fresh
 * clone, an edit since the last build): `cargo build --release -p app`, which
 * an up-to-date target dir answers in seconds. `--app-binary` names one and
 * is never rebuilt.
 */
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  rmSync,
  statSync,
  writeFileSync,
} from "node:fs"
import { tmpdir } from "node:os"
import { dirname, join } from "node:path"
import { viewsFor, type DesktopCapture, type DesktopDrive } from "@exp/view-catalog"
// The demo identity lives in ONE place (apps/web/scripts/screenshot-demo.ts) so
// the seed, the relay stub and every capture lane sign in as the same user. It
// is a dependency-free constants module; importing it beats a copy that drifts.
import {
  DEMO_EMAIL,
  DEMO_PASSWORD,
  NEWCOMER_EMAIL,
  NEWCOMER_PASSWORD,
  STARTER_EMAIL,
  STARTER_PASSWORD,
} from "../../../apps/web/scripts/screenshot-demo.ts"
import sharp from "sharp"
import { luminanceVariance } from "./encode.ts"
import { XvfbScreen, xvfbMissing } from "./desktop-xvfb.ts"
import { missingPlaceholder, resolveDriveValue, type DemoIds } from "./ids.ts"
import { killChild, run, sleep, track, type Child } from "./lib/proc.ts"
import { sessionManifestAdd } from "./lib/session-manifest.ts"
import { captureDbEnv, sharedDevDbArgs } from "./capture-db.ts"
import { rawShotPath, repoRoot } from "./paths.ts"
import { buildRepoFixture } from "./repo-fixture.ts"

/** `[[bin]] name` of `apps/desktop/crates/app` — also the CGWindow owner name. */
export const DEFAULT_PROCESS_NAME = `exp-desktop`
export const DEFAULT_BINARY = `apps/desktop/target/release/${DEFAULT_PROCESS_NAME}`
/** What the desktop app talks to. The vite dev server, not the Caddy proxy; `SHOTS_DEV_URL` overrides it (an isolated stack beside the shared one). */
export const DEFAULT_BASE_URL = process.env.SHOTS_DEV_URL ?? `http://localhost:5173`
/**
 * EXP-1654: the origin the WEB lane photographs (`capture:views`' base URL:
 * `CAPTURE_BASE_URL`, else the Caddy proxy). The app still talks to
 * `DEFAULT_BASE_URL`; this is only what it PRINTS (`EXP_DEV_PUBLIC_URL`: the
 * MCP endpoint, the server install one-liner), so desktop and web show the
 * same URL instead of the vite port.
 */
export const PUBLIC_URL = (
  process.env.CAPTURE_BASE_URL?.trim() ||
  process.env.SHOTS_PROXY_URL?.trim() ||
  `https://localhost:3000`
).replace(/\/+$/, ``)
/** `PLATFORM_FRAME.desktop` is 1800×1125 — this @2x source scales exactly onto it. */
export const WINDOW_SIZE = `1440x900`
/**
 * The capture app needs a demo-plausible name: it labels this machine (the
 * launch picker's "This device" line, the relay presence) from the OS
 * hostname, and `api::users::hostname()` reads the HOSTNAME env var first —
 * without this, desktop shots would carry the developer's real machine name.
 * EXP-1654: it no longer registers a `devices` row (`EXP_DEV_NO_REGISTER`).
 */
export const DEVICE_HOSTNAME = `Alex's Mac mini`
/**
 * The prompt the dev shell renders in the `terminal` view. `HOSTNAME` above is
 * not enough: the shell is a real login shell on a real PTY, so `%m` in the
 * user's own prompt resolves through `gethostname(2)` and ignores the env var
 * — the committed shot carried `<developer>@<their-macbook>` verbatim, the
 * same class of leak as the username-free `--repos-root` rule in
 * `shots/README.md`. Pinning it also makes the frame deterministic: whatever a
 * developer's `.zshrc` does (git status in the prompt, a greeting, a theme)
 * would otherwise land in the store.
 */
export const SHELL_PROMPT = `alex@mac %1~ %# `
/** The same prompt for bash, the dev shell of a Linux machine without zsh. */
export const BASH_PROMPT = `alex@mac \\W % `
/**
 * Quiet time AFTER the app signalled ready — the last frame of layout, not a
 * sync wait. It used to be 6s of blind sleep with the catalog pushing some
 * views to 2.5s on top; the ready handshake below replaced all of that, so the
 * default is now small on purpose (EXP-633).
 */
export const DEFAULT_ANCHOR_DELAY_MS = 900
const WINDOW_TIMEOUT_MS = 60_000
const WINDOW_POLL_MS = 500
/**
 * How long the app gets to reach a photographable state after its window
 * appears. Generous because it covers a COLD Electric: the first launch of a
 * run streams all 19 shapes from offset -1. Anything slower than this is not a
 * slow machine, it is a stack that will never come up (a stopped Electric, an
 * unseeded instance), and failing loudly beats a skeleton PNG.
 */
const READY_TIMEOUT_MS = 90_000
const READY_POLL_MS = 250
/** Mean per-channel stdev below this is an unpainted window, not a screen. */
const FLAT_IMAGE_STDEV = 6
const FLAT_RETRY_EXTRA_MS = 4_000


export interface CaptureDesktopOptions {
  ids: DemoIds
  /** Restrict to these view ids. */
  viewIds?: readonly string[]
  binary?: string
  processName?: string
  baseUrl?: string
  dryRun?: boolean
  /**
   * Directory to use as the app's repos-&-worktrees root, in the app's own
   * `<repos_root>/<owner>/<name>` layout. The repo-backed views (files,
   * source-control, terminal, the desktop launcher) read the clone straight off
   * disk, so pointing this at a prepared checkout is the whole difference
   * between a file tree and "This repository is not cloned yet." EXP-1558:
   * unset = the lane builds its own fixture (`repo-fixture.ts`), the same
   * tree, history and worktrees on every Mac.
   */
  reposRoot?: string
  /**
   * VAPP-127: capture these screens INSTEAD of the catalog's views (the
   * eval lane): `viewId` names the raw file, `screen` is the
   * `EXP_DEV_SCREEN` value, `env` layers on top.
   */
  targets?: readonly { viewId: string; screen: string; env?: Record<string, string> }[]
}

export interface DesktopShotResult {
  viewId: string
  state: `captured` | `skipped` | `failed`
  file?: string
  reason?: string
}

export interface CaptureDesktopResult {
  shots: DesktopShotResult[]
  failures: number
}

/** Which screen the lane photographs on a platform (#EXP-2825). */
export type DesktopScreenKind = `macos` | `xvfb`

export function desktopScreenKind(platform: NodeJS.Platform = process.platform): DesktopScreenKind | undefined {
  if (platform === `darwin`) return `macos`
  // Never the person's live session: always a hidden display of our own.
  if (platform === `linux`) return `xvfb`
  return undefined
}

/** Can this machine take desktop captures? Checked once, in the preflight. */
export async function desktopCaptureAllowed(
  platform: NodeJS.Platform = process.platform
): Promise<{ ok: true } | { ok: false; message: string }> {
  const kind = desktopScreenKind(platform)
  if (kind === `macos`) return screenRecordingAllowed()
  if (kind === `xvfb`) {
    const missing = await xvfbMissing()
    return missing ? { ok: false, message: missing } : { ok: true }
  }
  return { ok: false, message: `desktop captures need macOS (screencapture + System Events) or Linux (Xvfb)` }
}

/** The screen the app opens on and how its window is photographed. */
interface DesktopScreen {
  /** The environment the app starts from, before the lane's own variables. */
  appEnv(): Record<string, string | undefined>
  /** The app's login shell ($SHELL, also what the Tools pane prints). */
  shell: string
  windowRect(pid: number): Promise<string | undefined>
  raise(pid: number): Promise<void>
  parkPointer(rect: string): Promise<void>
  shoot(pid: number, rect: string, out: string): Promise<void>
  stop(): Promise<void>
}

const MAC_SCREEN: DesktopScreen = {
  appEnv: () => process.env,
  shell: `/bin/zsh`,
  windowRect: macWindowRect,
  raise: raiseWindow,
  parkPointer,
  shoot: shootWindow,
  stop: async () => {},
}

async function openScreen(): Promise<DesktopScreen> {
  if (desktopScreenKind() !== `xvfb`) return MAC_SCREEN
  const xvfb = await XvfbScreen.start()
  console.log(`[desktop] hidden display ${xvfb.display} (Xvfb)`)
  const zsh = existsSync(`/bin/zsh`)
  if (!zsh) xvfb.writeBashPrompt(BASH_PROMPT)
  return {
    appEnv: () => xvfb.appEnv(),
    shell: zsh ? `/bin/zsh` : `/bin/bash`,
    windowRect: (pid) => xvfb.windowRect(pid),
    raise: (pid) => xvfb.raise(pid),
    parkPointer: () => xvfb.parkPointer(),
    shoot: (_pid, rect, out) => xvfb.shoot(rect, out),
    stop: () => xvfb.stop(),
  }
}

/**
 * Can this process take screenshots at all?
 *
 * macOS gates `screencapture` behind the Screen Recording permission, and a
 * DENIED capture still exits 0 — it just writes a picture of the desktop
 * wallpaper. Probing with a 1×1 grab and checking the file exists is the only
 * cheap signal, so this is checked once in preflight rather than discovered
 * forty screenshots later.
 */
async function screenRecordingAllowed(): Promise<
  { ok: true } | { ok: false; message: string }
> {
  const grantMessage = [
    `macOS Screen Recording is not granted to this terminal.`,
    `  Grant it in System Settings → Privacy & Security → Screen & System Audio Recording,`,
    `  tick the app running this command (Terminal / iTerm / your editor), then RESTART that app —`,
    `  the permission is only picked up on a fresh launch.`,
  ].join(`\n`)

  // The authoritative check is the TCC API itself: a permission-DENIED
  // \`screencapture\` still exits 0 and writes a wallpaper-only image, so a
  // capture probe passes exactly the case this preflight exists to catch.
  // Neither JXA nor a shipped helper can reach CGPreflightScreenCaptureAccess,
  // but the system python3 can dlopen CoreGraphics directly.
  const tcc = await run({
    cmd: [
      `python3`,
      `-c`,
      `import ctypes; cg = ctypes.CDLL('/System/Library/Frameworks/CoreGraphics.framework/CoreGraphics'); print('granted' if cg.CGPreflightScreenCaptureAccess() else 'denied')`,
    ],
    timeoutMs: 15_000,
  })
  if (tcc.code === 0) {
    const verdict = tcc.stdout.trim()
    if (verdict === `granted`) return { ok: true }
    if (verdict === `denied`) return { ok: false, message: grantMessage }
  }

  // No python3 (or the dlopen failed): fall back to the capture probe, which
  // at least catches a hard failure — but it CANNOT distinguish "denied but
  // photographing wallpaper", so say so.
  const probe = join(mkdtempSync(join(tmpdir(), `exp-shots-probe-`)), `probe.png`)
  try {
    const result = await run({ cmd: [`screencapture`, `-x`, `-R0,0,1,1`, probe], timeoutMs: 15_000 })
    if (result.code === 0 && existsSync(probe)) {
      console.warn(
        `[desktop] warning: could not query the Screen Recording permission directly ` +
          `(python3 unavailable) — if every shot comes out as wallpaper, see the grant steps in shots/README.md`
      )
      return { ok: true }
    }
    return { ok: false, message: `screencapture failed (exit ${result.code}). ${grantMessage}` }
  } finally {
    rmSync(dirname(probe), { recursive: true, force: true })
  }
}

/**
 * Which seeded identity a wizard drive signs in as (EXP-725): the team
 * sub-pages need an account with NO team, the invite and devices steps one
 * whose team exists but has no board (the wizard resumes past the team step).
 */
function onboardingIdentity(drive: DesktopDrive): `newcomer` | `starter` {
  if (drive.kind !== `onboarding`) return `newcomer`
  return drive.value === `invite` || drive.value === `devices` ? `starter` : `newcomer`
}

/**
 * Sign a capture identity in and return a session token for `EXP_DEV_TOKEN`.
 *
 * Defaults to the demo user; the onboarding drives pass the NEWCOMER instead,
 * because the wizard only renders for an account with no team.
 *
 * Better Auth requires a same-origin `Origin` header on the sign-in endpoint,
 * and the capture host may be talking to the Caddy proxy over a self-signed
 * cert — hence the explicit header and the relaxed TLS.
 */
export async function mintSessionToken(
  baseUrl: string,
  email: string = DEMO_EMAIL,
  password: string = DEMO_PASSWORD
): Promise<string> {
  const response = await fetch(`${baseUrl}/api/auth/sign-in/email`, {
    method: `POST`,
    headers: { "content-type": `application/json`, origin: baseUrl },
    body: JSON.stringify({ email, password }),
    // Bun-only fetch option; the demo instance may sit behind Caddy's
    // self-signed dev certificate.
    tls: { rejectUnauthorized: false },
    // EXP-1267: a wedged server fails the lane in seconds, not never.
    signal: AbortSignal.timeout(15_000),
  }).catch((error: unknown) => {
    throw new Error(
      `sign-in for ${email} at ${baseUrl} got no answer (${error instanceof Error ? error.message : String(error)}) — is the server up?`
    )
  })
  if (!response.ok) {
    throw new Error(
      `sign-in failed (${response.status} ${response.statusText}) for ${email} at ${baseUrl} — has \`bun run seed:screenshots\` been run against this instance?`
    )
  }
  const body = (await response.json()) as { token?: string }
  if (body.token) return body.token
  // Older Better Auth builds only set the cookie; the desktop accepts either.
  const cookie = response.headers.get(`set-cookie`) ?? ``
  const match = cookie.match(/better-auth\.session_token=([^;]+)/)
  if (match) return decodeURIComponent(match[1]!)
  throw new Error(`sign-in returned neither a token nor a session cookie`)
}

/**
 * Is `token` still a live session?
 *
 * The lane mints once and then launches the app dozens of times, so a reseed
 * midway through rotates the demo user out from under it — `dev_inject_session`
 * then fails its validation, the shell renders the login pane, and every
 * remaining view is photographed as a sign-in card under the right filename.
 * That failure is invisible in the output (the window appears, it is not flat,
 * the capture "succeeds"), which is exactly why it is checked explicitly.
 */
export async function sessionValid(baseUrl: string, token: string): Promise<boolean> {
  return (await sessionMember(baseUrl, token)) !== null
}

/** The user id a session token signs in, null when it does not validate. */
export async function sessionMember(baseUrl: string, token: string): Promise<string | null> {
  try {
    const response = await fetch(`${baseUrl}/api/auth/get-session`, {
      headers: { authorization: `Bearer ${token}`, origin: baseUrl },
      tls: { rejectUnauthorized: false },
      signal: AbortSignal.timeout(15_000),
    })
    if (!response.ok) return null
    const body = (await response.json()) as { user?: { id?: string } } | null
    return body?.user?.id ?? null
  } catch {
    return null
  }
}

/** #EXP-1886: moved to @exp/view-catalog (web mirrors it, #EXP-1891). */
export { desktopWaitsForFeed } from "@exp/view-catalog"

/** Translate a catalog drive into the app's dev env vars. */
export function driveEnv(
  drive: DesktopDrive,
  ids: DemoIds
): { env: Record<string, string> } | { skip: string } {
  if (drive.kind === `manual`) {
    return { skip: `no automated path — capture it with \`--manual <view-id>\`` }
  }
  // Nothing to set: the ABSENCE of EXP_DEV_SERVER/EXP_DEV_TOKEN is what leaves
  // the app signed out, and `captureOne` gets there via `signedOut`.
  if (drive.kind === `login`) return { env: {} }
  // The wizard is not a screen the shell routes to — it renders INSTEAD of the
  // shell, for an account that has not finished onboarding. `captureOne`
  // supplies the rest of that shape (wizard identity token, scratch data dir,
  // no EXP_SKIP_ONBOARDING).
  if (drive.kind === `onboarding`) return { env: { EXP_DEV_ONBOARDING: drive.value } }
  const value = resolveDriveValue(drive.value, ids)
  if (value === undefined) {
    return { skip: `unresolved placeholder ${missingPlaceholder(drive.value, ids)} — reseed?` }
  }
  switch (drive.kind) {
    case `tool`:
      return { env: { EXP_DEV_TOOL: value } }
    case `settings`:
      return { env: { EXP_DEV_SCREEN: `settings`, EXP_DEV_SETTINGS: value } }
    case `dialog`:
      // Every desktop dialog is a real OS window centred over the opener
      // (EXP-284), so it lands inside the main window's rect and the existing
      // window capture picks it up unchanged. The catalog pairs the spec with
      // whatever rail/screen belongs behind it via `desktop.env`.
      return { env: { EXP_DEV_DIALOG: value } }
    case `screen`: {
      const env: Record<string, string> = { EXP_DEV_SCREEN: value }
      // Pair the rail with the centre view, the way the app opens them itself:
      // a chat with Support. (Reviews stopped being a rail tool in EXP-706,
      // and the Agent composer stands alone since EXP-923 — its Recent runs
      // live behind the history button, never beside it.)
      if (value.startsWith(`support:`)) env.EXP_DEV_TOOL = `support`
      return { env }
    }
  }
}

/**
 * Resolve `$placeholders` in a view's extra `desktop.env`.
 *
 * The same substitution the DRIVE gets, because the two are interchangeable in
 * practice: `board-empty` is `tool:board` plus `EXP_DEV_BOARD_ID=$emptyBoard`,
 * and an unresolved id there is exactly as silently wrong as one in the drive —
 * the app ignores the malformed value and photographs the DEFAULT board under
 * the empty board's filename.
 */
export function resolveEnv(
  env: Record<string, string>,
  ids: DemoIds
): { env: Record<string, string> } | { skip: string } {
  const out: Record<string, string> = {}
  for (const [key, raw] of Object.entries(env)) {
    const value = resolveDriveValue(raw, ids)
    if (value === undefined) {
      return { skip: `unresolved placeholder ${missingPlaceholder(raw, ids)} in ${key} — reseed?` }
    }
    out[key] = value
  }
  return { env: out }
}

/** Everything one view's launch adds to the environment, placeholders resolved. */
function resolveDesktopVars(
  desktop: DesktopCapture,
  ids: DemoIds
): { env: Record<string, string> } | { skip: string } {
  const drive = driveEnv(desktop.drive, ids)
  if (`skip` in drive) return drive
  const extra = resolveEnv(desktop.env ?? {}, ids)
  if (`skip` in extra) return extra
  return { env: { ...drive.env, ...extra.env } }
}

/**
 * Delete the `devices` rows this lane just registered.
 *
 * Every launch announces itself, and a fresh data dir means a fresh device id,
 * so one run adds one machine to the demo team PERMANENTLY. Two runs later the
 * Agents screen, the Add-server dialog and the launcher's device picker all
 * photograph a fleet of identical ghosts. Best-effort: a failure here costs the
 * next run a stray row, never this run's shots.
 */
async function pruneStrayDevices(): Promise<void> {
  await captureHelper(`screenshots:prune-devices`, `prune stray device rows`)
}

/**
 * #EXP-2424: clear the capture identities' composer drafts before a launch.
 * Drafts are synced rows, so the text a capture types (`/`, `Explain #`)
 * came back in the next view that opened the same composer: the lane
 * photographed `//` with no `/` menu and `Explain #Explain #/`.
 */
async function clearComposerDrafts(): Promise<void> {
  await captureHelper(`screenshots:clear-drafts`, `clear composer drafts`)
}

/** One `apps/web` capture helper against the capture DB; best-effort. */
async function captureHelper(script: string, what: string): Promise<void> {
  try {
    const result = await run({
      cmd: [`bun`, `run`, script, ...sharedDevDbArgs(process.env)],
      cwd: join(repoRoot(), `apps/web`),
      env: captureDbEnv(),
      timeoutMs: 60_000,
    })
    const line = result.stdout.trim().split(`\n`).at(-1)
    if (line) console.log(`[desktop] ${line}`)
  } catch (error) {
    console.warn(`[desktop] could not ${what}: ${error instanceof Error ? error.message : String(error)}`)
  }
}

/** Capture every desktop view the catalog drives automatically. */
export async function captureDesktop(
  options: CaptureDesktopOptions
): Promise<CaptureDesktopResult> {
  const baseUrl = options.baseUrl ?? DEFAULT_BASE_URL
  const processName = options.processName ?? DEFAULT_PROCESS_NAME
  const binary = options.dryRun ? resolveBinary(options.binary) : await ensureBinary(options.binary)
  const wanted = options.viewIds ? new Set(options.viewIds) : undefined
  const shots: DesktopShotResult[] = []

  const views: { id: string; desktop?: DesktopCapture }[] = options.targets
    ? options.targets.map((t) => ({ id: t.viewId, desktop: { drive: { kind: `screen`, value: t.screen }, env: t.env } as DesktopCapture }))
    : viewsFor(`desktop`).filter((view) => !wanted || wanted.has(view.id))
  if (views.length === 0) return { shots, failures: 0 }

  if (options.dryRun) {
    for (const view of views) {
      const resolved = resolveDesktopVars(view.desktop as DesktopCapture, options.ids)
      shots.push(
        `skip` in resolved
          ? { viewId: view.id, state: `skipped`, reason: resolved.skip }
          : {
              viewId: view.id,
              state: `skipped`,
              reason: `dry run: ${describe(resolved.env)}`,
            }
      )
    }
    return { shots, failures: 0 }
  }

  // Before AND after: an older build (or a run before EXP-1654's
  // `EXP_DEV_NO_REGISTER`) left registrations behind, and the fleet in every
  // machines-band shot has to be exactly the seed's, as on web and the natives.
  await pruneStrayDevices()

  // EXP-1558: no repos root given = the deterministic fixture clone, not
  // whatever this Mac happens to have checked out.
  const reposRoot = options.reposRoot ?? buildRepoFixture()
  console.log(`[desktop] repos root: ${reposRoot}${options.reposRoot ? `` : ` (the repo fixture)`}`)
  // Signed-out views get their OWN dirs — see `signedOut`. Tracked so an abort
  // cannot leave them behind.
  const scratchDirs: string[] = []
  // One `ZDOTDIR` per run, cleaned up with the data dirs below.
  const zdotdir = makeShellRcDir()
  scratchDirs.push(zdotdir)

  let token = await mintSessionToken(baseUrl)
  const member = await sessionMember(baseUrl, token)
  if (member === null) {
    throw new Error(
      `the freshly minted session for ${DEMO_EMAIL} does not validate at ${baseUrl} — the instance is not the one that was seeded`
    )
  }
  // One data dir per RUN: a stable device identity across the lane's launches.
  const dataDir = makeDataDir(reposRoot, member)
  // Minted on first use, and only if an onboarding view is in scope: most runs
  // never touch the wizard, and a lane that does not need them should not
  // fail because the seed predates it. Two wizard identities (EXP-725): the
  // team-less NEWCOMER for the team sub-pages, the STARTER (owner of a
  // board-less team) for the invite and devices steps the wizard resumes at.
  const wizardTokens: Partial<Record<`newcomer` | `starter`, string>> = {}
  let screen: DesktopScreen | undefined

  try {
   screen = await openScreen()
   for (const view of views) {
    const desktop = view.desktop as DesktopCapture
    const kind = desktop.drive.kind
    // A signed-out launch must not reuse the lane's data dir: the app persists
    // its injected account there, so it would come up SIGNED IN and photograph
    // the shell under a login filename. The wizard needs its own for the same
    // reason PLUS one more — the run's dir already completed onboarding.
    const signedOut = kind === `login`
    const onboarding = kind === `onboarding`

    // Re-check before every launch: a reseed between two views would otherwise
    // photograph the login pane for the rest of the lane (see sessionValid).
    if (!signedOut && !(await sessionValid(baseUrl, token))) {
      console.warn(`[desktop] session went stale (reseed?) — re-minting`)
      token = await mintSessionToken(baseUrl)
      if (!(await sessionValid(baseUrl, token))) {
        throw new Error(
          `session for ${DEMO_EMAIL} will not validate at ${baseUrl}; every remaining view would photograph the sign-in pane`
        )
      }
    }

    const resolved = resolveDesktopVars(desktop, options.ids)
    if (`skip` in resolved) {
      shots.push({ viewId: view.id, state: `skipped`, reason: resolved.skip })
      console.log(`[desktop] ${view.id}: skipped — ${resolved.skip}`)
      continue
    }

    const wizardIdentity = onboarding ? onboardingIdentity(desktop.drive) : undefined
    if (wizardIdentity && wizardTokens[wizardIdentity] === undefined) {
      const [email, password] =
        wizardIdentity === `starter`
          ? [STARTER_EMAIL, STARTER_PASSWORD]
          : [NEWCOMER_EMAIL, NEWCOMER_PASSWORD]
      try {
        wizardTokens[wizardIdentity] = await mintSessionToken(baseUrl, email, password)
      } catch (error) {
        const reason = `no ${email} session: ${error instanceof Error ? error.message : String(error)}`
        shots.push({ viewId: view.id, state: `skipped`, reason })
        console.log(`[desktop] ${view.id}: skipped — ${reason}`)
        continue
      }
    }

    // EXP-725: the wizard's devices step lists the account's OWN machines, and
    // every wizard launch before this one registered a ghost on its scratch
    // data dir (same hostname, so identical rows). Prune first, so the shot
    // shows exactly one machine — the one this launch registers.
    if (desktop.drive.kind === `onboarding` && desktop.drive.value === `devices`) {
      await pruneStrayDevices()
    }
    // #EXP-2424: every launch starts on empty composers, whatever an earlier
    // view (or another lane on this instance) typed.
    await clearComposerDrafts()

    try {
      const file = await captureOne({
        screen,
        viewId: view.id,
        binary,
        processName,
        baseUrl,
        token: wizardIdentity ? wizardTokens[wizardIdentity]! : token,
        teamId: options.ids.teamId,
        dataDir:
          signedOut || onboarding
            ? scratchDirs[scratchDirs.push(makeDataDir(reposRoot)) - 1]!
            : dataDir,
        // The view's own `env` layers on top: a drive says WHERE the app opens,
        // these say what else is already open when it gets there.
        driveVars: resolved.env,
        zdotdir,
        shellCwd: reposRoot,
        anchorDelayMs: desktop.anchorDelayMs ?? DEFAULT_ANCHOR_DELAY_MS,
        signedOut,
        onboarding,
      })
      shots.push({ viewId: view.id, state: `captured`, file })
    } catch (error) {
      const reason = error instanceof Error ? error.message : String(error)
      shots.push({ viewId: view.id, state: `failed`, reason })
      console.error(`[desktop] ${view.id}: FAILED — ${reason}`)
    }
   }
  } finally {
    await screen?.stop()
    // A mint failure or a stale session throws straight past the loop; without
    // this the run leaves an `exp-shots-desktop-*` dir (with a persisted
    // account in it) behind in tmp every time.
    for (const dir of [dataDir, ...scratchDirs]) {
      rmSync(dir, { recursive: true, force: true })
    }
    await pruneStrayDevices()
  }
  return { shots, failures: shots.filter((shot) => shot.state === `failed`).length }
}

/**
 * A throwaway app data dir with a settings.json the app merges over its
 * defaults on load (camelCase, every field optional): `reposRoot` moves the
 * repos root, and `changelogSeenId` = the head changelog entry pre-dismisses
 * the sidebar "What's new" card, the same dismissed state the web lane seeds
 * (`capture-web.ts`), so no client's shot carries a per-release banner.
 * `member` (#EXP-2121): the signed-in user, whose Assistant button already
 * slid in and welcomed them on this device (`assistant_fab.rs` `FabMemory`),
 * so a single-view run never photographs the welcome bubble.
 */
export function makeDataDir(reposRoot?: string, member?: string): string {
  const dir = mkdtempSync(join(tmpdir(), `exp-shots-desktop-`))
  // #EXP-1868: a run killed before its `finally` still loses it at session end.
  sessionManifestAdd(`dir`, dir)
  const settings = {
    ...(reposRoot ? { reposRoot } : {}),
    changelogSeenId: desktopChangelogHeadId(),
    ...(member ? { assistantFab: { [member]: { entered: true, welcomed: true, bubbled: [] } } } : {}),
  }
  writeFileSync(join(dir, `settings.json`), `${JSON.stringify(settings, null, 2)}\n`)
  return dir
}

/** The desktop changelog's `LATEST` id (the verbatim mirror of the web head
 *  entry): the key its "What's new" card dismisses on. */
export function desktopChangelogHeadId(): string {
  const source = readFileSync(
    join(repoRoot(), `apps/desktop/crates/ui/src/changelog.rs`),
    `utf8`
  )
  const id = /const LATEST: ChangelogEntry = ChangelogEntry \{\s*id: "([^"]+)"/.exec(source)?.[1]
  if (!id) throw new Error(`apps/desktop/crates/ui/src/changelog.rs names no LATEST id`)
  return id
}

/**
 * A throwaway `ZDOTDIR` holding one `.zshrc` that pins [`SHELL_PROMPT`].
 *
 * zsh reads `$ZDOTDIR/.zshrc` instead of `~/.zshrc`, which is the only hook
 * that reaches an interactive login shell's prompt from outside — `PS1` in the
 * environment is overwritten by whatever rc file runs next. Nothing else is
 * configured on purpose: the point is a shell that looks the same on every
 * machine. A Linux machine without zsh gets [`BASH_PROMPT`] instead.
 */
function makeShellRcDir(): string {
  const dir = mkdtempSync(join(tmpdir(), `exp-shots-zdotdir-`))
  sessionManifestAdd(`dir`, dir)
  writeFileSync(
    join(dir, `.zshrc`),
    [
      `# Written by packages/shots — the committed screenshot store must not`,
      `# carry a developer's account name, hostname or prompt theme.`,
      `PROMPT=${JSON.stringify(SHELL_PROMPT)}`,
      `RPROMPT=''`,
      ``,
    ].join(`\n`)
  )
  return dir
}

interface CaptureOneOptions {
  screen: DesktopScreen
  viewId: string
  binary: string
  processName: string
  baseUrl: string
  token: string
  teamId: string
  dataDir: string
  driveVars: Record<string, string>
  /** Throwaway `ZDOTDIR` pinning the dev shell's prompt — [`makeShellRcDir`]. */
  zdotdir: string
  /**
   * Where `EXP_DEV_OPEN_SHELL`'s shell starts. The tab is titled after this
   * directory's name, so `$HOME` (the default) would name the developer.
   */
  shellCwd?: string
  anchorDelayMs: number
  /**
   * Launch with NO injected session, on a throwaway data dir — the only way to
   * reach the pre-login surfaces, because the shell renders the login pane for
   * any session phase that is not `Synced` and `dev_inject_session` skips
   * everything when `EXP_DEV_SERVER`/`EXP_DEV_TOKEN` are absent.
   */
  signedOut?: boolean
  /**
   * The first-run wizard: signed in as the newcomer or the starter, but
   * WITHOUT `EXP_SKIP_ONBOARDING` (which would render the shell instead) and
   * without `EXP_DEV_TEAM` (the newcomer is in no team, and the starter's
   * team is the wizard's to resolve, not a screen to open).
   */
  onboarding?: boolean
}

async function captureOne(options: CaptureOneOptions): Promise<string> {
  const { screen } = options
  const out = rawShotPath(`desktop`, options.viewId)
  mkdirSync(dirname(out), { recursive: true })

  for (let attempt = 0; attempt < 2; attempt++) {
    // A FRESH path per attempt: a retry that found the previous attempt's file
    // would "succeed" instantly against a window that has not synced yet, which
    // is the exact failure the handshake exists to remove.
    const readyFile = join(
      mkdtempSync(join(tmpdir(), `exp-shots-ready-`)),
      `${options.viewId}.json`
    )
    rmSync(readyFile, { force: true })
    const child = track(
      Bun.spawn({
        cmd: [options.binary],
        env: {
          ...screen.appEnv(),
          EXP_INSTANCE_URL: options.baseUrl,
          ...(options.signedOut
            ? {}
            : {
                EXP_DEV_SERVER: options.baseUrl,
                EXP_DEV_TOKEN: options.token,
                // The wizard's whole precondition is "this account has no
                // team"; naming one would be a contradiction, not a hint.
                ...(options.onboarding ? {} : { EXP_DEV_TEAM: options.teamId }),
              }),
          EXP_DATA_DIR: options.dataDir,
          ...(options.onboarding ? {} : { EXP_SKIP_ONBOARDING: `1` }),
          EXP_DEV_READY_FILE: readyFile,
          EXP_WINDOW_SIZE: WINDOW_SIZE,
          HOSTNAME: DEVICE_HOSTNAME,
          // EXP-951: EVERY launch, not only Settings → Agents. The lane's
          // device row is photographed as "This device" on the Agents screen
          // (and mirrored by every client's machines band); without this the
          // app registers and heartbeats the capture machine's REAL agent
          // logins into it.
          EXP_DEV_AGENT_ACCOUNT: DEMO_EMAIL,
          // EXP-1654: and never REGISTER the capture Mac at all. Its row put
          // a second "My devices" card ("Alex's Mac mini · This device")
          // beside the seeded demo machine on the Devices page and the
          // Add-device dialog, a fleet web and the natives never show.
          EXP_DEV_NO_REGISTER: `1`,
          EXP_DEV_PUBLIC_URL: PUBLIC_URL,
          ZDOTDIR: options.zdotdir,
          // EXP-1654: the Tools pane's Terminal shell placeholder (and the
          // `terminal` shell, whose ZDOTDIR prompt is zsh) read $SHELL: pin
          // it, never the capture Mac's own login shell.
          SHELL: screen.shell,
          ...(options.shellCwd ? { EXP_DEV_SHELL_CWD: options.shellCwd } : {}),
          ...options.driveVars,
        } as Record<string, string>,
        // Never `pipe` without a reader: a chatty gpui build (wgpu warnings,
        // env_logger) fills the ~64KB kernel buffer and blocks before painting.
        stdout: `ignore`,
        stderr: `ignore`,
        stdin: `ignore`,
      })
    )

    try {
      const rect = await waitForWindowRect(screen, child.pid)
      if (!rect) {
        throw new Error(
          `no window from pid ${child.pid} (\`${options.processName}\`) within ${WINDOW_TIMEOUT_MS}ms (${describe(options.driveVars)})`
        )
      }
      await waitForReady(readyFile, child, options)
      // Raise BEFORE the settle, not only before the shutter: gpui only
      // repaints a window that is not key on its own schedule, and the
      // deferred layers (an open popover, a dialog's prefilled input) landed
      // reliably only after activation — measured at ~2s after the raise,
      // never within a 300ms grace. The second raise below is the guard
      // against something else having stolen the front in the meantime.
      await screen.raise(child.pid)
      // Release train 2026-10-29: the shutter photographs whatever row sits
      // under the pointer HOVERED (a lit Chats / General row in every shot);
      // park it outside the window before the settle repaints.
      await screen.parkPointer(rect)
      await sleep(options.anchorDelayMs + (attempt === 1 ? FLAT_RETRY_EXTRA_MS : 0))
      // Raise the window right before the shutter: the `-R` fallback
      // photographs a screen RECT, so anything overlapping it would end up in
      // the store.
      await screen.raise(child.pid)
      await sleep(300)

      await screen.shoot(child.pid, rect, out)

      const variance = await luminanceVariance(readFileSync(out))
      if (variance < FLAT_IMAGE_STDEV) {
        if (attempt === 0) {
          console.warn(
            `[desktop] ${options.viewId}: flat image (stdev ${variance.toFixed(1)}) — retrying with +${FLAT_RETRY_EXTRA_MS}ms`
          )
          continue
        }
        throw new Error(
          `window never painted (stdev ${variance.toFixed(1)} after retry) — is the app crashing on boot? Run it by hand with the same env`
        )
      }
      console.log(`[desktop] ${options.viewId}: captured (${describe(options.driveVars)})`)
      return out
    } finally {
      killChild(child)
      // #EXP-2696: the app quits gracefully on SIGTERM and flushes its
      // composer drafts as it goes; wait for it, so that write lands BEFORE
      // the next view's `clearComposerDrafts` instead of after it (the lane
      // photographed every earlier view's text in the New composer).
      await Promise.race([child.exited, sleep(10_000)])
      rmSync(dirname(readyFile), { recursive: true, force: true })
    }
  }
  throw new Error(`unreachable`)
}

/**
 * Block until the app writes its ready file (EXP-633).
 *
 * The window appearing proves only that gpui got a surface; everything the shot
 * is ABOUT — the board's rows, the members list, the dialog the drive asked for
 * — arrives over Electric afterwards. The old lane slept six seconds and hoped,
 * which was both wasteful on a warm stack and wrong on a cold one: a skeleton
 * screen is not flat, so the variance gate waved it straight through and the
 * store gained a confidently-empty picture under the right filename.
 *
 * So the app tells us instead. `install_dev_ready_probe` polls its own state
 * (session Synced, every shape Live, any requested dialog settled — or, for the
 * signed-out lane, the auth-config fetch finished) and writes the file once.
 * Until then it logs what it is blocked on every five seconds, which is why the
 * failure message says to run it by hand rather than guessing.
 *
 * Aborts early when the child has exited: a crash on boot would otherwise cost
 * the full timeout, twice, per view.
 */
async function waitForReady(
  readyFile: string,
  child: Child,
  options: CaptureOneOptions
): Promise<void> {
  const deadline = Date.now() + READY_TIMEOUT_MS
  while (Date.now() < deadline) {
    if (existsSync(readyFile)) return
    if (child.exitCode !== null) {
      throw new Error(
        `the app exited (${child.exitCode}) before signalling ready — run it by hand with the same env to see why: ${describe(options.driveVars)}`
      )
    }
    await sleep(READY_POLL_MS)
  }
  throw new Error(
    `never signalled ready within ${READY_TIMEOUT_MS / 1000}s (${describe(options.driveVars)}) — ` +
      `Electric is probably not syncing (a stopped electric container, an unseeded instance, or a ` +
      `dev server serving shapes without their control headers). Run it by hand with the same env ` +
      `plus EXP_DEV_READY_FILE; it logs what it is waiting for every 5s.`
  )
}

/** Poll `screen` until the app has a window; its `x,y,w,h` rect. */
async function waitForWindowRect(screen: DesktopScreen, pid: number): Promise<string | undefined> {
  const deadline = Date.now() + WINDOW_TIMEOUT_MS
  while (Date.now() < deadline) {
    const rect = await screen.windowRect(pid)
    if (rect) return rect
    await sleep(WINDOW_POLL_MS)
  }
  return undefined
}

/**
 * Ask System Events (Accessibility) for the process's window, and return its
 * screen rect as the `x,y,w,h` string `screencapture -R` takes. Keyed by
 * PID, never by process name — the developer's own installed Exponential.app is
 * the same binary name, and photographing THAT window would leak their real
 * workspace into the store.
 */
async function macWindowRect(pid: number): Promise<string | undefined> {
  const result = await run({
    cmd: [
      `osascript`,
      `-e`,
      `tell application "System Events" to tell (first application process whose unix id is ${pid}) to get {position, size} of window 1`,
    ],
    timeoutMs: 10_000,
  })
  // "144, 109, 1440, 901" — position then size, comma-joined by osascript.
  const parts = result.stdout.trim().split(`,`).map((part) => Number.parseInt(part.trim(), 10))
  if (result.code !== 0 || parts.length !== 4 || !parts.every(Number.isFinite)) return undefined
  const [x, y, w, h] = parts as [number, number, number, number]
  return w >= 200 && h >= 200 ? `${x},${y},${w},${h}` : undefined
}

/**
 * The CGWindowList number of `pid`'s first normal (layer 0) on-screen window,
 * or undefined. JXA: `objectForKey` on each entry (a `deepUnwrap` of the whole
 * list hands back empty objects).
 */
const WINDOW_ID_JXA = `ObjC.import("CoreGraphics")
function run(argv) {
  const list = ObjC.castRefToObject($.CGWindowListCopyWindowInfo($.kCGWindowListOptionOnScreenOnly | $.kCGWindowListExcludeDesktopElements, $.kCGNullWindowID))
  for (let i = 0; i < list.count; i++) {
    const w = list.objectAtIndex(i)
    if (ObjC.unwrap(w.objectForKey("kCGWindowOwnerPID")) === Number(argv[0]) && ObjC.unwrap(w.objectForKey("kCGWindowLayer")) === 0) {
      return String(ObjC.unwrap(w.objectForKey("kCGWindowNumber")))
    }
  }
  return ""
}`

async function windowId(pid: number): Promise<number | undefined> {
  const result = await run({ cmd: [`osascript`, `-l`, `JavaScript`, `-e`, WINDOW_ID_JXA, String(pid)], timeoutMs: 10_000 })
  const id = Number.parseInt(result.stdout.trim(), 10)
  return result.code === 0 && Number.isFinite(id) ? id : undefined
}

/** `SHOTS_DESKTOP_CAPTURE=rect` photographs the screen rect instead of the window. */
export function windowCapture(env: Record<string, string | undefined> = process.env): boolean {
  return env.SHOTS_DESKTOP_CAPTURE?.trim().toLowerCase() !== `rect`
}

/**
 * Photograph `pid`'s window into `out`: the window alone (`-l`, no shadow),
 * whatever sits on top of it, its transparent rounded corners flattened onto
 * black as the rect shots always had them; else the screen rect.
 */
async function shootWindow(pid: number, rect: string, out: string): Promise<void> {
  const id = windowCapture() ? await windowId(pid) : undefined
  const capture = await run({
    cmd: id === undefined ? [`screencapture`, `-x`, `-R${rect}`, out] : [`screencapture`, `-x`, `-o`, `-l${id}`, out],
    timeoutMs: 30_000,
  })
  if (capture.code !== 0 || !existsSync(out)) {
    throw new Error(`screencapture exited ${capture.code}: ${capture.stderr.trim()}`)
  }
  if (id !== undefined) {
    writeFileSync(out, await sharp(readFileSync(out)).flatten({ background: `#000000` }).png().toBuffer())
  }
}

/** Move the pointer just past the window's bottom-right corner (best-effort:
 *  `cliclick` is optional; without it the pointer stays where it is). */
async function parkPointer(rect: string): Promise<void> {
  const [x, y, w, h] = rect.split(`,`).map((part) => Number.parseInt(part, 10))
  if (![x, y, w, h].every((value) => Number.isFinite(value))) return
  await run({ cmd: [`cliclick`, `m:${x! + w! + 24},${y! + h! + 24}`], timeoutMs: 5_000 }).catch(() => undefined)
}

/** Bring the process's windows to the front so nothing overlaps the rect. */
async function raiseWindow(pid: number): Promise<void> {
  await run({
    cmd: [
      `osascript`,
      `-e`,
      `tell application "System Events" to set frontmost of (first application process whose unix id is ${pid}) to true`,
    ],
    timeoutMs: 10_000,
  })
}

/**
 * Capture whatever window is frontmost, after a countdown.
 *
 * The escape hatch for the `manual` drives — the instance picker and the sign-in
 * screen, which by definition cannot be reached with a session token injected.
 * Arrange the window, run this, and it files the shot under the right view id.
 */
export async function captureManual(
  viewId: string,
  options: { countdownMs?: number } = {}
): Promise<string> {
  // Its frontmost window is a person's: only the Mac lane may photograph one.
  if (desktopScreenKind() !== `macos`) throw new Error(`\`--manual\` captures need macOS`)
  const countdown = options.countdownMs ?? 3_000
  console.log(`[desktop] capturing \`${viewId}\` — bring the window to the front.`)
  for (let left = Math.ceil(countdown / 1000); left > 0; left--) {
    console.log(`  ${left}…`)
    await sleep(1_000)
  }
  const frontmost = await run({
    cmd: [
      `osascript`,
      `-e`,
      `tell application "System Events" to get {name, unix id} of first application process whose frontmost is true`,
    ],
    timeoutMs: 10_000,
  })
  const [owner, pidText] = frontmost.stdout.trim().split(`,`).map((part) => part.trim())
  const pid = Number.parseInt(pidText ?? ``, 10)
  if (!owner || !Number.isFinite(pid)) {
    throw new Error(`could not determine the frontmost application`)
  }
  const rect = await waitForWindowRect(MAC_SCREEN, pid)
  if (!rect) throw new Error(`\`${owner}\` has no capturable window`)

  const out = rawShotPath(`desktop`, viewId)
  mkdirSync(dirname(out), { recursive: true })
  await shootWindow(pid, rect, out)
  console.log(`[desktop] ${viewId}: captured from \`${owner}\` → ${out}`)
  return out
}

/**
 * Absolute path of the app binary, or a failure carrying the build command.
 *
 * `CARGO_TARGET_DIR` comes FIRST because this repo's dev machines export it
 * globally to share one artifact cache across worktrees — with it set, cargo
 * never writes `apps/desktop/target/` at all, and defaulting to that path finds
 * nothing on exactly the machines that have already built the app.
 */
export function resolveBinary(binary?: string): string {
  const targetDir = process.env.CARGO_TARGET_DIR
  const candidates = binary
    ? [binary.startsWith(`/`) ? binary : join(repoRoot(), binary)]
    : [
        ...(targetDir ? [join(targetDir, `release`, DEFAULT_PROCESS_NAME)] : []),
        join(repoRoot(), DEFAULT_BINARY),
        // `cargo build -p app` names the package, the [[bin]] names the file —
        // accept both spellings so a hand-built binary is still found.
        join(repoRoot(), `apps/desktop/target/release/app`),
      ]
  const found = candidates.find((candidate) => existsSync(candidate))
  if (found) return found
  throw new Error(
    [
      `desktop app binary not found (looked at ${candidates.join(`, `)}).`,
      `  Build it first: cd apps/desktop && cargo build --release -p app`,
    ].join(`\n`)
  )
}

/**
 * The binary to photograph. A named one (`--app-binary`) must already be this
 * checkout's; otherwise a missing, foreign or stale one is rebuilt from this
 * checkout first, so a fresh clone needs no manual step.
 */
export async function ensureBinary(binary?: string): Promise<string> {
  const check = (): string => {
    const found = resolveBinary(binary)
    assertBinaryFromCheckout(found)
    return found
  }
  if (binary) return check()
  try {
    return check()
  } catch (error) {
    const why = error instanceof Error ? error.message.split(`\n`)[0] : String(error)
    console.log(`[desktop] ${why}\n[desktop] building it: cargo build --release -p app`)
  }
  const build = await run({
    cmd: [`cargo`, `build`, `--release`, `-p`, `app`, `--manifest-path`, join(repoRoot(), `apps/desktop/Cargo.toml`)],
    cwd: join(repoRoot(), `apps/desktop`),
    stream: true,
    label: `[desktop:build]`,
    timeoutMs: 90 * 60_000,
  })
  if (build.code !== 0) throw new Error(`\`cargo build --release -p app\` (apps/desktop) exited ${build.code}`)
  return check()
}

/** EXP-1558: the literal `crates/app/src/main.rs` links into every build (`BUILT_FROM`). */
export const BUILT_FROM_MARKER = `exp-built-from:`
const APP_CRATE = `apps/desktop/crates/app`

/**
 * Which checkout linked `binary`: the `exp-built-from:<dir>` literal, cut at
 * the app crate's own path (Rust packs string literals back to back, so
 * there is no terminator to read up to). `undefined` = a build from before
 * the marker, or not this app at all.
 */
export function binaryCheckout(bytes: Uint8Array): string | undefined {
  const buffer = Buffer.from(bytes.buffer, bytes.byteOffset, bytes.byteLength)
  const at = buffer.indexOf(BUILT_FROM_MARKER)
  if (at === -1) return undefined
  const start = at + BUILT_FROM_MARKER.length
  const end = buffer.indexOf(`/${APP_CRATE}`, start)
  if (end === -1 || end - start > 4_096) return undefined
  return buffer.subarray(start, end).toString(`utf8`)
}

/** The newest mtime among the desktop's Rust sources and its lockfile. */
export function newestDesktopSource(root: string = repoRoot()): number {
  const crates = join(root, `apps/desktop/crates`)
  let newest = statSync(join(root, `apps/desktop/Cargo.lock`)).mtimeMs
  for (const entry of readdirSync(crates, { recursive: true, withFileTypes: true })) {
    if (!entry.isFile() || !(entry.name.endsWith(`.rs`) || entry.name === `Cargo.toml`)) continue
    // `withFileTypes` + `recursive` hands back the entry's own directory.
    const dir = (entry as unknown as { parentPath?: string; path?: string }).parentPath ??
      (entry as unknown as { path: string }).path
    if (dir.includes(`/target`)) continue
    newest = Math.max(newest, statSync(join(dir, entry.name)).mtimeMs)
  }
  return newest
}

/**
 * EXP-1558: refuse a binary this checkout did not build. Every worktree
 * shares one `CARGO_TARGET_DIR`, so `release/exp-desktop` is whichever
 * worktree linked last, and a lane that photographed it filed another
 * branch's UI under this branch's shots. Two cheap checks: the binary's
 * `exp-built-from:` literal must name THIS checkout, and no desktop source
 * may be newer than the binary (an edit since the build). A binary without
 * the literal (built before it existed) only warns.
 */
export function assertBinaryFromCheckout(
  binary: string,
  root: string = repoRoot(),
  bytes: Uint8Array = readFileSync(binary)
): void {
  const rebuild = `  Rebuild it from this checkout: cargo build --release -p app --manifest-path ${join(root, `apps/desktop/Cargo.toml`)}`
  const built = binaryCheckout(bytes)
  if (built === undefined) {
    console.warn(`[desktop] warning: ${binary} names no checkout (built before EXP-1558?) — cannot tell whose sources it holds`)
  } else if (built !== root) {
    throw new Error(
      [`desktop binary ${binary} was built from ${built}, not this checkout (${root}).`, rebuild].join(`\n`)
    )
  }
  const age = statSync(binary).mtimeMs
  const newest = newestDesktopSource(root)
  if (newest > age) {
    throw new Error(
      [
        `desktop binary ${binary} (${new Date(age).toISOString()}) is older than this checkout's newest desktop source (${new Date(newest).toISOString()}).`,
        rebuild,
      ].join(`\n`)
    )
  }
}

function describe(env: Record<string, string>): string {
  return Object.entries(env)
    .map(([key, value]) => `${key}=${value}`)
    .join(` `)
}

if (import.meta.main) {
  const argv = process.argv.slice(2)
  const flag = (name: string): string | undefined => {
    const index = argv.indexOf(`--${name}`)
    return index === -1 ? undefined : argv[index + 1]
  }

  const manual = flag(`manual`)
  if (manual) {
    await captureManual(manual)
  } else {
    const { fetchDemoIds } = await import(`./ids.ts`)
    const allowed = await desktopCaptureAllowed()
    if (!allowed.ok) {
      console.error(allowed.message)
      process.exit(1)
    }
    const result = await captureDesktop({
      ids: await fetchDemoIds(),
      viewIds: flag(`views`)?.split(`,`).filter(Boolean),
      binary: flag(`app-binary`),
      processName: flag(`process-name`),
      baseUrl: flag(`base-url`),
      reposRoot: flag(`repos-root`) ?? process.env.SHOTS_REPOS_ROOT,
      dryRun: argv.includes(`--dry-run`),
    })
    // A dry run's whole output IS the plan, and the capture path logs as it
    // goes, so print only what the caller has not already seen.
    if (argv.includes(`--dry-run`)) {
      for (const shot of result.shots) {
        console.log(`[desktop] ${shot.viewId}: ${shot.reason ?? shot.state}`)
      }
    }
    console.log(
      `[desktop] ${result.shots.filter((shot) => shot.state === `captured`).length} captured, ` +
        `${result.shots.filter((shot) => shot.state === `skipped`).length} skipped, ` +
        `${result.failures} failed`
    )
    if (result.failures > 0) process.exit(1)
  }
}
