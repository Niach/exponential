import { describe, expect, test } from "bun:test"
import fixture from "../fixtures/focus-ring.json" with { type: "json" }
import { BUILTIN_THEME_IDS, builtinTheme } from "./themes"
import { MODES } from "./theme"
import { activeMarker, FOCUS_RING, focusContrast, focusOutline, focusRingFixture } from "./focus-ring"
import { BASE_CSS } from "./web/base-css"

describe(`#EDE-301 focus ring`, () => {
  test(`the fixture is the TS reference's`, () => {
    const fresh = JSON.parse(JSON.stringify(focusRingFixture(``))) as typeof fixture
    expect(fresh.themes).toEqual(fixture.themes)
    expect(fresh.recipe).toEqual(fixture.recipe)
  })

  test(`every built-in ring keeps 3:1 on every surface it sits on`, () => {
    for (const id of BUILTIN_THEME_IDS)
      for (const mode of MODES) {
        const { min, surface } = focusContrast(builtinTheme(id), mode)
        expect({ id, mode, surface, ok: min >= FOCUS_RING.minContrast }).toEqual({ id, mode, surface, ok: true })
      }
  })

  test(`the exponential ring is zinc-400 on dark, zinc-500 on light, >= 3.8:1`, () => {
    const t = builtinTheme(`exponential`)
    expect(t.modes.dark.color.ring).toBe(`#a1a1aa`)
    expect(t.modes.light.color.ring).toBe(`#71717a`)
    for (const mode of MODES) expect(focusContrast(t, mode).min).toBeGreaterThanOrEqual(3.8)
  })

  test(`only keyboard focus rings; the marker is separate`, () => {
    const frame = { x: 0, y: 0, width: 10, height: 10 }
    expect(focusOutline({ target: `field`, origin: `autofocus`, frame, radius: 4 })).toBeNull()
    expect(focusOutline({ target: `button`, origin: `pointer`, frame, radius: 4 })).toBeNull()
    expect(focusOutline({ target: `button`, origin: `keyboard`, frame, radius: 4 })).toMatchObject({ x: -2, width: 14, radius: 6, strokeWidth: 1, token: `ring` })
    expect(focusOutline({ target: `button`, origin: `keyboard`, highContrast: true, frame, radius: 4 })).toMatchObject({ x: -3, width: 16, radius: 7, strokeWidth: 2, token: `foreground` })
    expect(activeMarker({ target: `row`, selected: true, direction: `rtl`, frame, radius: 4 })).toEqual({ x: 7, y: 0, width: 3, height: 10, token: `primary` })
  })

  test(`the web base CSS paints the recipe: 1 px ring at 1 px, 2 px foreground under more contrast`, () => {
    expect(BASE_CSS).toContain(`outline:${FOCUS_RING.width}px solid var(--xui-color-ring);outline-offset:${FOCUS_RING.offset}px`)
    expect(BASE_CSS).toContain(`outline:${FOCUS_RING.contrastWidth}px solid var(--xui-color-foreground)`)
    expect(BASE_CSS).not.toContain(`outline:3px solid`)
  })
})
