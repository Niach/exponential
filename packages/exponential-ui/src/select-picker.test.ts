import { describe, expect, test } from "bun:test"
import fixture from "../fixtures/select-picker.json" with { type: "json" }
import { SELECT_SEARCH_AFTER, selectAvatars, selectCreateRow, selectOptionMatches, selectPresentsAsSheet, selectPresetPress, selectPresetStates, selectReadOnly, selectShowsSearch, selectTriggerText, type SelectPreset } from "./select-picker"

describe(`#EXP-2625 fixtures/select-picker.json`, () => {
  test(`searchAfter`, () => expect(SELECT_SEARCH_AFTER).toBe(fixture.searchAfter))
  test(`presets`, () => {
    for (const c of fixture.presetCases) expect(selectPresetStates(c.presets as SelectPreset[], c.options, c.value), c.name).toEqual(c.expected)
  })
  test(`press`, () => {
    for (const c of fixture.pressCases) expect(selectPresetPress((c.presets as SelectPreset[])[c.preset]!, c.options), c.name).toEqual(c.expected)
  })
  test(`search`, () => {
    for (const c of fixture.searchCases) expect(selectShowsSearch(c.searchable, c.count), c.name).toBe(c.expected)
  })
  test(`avatars`, () => {
    for (const c of fixture.avatarCases) expect(selectAvatars(c.options), c.name).toEqual(c.expected)
  })
  test(`trigger`, () => {
    for (const c of fixture.triggerCases) expect(selectTriggerText(c.presets as SelectPreset[], c.options, c.value, c.countLabel), c.name).toBe(c.expected)
  })
  test(`create`, () => {
    for (const c of fixture.createCases) expect(selectCreateRow(c.createLabel, c.query, c.options), c.name).toBe(c.expected)
  })
  test(`match`, () => {
    for (const c of fixture.readOnlyCases) expect(selectReadOnly({ multiple: c.multiple, options: c.options, value: c.value, presets: (c.presets ?? []) as SelectPreset[], countLabel: c.countLabel ?? null, placeholder: c.placeholder ?? null, label: c.label ?? null }), c.name).toEqual(c.expected)
    for (const c of fixture.matchCases) expect(selectOptionMatches(c.option, c.query), c.name).toBe(c.expected)
  })
  test(`sheet`, () => {
    for (const c of fixture.sheetCases) expect(selectPresentsAsSheet({ width: c.width, hover: c.hover, formFactor: c.formFactor as `phone` | `wide` | null, hosted: c.hosted }), c.name).toBe(c.expected)
  })
})
