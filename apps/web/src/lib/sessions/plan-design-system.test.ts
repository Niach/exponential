import { describe, expect, it, vi } from "vitest"
import { cardDesignSystem } from "@exp/domain-contract/plan-card"

// #EXP-2331 (plan-card.json `designSystem`): a posted plan or question card
// carries the posting session's pin; a surface card carries none.
const pinned = vi.hoisted(() => ({ value: null as null | { id: string; name: string; version: number } }))
vi.mock(`@/lib/design-systems`, () => ({
  sessionDesignSystem: vi.fn(async () => (pinned.value ? { ...pinned.value, source: `team`, document: {} } : null)),
}))

const { stampDesignSystem } = await import(`@/lib/sessions/plan`)

describe(`stampDesignSystem`, () => {
  it(`a plan takes the session's pin, a sealed question too, a surface card none`, async () => {
    pinned.value = { id: `ds-1`, name: `Acme`, version: 3 }
    const plan = { kind: `plan`, pages: [] } as never as Parameters<typeof stampDesignSystem>[0]
    await stampDesignSystem(plan, `s1`)
    expect(cardDesignSystem(plan as never)).toEqual({ id: `ds-1`, name: `Acme`, version: 3 })
    const sealed = { kind: `question`, sealed: `v1:1:abc` } as never as Parameters<typeof stampDesignSystem>[0]
    await stampDesignSystem(sealed, `s1`)
    expect((sealed as { designSystem?: unknown }).designSystem).toEqual({ id: `ds-1`, name: `Acme`, version: 3 })
    const surface = { kind: `surface`, surface: null } as never as Parameters<typeof stampDesignSystem>[0]
    await stampDesignSystem(surface, `s1`)
    expect(`designSystem` in (surface as object)).toBe(false)
  })

  it(`no pin = null (the default theme)`, async () => {
    pinned.value = null
    const plan = { kind: `plan`, pages: [] } as never as Parameters<typeof stampDesignSystem>[0]
    await stampDesignSystem(plan, `s1`)
    expect((plan as { designSystem?: unknown }).designSystem).toBeNull()
  })
})
