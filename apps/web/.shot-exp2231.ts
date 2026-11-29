import { chromium } from 'playwright'
import { launchContext, login, shot, settle } from './scripts/lib/capture-web'
const base = `http://localhost:5181`
const out = `/tmp/exp2231-stack/adhoc`
const step = process.argv[2] ?? `probe`
const mobile = process.argv[3] === `mobile`
const browser = await chromium.launch()
const ctx = await launchContext(browser, mobile
  ? { viewport: { width: 390, height: 844 }, deviceScaleFactor: 3, isMobile: true }
  : { viewport: { width: 1440, height: 900 }, deviceScaleFactor: 2, isMobile: false })
const page = await ctx.newPage()
page.on(`console`, (m) => { if (m.type() === `error`) console.log(`[console]`, m.text().slice(0, 200)) })
try {
  if (step === `probe`) {
    await page.goto(`${base}/auth/login`)
    await page.waitForTimeout(15000)
    await shot(page, `${out}/probe.png`)
    console.log(await page.locator(`body`).innerText().catch(() => ``))
  } else {
    await login(page, base)
    if (step === `chip`) {
      await page.goto(`${base}/t/acme/sessions/be4bcc34-92de-4ea0-a87f-c4f1d160348c`)
      await page.getByText(/Sandboxed on/).filter({ visible: true }).first().waitFor({ timeout: 45000 })
      await settle(page, 1500)
      await shot(page, `${out}/${mobile ? `web-mobile` : `web`}-session-chip.png`)
    } else if (step === `devices`) {
      await page.goto(`${base}/t/acme/devices`)
      await page.getByText(`Acme build server`).filter({ visible: true }).first().waitFor({ timeout: 45000 })
      await settle(page, 1500)
      await shot(page, `${out}/${mobile ? `web-mobile` : `web`}-devices.png`)
    } else if (step === `settings`) {
      await page.goto(`${base}/t/acme/devices`)
      const card = page.getByText(`Acme build server`).filter({ visible: true }).first()
      await card.waitFor({ timeout: 45000 })
      await settle(page, 1500)
      await shot(page, `${out}/devices-before-settings.png`)
      console.log(`READY`)
    }
  }
} catch (e) {
  console.log(`ERR`, String(e).slice(0, 400))
  await shot(page, `${out}/err-${step}${mobile ? `-m` : ``}.png`)
}
await browser.close()
