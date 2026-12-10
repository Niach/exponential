import { describe, expect, test } from "bun:test"
import fixture from "../fixtures/tab-indicator.json" with { type: "json" }
import { drawsIndicator, indicatorAt, indicatorHeaderPart, type IndicatorBox } from "./tab-indicator"

describe(`#EXP-2696 fixtures/tab-indicator.json`, () => {
  test(`draws`, () => {
    for (const c of fixture.draws) {
      const props = c.props as Record<string, unknown>
      expect(drawsIndicator(c.component, props), `${c.component} ${JSON.stringify(props)}`).toBe(c.draws)
      expect(indicatorHeaderPart(c.component, props.variant as string | undefined)).toBe(c.header as never)
    }
  })
  test(`slide`, () => {
    for (const c of fixture.slide) {
      const got = indicatorAt(c.from as IndicatorBox | null, c.to, c.elapsedMs, c.durationMs, c.easing as [number, number, number, number], c.reduced)
      for (const k of [`x`, `y`, `w`, `h`] as const) expect(Math.abs(got[k] - c.box[k]), `${c.name} ${k}`).toBeLessThan(1e-3)
    }
  })
})
