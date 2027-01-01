/* The built ARC docs in Chromium under agentremotecontrols.com's docs CSP:
   no CSP or console errors on a set of pages, the search finds a page, and
   (with a shots dir) a picture of each page, desktop and phone.
   `bun run scripts/paint-check.ts <baseUrl> [shotsDir]`, with the docs
   served under /docs: the arc-os site's Caddyfile, or `scripts/serve.ts`. */
import { chromium } from "playwright"
import { mkdirSync } from "node:fs"

const base = process.argv[2] ?? `http://localhost:4392`
const shots = process.argv[3]
const PAGES = [`/docs/`, `/docs/get-started/`, `/docs/get-started/agent/`, `/docs/using/talking/`, `/docs/using/asks/`, `/docs/using/phone-app/`, `/docs/build/`, `/docs/build/ask-your-agent/`, `/docs/build/screens/`, `/docs/build/input/`, `/docs/build/example/`, `/docs/build/try/`, `/docs/build/reference/`, `/docs/sdk/`, `/docs/sdk/genui/`, `/docs/sdk/genui/reference/components/button/`, `/docs/sdk/apps/`]
const SIZES = { desktop: { width: 1280, height: 860 }, phone: { width: 390, height: 844 } }

if (shots) mkdirSync(shots, { recursive: true })
const browser = await chromium.launch()
const problems: string[] = []
for (const [form, viewport] of Object.entries(SIZES)) {
  const page = await browser.newPage({ viewport, deviceScaleFactor: 2 })
  page.on(`console`, (m) => {
    if (m.type() === `error`) problems.push(`${page.url()}: ${m.text()}`)
  })
  page.on(`pageerror`, (e) => problems.push(`${page.url()}: ${e.message}`))
  for (const path of PAGES) {
    const res = await page.goto(`${base}${path}`, { waitUntil: `networkidle` })
    if (!res?.ok()) problems.push(`${path}: HTTP ${res?.status()}`)
    if (shots) await page.screenshot({ path: `${shots}/${form}${path.replace(/\//g, `_`)}.png` })
  }
  if (form === `desktop`) {
    await page.goto(`${base}/docs/`, { waitUntil: `networkidle` })
    await page.click(`site-search button`)
    await page.keyboard.type(`orange key`)
    const hit = await page.waitForSelector(`.pagefind-ui__result-link`, { timeout: 10_000 }).catch(() => null)
    if (!hit) problems.push(`search: no result for "orange key"`)
    else if (shots) await page.screenshot({ path: `${shots}/desktop_search.png` })
  }
  await page.close()
}
await browser.close()
if (problems.length) {
  console.error(problems.join(`\n`))
  process.exit(1)
}
console.log(`${PAGES.length} pages × ${Object.keys(SIZES).length} sizes: no errors; search works`)
