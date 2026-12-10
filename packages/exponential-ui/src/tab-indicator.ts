// #EXP-2696 (docs/round-10-contract.md, fixtures/tab-indicator.json): THE
// sliding selection of Tabs (every variant) and Segmented (every variant,
// `type: single`): ONE `indicator` box behind the headers at the selected
// header's box, wearing that header's `selected` recipe. A new target box
// (a new selection, a resize, a re-layout) is reached by sliding from the
// box it SHOWS now over `$motion.standard` on `$ease.standard`; reduced
// motion and the first paint = the target at once. Every painter tweens the
// same way (CSS transitions on web, the core's transition on the natives);
// this is the reference the fixture pins.

import { cubicBezier } from "./animation"
import type { Easing } from "./theme-types"

/** A box in the list's own coordinates (px). */
export interface IndicatorBox {
  x: number
  y: number
  w: number
  h: number
}

/** The props that decide whether a node draws the sliding indicator. */
export function drawsIndicator(component: string, props: Record<string, unknown>): boolean {
  if (component === `Tabs`) return true
  if (component === `Segmented`) return (props.type ?? `single`) !== `multiple`
  return false
}

/** The header box the indicator sits on: a strip's `item` (the tab plus its
 *  ×), else the `tab` (Tabs) or `item` (Segmented) itself. */
export function indicatorHeaderPart(component: string, variant: string | undefined): `tab` | `item` {
  if (component === `Segmented`) return `item`
  return variant === `strip` ? `item` : `tab`
}

/** The indicator's box `elapsedMs` into a slide from `from` (what it showed)
 *  to `to` over `durationMs` on `easing`. `from` null (the first paint),
 *  `reduced` or a zero duration = `to`. */
export function indicatorAt(from: IndicatorBox | null, to: IndicatorBox, elapsedMs: number, durationMs: number, easing: Easing, reduced = false): IndicatorBox {
  if (!from || reduced || durationMs <= 0 || elapsedMs >= durationMs) return { ...to }
  const p = cubicBezier(easing, Math.max(elapsedMs, 0) / durationMs)
  const lerp = (a: number, b: number) => a + (b - a) * p
  return { x: lerp(from.x, to.x), y: lerp(from.y, to.y), w: lerp(from.w, to.w), h: lerp(from.h, to.h) }
}
