/**
 * Capture every web view in the catalog (EXP-566).
 *
 * The manifest — `packages/view-catalog/views.json` — is the shot list: this
 * script owns no list of its own. It resolves each view's route placeholders
 * against the seeded demo instance, drives the browser to it (optionally via a
 * recipe from `lib/view-recipes.ts`), waits for the view's anchor and writes a
 * raw PNG. Downscaling to the store's nominal frame is a later stage's job.
 *
 * Prereqs (same stack as the store screenshots, see seed-screenshots.ts):
 *   1. backend up + the BUILT web server on :5173 behind the Caddy h2 proxy on
 *      :3000 — Electric's 19 long-polls starve Chromium's 6-connection HTTP/1.1
 *      limit, so captures go through https://localhost:3000 (a plain-http
 *      `CAPTURE_BASE_URL`, an isolated stack's web server, gets its own h2
 *      front: lib/h2-front.ts)
 *   2. bun run seed:screenshots
 *   3. bun run screenshots:desktop   # the `steering` view needs a live relay
 *
 * Then, from apps/web:
 *   bun run capture:views
 *   bun run capture:views -- --form-factor web --views board,issue-detail
 *   bun run capture:views -- --appearance light --views board   # #EXP-2976
 *
 * Writes <out>/<form-factor>/<view-id>.png, defaulting to <repo-root>/.shots-raw
 * (light: .shots-raw-light, never the store's input)
 * (NOT committed — EXP-348 keeps screenshots out of git).
 *
 * A failed view never stops the lane (EXP-913): it is recorded, the identity's
 * browser context is recycled so a wedged page cannot fail every view after
 * it, and the run goes on. Per-view results land in <out>/capture-views.json
 * as they happen, so the orchestrator can tell the two form factors apart and
 * a killed run still says what it got.
 */
import { randomUUID } from "node:crypto"
import type { AppearanceMode } from "@exp/domain-contract/appearance"
import { chromium, type BrowserContext, type Page } from "@playwright/test"
import { dirname, resolve } from "node:path"
import { fileURLToPath } from "node:url"
import { mkdirSync, statSync, writeFileSync } from "node:fs"
import {
  captureFor,
  viewsFor,
  webWaitsForFeed,
  type Platform,
  type WebCapture,
  type WebIdentity,
} from "@exp/view-catalog"
import { APP_LANDING, launchContext, login, parkPointer, settle, shot, waitForAnchor, waitForFeedRows } from "./lib/capture-web"
import { captureBase } from "./lib/h2-front"
import { KEEPS_POINTER, RECIPES, recipeContext, type RecipeCtx } from "./lib/view-recipes"
import type { NotificationReadState } from "./lib/demo-notifications"
import {
  DEMO_EMAIL,
  DEMO_INVITE_TOKEN,
  DEMO_PASSWORD,
  DEMO_ACTION_ID,
  DEMO_AGENT_ID,
  DEMO_SKILL_ID,
  DEMO_DESIGN_SYSTEM_ID,
  DEMO_APP_SLUG,
  DEMO_OPS_SHARE_TOKEN,
  DEMO_APP_ID,
  DEMO_AWAY_SESSION_ID,
  DEMO_DIFF_CHAT_ID,
  DEMO_GUIDE_CHAT_ID,
  DEMO_SESSION_ID,
  DEMO_CHAT_ID,
  NEWCOMER_EMAIL,
  NEWCOMER_PASSWORD,
  STARTER_EMAIL,
  STARTER_PASSWORD,
} from "./screenshot-demo"

const HERE = dirname(fileURLToPath(import.meta.url))
const REPO_ROOT = resolve(HERE, `../../..`)

/** The two browser form factors the catalog knows about. */
type FormFactor = Extract<Platform, `web` | `web-mobile`>

const FORM_FACTORS: Record<
  FormFactor,
  { viewport: { width: number; height: number }; deviceScaleFactor: number; isMobile?: boolean }
> = {
  web: { viewport: { width: 1440, height: 960 }, deviceScaleFactor: 2 },
  [`web-mobile`]: {
    viewport: { width: 440, height: 956 },
    deviceScaleFactor: 3,
    isMobile: true,
  },
}

/** Both form factors, in the order a run walks them. */
const FORM_FACTORS_ORDER: readonly FormFactor[] = [`web`, `web-mobile`]

/**
 * Who a view is photographed as, when the manifest does not say.
 *
 * `/auth/*` redirects a signed-in user straight to their team, so the sign-in
 * and sign-up shots have to be anonymous. Everything else is the demo user —
 * including `/onboarding` and `/invite/$token`, which are NOT anonymous views:
 * both need a real session that simply has no team yet, so the manifest marks
 * them `auth: "newcomer"` explicitly.
 */
function identityFor(capture: WebCapture): WebIdentity {
  if (capture.auth) return capture.auth
  return capture.route.startsWith(`/auth`) ? `anonymous` : `demo`
}

const CREDENTIALS: Record<Exclude<WebIdentity, `anonymous`>, Credentials> = {
  demo: { email: DEMO_EMAIL, password: DEMO_PASSWORD, landing: APP_LANDING },
  // Signing in with no team lands on the wizard, never on a team route.
  newcomer: {
    email: NEWCOMER_EMAIL,
    password: NEWCOMER_PASSWORD,
    landing: `**/onboarding**`,
  },
  // EXP-725: owns a board-less team, so the flag is still NULL and the wizard
  // resumes (past the team step) — same landing.
  starter: {
    email: STARTER_EMAIL,
    password: STARTER_PASSWORD,
    landing: `**/onboarding**`,
  },
}

interface Credentials {
  email: string
  password: string
  landing: string | RegExp
}

/**
 * The route placeholders that need the DATABASE, not a constant: the reporter's
 * magic link is an HMAC over the seeded widget issue's id (minted only once the
 * seed has planted that row and only with the server secret), and the
 * Agent composer's subjects (EXP-825: `?issues=$issueA,$issueB`, `&pr=$prIssue`)
 * are issue uuids the seed mints afresh every run. Kept out of `resolveRoute`
 * so the browser lane never imports the db layer unless a view it actually
 * wants asks for it.
 */
const DB_PLACEHOLDERS = [`$supportToken`, `$issueA`, `$issueB`, `$prIssue`] as const
type DbPlaceholder = (typeof DB_PLACEHOLDERS)[number]
type DbPlaceholders = Partial<Record<DbPlaceholder, string>>

/** The database placeholders a route carries that the lookup could not fill. */
function unresolvedDbPlaceholders(route: string, db: DbPlaceholders): DbPlaceholder[] {
  return DB_PLACEHOLDERS.filter((name) => route.includes(name) && !db[name])
}

/** Placeholder substitution against the seeded demo instance. */
function resolveRoute(route: string, ctx: RecipeCtx, db: DbPlaceholders): string {
  let resolved = route
    .replaceAll(`$teamSlug`, ctx.demo.teamSlug)
    .replaceAll(`$boardSlug`, ctx.demo.boardSlug)
    // EXP-740: a session is its own route, and the seed pins the id
    // (EXP-1293: the cold-start chat's child session).
    .replaceAll(`$sessionId`, DEMO_SESSION_ID)
    // #EXP-2075: FB-9's chat on the offline build server (a not-live transcript).
    .replaceAll(`$awaySessionId`, DEMO_AWAY_SESSION_ID)
    // EXP-1293: a chat is a root session, an agent too; pinned the same
    // way. `$guideChatId`/`$diffChatId` before `$chatId`: none is a
    // prefix of another, but keep the longer names first like the rest of
    // this chain.
    .replaceAll(`$guideChatId`, DEMO_GUIDE_CHAT_ID)
    .replaceAll(`$diffChatId`, DEMO_DIFF_CHAT_ID)
    .replaceAll(`$chatId`, DEMO_CHAT_ID)
    .replaceAll(`$agentId`, DEMO_AGENT_ID)
    .replaceAll(`$skillId`, DEMO_SKILL_ID)
    // #EXP-2329: the seeded Invoice design system.
    .replaceAll(`$designSystemId`, DEMO_DESIGN_SYSTEM_ID)
    .replaceAll(`$appSlug`, DEMO_APP_SLUG)
    .replaceAll(`$shareToken`, DEMO_OPS_SHARE_TOKEN)
    .replaceAll(`$appId`, DEMO_APP_ID)
    // SLOP-2: an action is a page too, and the seed pins its id the same way.
    .replaceAll(`$actionId`, DEMO_ACTION_ID)
    .replaceAll(`$inviteToken`, DEMO_INVITE_TOKEN)
    // EXP-1170: the New issue page is a fresh draft; the id is client-minted,
    // so any uuid is a blank page (no row, the team's default board).
    .replaceAll(`$draftId`, randomUUID())
  for (const name of DB_PLACEHOLDERS) {
    resolved = resolved.replaceAll(name, db[name] ?? ``)
  }
  return resolved
}

/**
 * Look the database placeholders up, once, and only when something wants them.
 *
 * DYNAMIC import on purpose: `lib/demo-ids.ts` pulls in `@/db/connection`, and a
 * `--views board` run has no business opening a database connection (or failing
 * because `DATABASE_URL` is not exported on the capture host). Returns what it
 * could rather than throwing — the support token is a credential the host may
 * legitimately not be able to mint (no `BETTER_AUTH_SECRET`), and one skipped
 * view is a better outcome than a failed lane.
 */
async function resolveDbPlaceholders(): Promise<DbPlaceholders> {
  try {
    const { resolveDemoIds } = await import(`./lib/demo-ids`)
    const ids = await resolveDemoIds()
    return {
      $supportToken: ids.supportToken,
      $issueA: ids.issueAId,
      $issueB: ids.issueBId,
      $prIssue: ids.prIssueId,
    }
  } catch (err) {
    console.warn(
      `  could not resolve ${DB_PLACEHOLDERS.join(`/`)}: ${err instanceof Error ? err.message : String(err)}`
    )
    return {}
  }
}

interface Args {
  formFactors: FormFactor[]
  viewIds: string[] | null
  baseUrl: string
  out: string
  appearance: AppearanceMode
}

function parseArgs(argv: string[]): Args {
  const flags = new Map<string, string>()
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i]!
    if (!arg.startsWith(`--`)) continue
    const eq = arg.indexOf(`=`)
    if (eq !== -1) {
      flags.set(arg.slice(2, eq), arg.slice(eq + 1))
    } else {
      flags.set(arg.slice(2), argv[i + 1] ?? ``)
      i += 1
    }
  }

  const factor = flags.get(`form-factor`) ?? `all`
  const formFactors: FormFactor[] =
    factor === `all`
      ? [`web`, `web-mobile`]
      : factor === `web` || factor === `web-mobile`
        ? [factor]
        : (() => {
            throw new Error(`--form-factor must be web, web-mobile or all (got "${factor}")`)
          })()

  const appearance = flags.get(`appearance`) ?? `dark`
  if (appearance !== `dark` && appearance !== `light`) throw new Error(`--appearance must be dark or light (got "${appearance}")`)

  const views = flags.get(`views`)?.trim()
  return {
    formFactors,
    viewIds: views ? views.split(`,`).map((id) => id.trim()).filter(Boolean) : null,
    baseUrl: (flags.get(`base-url`) || process.env.CAPTURE_BASE_URL || `https://localhost:3000`).replace(
      /\/$/,
      ``
    ),
    out: resolve(flags.get(`out`) || resolve(REPO_ROOT, appearance === `light` ? `.shots-raw-light` : `.shots-raw`)),
    appearance,
  }
}

/**
 * The most one view may take, recipe + anchor + settle + shutter. The slowest
 * legitimate view (a live GitHub diff) needs about a minute; without a cap one
 * wedged view could eat the orchestrator's whole lane budget.
 */
const VIEW_DEADLINE_MS = 4 * 60_000

/**
 * Machine-readable results, rewritten after every view (see the header). The
 * orchestrator reads it by this name (packages/shots capture-all.ts).
 */
const RESULTS_FILE = `capture-views.json`

async function withDeadline<T>(work: Promise<T>, ms: number, label: string): Promise<T> {
  let timer: ReturnType<typeof setTimeout> | undefined
  const deadline = new Promise<never>((_, reject) => {
    timer = setTimeout(() => reject(new Error(`${label} exceeded ${ms / 1000}s`)), ms)
  })
  try {
    return await Promise.race([work, deadline])
  } finally {
    clearTimeout(timer)
  }
}

function writeResults(out: string, results: Result[]): void {
  mkdirSync(out, { recursive: true })
  writeFileSync(resolve(out, RESULTS_FILE), `${JSON.stringify(results, null, 2)}\n`)
}

interface Result {
  formFactor: FormFactor
  viewId: string
  /** PNG size in bytes, or the first line of the error that stopped the shot. */
  bytes?: number
  error?: string
}

function fileSize(path: string): number | undefined {
  try {
    return statSync(path).size
  } catch {
    return undefined
  }
}

function printSummary(results: Result[]): void {
  const width = Math.max(...results.map((r) => `${r.formFactor}/${r.viewId}`.length), 12)
  console.log(`\n${`view`.padEnd(width)}  result`)
  console.log(`${`-`.repeat(width)}  ------`)
  for (const result of results) {
    const label = `${result.formFactor}/${result.viewId}`.padEnd(width)
    const detail =
      result.error !== undefined
        ? `FAIL  ${result.error}`
        : `ok    ${((result.bytes ?? 0) / 1024).toFixed(0)} KB`
    console.log(`${label}  ${detail}`)
  }
}

/** Forget the window's work tabs (`exp:work-tabs:v1:<team>`). The page is
 *  still on the previous view's origin, which owns the storage; a fresh
 *  context (about:blank) has none to clear. */
async function clearWorkTabs(page: Page): Promise<void> {
  await page
    .evaluate(() => {
      for (const key of Object.keys(window.sessionStorage)) {
        if (key.startsWith(`exp:work-tabs:`)) window.sessionStorage.removeItem(key)
      }
    })
    .catch(() => {})
}

/** Drive one view and press the shutter. Throws; the caller records it. */
async function captureView(
  page: Page,
  capture: WebCapture,
  ctx: RecipeCtx,
  outPath: string,
  db: DbPlaceholders,
  waitFeed = false
): Promise<void> {
  // EXP-1284: every view starts with an empty work-tab strip — the tabs the
  // previous views opened (issues, sessions, chats) live in this window's
  // sessionStorage and would otherwise pile up in every later shot.
  await clearWorkTabs(page)
  await page.goto(`${ctx.baseUrl}${resolveRoute(capture.route, ctx, db)}`)
  // EXP-1558: no hover carried over from the previous view's clicks.
  await parkPointer(page)

  // Recipe FIRST, anchor after: most recipe-driven views anchor on text the
  // recipe itself reveals ("Create an account", "Priority", "@Composable"), and
  // every recipe already waits for the trigger it clicks. So the anchor always
  // describes the FINAL photographed state, which is what the manifest means.
  const recipe = capture.recipe ? RECIPES[capture.recipe] : undefined
  if (capture.recipe && !recipe) {
    throw new Error(`unknown recipe "${capture.recipe}" — not in lib/view-recipes.ts`)
  }
  // #EXP-1891: a Chat tab's view waits for the stub's feed first.
  if (waitFeed) await waitForFeedRows(page)
  if (recipe) await recipe(page, ctx)

  await waitForAnchor(page, capture.anchor)
  // EXP-1558: …nor from the recipe's own clicks, unless the hover IS the view.
  if (!capture.recipe || !KEEPS_POINTER.has(capture.recipe)) await parkPointer(page)
  await settle(page, capture.settleMs)
  await shot(page, outPath, { fullPage: capture.fullPage })
  await dropComposerDraft(page)
}

/**
 * #EXP-2425: what a view typed into the New composer is a SYNCED draft, so
 * every later view with that composer (Home, the sidebar menus, the inbox)
 * photographed a `/` or an `Explain #`. Empty it and give the debounced write
 * a moment. Best effort: the shot is already taken.
 */
async function dropComposerDraft(page: Page): Promise<void> {
  const field = page.getByTestId(`new-composer-field`).first()
  if ((await field.count()) === 0) return
  if ((await field.inputValue({ timeout: 1_000 }).catch(() => ``)) === ``) return
  await field.fill(``, { timeout: 3_000 }).catch(() => {})
  await page.waitForTimeout(1_500)
}

/**
 * Snapshot the demo user's notification read state, so every view can be
 * photographed against it (EXP-666 — see `lib/demo-notifications.ts` for why).
 *
 * DYNAMIC import for the same reason as the support token: the helper pulls in
 * `@/db/connection`, and a `--views board` run on a host without `DATABASE_URL`
 * has no business opening a database. A host that cannot reach the database
 * simply does not pin the badge — the capture is still taken.
 */
async function resolveNotificationBaseline(): Promise<
  { snapshot: readonly NotificationReadState[]; restore: () => Promise<void> } | undefined
> {
  try {
    const {
      snapshotDemoNotifications,
      restoreDemoNotifications,
      snapshotDemoChatArchives,
      restoreDemoChatArchives,
    } = await import(`./lib/demo-notifications`)
    const snapshot = await snapshotDemoNotifications()
    // #EXP-1388: and the archived chats (the chat-selection recipe archives one).
    const archives = await snapshotDemoChatArchives()
    if (snapshot.length === 0 && !archives) return undefined
    return {
      snapshot,
      restore: async () => {
        await restoreDemoNotifications(snapshot)
        if (archives) await restoreDemoChatArchives(archives)
      },
    }
  } catch (err) {
    console.warn(
      `  not pinning the unread badge: ${err instanceof Error ? err.message : String(err)}`
    )
    return undefined
  }
}

/**
 * The re-clock of the seeded "X ago" labels (EXP-913, `lib/demo-reclock.ts`).
 * Dynamic for the same reason as the baselines above; a host without a
 * database simply photographs whatever age the rows have reached.
 */
async function resolveReclock(): Promise<(() => Promise<unknown>) | undefined> {
  try {
    const { reclockDemoRows } = await import(`./lib/demo-reclock`)
    await reclockDemoRows()
    return () => reclockDemoRows()
  } catch (err) {
    console.warn(
      `  not re-clocking the seeded labels: ${err instanceof Error ? err.message : String(err)}`
    )
    return undefined
  }
}

async function main() {
  const args = parseArgs(process.argv.slice(2))

  // EXP-913, FIRST thing: the orchestrator judges this lane on the results
  // file, so a run that dies before its first view (a DB lookup, a browser
  // that will not launch) must not be read against the PREVIOUS run's rows.
  // An empty array says "this run recorded nothing" — which is the truth.
  const results: Result[] = []
  writeResults(args.out, results)

  // A plain-http base gets an h2 front, or client navigations never settle
  // (lib/h2-front.ts).
  const front = await captureBase(args.baseUrl)
  console.log(`base ${args.baseUrl}${front.url === args.baseUrl ? `` : ` via h2 front ${front.url}`}`)
  args.baseUrl = front.url
  const ctx = recipeContext(args.baseUrl)
  console.log(`out  ${args.out}`)

  // One lookup for the whole run, and only when a wanted view needs it.
  const wantsDb = FORM_FACTORS_ORDER.some((formFactor) =>
    args.formFactors.includes(formFactor)
      ? viewsFor(formFactor).some(
          (view) =>
            (!args.viewIds || args.viewIds.includes(view.id)) &&
            unresolvedDbPlaceholders((captureFor(view, formFactor) as WebCapture).route, {})
              .length > 0
        )
      : false
  )
  const db = wantsDb ? await resolveDbPlaceholders() : {}
  // Before the first view, so the baseline is the SEEDED state and not
  // whatever the first few captures already cleared.
  const notificationBaseline = await resolveNotificationBaseline()
  const reclock = await resolveReclock()

  const browser = await chromium.launch()

  try {
    for (const formFactor of args.formFactors) {
      const wanted = viewsFor(formFactor).filter(
        (view) => !args.viewIds || args.viewIds.includes(view.id)
      )
      if (args.viewIds) {
        const unknown = args.viewIds.filter((id) => !wanted.some((view) => view.id === id))
        for (const id of unknown) {
          console.warn(`  skip ${id} — no ${formFactor} capture in the catalog`)
        }
      }
      if (wanted.length === 0) continue

      console.log(`\n=== ${formFactor} (${wanted.length} views) ===`)
      const geometry = FORM_FACTORS[formFactor]

      // One signed-in context per IDENTITY per form factor; the anonymous views
      // each get a throwaway one so no session cookie can leak into a /auth shot.
      const sessions = new Map<
        Exclude<WebIdentity, `anonymous`>,
        { context: BrowserContext; page: Page }
      >()

      try {
        for (const view of wanted) {
          const capture = captureFor(view, formFactor) as WebCapture
          const outPath = resolve(args.out, formFactor, `${view.id}.png`)
          const identity = identityFor(capture)

          const unresolved = unresolvedDbPlaceholders(capture.route, db)
          if (unresolved.length > 0) {
            // Skipped, not failed: without the token the route 404s and the shot
            // would be a "link expired" card filed under the view's name; without
            // the issue ids the composer renders empty under the chipped view's.
            console.warn(
              `  skip  ${view.id} — no ${unresolved.join(`/`)} (re-seed, and export ` +
                `BETTER_AUTH_SECRET so the support token can be minted)`
            )
            continue
          }

          let page: Page | undefined
          let throwaway: BrowserContext | null = null
          try {
            // Every view starts from the same unread badge (EXP-666). Restoring
            // BEFORE navigating leaves the whole anchor + settle window for
            // Electric to deliver it, so the badge is stable by the time the
            // shutter opens. EXP-913: and at the seeded age of every "X ago".
            await reclock?.()
            await notificationBaseline?.restore()

            if (identity === `anonymous`) {
              throwaway = await launchContext(browser, geometry, args.appearance)
              page = await throwaway.newPage()
            } else {
              // One long-lived context per identity: signing in is the slowest
              // step in the lane, and the two never share cookies.
              let session = sessions.get(identity)
              if (!session) {
                const credentials = CREDENTIALS[identity]
                const context = await launchContext(browser, geometry, args.appearance)
                // In the map BEFORE signing in, so a failed sign-in is recycled
                // like any other failure below.
                session = { context, page: await context.newPage() }
                sessions.set(identity, session)
                console.log(`  signing in as ${credentials.email}`)
                await login(session.page, args.baseUrl, credentials, credentials.landing)
              }
              page = session.page
            }

            await withDeadline(
              captureView(page, capture, ctx, outPath, db, webWaitsForFeed(view)),
              VIEW_DEADLINE_MS,
              view.id
            )
            results.push({ formFactor, viewId: view.id, bytes: fileSize(outPath) })
            console.log(`  ok    ${view.id}`)
          } catch (err) {
            const message = err instanceof Error ? err.message.split(`\n`)[0]! : String(err)
            results.push({ formFactor, viewId: view.id, error: message })
            console.error(`  FAIL  ${view.id} — ${message}`)
            // Best-effort evidence of what was actually on screen.
            if (page) {
              await withDeadline(
                shot(page, resolve(args.out, formFactor, `_failed-${view.id}.png`)),
                30_000,
                `failure shot`
              ).catch(() => {})
            }
            // Recycle the identity's context: a page left mid-recipe, crashed
            // or still running a timed-out wait would otherwise fail every
            // later view that shares it. The next view signs in afresh.
            const session = identity === `anonymous` ? undefined : sessions.get(identity)
            if (session) {
              sessions.delete(identity as Exclude<WebIdentity, `anonymous`>)
              await session.context.close().catch(() => {})
            }
          } finally {
            if (throwaway) await throwaway.close().catch(() => {})
            writeResults(args.out, results)
          }
        }
      } finally {
        for (const session of sessions.values()) await session.context.close().catch(() => {})
      }
    }
  } finally {
    await browser.close()
    await front.close()
    // The last view's side effects too: the native lanes capture over the
    // same database after this one.
    await notificationBaseline?.restore().catch(() => {})
  }

  if (results.length === 0) {
    console.log(`\nnothing to capture`)
    return
  }
  printSummary(results)
  const failed = results.filter((result) => result.error !== undefined)
  console.log(`\n${results.length - failed.length} captured, ${failed.length} failed → ${args.out}`)
  if (failed.length > 0) process.exit(1)
}

main().catch((err) => {
  console.error(err)
  process.exit(1)
})
