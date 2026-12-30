// #EXP-2976: THE APPEARANCE SETTING ×4 (fixtures/appearance.json is the spec):
// the options, how the stored choice and the system's look resolve to one mode,
// and `inkOnLight`, which keeps a colour somebody picked readable on white.

import fixture from "../fixtures-runtime/appearance.json" with { type: "json" }

export const APPEARANCE = fixture

export type AppearanceMode = `light` | `dark`
export type AppearanceChoice = AppearanceMode | `system`

/** The stored value as a choice; anything else is the default. */
export function parseAppearance(stored: string | null | undefined): AppearanceChoice {
  return stored === `light` || stored === `dark` || stored === `system`
    ? stored
    : (APPEARANCE.default as AppearanceChoice)
}

/** The mode a client draws in. */
export function appearanceMode(choice: AppearanceChoice, systemDark: boolean): AppearanceMode {
  if (choice === `system`) return systemDark ? `dark` : `light`
  return choice
}

const HEX = /^#[0-9a-f]{6}$/i

function luminance(channels: number[]): number {
  const [r, g, b] = channels.map((value) => {
    const c = value / 255
    return c <= 0.04045 ? c / 12.92 : Math.pow((c + 0.055) / 1.055, 2.4)
  })
  return 0.2126 * r! + 0.7152 * g! + 0.0722 * b!
}

/**
 * A stored colour (status, board, label, app) as it is drawn in light mode:
 * itself when it reads on white, `null` (= the text colour) when it is the
 * dark look's near-white, else the same hue scaled down until it reads.
 * Dark mode never calls this.
 */
export function inkOnLight(hex: string): string | null {
  if (!HEX.test(hex)) return hex
  const channels = [1, 3, 5].map((at) => parseInt(hex.slice(at, at + 2), 16))
  const { nearWhite, contrast, stepPercent } = APPEARANCE.ink
  const min = Math.min(...channels)
  if (min >= nearWhite.min && Math.max(...channels) - min <= nearWhite.spread) return null
  for (let percent = 100; percent > 0; percent -= stepPercent) {
    const scaled = channels.map((c) => Math.floor((c * percent + 50) / 100))
    if (1.05 / (luminance(scaled) + 0.05) >= contrast) {
      return percent === 100 ? hex : `#${scaled.map((c) => c.toString(16).padStart(2, `0`)).join(``)}`
    }
  }
  return `#000000`
}
