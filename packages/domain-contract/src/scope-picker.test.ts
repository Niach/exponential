import { describe, expect, test } from "bun:test"

import fixture from "../fixtures/scope-picker.json" with { type: "json" }
import {
  scopeDeviceLabel,
  scopeDeviceShortcuts,
  scopeDeviceToggle,
  recordScopeUse,
  resolveScopeDefault,
  scopeFollow,
  scopeMultiKey,
  scopeMultiNames,
  scopeMultiShortcuts,
  scopeMultiToggle,
  scopeOptions,
  scopePillLabel,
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

describe(`devicePick (#EXP-2305)`, () => {
  const teams = fixture.world.teams
  for (const entry of fixture.devicePick.toggleCases) {
    test(entry.name, () => expect(scopeDeviceToggle({ teams, ...entry.input })).toEqual(entry.expected))
  }
  for (const entry of fixture.devicePick.shortcutCases) {
    test(entry.name, () => expect(scopeDeviceShortcuts({ teams, ...entry.input })).toEqual(entry.expected))
  }
  for (const entry of fixture.devicePick.labelCases) {
    test(entry.name, () => expect(scopeDeviceLabel({ teams, ...entry.input })).toBe(entry.expected))
  }
})
