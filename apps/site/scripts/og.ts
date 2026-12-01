/* Draws an Open Graph card (1200×630) in the site's style with a local
   Chromium: bun scripts/og.ts <out.png> "<headline>" "<lead>"
   /pricing/: bun scripts/og.ts public/og/og-pricing.png "Free for everyone" \
     "Unlimited members, 500 MB of storage per team, coding agents on your own machines. Self-host free, open source under Apache-2.0." */
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"

const [out, headline, lead] = process.argv.slice(2)
if (!out || !headline || !lead) throw new Error(`usage: bun scripts/og.ts <out.png> "<headline>" "<lead>"`)

const asset = (path: string) => readFileSync(join(import.meta.dir, `../public`, path))
const text = (s: string) => s.replaceAll(`&`, `&amp;`).replaceAll(`<`, `&lt;`)
const html = `<!doctype html><meta charset="utf-8"><style>
@font-face { font-family: Geist; font-weight: 100 900; src: url(data:font/woff2;base64,${asset(`fonts/geist-latin.woff2`).toString(`base64`)}) }
* { margin: 0; box-sizing: border-box }
body { width: 1200px; height: 630px; padding: 72px; background: #09090b; color: #fafafa; font-family: Geist; overflow: hidden }
main { height: 426px; border-bottom: 1px solid #27272a; display: flex; flex-direction: column }
header { display: flex; align-items: center; gap: 21px; font-size: 36px; font-weight: 600; letter-spacing: -.36px }
header img { width: 64px; height: 64px }
section { margin: auto 0 }
h1 { font-size: 76px; line-height: 80px; font-weight: 700; letter-spacing: -1.5px }
p { margin-top: 26px; max-width: 920px; font-size: 32px; line-height: 42px; color: #a1a1aa }
footer { margin-top: 26px; font-size: 28px; color: #a1a1aa }
</style><main><header><img src="data:image/svg+xml;base64,${asset(`logo-light.svg`).toString(`base64`)}">Exponential</header>
<section><h1>${text(headline)}</h1><p>${text(lead)}</p></section></main><footer>exponential.at</footer>`

const dir = mkdtempSync(join(tmpdir(), `og-`))
try {
  writeFileSync(join(dir, `og.html`), html)
  const chrome = Bun.spawnSync([
    process.env.CHROME ?? `chromium`, `--headless`, `--hide-scrollbars`, `--user-data-dir=${join(dir, `profile`)}`, `--window-size=1200,630`,
    `--virtual-time-budget=2000`, `--screenshot=${join(process.cwd(), out)}`, join(dir, `og.html`),
  ])
  if (chrome.exitCode !== 0) throw new Error(chrome.stderr.toString())
} finally {
  rmSync(dir, { recursive: true, force: true })
}
