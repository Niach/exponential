import { describe, expect, it } from "vitest"
import fixture from "../fixtures/design-systems-export.json" with { type: "json" }
import { EXPORT_TARGETS, exportDesignSystem, exportTypeName, type ExportInput, type ExportTarget } from "./design-systems-export"

type Expected = { files: { path: string; mediaType: string; lines: string[] }[]; losses: unknown[] }

describe(`design-systems-export.json (#EXP-2330)`, () => {
  it(`every target has a case per example`, () => {
    for (const c of fixture.cases) expect(Object.keys(c.expected).sort()).toEqual([...EXPORT_TARGETS].sort())
  })

  for (const c of fixture.cases) {
    for (const target of EXPORT_TARGETS) {
      it(`${c.name} → ${target}`, () => {
        const expected = (c.expected as Record<string, Expected>)[target]
        const result = exportDesignSystem(c.input as unknown as ExportInput, target)
        expect(result.target).toBe(target)
        expect(result.files.map((f) => ({ path: f.path, mediaType: f.mediaType, lines: f.content.split(`\n`) }))).toEqual(expected.files)
        expect(result.losses).toEqual(expected.losses)
      })
    }
  }

  it(`is deterministic and ignores the input's key order`, () => {
    const input = fixture.cases[0].input as unknown as ExportInput
    const shuffled = JSON.parse(JSON.stringify(input, (_key, value) => {
      if (value && typeof value === `object` && !Array.isArray(value)) return Object.fromEntries(Object.entries(value).reverse())
      return value
    })) as ExportInput
    for (const target of EXPORT_TARGETS) expect(exportDesignSystem(shuffled, target)).toEqual(exportDesignSystem(input, target))
  })

  it(`never edits its input`, () => {
    const input = fixture.cases[0].input as unknown as ExportInput
    const before = JSON.stringify(input)
    for (const target of EXPORT_TARGETS) exportDesignSystem(input, target)
    expect(JSON.stringify(input)).toBe(before)
  })

  it(`refuses an unknown target`, () => {
    expect(() => exportDesignSystem(fixture.cases[0].input as unknown as ExportInput, `sketch` as ExportTarget)).toThrow(/Unknown export target/)
  })

  it(`names the native type after the system`, () => {
    expect(exportTypeName(`Acme Invoices`)).toBe(`AcmeInvoicesTheme`)
    expect(exportTypeName(`acme-brand 2`)).toBe(`AcmeBrand2Theme`)
    expect(exportTypeName(`9 Lives`)).toBe(`DesignSystemTheme`)
    expect(exportTypeName(`✨`)).toBe(`DesignSystemTheme`)
  })

  it(`every loss code the adapters report is in the fixture, every target's file list too`, () => {
    for (const c of fixture.cases)
      for (const target of EXPORT_TARGETS) {
        const result = exportDesignSystem(c.input as unknown as ExportInput, target)
        for (const loss of result.losses) expect(Object.keys(fixture.losses)).toContain(loss.code)
        const allowed = fixture.targets.find((t) => t.id === target)!.files
        for (const file of result.files) expect(allowed.some((f) => f === file.path || f === `{typeName}${file.path.slice(file.path.lastIndexOf(`.`))}`)).toBe(true)
      }
  })

  it(`keywords become escaped identifiers`, () => {
    const input = structuredClone(fixture.cases[1].input) as unknown as ExportInput
    input.theme.tokens = { opacity: { default: 0.5 }, spacing: { in: 4 } }
    const swift = exportDesignSystem(input, `swiftui`).files[0].content
    expect(swift).toContain(`public static let \`default\`: Double = 0.5`)
    expect(swift).toContain(`public static let \`in\`: CGFloat = 4`)
    const kotlin = exportDesignSystem(input, `compose`).files[0].content
    expect(kotlin).toContain(`const val default = 0.5f`)
    expect(kotlin).toContain(`val \`in\` = 4.dp`)
  })
})
