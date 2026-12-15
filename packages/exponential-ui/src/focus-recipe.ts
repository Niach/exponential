// #EDE-301 (Danny, 2026-12-15): ONE keyboard-focus look on every genUI
// renderer (web React + Solid + element, eui-gpui, SwiftUI, Compose), locked
// by fixtures/focus-ring.json (the `focus-ring` conformance suite).
//
// - The OUTLINE: `width` px solid, `offset` px OUTSIDE the control's box,
//   following its corners (outer radius = box radius + offset + width; a
//   square box stays square). Keyboard focus only (`:focus-visible`): a
//   pointer press, a programmatic focus or an autofocused field never rings,
//   and Tab always does. A text field keeps its own `strokeActive` edge for
//   any focus; only Tab into it adds the outline (one edge at a time).
// - The COLOUR is the theme's: `ring` (a destructive Button: `destructive`).
//   Every built-in theme's ring keeps >= `minContrast` against every surface
//   it can sit on (`FOCUS_SURFACES`, alpha fills over the ground).
// - HIGH CONTRAST (the platform's increased contrast / `prefers-contrast:
//   more` / forced colours): `contrastWidth` px of `foreground`, so it reads
//   on any fill.
// - A LIST ROW (Row root) lives in a scroller that clips outside paint: its
//   outline is the same stroke drawn INSIDE its edge (outer edge = the row).
// - The ACTIVE MARKER of a selected list row is separate from focus: a
//   `markerWidth` px bar of `primary` on the row's LEADING edge (the right
//   edge in rtl), full height, inside the row. Focus never doubles as it.
// Width and offset are the recipe's, never a theme's: tokens set colour only.


export const FOCUS_RING = {
  width: 1,
  offset: 1,
  contrastWidth: 2,
  markerWidth: 3,
  color: `ring`,
  destructiveColor: `destructive`,
  contrastColor: `foreground`,
  markerColor: `primary`,
  minContrast: 3,
} as const

/** The surfaces a focus outline sits on (it is drawn outside the control). */
export const FOCUS_SURFACES: readonly string[] = [`background`, `card`, `popover`, `muted`, `secondary`, `accent`]

export type FocusOrigin = `keyboard` | `pointer` | `autofocus` | `program`
export type FocusTarget = `box` | `button` | `buttonDestructive` | `field` | `row`

export interface FocusFrame {
  x: number
  y: number
  width: number
  height: number
}

export interface FocusRingInput {
  target: FocusTarget
  /** How the focus arrived; absent = not focused. */
  origin?: FocusOrigin
  /** A list row that is the active / selected one. */
  selected?: boolean
  highContrast?: boolean
  direction?: `ltr` | `rtl`
  frame: FocusFrame
  /** The control's corner radius (px). */
  radius: number
}

export interface FocusOutline extends FocusFrame {
  /** The OUTER edge's corner radius (0 = square). */
  radius: number
  strokeWidth: number
  /** The theme colour token it takes. */
  token: string
}

export interface ActiveMarker extends FocusFrame {
  token: string
}

/** The outline a focused control paints, its outer edge; null = none. */
export function focusOutline(input: FocusRingInput): FocusOutline | null {
  if (input.origin !== `keyboard`) return null
  const strokeWidth = input.highContrast ? FOCUS_RING.contrastWidth : FOCUS_RING.width
  // A list row sits in a scroller that clips anything outside it, so its
  // outline is drawn INSIDE its edge (outer edge = the row's box).
  const reach = input.target === `row` ? 0 : FOCUS_RING.offset + strokeWidth
  const { x, y, width, height } = input.frame
  return {
    x: x - reach,
    y: y - reach,
    width: width + 2 * reach,
    height: height + 2 * reach,
    radius: input.radius > 0 ? input.radius + reach : 0,
    strokeWidth,
    token: input.highContrast ? FOCUS_RING.contrastColor : input.target === `buttonDestructive` ? FOCUS_RING.destructiveColor : FOCUS_RING.color,
  }
}

/** A selected row's leading bar; null = none (not a row, not selected). */
export function activeMarker(input: FocusRingInput): ActiveMarker | null {
  if (input.target !== `row` || !input.selected) return null
  const { x, y, width, height } = input.frame
  const w = FOCUS_RING.markerWidth
  return { x: input.direction === `rtl` ? x + width - w : x, y, width: w, height, token: FOCUS_RING.markerColor }
}
