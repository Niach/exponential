// #EXP-2245: times a COLD page load (a new document: reload, typed URL) of a
// BUILT app with seeded data: navigation start → the first frame whose page
// shows its real rows (a seeded text in the page, no placeholder), for Home,
// Chats, a board and a chat. One profile directory holds the browser's
// state between loads (HTTP cache, service worker, OPFS), like a person's
// browser. Run under Node (not bun):
//
//   node scripts/probe-cold-load.mjs --base-url https://localhost:3000 \
//     --chat <session id> [--latency 80] [--runs 5] [--offline] [--in-app-only] [--profile dir] [--out file.json] [--shots dir]
//
// The last row, `chat (in app)`, is not a cold load: the Chats page is loaded
// cold, left to settle, and the chat's row is clicked; the time is click →
// the first frame with the transcript (a chat opened in a running app).
//
// `--offline`: after one warm visit per page the network goes away and the
// loads are timed with the server unreachable (null = the page never showed
// its rows). Signs in as the screenshots demo user (`bun run seed:screenshots`).
import { chromium } from "playwright"
import { mkdtempSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"

const arg = (name, fallback) => {
  const at = process.argv.indexOf(`--${name}`)
  return at === -1 ? fallback : process.argv[at + 1]
}
const flag = (name) => process.argv.includes(`--${name}`)
const base = arg(`base-url`, `https://localhost:3000`)
const latency = Number(arg(`latency`, `80`))
const runs = Number(arg(`runs`, `5`))
const offline = flag(`offline`)
const inAppOnly = flag(`in-app-only`)
const out = arg(`out`, null)
const shots = arg(`shots`, null)
const profile = arg(`profile`, mkdtempSync(join(tmpdir(), `exp-cold-load-`)))
const giveUpMs = Number(arg(`give-up-ms`, `20000`))

// The seeded rows each page must show (scripts/seed-screenshots.ts).
const TEAM = `acme`
// The seeded chat "Spike: offline queue" (found by its title: its id is random).
const CHAT = arg(`chat`, null)
if (!CHAT) throw new Error(`--chat <session id> (the seeded "Spike: offline queue" chat)`)
const PAGES = [
  // Home's own rows are the sidebar's: the boards and the agent row.
  { name: `home`, path: `/home`, scope: `body`, text: `Mobile App` },
  { name: `chats`, path: `/chats`, scope: `main`, text: `Spike: offline queue` },
  { name: `board`, path: `/t/${TEAM}/boards/mobile-app`, scope: `main`, text: `APP-5` },
  { name: `chat`, path: `/t/${TEAM}/sessions/${CHAT}`, scope: `main`, text: `Spike an offline queue` },
]

const context = await chromium.launchPersistentContext(profile, {
  args: [`--ignore-certificate-errors`],
  ignoreHTTPSErrors: true,
  viewport: { width: 1440, height: 900 },
})
// Per document: the first frame whose `scope` holds `text` and no placeholder.
await context.addInitScript(() => {
  const want = () => {
    try {
      return JSON.parse(window.sessionStorage.getItem(`exp.probe.coldLoad`) ?? `null`)
    } catch {
      return null
    }
  }
  const frame = () => {
    const target = want()
    const scope = target ? document.querySelector(target.scope) : null
    if (target && scope && !document.querySelector(`main [aria-busy="true"]`)) {
      if ((scope.innerText ?? ``).includes(target.text)) {
        window.__expColdLoad = { contentMs: Math.round(performance.now()), path: window.location.pathname }
        return
      }
    }
    requestAnimationFrame(frame)
  }
  requestAnimationFrame(frame)
})
const page = context.pages()[0] ?? (await context.newPage())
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
const cdp = await context.newCDPSession(page)
await cdp.send(`Network.enable`)
const network = (isOffline) =>
  cdp.send(`Network.emulateNetworkConditions`, { offline: isOffline, latency, downloadThroughput: -1, uploadThroughput: -1 })
if (latency > 0) await network(false)

/** One cold load of `target`; ms to its rows, or null. */
async function load(target) {
  await page.evaluate((want) => window.sessionStorage.setItem(`exp.probe.coldLoad`, JSON.stringify(want)), {
    scope: target.scope,
    text: target.text,
  })
  await page.goto(`${base}${target.path}`, { waitUntil: `commit`, timeout: giveUpMs }).catch(() => undefined)
  const sample = await page
    .waitForFunction(() => window.__expColdLoad ?? null, null, { timeout: giveUpMs })
    .then((handle) => handle.jsonValue())
    .catch(() => null)
  // Let the page settle (its shapes, what it writes to disk) before the next.
  await page.waitForTimeout(2500)
  return sample?.contentMs ?? null
}

/** The chat opened by a click in the running app; ms click → its rows. */
async function openInApp() {
  if ((await load(PAGES[1])) === null) return null
  return page
    .evaluate(
      ({ href, title, text, giveUp }) =>
        new Promise((resolve) => {
          // The chat's row in the list (a button or a link holding its title).
          const link = [...document.querySelectorAll(`main button, main a`)].find((row) => (row.innerText ?? ``).includes(title))
          if (!link) return resolve(null)
          const start = performance.now()
          const frame = () => {
            const main = document.querySelector(`main`)
            const shown =
              window.location.pathname.includes(href) &&
              main &&
              !document.querySelector(`main [aria-busy="true"]`) &&
              (main.innerText ?? ``).includes(text)
            if (shown) return resolve(Math.round(performance.now() - start))
            if (performance.now() - start > giveUp) return resolve(null)
            requestAnimationFrame(frame)
          }
          link.click()
          requestAnimationFrame(frame)
        }),
      { href: `/sessions/${CHAT}`, title: PAGES[1].text, text: PAGES[3].text, giveUp: giveUpMs }
    )
    .catch(() => null)
}

const median = (values) => {
  const sorted = values.filter((value) => value !== null).sort((a, b) => a - b)
  return sorted.length === 0 ? null : sorted[Math.floor((sorted.length - 1) / 2)]
}

const result = { base, latency, offline, runs, pages: {} }
// The FIRST load of each page in this profile (nothing on disk yet), then
// the repeat loads a returning person gets.
const cold = inAppOnly ? [] : PAGES
for (const target of cold) result.pages[target.name] = { first: await load(target), repeats: [] }
if (offline) await network(true)
for (let run = 0; run < runs; run++) {
  for (const target of cold) {
    result.pages[target.name].repeats.push(await load(target))
    if (shots) await page.screenshot({ path: `${shots}/${offline ? `offline` : `online`}-${target.name}-${run}.png` })
  }
}
const IN_APP = `chat (in app)`
result.pages[IN_APP] = { first: null, repeats: [] }
for (let run = 0; run < runs; run++) result.pages[IN_APP].repeats.push(await openInApp())
const storage = await page.evaluate(() => navigator.storage?.estimate?.().then((estimate) => estimate.usage ?? null)).catch(() => null)
result.storageBytes = storage
await context.close()

console.log(`cold load → first frame with the page's rows; latency ${latency} ms${offline ? `, repeats OFFLINE` : ``}; ${runs} repeats`)
console.log(`| page | first load (empty profile) | repeat load, median | repeats |`)
console.log(`|---|---|---|---|`)
for (const target of [...cold, { name: IN_APP }]) {
  const row = result.pages[target.name]
  row.median = median(row.repeats)
  console.log(`| ${target.name} | ${row.first ?? `none`} | ${row.median ?? `none`} | ${row.repeats.map((value) => value ?? `none`).join(`, `)} |`)
}
console.log(`origin storage: ${storage === null ? `unknown` : `${Math.round(storage / 1024)} KiB`}`)
if (out) writeFileSync(out, JSON.stringify(result, null, 2))
