import type { Locator, Page } from "@playwright/test"
import { eq } from "drizzle-orm"
import { users } from "../../src/db/auth-schema"
import { db } from "../../src/db/connection"
import { devices } from "../../src/db/schema"
import { createTeamThroughOnboarding, registerUser } from "./helpers/auth"
import { expect, test, type AppFixture } from "./fixtures"

// FEED-366 / EXP-2615: the settings dialog is a genUI surface; the overlays
// its pages open are the app's own (@exp/ui Prompt, Picker popover or sheet),
// <body> portals at z-50. They used to paint UNDER the dialog's overlay layer
// (z 52), so "Remove device" showed a confirmation nobody could click and a
// Picker opened behind the dialog. Each overlay must be the topmost element
// at its own centre, and its own dismissal must leave the settings dialog open.

test.describe.configure({ timeout: 240_000 })

const VIEWPORTS = [
  { name: `web`, viewport: { width: 1440, height: 960 } },
  { name: `web-mobile`, viewport: { width: 390, height: 844 } },
] as const

async function seedDevice(app: AppFixture): Promise<string> {
  const [user] = await db.select({ id: users.id }).from(users).where(eq(users.email, app.owner.email))
  if (!user) throw new Error(`owner ${app.owner.email} not found`)
  const [row] = await db
    .insert(devices)
    .values({ userId: user.id, deviceId: `${app.namespace}-desktop`, label: `Desk ${app.namespace}`, kind: `desktop`, platform: `macos` })
    .returning({ id: devices.id })
  return row!.id
}

/** Whether [overlay] is what a click at its centre lands on. */
async function isTopmost(overlay: Locator): Promise<boolean> {
  return overlay.evaluate((el) => {
    const rect = el.getBoundingClientRect()
    const hit = document.elementFromPoint(rect.x + rect.width / 2, rect.y + rect.height / 2)
    return hit !== null && el.contains(hit)
  })
}

/** Opens [path] (a settings URL) until the settings dialog stands on it. */
async function openSettings(page: Page, path: string, ready: Locator) {
  // A cold settings URL opens the dialog over Home; the dev server's first
  // compile can reload the page under it, so retry until the page stands.
  await expect(async () => {
    await page.goto(path)
    await expect(ready).toBeVisible({ timeout: 30_000 })
  }).toPass({ timeout: 150_000 })
}

for (const { name, viewport } of VIEWPORTS) {
  test(`overlays opened inside the settings dialog paint above it and take clicks (${name})`, async ({ app, page }) => {
    await registerUser(page, app.owner)
    const teamSlug = await createTeamThroughOnboarding(page, `${app.namespace} team`, app.boardName)
    const deviceId = await seedDevice(app)
    await page.setViewportSize(viewport)

    const settings = page.locator(`.settings-dialog-surface [role=dialog]`).first()

    // The device page's Danger zone: "Remove device" asks first (Prompt).
    const remove = page.getByRole(`button`, { name: /Remove device/ }).first()
    await openSettings(page, `/devices/${deviceId}/settings`, remove)
    await remove.scrollIntoViewIfNeeded()
    await remove.click()
    const prompt = page.getByRole(`alertdialog`)
    await expect(prompt).toBeVisible()
    await expect.poll(() => isTopmost(prompt)).toBe(true)
    await prompt.getByRole(`button`, { name: `Cancel` }).click()
    await expect(prompt).toBeHidden()
    await expect(settings).toBeVisible()

    // Agents › Lead Assistant: a Picker (popover wide, sheet on phones).
    const lead = page.getByRole(`button`, { name: /Lead Assistant/ })
    await openSettings(page, `/t/${teamSlug}/settings/agents`, lead)
    await lead.click()
    const picker = page.locator(`[data-radix-popper-content-wrapper] > *, [data-slot=sheet-content]`).first()
    await expect(picker).toBeVisible()
    await expect.poll(() => isTopmost(picker)).toBe(true)
    await page.keyboard.press(`Escape`)
    await expect(picker).toBeHidden()
    await expect(settings).toBeVisible()
  })
}

// The other direction: settings opened while an app dialog is up (a settings
// link inside it) stacks above that dialog. In the app tree the dialog sat
// before every <body> portal, so at the shared z-50 the open dialog won.
test(`the settings dialog opened over an app dialog paints above it`, async ({ app, page }) => {
  await registerUser(page, app.owner)
  await createTeamThroughOnboarding(page, `${app.namespace} team`, app.boardName)

  await page.getByRole(`button`, { name: /search/i }).first().click()
  const search = page.getByRole(`dialog`).filter({ has: page.getByPlaceholder(`Search issues`) })
  await expect(search).toBeVisible()
  // What a settings link inside the dialog does: a client-side navigation.
  await page.evaluate(() => {
    history.pushState({}, ``, `/settings/account`)
    dispatchEvent(new PopStateEvent(`popstate`))
  })
  const settings = page.locator(`.settings-dialog-surface [role=dialog]`).first()
  await expect(settings).toBeVisible()
  await expect.poll(() => isTopmost(settings)).toBe(true)
})
