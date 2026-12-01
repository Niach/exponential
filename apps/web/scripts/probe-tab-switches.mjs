// #EXP-2241: drives the tab-switch probe (src/lib/tab-switch-probe.ts) over
// the sidebar's top tabs of a BUILT app with seeded data and prints, per tab,
// switch start → first frame with content (ms) in four states: the first
// visit after a cold load, a second visit, after the session cache expired
// (35 s idle before each switch) and after the page-only collections were
// dropped (6 min idle). Run under Node (not bun):
//
//   node scripts/probe-tab-switches.mjs --base-url https://localhost:3000 \
//     [--latency 80] [--idle-ms 35000] [--long-idle-ms 360000] [--out file.json] [--shots dir]
//
// Signs in as the screenshots demo user (`bun run seed:screenshots`).
import { chromium } from "playwright"
import { writeFileSync } from "node:fs"

const arg = (name, fallback) => {
  const at = process.argv.indexOf(`--${name}`)
  return at === -1 ? fallback : process.argv[at + 1]
}
const base = arg(`base-url`, `https://localhost:3000`)
const latency = Number(arg(`latency`, `80`))
const idleMs = Number(arg(`idle-ms`, `35000`))
const longIdleMs = Number(arg(`long-idle-ms`, `360000`))
const out = arg(`out`, null)
const shots = arg(`shots`, null)

const TABS = [
  [`assistant`, `[data-testid="sidebar-assistant"]`],
  [`needs-you`, `[data-testid="nav-needs-you"]`],
  [`chats`, `[data-testid="nav-chats"]`],
  [`drafts`, `[data-testid="nav-drafts"]`],
  [`device`, `[data-testid="sidebar-device-row"] a`],
  [`ci`, `[data-testid="nav-ci"]`],
  [`board`, `[data-testid="sidebar-board-row"] a`],
  [`repo`, `[data-testid="sidebar-repository-row"] a`],
  [`app`, `[data-testid="apps-row"]`],
  [`agent`, `[data-testid="agents-row"]`],
  [`settings`, `[data-testid="sidebar-settings"]`],
]
const HOME = `[data-testid="sidebar-home"]`

const browser = await chromium.launch({ args: [`--ignore-certificate-errors`] })
const context = await browser.newContext({ ignoreHTTPSErrors: true, viewport: { width: 1440, height: 900 } })
await context.addInitScript(() => window.localStorage.setItem(`exp.probe.tabSwitch`, `1`))
const page = await context.newPage()
await page.goto(`${base}/auth/login`)
const signedIn = await page.evaluate(
  async () =>
    (
      await fetch(`/api/auth/sign-in/email`, {
        method: `POST`,
        headers: { "content-type": `application/json` },
        body: JSON.stringify({ email: `demo@exponential.at`, password: `screenshots-demo` }),
      })
    ).status
)
if (signedIn !== 200) throw new Error(`sign-in answered ${signedIn}`)
if (latency > 0) {
  const cdp = await context.newCDPSession(page)
  await cdp.send(`Network.enable`)
  await cdp.send(`Network.emulateNetworkConditions`, { offline: false, latency, downloadThroughput: -1, uploadThroughput: -1 })
}

const coldStart = Date.now()
await page.goto(`${base}/home`)
await page.waitForSelector(`[data-testid="nav-ci"]`, { timeout: 60_000 })
const coldMs = Date.now() - coldStart
await page.waitForTimeout(8000)

// What each switch asked the server for (tRPC procedures, shape snapshots).
let asked = []
page.on(`request`, (request) => {
  const url = new URL(request.url())
  if (url.pathname.startsWith(`/api/trpc/`)) asked.push(`trpc:${url.pathname.slice(10)}`)
  else if (url.pathname === `/api/auth/get-session`) asked.push(`auth:get-session`)
  else if (url.pathname.startsWith(`/api/shapes/`) && [...url.searchParams.keys()].some((key) => key.startsWith(`subset__`))) asked.push(`subset:${url.pathname.slice(12)}`)
  else if (url.pathname.startsWith(`/api/shapes/`) && url.searchParams.get(`offset`) === `-1`) asked.push(`shape:${url.pathname.slice(12)}`)
})

/** Press `selector`, wait for the probe's sample of that switch. */
async function switchTo(selector) {
  const before = await page.evaluate(() => window.__expTabSwitches.length)
  asked = []
  // An in-page click: the sidebar may have scrolled the row out of view.
  await page.evaluate((query) => document.querySelector(query).click(), selector)
  await page
    .waitForFunction((n) => window.__expTabSwitches.length > n && window.__expTabSwitches.at(-1).contentMs !== null, before, { timeout: 35_000 })
    .catch(() => undefined)
  await page.waitForTimeout(1500)
  const sample = await page.evaluate((n) => window.__expTabSwitches[n] ?? null, before)
  return sample ? { ...sample, asked: [...asked] } : null
}

async function round(name, waitBefore) {
  const row = {}
  for (const [tab, selector] of TABS) {
    if (waitBefore > 0) await page.waitForTimeout(waitBefore)
    row[tab] = await switchTo(selector)
    if (shots) await page.screenshot({ path: `${shots}/${name}-${tab}.png` })
    const home = await switchTo(HOME)
    if (tab === `chats`) row.home = home
  }
  return row
}

const result = { base, latency, coldMs, rounds: {} }
result.rounds.first = await round(`first`, 0)
result.rounds.second = await round(`second`, 0)
result.rounds.sessionExpired = await round(`session-expired`, idleMs)
await page.waitForTimeout(longIdleMs)
result.rounds.longIdle = await round(`long-idle`, 0)
await browser.close()

const names = [`home`, ...TABS.map(([tab]) => tab)]
const cell = (sample) => (sample ? `${sample.contentMs ?? `>30000`} (${sample.gateMs}/${sample.placeholderMs})` : `-`)
console.log(`cold load to chrome: ${coldMs} ms; latency ${latency} ms; cells = content ms (gate ms / placeholder ms)`)
console.log(`| tab | first visit | second visit | session cache expired | after ${Math.round(longIdleMs / 60_000)} min idle |`)
console.log(`|---|---|---|---|---|`)
for (const tab of names) {
  const r = result.rounds
  console.log(`| ${tab} | ${cell(r.first[tab])} | ${cell(r.second[tab])} | ${cell(r.sessionExpired[tab])} | ${cell(r.longIdle[tab])} |`)
}
if (out) writeFileSync(out, JSON.stringify(result, null, 2))
