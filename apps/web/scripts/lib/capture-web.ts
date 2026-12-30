/**
 * The browser engine every web capture shares (EXP-566).
 *
 * Lifted verbatim out of `capture-social-shots.ts`, which grew it first: the
 * dark-mode context, the "What's new" pre-dismissal, the login walk, the
 * settle-after-anchor beat and the anchor waiter. Both the manifest-driven
 * `capture-views.ts` and the social-card capture now sit on top of it, so the
 * two lanes cannot drift into photographing subtly different apps.
 *
 * Nothing here knows what a "view" is — that is the catalog's job. This file
 * only knows how to drive one Chromium page at a fixed viewport.
 */
import type { Browser, BrowserContext, Page } from "@playwright/test"
import { mkdirSync } from "node:fs"
import { dirname } from "node:path"
import { APPEARANCE, type AppearanceMode } from "@exp/domain-contract/appearance"
import { latestChangelogEntry } from "@/lib/changelog"
import { DEMO_EMAIL, DEMO_PASSWORD } from "../screenshot-demo"

/** The geometry half of a form factor. */
export interface ContextOptions {
  viewport: { width: number; height: number }
  deviceScaleFactor: number
  /** Phone form factors: mobile UA + touch, so the app renders its phone layout. */
  isMobile?: boolean
}

/**
 * A context pinned to the demo instance's conditions: self-signed certs
 * accepted (captures go through the Caddy h2 proxy on https://localhost:3000),
 * the app's dark default, or its light appearance (#EXP-2976: chosen as a
 * person would have, in this browser's storage), and a fixed locale/timezone so relative dates and
 * number formats are byte-stable between runs.
 */
export async function launchContext(
  browser: Browser,
  options: ContextOptions,
  appearance: AppearanceMode = `dark`
): Promise<BrowserContext> {
  const context = await browser.newContext({
    viewport: options.viewport,
    deviceScaleFactor: options.deviceScaleFactor,
    isMobile: options.isMobile,
    hasTouch: options.isMobile,
    ignoreHTTPSErrors: true,
    colorScheme: appearance,
    locale: `en-US`,
    timezoneId: `Europe/Berlin`,
  })
  if (appearance === `light`) {
    await context.addInitScript(([key]) => window.localStorage.setItem(key, `light`), [APPEARANCE.storageKey])
  }
  // Pre-dismiss the sidebar "What's new" card — a screenshot store shouldn't
  // carry a release-specific banner that changes every ship (key + semantics:
  // lib/changelog-seen.ts).
  const head = latestChangelogEntry()
  if (head) {
    await context.addInitScript(
      ([id]) => window.localStorage.setItem(`exp.changelogSeenId`, id),
      [head.id]
    )
  }
  return context
}

/** Sign the demo user in and wait until a team route has taken over. */
/** #EXP-2027: a signed-in member lands in a team (phones) or on Home (md+). */
export const APP_LANDING = /\/(chats|t\/|home(\?|$))/

export async function login(
  page: Page,
  baseUrl: string,
  credentials?: { email: string; password: string },
  /**
   * Where a successful sign-in lands. The demo user has a team, so it is
   * `/chats` on a phone (#EXP-2109) and the team-less `/home` from md+; the
   * team-less newcomer (EXP-566) is bounced to `/onboarding` instead, and
   * waiting for a team URL would time out on the happy path.
   */
  landing: string | RegExp = APP_LANDING
): Promise<void> {
  await page.goto(`${baseUrl}/auth/login`)
  // EXP-857: the page opens on the Continue list; the password form sits
  // behind "Continue with email" (the capture stack has no mail transport, so
  // that button reveals the password form rather than the code field).
  // NEW-46: a cold dev server can lose the client entry on the first load
  // (Caddy answers 502 while vite still compiles it) and the page never
  // hydrates: one reload before the click times out instead of a failed view.
  const continueWithEmail = page.getByRole(`button`, { name: `Continue with email` })
  if (!(await continueWithEmail.isVisible({ timeout: 10_000 }).catch(() => false))) {
    await page.reload()
  }
  await continueWithEmail.click()
  await page.fill(`#email`, credentials?.email ?? DEMO_EMAIL)
  await page.fill(`#password`, credentials?.password ?? DEMO_PASSWORD)
  await page.getByRole(`button`, { name: `Continue`, exact: true }).click()
  await page.waitForURL(landing, { timeout: 30_000 })
}

/**
 * Give Electric a beat after the anchor text lands: avatars, icon fonts and the
 * remaining shapes stream in just behind the first paint. `networkidle` is
 * best-effort — the app holds 19 long-polls open, so it usually never fires and
 * the 10s cap is the real timer.
 */
export async function settle(page: Page, extraMs = 1_200): Promise<void> {
  await page.waitForLoadState(`networkidle`, { timeout: 10_000 }).catch(() => {})
  await page.waitForTimeout(extraMs)
}

/**
 * EXP-1558: park the pointer in the top-left corner (the window chrome above
 * the team switcher, which hovers nothing). Playwright's mouse stays wherever
 * the last click left it, across views on the same page, so a list row under
 * it lit up in the shot (ask-dock, chats) where no other client lights one.
 */
export async function parkPointer(page: Page): Promise<void> {
  await page.mouse.move(0, 0).catch(() => {})
}

/** What the capturer waits for before it presses the shutter (catalog `Anchor`). */
export interface AnchorSpec {
  text?: string
  testId?: string
  timeoutMs?: number
}

/**
 * Wait for a view's anchor. `testId` wins when both are given — it is the
 * stabler of the two. An anchor with neither is a manifest bug, so it throws
 * rather than silently photographing whatever happens to be on screen.
 */
export async function waitForAnchor(page: Page, anchor: AnchorSpec): Promise<void> {
  const timeout = anchor.timeoutMs ?? 30_000
  // Filter to VISIBLE matches: the mobile layout keeps the list route in the
  // DOM under a pushed detail view, so `.first()` alone can land on a hidden
  // copy of the text and wait on it forever.
  if (anchor.testId) {
    await page.getByTestId(anchor.testId).filter({ visible: true }).first().waitFor({ timeout })
    return
  }
  if (anchor.text) {
    await page.getByText(anchor.text).filter({ visible: true }).first().waitFor({ timeout })
    return
  }
  throw new Error(`anchor has neither text nor testId`)
}

/** #EXP-1891: the feed's rows reach the transcript in this long (the stub's
 *  dial + replay; desktop gives its `EXP_DEV_WAIT_FEED` the same order). */
export const FEED_ROWS_TIMEOUT_MS = 45_000

/**
 * #EXP-1891: wait until the session view's transcript draws a feed row
 * (`transcript-feed` with `data-feed="rows"`): the relay stub's replay
 * lands after the header, so an anchor on the header pictured "No live
 * transcript". Throws naming the stub when it never comes.
 */
export async function waitForFeedRows(page: Page, timeout = FEED_ROWS_TIMEOUT_MS): Promise<void> {
  try {
    await page.locator(`[data-testid="transcript-feed"][data-feed="rows"]`).filter({ visible: true }).first().waitFor({ timeout })
  } catch {
    throw new Error(
      `no feed rows in the session view after ${timeout} ms: the relay stub ` +
        `(bun run screenshots:desktop) serves this chat's feed; "No live transcript" = it is not`
    )
  }
}

/** Write the PNG, creating the directory tree on the way. */
export async function shot(
  page: Page,
  outPath: string,
  options: { fullPage?: boolean } = {}
): Promise<void> {
  mkdirSync(dirname(outPath), { recursive: true })
  await page.screenshot({ path: outPath, fullPage: options.fullPage ?? false })
}
