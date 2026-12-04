import { chromium } from "playwright"
const [,, tag, outDir] = process.argv
const base = `https://localhost:3049`
const browser = await chromium.launch({ args: [`--ignore-certificate-errors`] })
for (const [ff, viewport, scale] of [[`web`, { width: 1440, height: 1000 }, 2], [`web-mobile`, { width: 390, height: 844 }, 3], [`narrow`, { width: 300, height: 844 }, 3]]) {
  const ctx = await browser.newContext({ viewport, deviceScaleFactor: scale, ignoreHTTPSErrors: true, colorScheme: `dark` })
  const page = await ctx.newPage()
  await page.goto(`${base}/auth/login`, { waitUntil: `domcontentloaded`, timeout: 90000 })
  const r = await page.evaluate(async () => (await fetch(`/api/auth/sign-in/email`, { method: `POST`, headers: { "content-type": `application/json` }, body: JSON.stringify({ email: `starter@exponential.at`, password: `screenshots-starter` }) })).status)
  console.log(`signin`, r)
  await page.goto(`${base}/onboarding`, { waitUntil: `domcontentloaded`, timeout: 90000 })
  await page.getByTestId(`onboarding-board-step`).waitFor({ timeout: 30000 }).catch(async () => { await page.goto(`${base}/onboarding`); await page.getByTestId(`onboarding-board-step`).waitFor({ timeout: 90000 }) })
  await page.waitForTimeout(1500)
  await page.screenshot({ path: `${outDir}/${ff}-board-${tag}.png` })
  // skip board, then people
  await page.getByRole(`button`, { name: `Skip` }).click()
  await page.getByTestId(`onboarding-invite-step`).waitFor({ timeout: 60000 })
  await page.getByRole(`button`, { name: `Skip` }).click()
  await page.getByTestId(`onboarding-devices-step`).waitFor({ timeout: 60000 })
  await page.waitForTimeout(1500)
  for (const sw of await page.locator(`[data-testid^="team-setup-device-"][role="switch"]`).all()) await sw.click()
  await page.waitForTimeout(1500)
  await page.screenshot({ path: `${outDir}/${ff}-devices-${tag}.png` })
  await ctx.close()
}
await browser.close()
