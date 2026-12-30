import { describe, expect, test } from "bun:test"

import fixture from "../fixtures/new-composer.json" with { type: "json" }
import {
  composerBottomRow,
  composerDismiss,
  composerHasContent,
  composerPresentation,
  composerRow,
  composerTabs,
  teamFilterLabel,
  teamFilterPick,
  teamFilterShown,
  type ComposerDismiss,
  type ComposerFormFactor,
  type ComposerTabKind,
  type TeamFilter,
} from "./new-composer"

describe(`new-composer.json`, () => {
  for (const c of fixture.tabsCases) {
    test(`tabs: ${c.name}`, () => {
      const input = c.input as Parameters<typeof composerTabs>[0]
      expect(composerTabs(input)).toEqual(c.expected as ReturnType<typeof composerTabs>)
    })
  }
  for (const c of fixture.rowCases) {
    test(`row: ${c.name}`, () => {
      const input = c.input as Parameters<typeof composerRow>[0]
      expect(composerRow(input)).toEqual(c.expected as ReturnType<typeof composerRow>)
      // Regrouping never retargets: exactly the selected target is lit.
      expect(composerRow(input).places.filter((place) => place.selected).map((place) => place.value)).toEqual([input.selected])
    })
  }
  for (const c of fixture.bottomRowCases) {
    test(`bottom row: ${c.name}`, () => {
      const input = c.input as { kind: ComposerTabKind; assistant?: boolean; pinsModel?: boolean }
      expect(composerBottomRow(input)).toEqual(c.expected as ReturnType<typeof composerBottomRow>)
    })
  }
  for (const c of fixture.teamFilterCases) {
    test(`team filter: ${c.name}`, () => {
      expect(teamFilterPick(c.input.current as TeamFilter, c.input.pick, c.input.teamIds)).toEqual(c.expected as TeamFilter)
    })
  }
  for (const c of fixture.teamFilterShownCases) {
    test(`team filter shown: ${c.name}`, () => {
      expect(teamFilterShown(c.input as Parameters<typeof teamFilterShown>[0])).toBe(c.expected)
    })
  }
  for (const c of fixture.teamLabelCases) {
    test(`team label: ${c.name}`, () => {
      expect(teamFilterLabel(c.input.current as TeamFilter, c.input.teams)).toBe(c.expected)
    })
  }
  for (const c of fixture.dismissCases) {
    test(`dismiss: ${c.name}`, () => {
      expect(composerDismiss({ how: c.input.how as ComposerDismiss, hasContent: c.input.hasContent })).toEqual(c.expected)
    })
  }
  for (const c of fixture.contentCases) {
    test(`content: ${c.name}`, () => {
      expect(composerHasContent(c.input as Parameters<typeof composerHasContent>[0])).toBe(c.expected)
    })
  }
  for (const c of fixture.presentationCases) {
    test(`presentation: ${c.name}`, () => {
      expect(composerPresentation(c.input.formFactor as ComposerFormFactor, c.input.expanded, c.input.host as `dialog` | `home`, c.input.kind as ComposerTabKind)).toBe(c.expected)
    })
  }
})
