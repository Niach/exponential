import { describe, expect, test } from "bun:test"

import fixture from "../fixtures/scope-picker.json" with { type: "json" }
import {
  recordScopeUse,
  resolveScopeDefault,
  scopeFollow,
  scopeMultiKey,
  scopeMultiNames,
  scopeMultiShortcuts,
  scopeMultiToggle,
  scopeOptions,
  scopePillLabel,
  scopeChipLabel,
  scopeRecentKey,
  scopeRepositoryCue,
  scopeTextCues,
  type ScopeOptionsInput,
  type ScopePillInput,
  type ScopeResolveInput,
} from "./scope-picker"

const merged = <T>(input: object): T => ({ ...fixture.world, ...input }) as T

describe(`resolveScopeDefault`, () => {
  for (const entry of fixture.resolveCases) {
    test(entry.name, () => expect(resolveScopeDefault(merged<ScopeResolveInput>(entry.input))).toEqual(entry.expected as never))
  }
})

describe(`scopeOptions`, () => {
  for (const entry of fixture.optionCases) {
    test(entry.name, () => expect(scopeOptions(merged<ScopeOptionsInput>(entry.input))).toEqual(entry.expected as never))
  }
})

describe(`scopePillLabel`, () => {
  for (const entry of fixture.pillCases) {
    test(entry.name, () => expect(scopePillLabel(merged<ScopePillInput>(entry.input))).toBe(entry.expected))
  }
})

describe(`scopeChipLabel`, () => {
  for (const entry of fixture.chip.cases) {
    test(entry.name, () => expect(scopeChipLabel(merged<ScopePillInput>(entry.input))).toBe(entry.expected))
  }
})

describe(`recordScopeUse`, () => {
  for (const entry of fixture.recordCases) {
    test(entry.name, () => expect(recordScopeUse(entry.input.recents, entry.input.entry)).toEqual(entry.expected))
  }
})

describe(`scopeTextCues`, () => {
  for (const entry of fixture.textCueCases) {
    test(entry.name, () => expect(scopeTextCues(entry.input)).toEqual(entry.expected))
  }
})

describe(`scopeRepositoryCue`, () => {
  for (const entry of fixture.repositoryCueCases) {
    const input = { ...entry.input, repositories: fixture.world.repositories }
    test(entry.name, () => expect(scopeRepositoryCue(input)).toBe(entry.expected as never))
  }
})

describe(`scopeFollow`, () => {
  for (const entry of fixture.followCases) {
    test(entry.name, () => expect(scopeFollow(entry.input as never)).toEqual(entry.expected as never))
  }
})

test(`the storage key is per account and surface`, () => {
  expect(scopeRecentKey(`acc1`, `share`)).toBe(`scope-recent:v1:acc1:share`)
  expect(fixture.storage.surfaces).toEqual([`chat`, `issue`, `share`])
})

describe(`multiPick (#EXP-2321)`, () => {
  const teams = fixture.world.teams
  for (const entry of fixture.multiPick.toggleCases) {
    test(`toggle: ${entry.name}`, () => expect(scopeMultiToggle({ teams, ...entry.input })).toEqual(entry.expected))
  }
  for (const entry of fixture.multiPick.shortcutCases) {
    test(`shortcuts: ${entry.name}`, () =>
      expect(scopeMultiShortcuts({ teams, ...entry.input })).toEqual(entry.expected as never))
  }
  for (const entry of fixture.multiPick.keyCases) {
    test(`keys: ${entry.name}`, () => expect(scopeMultiKey(entry.input)).toBe(entry.expected as never))
  }
  for (const entry of fixture.multiPick.namesCases) {
    test(`names: ${entry.name}`, () => expect(scopeMultiNames({ teams, ...entry.input })).toEqual(entry.expected))
  }
})

describe(`#EXP-2625 select (the popup as THE genUI Select)`, async () => {
  const { scopeSelectProps, scopeSelectChange } = await import(`./scope-picker`)
  test(`nodeCases`, () => {
    for (const c of fixture.select.nodeCases as { name: string; input: object; expected?: object; expected_value?: string }[]) {
      const got = scopeSelectProps(merged(c.input))
      if (c.expected) expect(got, c.name).toEqual(c.expected as never)
      else expect(got.value, c.name).toBe(c.expected_value!)
    }
  })
  test(`changeCases`, () => {
    for (const c of fixture.select.changeCases) expect(scopeSelectChange(merged(c.input)), c.name).toEqual(c.expected as never)
  })
})
