import { describe, expect, test } from "bun:test"
import fixture from "../fixtures/touch-targets.json" with { type: "json" }
import { TOUCH_TARGET } from "./layout"
import { TOUCH_TARGET_EXEMPT, touchHitArea } from "./touch-target"
import type { FormFactor } from "./style"

describe(`#EXP-2303 fixtures/touch-targets.json`, () => {
  test(`the target is the layout's`, () => {
    expect(TOUCH_TARGET).toBe(fixture.target)
    expect([...TOUCH_TARGET_EXEMPT]).toEqual(fixture.exempt)
  })
  for (const c of fixture.cases) {
    test(c.name, () => {
      expect(touchHitArea(c.width, c.height, c.formFactor as FormFactor)).toEqual(c.expected)
    })
  }
})
