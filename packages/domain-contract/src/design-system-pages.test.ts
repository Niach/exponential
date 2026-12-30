import { describe, expect, test } from "bun:test"
import fixture from "../fixtures/design-system-pages.json" with { type: "json" }
import settingsNav from "../fixtures/settings-nav.json" with { type: "json" }
import {
  designSystemEditorPath,
  designSystemPath,
  designSystemsPath,
  detailMenu,
  editorTab,
  extensionWarning,
  fieldValue,
  normalizeHex,
  listRows,
  setField,
  stampTheme,
  versionOptions,
  warningCount,
  type DesignSystemMode,
} from "./design-system-pages"
import { importedDocument, runImport, DesignSystemImportError } from "./design-system-imports"
import { validateDesignSystemDocument } from "./design-systems"

describe(`design-system-pages.json (#EXP-2329)`, () => {
  for (const c of fixture.listCases) test(`list: ${c.name}`, () => expect(listRows(c.systems, c.teamDefaultId)).toEqual(c.expected))
  for (const c of fixture.versionCases) test(`versions: ${c.name}`, () => expect(versionOptions(c.publishedVersion, c.hasDraft)).toEqual(c.expected as never))
  for (const c of fixture.menuCases) test(`menu: ${c.name}`, () => expect(detailMenu(c)).toEqual(c.expected as never))
  for (const c of fixture.tabCases) test(`tab: ${c.name}`, () => expect(editorTab(c.phone, c.requested)).toBe(c.expected as never))
  for (const c of fixture.stampCases)
    test(`stamp: ${c.name}`, () => expect(stampTheme(c.document as never, c.systemId, c.systemName, c.version as never)).toEqual(c.expected))
  for (const c of fixture.fieldCases)
    test(`field: ${c.name}`, () => {
      const next = setField(c.document, c.path, c.mode as DesignSystemMode, c.value)
      expect(next).toEqual(c.expected as never)
      expect(fieldValue(next, c.path, c.mode as DesignSystemMode)).toEqual(c.expectedValue)
      expect(c.document).not.toBe(next)
    })
  for (const c of fixture.hexCases) test(`hex: ${c.input}`, () => expect(normalizeHex(c.input)).toBe(c.expected))
  for (const c of fixture.warningCountCases) test(`warnings: ${c.n}`, () => expect(warningCount(c.n)).toBe(c.expected))
  for (const c of fixture.extensionCases) test(`extension: ${c.name}`, () => expect(extensionWarning(c.extension)).toBe(c.expected))

  test(`every token field path names a known kind and the colour group switches modes`, () => {
    for (const group of fixture.tokenGroups) {
      for (const field of group.fields) expect([`select`, `color`, `number`]).toContain(field.kind)
      expect(group.fields.some((field) => field.path.includes(`{mode}`))).toBe(group.modeSwitch === true)
    }
  })

  test(`the pages are the team's own, no settings row (#EXP-3001)`, () => {
    expect(designSystemsPath(`a b`)).toBe(`/t/a%20b/design-systems`)
    expect(designSystemPath(`acme`, `y-1`)).toBe(`/t/acme/design-systems/y-1`)
    expect(designSystemEditorPath(`acme`, `y-1`)).toBe(`/t/acme/design-system-editor/y-1`)
    expect(settingsNav.rows.map((row) => row.id)).not.toContain(`design-systems`)
  })

  test(`specimen surfaces use only core components`, async () => {
    const catalog = (await import(`@exponential_app/eui/catalog/core.catalog.json`)).default as { components: Record<string, unknown> }
    const walk = (node: Record<string, unknown>): void => {
      expect(Object.keys(catalog.components)).toContain(node.component as string)
      for (const child of (node.children as Record<string, unknown>[] | undefined) ?? []) walk(child)
      for (const child of Object.values((node.slots as Record<string, Record<string, unknown>> | undefined) ?? {})) walk(child)
    }
    walk(fixture.specimen.components.root as never)
    for (const screen of fixture.specimen.screens) walk(screen.surface.root as never)
  })
})

describe(`design-system-pages.json imports (#EXP-2329)`, () => {
  for (const c of fixture.imports.cases as { name: string; kind: string; ref: string | null; content: string; expected: Record<string, unknown> }[]) {
    test(c.name, () => {
      if (`error` in c.expected) {
        expect(() => runImport(c.kind as never, c.content, c.ref)).toThrow(DesignSystemImportError)
        expect(() => runImport(c.kind as never, c.content, c.ref)).toThrow(c.expected.error as string)
        return
      }
      const result = runImport(c.kind as never, c.content, c.ref)
      expect(result.theme).toEqual(c.expected.theme as never)
      expect(result.warnings).toEqual(c.expected.warnings as never)
      if (`ref` in c.expected) expect(result.ref).toBe(c.expected.ref as string)
      if (`linked` in c.expected) expect(result.linked).toBe(c.expected.linked as boolean)
      if (`extensions` in c.expected) expect(result.extensions).toEqual(c.expected.extensions as never)
      // Every import yields a VALID draft.
      expect(validateDesignSystemDocument(importedDocument(c.kind as never, result, result.ref, `2026-12-02T00:00:00.000Z`))).toEqual([])
    })
  }
  test(`a screenshot draft is valid and says it is uncertain`, () => {
    const doc = importedDocument(`screenshot`, null, `home.png`, `2026-12-02T00:00:00.000Z`)
    expect(validateDesignSystemDocument(doc)).toEqual([])
    expect(doc.sources[0]!.warnings).toEqual([fixture.imports.screenshotWarning])
  })
})
