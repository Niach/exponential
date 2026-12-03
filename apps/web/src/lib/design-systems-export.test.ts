import { describe, expect, it } from "vitest"
import { BUILTIN_THEMES, loadTheme, THEME_SCHEMA_ID } from "@exponential_app/eui"
import { DESIGN_SYSTEMS } from "@exp/domain-contract/design-systems"
import { EXPORT_TARGETS, exportDesignSystem, type ExportInput } from "@exp/domain-contract/design-systems-export"

// #EXP-2330: the export adapters over the REAL resolved built-in themes (the
// fixture's cases are small hand-resolved systems): every target exports
// every colour of both modes, deterministically, for every built-in base.

function inputFor(base: string, density = `default`): ExportInput {
  const theme = loadTheme({ $schema: THEME_SCHEMA_ID, id: `ds-12345678-v1`, name: `Brand`, extends: base }, { themes: BUILTIN_THEMES })
  return {
    system: { id: `12345678-1234-4234-8234-123456789012`, name: `Brand`, version: 1 },
    document: { ...structuredClone(DESIGN_SYSTEMS.emptyDocument), theme: { extends: base }, density } as ExportInput[`document`],
    theme: { id: theme.id, extends: base, modes: theme.modes, contrast: theme.contrast, tokens: theme.tokens as unknown as Record<string, unknown>, fonts: theme.fonts },
  }
}

describe(`design system exports over the built-in themes (#EXP-2330)`, () => {
  for (const base of DESIGN_SYSTEMS.builtinThemes) {
    it(`${base}: every target, every colour, deterministic`, () => {
      const input = inputFor(base, `compact`)
      const theme = loadTheme({ $schema: THEME_SCHEMA_ID, id: `x`, name: `x`, extends: base }, { themes: BUILTIN_THEMES })
      for (const target of EXPORT_TARGETS) {
        const result = exportDesignSystem(input, target)
        expect(result).toEqual(exportDesignSystem(inputFor(base, `compact`), target))
        expect(result.files.at(-1)!.path).toBe(`DESIGN.md`)
        const all = result.files.map((f) => f.content).join(`\n`)
        for (const [name, value] of Object.entries(theme.modes.dark.color)) {
          if (target === `css` || target === `tailwind`) expect(all).toContain(`--color-${name.replace(/[A-Z]/g, (c) => `-${c.toLowerCase()}`)}: ${value};`)
          if (target === `tokens`) expect(all).toContain(`"hex":"${value.slice(0, 7)}"`)
          if (target === `swiftui`) expect(all).toContain(`public let ${name}: Color`)
          if (target === `compose`) expect(all).toContain(`val ${name}: Color,`)
        }
        for (const file of result.files.filter((f) => f.path.endsWith(`.json`))) expect(() => JSON.parse(file.content)).not.toThrow()
        // braces balance in every generated source (a cheap syntax guard)
        for (const file of result.files.filter((f) => !f.path.endsWith(`.md`) && !f.path.endsWith(`.json`))) {
          const code = file.content.replace(/"(?:[^"\\]|\\.)*"/g, `""`)
          expect(code.split(`{`).length, file.path).toBe(code.split(`}`).length)
          expect(code.split(`(`).length, file.path).toBe(code.split(`)`).length)
        }
      }
    })
  }

  it(`compact density: :root spacing is scaled, the default block keeps the written values`, () => {
    const css = exportDesignSystem(inputFor(`neutral`, `compact`), `css`).files[0]!.content
    expect(css).toContain(`  --spacing-md: 11px;`)
    expect(css).toContain(`[data-density="default"] {\n  --spacing-none: 0px;`)
    expect(css).toContain(`[data-density="comfortable"]`)
  })
})
