import { renderHook } from "@testing-library/react"
import { describe, expect, it } from "vitest"
import type { ScopeDefault, ScopeReason } from "@exp/domain-contract/scope-picker"
import { useLiveScope } from "@/hooks/use-live-scope"

const at = (teamId: string, reason: ScopeReason): ScopeDefault => ({ teamId, boardId: null, teamIds: null, reason })

// scope-picker.json `scopeFollow` (its cases replay in the domain contract),
// held across renders.
describe(`useLiveScope`, () => {
  it(`a cue moves and flashes once, gone = back, a hand pick freezes it`, () => {
    const opened = at(`t1`, `recent`)
    const { result, rerender } = renderHook(useLiveScope, { initialProps: { opened, fresh: opened, picked: false } })
    expect(result.current).toEqual({ scope: opened, flash: 0 })
    rerender({ opened, fresh: at(`t2`, `cue:issue`), picked: false })
    expect(result.current).toEqual({ scope: at(`t2`, `cue:issue`), flash: 1 })
    rerender({ opened, fresh: at(`t2`, `cue:issue`), picked: false })
    expect(result.current.flash).toBe(1)
    rerender({ opened, fresh: opened, picked: false })
    expect(result.current).toEqual({ scope: opened, flash: 1 })
    rerender({ opened, fresh: at(`t2`, `cue:url`), picked: true })
    expect(result.current).toEqual({ scope: opened, flash: 1 })
  })
})
