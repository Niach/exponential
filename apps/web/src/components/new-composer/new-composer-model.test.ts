import type { PendingAttachment } from "@/lib/pending-images"
import { describe, expect, it, vi } from "vitest"
import fixture from "@exp/domain-contract/fixtures/new-composer.json"
import { restoreComposerState } from "@exp/domain-contract/composer-draft"
import {
  CHIP_GLYPH_SLOT,
  chipAround,
  chipDisplay,
  displayChipBackspace,
  displayOffsetToGfm,
  displayToGfm,
  gfmOffsetToDisplay,
  issueChipDisplay,
  chipBackspace,
  chipSegments,
  chipSpans,
  issueChips,
  newComposerPlaceholder,
  newComposerState,
  priorityFromState,
  priorityToState,
  readComposerCaret,
  rememberUploadTeam,
  restoreDraftAttachment,
  dispositionFilename,
  tabTarget,
  toggleIssueChip,
  uploadTeamOf,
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

  describe(`as the field shows them`, () => {
    const titles: Record<string, string> = { "EXP-12": `Fix the sidebar dot`, "APP-3": `Dark mode contrast pass across every settings screen` }
    const resolve = (identifier: string) => titles[identifier] ?? null
    const gfm = `See #EXP-12 and #APP-3, @danny@example.com #NOPE-1 end #EXP-12`

    it(`expands a resolved issue chip into glyph slot, identifier and cut title`, () => {
      expect(issueChipDisplay(`EXP-12`, `Fix the sidebar dot`)).toBe(`${CHIP_GLYPH_SLOT}EXP\u201112\u00a0Fix\u00a0the\u00a0sidebar\u00a0dot`)
      const long = issueChipDisplay(`APP-3`, titles[`APP-3`]!)
      expect(long.endsWith(`\u2026`)).toBe(true)
      expect(long.length).toBeLessThanOrEqual(CHIP_GLYPH_SLOT.length + `APP-3 `.length + 32)
      const view = chipDisplay(gfm, resolve)
      expect(view.segments.filter((segment) => segment.issue).map((segment) => segment.issue)).toEqual([`EXP-12`, `APP-3`])
      // Unknown issues and a token still at the very end stay as typed.
      expect(view.display).toContain(`#NOPE-1`)
      expect(view.display.endsWith(`#EXP-12`)).toBe(true)
    })

    it(`round-trips the text and the offsets`, () => {
      const view = chipDisplay(gfm, resolve)
      expect(displayToGfm(view.display, view)).toBe(gfm)
      const and = gfm.indexOf(` and`)
      expect(displayOffsetToGfm(view, gfmOffsetToDisplay(view, and))).toBe(and)
      // Inside a chip = behind it.
      const chip = view.segments.find((segment) => segment.issue === `EXP-12`)!
      expect(displayOffsetToGfm(view, chip.start + 3)).toBe(chip.gfmEnd)
      expect(chipAround(view, chip.start + 3)).toBe(chip)
      expect(chipAround(view, chip.end)).toBeNull()
    })

    it(`an edited chip falls back to plain text, Backspace behind one takes it`, () => {
      const view = chipDisplay(gfm, resolve)
      const chip = view.segments.find((segment) => segment.issue === `EXP-12`)!
      const edited = view.display.slice(0, chip.end - 1) + view.display.slice(chip.end)
      expect(displayToGfm(edited, view)).not.toContain(`#EXP-12 and`)
      const back = displayChipBackspace(view, chip.end)!
      expect(displayToGfm(back.display, view)).toBe(gfm.replace(`#EXP-12 and`, ` and`))
      expect(back.caret).toBe(chip.start)
    })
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
      tabName: `Builder`,
      teams: [`t2`],
      issue: { title: `Fix the dot`, teamId: `t2`, boardId: `b1`, statusId: `s1`, priority: `high`, assigneeId: null, labelIds: [`l1`] },
      picks: { deviceId: `d1`, model: `opus` },
      attachmentIds: [`att-1`, `att-2`],
      expanded: true,
    })
    const restored = restoreComposerState(JSON.parse(JSON.stringify(state)), {
      teamIds: [`t1`, `t2`],
      deviceIds: [`d1`],
      repositoryIds: [],
    })
    expect(restored).toEqual({
      tab: `agent:a1`,
      tabName: `Builder`,
      teams: [`t2`],
      issue: { title: `Fix the dot`, teamId: `t2`, boardId: `b1`, status: `s1`, priority: 2, assigneeId: null, labelIds: [`l1`] },
      picks: { deviceId: `d1`, model: `opus` },
      // The files upload as picked: a reopen restores them by id.
      attachmentIds: [`att-1`, `att-2`],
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

describe(`the draft's files, back from their ids`, () => {
  const memory = () => {
    const store = new Map<string, string>()
    vi.stubGlobal(`localStorage`, {
      getItem: (key: string) => store.get(key) ?? null,
      setItem: (key: string, value: string) => store.set(key, value),
      removeItem: (key: string) => store.delete(key),
    })
  }

  it(`remembers each upload's team on this device (unknown elsewhere)`, () => {
    memory()
    expect(uploadTeamOf(`att-1`)).toBe(``)
    rememberUploadTeam(`att-1`, `t1`)
    rememberUploadTeam(`att-2`, `t2`)
    expect(uploadTeamOf(`att-1`)).toBe(`t1`)
    expect(uploadTeamOf(`att-2`)).toBe(`t2`)
    vi.unstubAllGlobals()
  })

  it(`reads the filename off Content-Disposition`, () => {
    expect(dispositionFilename(`inline; filename="shot.png"`)).toBe(`shot.png`)
    expect(dispositionFilename(`attachment; filename="a.txt"; filename*=UTF-8''r%C3%A9sum%C3%A9.pdf`)).toBe(`résumé.pdf`)
    expect(dispositionFilename(null)).toBeNull()
  })

  it(`fetches the bytes into a pending attachment that already landed`, async () => {
    memory()
    rememberUploadTeam(`att-1`, `t1`)
    const fetcher = vi.fn(async () =>
      new Response(new Blob([`png`], { type: `image/png` }), {
        headers: { "Content-Type": `image/png`, "Content-Disposition": `inline; filename="shot.png"` },
      })
    ) as unknown as typeof fetch
    const restored = await restoreDraftAttachment(`att-1`, {
      fetcher,
      classify: () => `image`,
      createUrl: () => `blob:att-1`,
    })
    expect(fetcher).toHaveBeenCalledWith(`/api/attachments/att-1`, { credentials: `same-origin` })
    expect(restored).toMatchObject({ kind: `image`, url: `blob:att-1`, uploadedId: `att-1`, uploadedName: `shot.png`, uploadTeamId: `t1` })
    const file = (restored as PendingAttachment).file
    expect(file.name).toBe(`shot.png`)
    expect(file.type).toBe(`image/png`)
    vi.unstubAllGlobals()
  })

  it(`a file that is gone (swept, deleted) or refused restores nothing`, async () => {
    const gone = vi.fn(async () => new Response(null, { status: 404 })) as unknown as typeof fetch
    expect(await restoreDraftAttachment(`att-x`, { fetcher: gone, classify: () => `image` })).toBeNull()
    const ok = vi.fn(async () => new Response(new Blob([`x`]))) as unknown as typeof fetch
    expect(await restoreDraftAttachment(`att-y`, { fetcher: ok, classify: () => null })).toBeNull()
  })

  it(`#EXP-3045: only 403, 404 and 410 mean gone`, async () => {
    const answers = [async () => Promise.reject(new TypeError(`Failed to fetch`)), ...[500, 503, 400, 401, 408, 426, 429].map((status) => async () => new Response(null, { status }))]
    for (const answer of answers) {
      expect(await restoreDraftAttachment(`att-z`, { fetcher: answer as unknown as typeof fetch, classify: () => `image` })).toBe(`later`)
    }
    for (const status of [403, 404, 410]) {
      const fetcher = (async () => new Response(null, { status })) as unknown as typeof fetch
      expect(await restoreDraftAttachment(`att-z`, { fetcher, classify: () => `image` })).toBeNull()
    }
  })
})
