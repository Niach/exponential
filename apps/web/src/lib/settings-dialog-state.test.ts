import { afterAll, beforeAll, describe, expect, it } from "bun:test"
import { closeSettings, openSettingsFromRoute, settingsDialogState, showSettingsPage } from "./settings-dialog-state"

// A wide browser (the dialog opens only in the client), for this file only.
const host = globalThis as { window?: unknown }
const hadWindow = `window` in host
beforeAll(() => {
  if (!hadWindow) host.window = { innerWidth: 1280 }
})
afterAll(() => {
  if (!hadWindow) delete host.window
})

const open = (pathname: string) => {
  try {
    openSettingsFromRoute({ pathname, search: {} }, `exponential`)
  } catch {
    // The route redirects back to where the app was.
  }
  return settingsDialogState()
}

describe(`settings dialog opening (#EXP-2549 settings-nav.json dialog OPENING)`, () => {
  it(`the gear's bare /settings reopens the page last open in this run; a page URL opens its page`, () => {
    expect(open(`/settings/notifications`).page).toBe(`notifications`)
    showSettingsPage(`security`)
    closeSettings()
    expect(open(`/settings`).page).toBe(`security`)
    closeSettings()
    expect(open(`/t/exponential/settings/members`).page).toBe(`members`)
  })
})
