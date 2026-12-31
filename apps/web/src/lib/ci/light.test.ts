import { describe, expect, it } from "vitest"
import { hasPlace, isLightJob, LIGHT_JOB_MS } from "@/lib/ci/light"

describe(`light slots`, () => {
  const named = new Set([`skills-drift`])

  it(`takes a named check whose last runs were all short`, () => {
    expect(isLightJob(named, `skills-drift`, 6_000)).toBe(true)
    expect(isLightJob(named, `skills-drift`, LIGHT_JOB_MS)).toBe(false)
    expect(isLightJob(named, `typecheck`, 6_000)).toBe(false)
    expect(isLightJob(named, `skills-drift`, undefined)).toBe(false)
  })

  it(`adds a place for a light job only`, () => {
    const runner = { slots: 2, lightSlots: 1 }
    expect(hasPlace(runner, { running: 2, light: 0 }, true)).toBe(true)
    expect(hasPlace(runner, { running: 2, light: 0 }, false)).toBe(false)
    expect(hasPlace(runner, { running: 3, light: 1 }, true)).toBe(false)
  })

  it(`a running light job leaves both full slots to the others`, () => {
    const runner = { slots: 2, lightSlots: 1 }
    expect(hasPlace(runner, { running: 1, light: 1 }, false)).toBe(true)
    expect(hasPlace(runner, { running: 2, light: 1 }, false)).toBe(true)
    expect(hasPlace(runner, { running: 2, light: 2 }, false)).toBe(true)
    expect(hasPlace(runner, { running: 3, light: 3 }, false)).toBe(false)
  })

  it(`changes nothing without light slots`, () => {
    const runner = { slots: 2, lightSlots: 0 }
    for (const light of [0, 1, 2]) {
      expect(hasPlace(runner, { running: 1, light: Math.min(light, 1) }, true)).toBe(true)
      expect(hasPlace(runner, { running: 2, light }, true)).toBe(false)
    }
  })
})
