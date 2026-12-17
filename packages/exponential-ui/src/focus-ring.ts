// #EDE-301: the focus recipe's fixture (fixtures/focus-ring.json) and the
// built-in themes' contrast check; the recipe itself is src/focus-recipe.ts.

import { contrast, parseColor, toHex, type Rgba } from "./color"
import { activeMarker, FOCUS_RING, FOCUS_SURFACES, focusOutline, type FocusFrame, type FocusRingInput } from "./focus-recipe"
import { BUILTIN_THEME_IDS, builtinTheme } from "./themes"
import { applyContrast, MODES } from "./theme"
import type { ModeName, ResolvedTheme } from "./theme-types"

export * from "./focus-recipe"

/** A theme colour of a mode as opaque `#rrggbb`, alpha fills composited over
 *  the mode's `background` (the ground every surface sits on). */
export function opaqueThemeColor(theme: ResolvedTheme, mode: ModeName, token: string): `#${string}` {
  const table = theme.modes[mode].color as Record<string, string>
  const ground = parseColor(table.background) ?? { r: 255, g: 255, b: 255, a: 1 }
  const c = parseColor(table[token])
  if (!c) throw new Error(`theme ${theme.id} ${mode} lacks colour ${token}`)
  const mix = (top: Rgba, bottom: Rgba): Rgba => ({ r: top.r * top.a + bottom.r * (1 - top.a), g: top.g * top.a + bottom.g * (1 - top.a), b: top.b * top.a + bottom.b * (1 - top.a), a: 1 })
  return toHex(mix(c, ground)).slice(0, 7) as `#${string}`
}

/** The lowest contrast of the theme's ring (or `token`) against the focus surfaces. */
export function focusContrast(theme: ResolvedTheme, mode: ModeName, token: string = FOCUS_RING.color): { min: number; surface: string } {
  const ink = parseColor(opaqueThemeColor(theme, mode, token))!
  let min = Infinity
  let surface = ``
  for (const s of FOCUS_SURFACES) {
    const ratio = contrast(ink, parseColor(opaqueThemeColor(theme, mode, s))!)
    if (ratio < min) {
      min = ratio
      surface = s
    }
  }
  return { min: Math.round(min * 100) / 100, surface }
}

interface FixtureProbe {
  name: string
  input: Omit<FocusRingInput, `highContrast`>
}

const FRAME: FocusFrame = { x: 20, y: 20, width: 120, height: 36 }

const PROBES: FixtureProbe[] = [
  { name: `Button keyboard`, input: { target: `button`, origin: `keyboard`, frame: FRAME, radius: 8 } },
  { name: `Button pointer`, input: { target: `button`, origin: `pointer`, frame: FRAME, radius: 8 } },
  { name: `Button destructive keyboard`, input: { target: `buttonDestructive`, origin: `keyboard`, frame: FRAME, radius: 8 } },
  { name: `Box square keyboard`, input: { target: `box`, origin: `keyboard`, frame: FRAME, radius: 0 } },
  { name: `Input keyboard`, input: { target: `field`, origin: `keyboard`, frame: FRAME, radius: 8 } },
  { name: `Input pointer`, input: { target: `field`, origin: `pointer`, frame: FRAME, radius: 8 } },
  { name: `Input autofocus`, input: { target: `field`, origin: `autofocus`, frame: FRAME, radius: 8 } },
  { name: `Row keyboard selected`, input: { target: `row`, origin: `keyboard`, selected: true, frame: FRAME, radius: 6 } },
  { name: `Row keyboard selected rtl`, input: { target: `row`, origin: `keyboard`, selected: true, direction: `rtl`, frame: FRAME, radius: 6 } },
  { name: `Row pointer selected`, input: { target: `row`, origin: `pointer`, selected: true, frame: FRAME, radius: 6 } },
  { name: `Row keyboard`, input: { target: `row`, origin: `keyboard`, frame: FRAME, radius: 6 } },
  { name: `Row unfocused`, input: { target: `row`, frame: FRAME, radius: 6 } },
]

/** fixtures/focus-ring.json: the recipe, the probes, and per built-in theme ×
 *  mode × contrast the outline and marker each probe paints, colours resolved. */
export function focusRingFixture(header: string): unknown {
  const themes: Record<string, unknown> = {}
  for (const id of BUILTIN_THEME_IDS) {
    const base = builtinTheme(id)
    const byMode: Record<string, unknown> = {}
    for (const mode of MODES)
      for (const highContrast of [false, true]) {
        const theme = highContrast ? applyContrast(base) : base
        const cases: Record<string, unknown> = {}
        for (const p of PROBES) {
          const input = { ...p.input, highContrast }
          const outline = focusOutline(input)
          const marker = activeMarker(input)
          cases[p.name] = {
            outline: outline && { ...outline, color: opaqueThemeColor(theme, mode, outline.token) },
            marker: marker && { ...marker, color: opaqueThemeColor(theme, mode, marker.token) },
          }
        }
        byMode[`${mode}${highContrast ? `-contrast` : ``}`] = {
          contrast: focusContrast(theme, mode),
          cases,
        }
      }
    themes[id] = byMode
  }
  return {
    $comment: `${header} #EDE-301 (src/focus-ring.ts, the TS reference): THE keyboard-focus recipe every renderer paints. \`recipe\`: the outline is \`width\` px solid, \`offset\` px OUTSIDE the box, its outer corner radius = the box radius + offset + width (a square box stays square), a list row's (Row root, inside a clipping scroller) INSIDE its edge instead (outer edge = the row), only for KEYBOARD focus (\`:focus-visible\`): pointer, programmatic and autofocus never ring, Tab always does; a text field keeps its own \`strokeActive\` edge for any focus and only Tab adds the outline. Colour = the theme's \`ring\` (a destructive Button: \`destructive\`), \`contrastWidth\` px of \`foreground\` when the platform asks for more contrast (the theme's contrast overlay applied). A selected list row's active marker is separate: a \`markerWidth\` px bar of \`primary\` on its leading edge (right in rtl), full height. Width and offset are the recipe's, never a theme's. \`probes\` = the inputs (frame px, radius, origin, selected, direction); \`themes.<id>.<mode>[-contrast]\` = \`contrast\` (the ring's lowest WCAG ratio against \`surfaces\`, alpha fills over the ground; >= \`minContrast\`, src/focus-ring.test.ts) + per probe the \`outline\` (outer edge frame, radius, strokeWidth, token, opaque colour) and \`marker\`, null = none. Replayed by the \`focus-ring\` suite: web (computed outline of the painted control after Tab / a click), eui-core + eui-gpui, SwiftUI, Compose.`,
    recipe: FOCUS_RING,
    surfaces: FOCUS_SURFACES,
    probes: PROBES,
    themes,
  }
}

/** Every case of the fixture as `<theme> <mode> <probe>` (the suite's case names). */
export function focusRingCaseCount(fixture: { themes: Record<string, Record<string, { cases: Record<string, unknown> }>> }): number {
  return Object.values(fixture.themes).reduce((sum, byMode) => sum + Object.values(byMode).reduce((s, m) => s + Object.keys(m.cases).length, 0), 0)
}
