import { chromium } from "playwright"
const base = `https://localhost:3049`
const browser = await chromium.launch({ args: [`--ignore-certificate-errors`] })
const ctx = await browser.newContext({ viewport: { width: 390, height: 844 }, ignoreHTTPSErrors: true, colorScheme: `dark` })
const page = await ctx.newPage()
await page.goto(`${base}/auth/login`, { waitUntil: `domcontentloaded`, timeout: 90000 })
await page.evaluate(async () => (await fetch(`/api/auth/sign-in/email`, { method: `POST`, headers: { "content-type": `application/json` }, body: JSON.stringify({ email: `starter@exponential.at`, password: `screenshots-starter` }) })).status)
await page.goto(`${base}/onboarding`, { waitUntil: `domcontentloaded`, timeout: 90000 })
await page.getByTestId(`onboarding-board-step`).waitFor({ timeout: 30000 }).catch(async () => { await page.goto(`${base}/onboarding`); await page.getByTestId(`onboarding-board-step`).waitFor({ timeout: 90000 }) })
await page.getByRole(`button`, { name: `Skip` }).click()
await page.getByTestId(`onboarding-invite-step`).waitFor({ timeout: 60000 })
await page.getByRole(`button`, { name: `Skip` }).click()
await page.getByTestId(`onboarding-devices-step`).waitFor({ timeout: 60000 })
await page.waitForTimeout(2500); for (const sw of await page.locator(`[data-testid^="team-setup-device-"][role="switch"]`).all()) await sw.click(); await page.waitForTimeout(1500)
const out0 = await page.evaluate(() => [...document.querySelectorAll(`[data-testid="team-setup-device-badge"]`)].map((w) => ({ b: (() => { const e = w.querySelector(`.xui-Box-root .xui-Box-root`) ?? w.querySelector(`[class*="-badge "]`); const cs = getComputedStyle(e); return [e.className.slice(0,60), cs.borderTopWidth, cs.borderTopColor, cs.backgroundColor, cs.color] })(), line: w.parentElement.getBoundingClientRect().width, kids: [...w.parentElement.children].map((c) => Math.round(c.getBoundingClientRect().width)) }))); console.log(JSON.stringify(out0)); await browser.close(); process.exit(0); const out = await page.evaluate(() => { const s = document.querySelector(`.xui-surface.xui-s-team-setup-badge-shots-mac-02`); const walk = (el, d) => { if (!el || d > 6) return null; const cs = getComputedStyle(el); return { tag: el.tagName, cls: el.className?.toString?.().slice(0, 90), w: Math.round(el.getBoundingClientRect().width), ct: cs.containerType, width: cs.width, display: cs.display, pos: cs.position, kids: [...el.children].map((c) => walk(c, d + 1)) } }; return walk(s, 0) }); console.log(JSON.stringify(out, null, 1)); await browser.close(); process.exit(0); const _x = await page.evaluate(() => [...document.querySelectorAll(`[data-testid="team-setup-device-badge"]`)].map((w) => {
  const chain = []
  let el = w
  for (let i = 0; i < 9 && el; i++) { const cs = getComputedStyle(el); chain.push({ cls: el.className?.toString?.().slice(0, 140), w: el.getBoundingClientRect().width, ct: cs.containerType, width: cs.width, contain: cs.contain, display: cs.display, pos: cs.position, ov: cs.overflow }); el = el.firstElementChild }
  const line = w.parentElement; return { line: line.getBoundingClientRect().width, kids: [...line.children].map((c) => c.getBoundingClientRect().width), chain }
}))
console.log(JSON.stringify(out, null, 1))
await browser.close()
