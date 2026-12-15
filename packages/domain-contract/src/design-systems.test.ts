import { describe, expect, it } from "vitest"
import fixture from "../fixtures/design-systems.json" with { type: "json" }
import {
  applyDesignSystemOp,
  checkDefault,
  createDesignSystemState,
  designSystemPromptBlock,
  emptyDesignSystemDocument,
  linkedSourceIssues,
  renderDiagnostics,
  resolveDesignSystem,
  composerPick,
  validateDesignSystemDocument,
  type DefaultTarget,
  type DesignSystemDocument,
  type DesignSystemOp,
  type DesignSystemSource,
  type DesignSystemState,
  type PinnedDesignSystem,
  type RepositoryOverride,
} from "./design-systems"

// The fixture's spelling helpers: `$emptyDocument`, `{repeat, times}` (a long
// string), `{repeatItem, times}` (a long list).
function spell(value: unknown): unknown {
  if (value === `$emptyDocument`) return emptyDesignSystemDocument()
  if (Array.isArray(value)) return value.map(spell)
  if (typeof value === `object` && value !== null) {
    const record = value as Record<string, unknown>
    if (typeof record.repeat === `string` && typeof record.times === `number`) return record.repeat.repeat(record.times)
    if (`repeatItem` in record && typeof record.times === `number`)
      return Array.from({ length: record.times }, () => structuredClone(record.repeatItem))
    return Object.fromEntries(Object.entries(record).map(([key, inner]) => [key, spell(inner)]))
  }
  return value
}

describe(`design-systems.json (#EXP-2328)`, () => {
  it.each(fixture.validationCases)(`validate: $name`, ({ document, expected }) => {
    expect(validateDesignSystemDocument(spell(document))).toEqual(expected)
  })

  it.each(fixture.linkedCases)(`linked sources: $name`, ({ before, after, unlink, expected }) => {
    expect(linkedSourceIssues(before as DesignSystemSource[], after as DesignSystemSource[], unlink)).toEqual(expected)
  })

  // The lifecycle's toy documents are partial; `invalid: true` stands for a
  // draft with errors.
  const stubValidate = (document: unknown) =>
    (document as { invalid?: boolean } | null)?.invalid ? [{ code: `format` as const, path: `format` }] : []

  it.each(fixture.lifecycleCases)(`lifecycle: $name`, ({ steps }) => {
    let state: DesignSystemState | null = null
    for (const step of steps as unknown as Array<Record<string, unknown> & { expect: Record<string, unknown> }>) {
      const { expect: want, ...op } = step
      if (op.op === `create`) {
        state = createDesignSystemState(`System`, spell(op.document) as unknown)
      } else {
        const result = applyDesignSystemOp(state!, op as unknown as DesignSystemOp, stubValidate)
        if (`error` in want) {
          expect(result.ok).toBe(false)
          if (!result.ok) {
            expect(result.error).toBe(want.error)
            if (`currentRevision` in want) expect(result.currentRevision).toBe(want.currentRevision)
          }
        } else {
          expect(result.ok, JSON.stringify(result)).toBe(true)
          if (result.ok) state = result.state
        }
      }
      for (const key of [`revision`, `publishedVersion`, `draft`, `name`, `versions`] as const) {
        if (key in want) expect(state![key], `${String(op.op)} ${key}`).toEqual(spell(want[key]))
      }
    }
  })

  it.each(fixture.resolutionCases)(`resolve: $name`, ({ repository, teamDefault, systems, expected }) => {
    expect(
      resolveDesignSystem({ repository: repository as RepositoryOverride | null, teamDefault, systems: systems as Record<string, number> })
    ).toEqual(expected)
  })

  it.each(fixture.composerPick.pickCases)(`composer pick (#EXP-2772): $name`, ({ systems, teamDefault, repository, picked, expected }) => {
    expect(composerPick({ systems, teamDefault, repository: repository as RepositoryOverride | null, picked })).toEqual(expected)
  })

  it.each(fixture.defaultCases)(`set default: $name`, ({ target, systems, expected }) => {
    expect(checkDefault(target as DefaultTarget, systems as Record<string, number>)).toBe(expected)
  })

  it.each(fixture.promptCases)(`prompt block: $name`, (testCase) => {
    const resolved = spell(testCase.resolved) as PinnedDesignSystem | null
    const block = designSystemPromptBlock(resolved)
    if (`expected` in testCase) expect(block).toBe(testCase.expected)
    else {
      const guidance = block!.split(`${fixture.promptBlock.guidance}\n`)[1]
      expect([...guidance].length).toBe(testCase.expectedGuidanceChars! + 1)
      expect(guidance.endsWith(testCase.expectedEndsWith!)).toBe(true)
    }
  })

  it.each(fixture.renderCases)(`render diagnostics: $name`, ({ surface, document, known, expected }) => {
    expect(renderDiagnostics(surface, spell(document) as DesignSystemDocument, known)).toEqual(expected)
  })

  it(`every member writes: no owner-only rule`, () => {
    expect(Object.values(fixture.permissions.member).every(Boolean)).toBe(true)
    expect(fixture.permissions.capability.write).toBe(`mutate_resources`)
  })

  it(`the empty document is valid and extends the default theme`, () => {
    expect(validateDesignSystemDocument(emptyDesignSystemDocument())).toEqual([])
    expect(emptyDesignSystemDocument().theme.extends).toBe(fixture.defaultTheme)
  })
})
