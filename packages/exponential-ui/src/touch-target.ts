// #EXP-2303 (catalog/layout.json `touchTarget`, fixtures/touch-targets.json):
// on the PHONE form factor an interactive control smaller than the touch
// target keeps its painted box and gets an invisible hit area centred on it,
// grown to the target on each axis that is short. Every painter draws it its
// own way (web: an `::after` under the parent's other children, SwiftUI: the
// content shape, Compose: its own 48 dp minimum touch target); this is the
// box they all reach.

import { TOUCH_TARGET } from "./layout"
import type { FormFactor } from "./style"

/** How far the hit area reaches past each edge of the painted box (px, >= 0). */
export interface TouchOutsets {
  horizontal: number
  vertical: number
}

/** The hit area's outsets for a control of this box; null = none (a wide
 *  surface, or a box already at least the target on both axes). */
export function touchHitArea(width: number, height: number, formFactor: FormFactor, target: number = TOUCH_TARGET): TouchOutsets | null {
  if (formFactor !== `phone`) return null
  const horizontal = Math.max(0, (target - width) / 2)
  const vertical = Math.max(0, (target - height) / 2)
  return horizontal === 0 && vertical === 0 ? null : { horizontal, vertical }
}

/** Text entry is its own target: these components' fields never grow one. */
export const TOUCH_TARGET_EXEMPT: readonly string[] = [`Input`, `Textarea`, `NumberField`, `ChipInput`]
