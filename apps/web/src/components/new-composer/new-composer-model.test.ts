import { describe, expect, it, vi } from "vitest"
import fixture from "@exp/domain-contract/fixtures/new-composer.json"
import { restoreComposerState } from "@exp/domain-contract/composer-draft"
import {
  chipBackspace,
  chipSegments,
  chipSpans,
  issueChips,
  newComposerPlaceholder,
  newComposerState,
  priorityFromState,
  priorityToState,
  readComposerCaret,
  tabTarget,
  toggleIssueChip,
  writeComposerCaret,
} from "@/components/new-composer/new-composer-model"

// #EXP-2696 (new-composer.json): the web's pure half of the New composer.

describe(`newComposerPlaceholder`, () => {
  it(`asks per tab with the fixture's copy`, () => {
    expect(newComposerPlaceholder({ kind: `issue`, label: `Issue` })).toBe(fixture.copy.descriptionPlaceholder)
    expect(newComposerPlaceholder({ kind: `agent`, label: `Builder` })).toBe(`Message Builder…`)
    expect(newComposerPlaceholder({ kind: `device`, label: `niach-mint` })).toBe(`What should we build on niach-mint?`)
    expect(newComposerPlaceholder(null)).toBe(fixture.copy.descriptionPlaceholder)
  })
})

describe(`tabTarget`, () => {
  it(`reads the tab value`, () => {
    expect(tabTarget(`issue`)).toEqual({ kind: `issue`, id: null })
    expect(tabTarget(`agent:a1`)).toEqual({ kind: `agent`, id: `a1` })
    expect(tabTarget(`device:d1`)).toEqual({ kind: `device`, id: `d1` })
    expect(tabTarget(null)).toEqual({ kind: `issue`, id: null })
  })
})

describe(`inline chips (GFM #IDENT and @<email>)`, () => {
  const text = `Compare #EXP-2696 with #exp-2668 and ask @danny@example.com`

  it(`finds every chip in order`, () => {
    expect(chipSpans(text).map((span) => [span.kind, span.value])).toEqual([
      [`issue`, `EXP-2696`],
      [`issue`, `EXP-2668`],
      [`mention`, `danny@example.com`],
    ])
  })

  it(`cuts the text at its chips and joins back`, () => {
    const segments = chipSegments(text)
    expect(segments.map((segment) => segment.text).join(``)).toBe(text)
    expect(segments.filter((segment) => segment.chip).map((segment) => segment.text)).toEqual([
      `#EXP-2696`,
      `#exp-2668`,
      `@danny@example.com`,
    ])
  })

  it(`Backspace behind a chip removes the whole chip`, () => {
    const at = `See #EXP-12`.length
    expect(chipBackspace(`See #EXP-12 now`, at)).toEqual({ text: `See  now`, caret: 4 })
    // Not behind a chip, or a selection: a plain Backspace.
    expect(chipBackspace(`See #EXP-12 now`, 3)).toBeNull()
    expect(chipBackspace(`See #EXP-12 now`, 4, at)).toBeNull()
  })

  it(`lists the issue chips once, uppercase`, () => {
    expect(issueChips(`#EXP-1 and #exp-1 and #APP-3`)).toEqual([`EXP-1`, `APP-3`])
  })

  it(`+ › Context toggles a chip at the caret`, () => {
    expect(toggleIssueChip(`Fix`, `EXP-9`, 3)).toEqual({ text: `Fix #EXP-9 `, caret: 11 })
    expect(toggleIssueChip(``, `EXP-9`, 0)).toEqual({ text: `#EXP-9 `, caret: 7 })
    // A second pick removes it (the space it brought too).
    expect(toggleIssueChip(`Fix #EXP-9 now`, `exp-9`, 14)).toEqual({ text: `Fix now`, caret: 7 })
  })
})

describe(`the draft state (composer-draft.json \`state\`)`, () => {
  it(`stores the priority as the contract's index`, () => {
    expect(priorityToState(`none`)).toBe(0)
    expect(priorityToState(`high`)).toBe(2)
    expect(priorityFromState(2)).toBe(`high`)
    expect(priorityFromState(null)).toBe(`none`)
  })

  it(`round-trips through restoreComposerState`, () => {
    const state = newComposerState({
      tab: `agent:a1`,
      teams: [`t2`],
      issue: { title: `Fix the dot`, teamId: `t2`, boardId: `b1`, statusId: `s1`, priority: `high`, assigneeId: null, labelIds: [`l1`] },
      picks: { deviceId: `d1`, model: `opus` },
      expanded: true,
    })
    const restored = restoreComposerState(JSON.parse(JSON.stringify(state)), {
      tabs: [`issue`, `agent:a1`],
      teamIds: [`t1`, `t2`],
      deviceIds: [`d1`],
      repositoryIds: [],
    })
    expect(restored).toEqual({
      tab: `agent:a1`,
      teams: [`t2`],
      issue: { title: `Fix the dot`, teamId: `t2`, boardId: `b1`, status: `s1`, priority: 2, assigneeId: null, labelIds: [`l1`] },
      picks: { deviceId: `d1`, model: `opus` },
      attachmentIds: [],
      expanded: true,
    })
  })
})

describe(`caret and scroll per key`, () => {
  it(`are kept on this device and cleared`, () => {
    const store = new Map<string, string>()
    vi.stubGlobal(`localStorage`, {
      getItem: (key: string) => store.get(key) ?? null,
      setItem: (key: string, value: string) => store.set(key, value),
      removeItem: (key: string) => store.delete(key),
    })
    writeComposerCaret(`new:u1`, { start: 3, end: 5, scroll: 40 })
    expect(readComposerCaret(`new:u1`)).toEqual({ start: 3, end: 5, scroll: 40 })
    writeComposerCaret(`new:u1`, null)
    expect(readComposerCaret(`new:u1`)).toBeNull()
    vi.unstubAllGlobals()
  })
})
