// EXP-1275 / EXP-1271 (EXP-1259 D8.4): "the mark": the logo's two
// blades sweep in turn while a run starts. Vector only, ×4 from the
// logo's own bezier data (#EXP-3002); no Lottie, no GIF. This is the pure TIMELINE every
// client paints from, byte-locked by `fixtures/feedback-states.json`
// (`mark.cases`): desktop `ui::feedback::mark`, iOS `ExpUI FeedbackMark`,
// Android `components/FeedbackMark.kt`, web `@exp/ui` `<FeedbackMark>`.

import fixture from "../fixtures-runtime/feedback-states.json" with { type: "json" }

export const FEEDBACK_STATES = fixture
export const MARK = fixture.mark

/** A visible part of one blade, in its edges' shared parameter t (0..1). */
export type MarkSpan = [number, number] | null

function easeInOutCubic(x: number): number {
  return x < 0.5 ? 4 * x * x * x : 1 - Math.pow(-2 * x + 2, 3) / 2
}

function round(value: number): number {
  return Math.round(value * 10_000) / 10_000
}

/**
 * The visible span of blade `index` (0 = the small one) at loop `phase` (0..1):
 * it DRAWS IN from t=0 during its draw window, stays whole, then ERASES
 * from t=0 during its erase window, and is absent outside them, so the loop
 * starts and ends on the faint track alone. Rounded to 4 decimals.
 */
export function markBladeSpan(index: number, phase: number): MarkSpan {
  const blade = MARK.blades[index]
  if (!blade) return null
  const p = ((phase % 1) + 1) % 1
  const [drawFrom, drawTo] = blade.draw
  const [eraseFrom, eraseTo] = blade.erase
  if (p < drawFrom || p >= eraseTo) return null
  if (p < drawTo) return [0, round(easeInOutCubic((p - drawFrom) / (drawTo - drawFrom)))]
  if (p < eraseFrom) return [0, 1]
  return [round(easeInOutCubic((p - eraseFrom) / (eraseTo - eraseFrom))), 1]
}

const cubicAt = (cubic: readonly (readonly number[])[], t: number): [number, number] => {
  const u = 1 - t
  const [a, b, c, d] = [u * u * u, 3 * u * u * t, 3 * u * t * t, t * t * t]
  const axis = (i: number) => a * cubic[0]![i]! + b * cubic[1]![i]! + c * cubic[2]![i]! + d * cubic[3]![i]!
  return [axis(0), axis(1)]
}

/** The two edge points of a blade at parameter t, in the logo's 100×100 grid. */
export function markBladeEdges(index: number, t: number): { inner: [number, number]; outer: [number, number] } {
  const blade = MARK.blades[index]!
  return { inner: cubicAt(blade.inner, t), outer: cubicAt(blade.outer, t) }
}
