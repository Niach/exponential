// #EXP-2329 (fixtures/design-system-pages.json `imports`): the SERVER-SIDE
// importers. CSS variables, Tailwind (v4 `@theme` blocks or a v3
// tailwind.config) and App Express packages (format 7 envelopes, format 6
// app versions) become a draft document's theme + extensions, with ONE
// source whose warnings list every value that was not mapped or was guessed.
// A screenshot is extracted by the editor chat's agent, not here.

import fixture from "../fixtures-runtime/design-system-pages.json" with { type: "json" }
import model from "../fixtures-runtime/design-systems.json" with { type: "json" }
import type { DesignSystemExtension } from "./design-systems"

export type DesignSystemImportKind = `css` | `tailwind` | `app` | `package` | `screenshot`
export interface ImportWarning {
  path: string
  message: string
}
export interface ImportResult {
  ref: string
  linked: boolean
  theme: Record<string, unknown> & { extends: string }
  extensions: DesignSystemExtension[]
  warnings: ImportWarning[]
}

export const DESIGN_SYSTEM_IMPORTS = fixture.imports
export const DESIGN_SYSTEM_IMPORT_ERRORS = fixture.imports.errors

export class DesignSystemImportError extends Error {}

const CSS_COLORS = fixture.imports.cssVariables as Record<string, string>
const COLOR_NAMES = new Set(model.colorNames)
const unmapped = (path: string): ImportWarning => ({ path, message: `No design system token for ${path}` })
const isObj = (value: unknown): value is Record<string, unknown> =>
  typeof value === `object` && value !== null && !Array.isArray(value)

// ── Colours → lowercase #rrggbb[aa] ───────────────────────────────────────

const hex2 = (n: number) =>
  Math.round(Math.min(255, Math.max(0, n)))
    .toString(16)
    .padStart(2, `0`)
const toHex = (r: number, g: number, b: number, a = 1) => `#${hex2(r)}${hex2(g)}${hex2(b)}${a < 1 ? hex2(a * 255) : ``}`

/** A number or a percentage of `scale`. */
function num(token: string, scale: number): number {
  const t = token.trim()
  if (t.endsWith(`%`)) return (parseFloat(t) / 100) * scale
  return parseFloat(t)
}

function hslToRgb(h: number, s: number, l: number): [number, number, number] {
  const k = (n: number) => (n + h / 30) % 12
  const a = s * Math.min(l, 1 - l)
  const f = (n: number) => l - a * Math.max(-1, Math.min(k(n) - 3, Math.min(9 - k(n), 1)))
  return [f(0) * 255, f(8) * 255, f(4) * 255]
}

function oklchToRgb(L: number, C: number, H: number): [number, number, number] {
  const hr = (H * Math.PI) / 180
  const a = C * Math.cos(hr)
  const b = C * Math.sin(hr)
  const l_ = L + 0.3963377774 * a + 0.2158037573 * b
  const m_ = L - 0.1055613458 * a - 0.0638541728 * b
  const s_ = L - 0.0894841775 * a - 1.291485548 * b
  const l = l_ ** 3
  const m = m_ ** 3
  const s = s_ ** 3
  const lin = [
    4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
    -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
    -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s,
  ]
  const gamma = (x: number) => (x <= 0.0031308 ? 12.92 * x : 1.055 * x ** (1 / 2.4) - 0.055)
  return lin.map((x) => gamma(Math.min(1, Math.max(0, x))) * 255) as [number, number, number]
}

/** The function's arguments: commas or spaces, an optional `/ alpha`. */
function args(inner: string): { parts: string[]; alpha: number } {
  const [main, alpha] = inner.split(`/`)
  const parts = main!.trim().split(/[\s,]+/).filter(Boolean)
  let a = 1
  if (alpha !== undefined) a = num(alpha, 1)
  else if (parts.length === 4) a = num(parts.pop()!, 1)
  return { parts, alpha: Number.isFinite(a) ? a : 1 }
}

/** A CSS colour → lowercase `#rrggbb[aa]`, or null when it is not one this
 *  importer reads (hex, rgb(), hsl(), oklch(), shadcn's bare `H S% L%`). */
export function parseCssColor(raw: string): string | null {
  const value = raw.trim().toLowerCase()
  let m = /^#([0-9a-f]{3,8})$/.exec(value)
  if (m) {
    const h = m[1]!
    if (h.length === 3 || h.length === 4) return `#${[...h.slice(0, 3)].map((c) => c + c).join(``)}${h.length === 4 ? h[3]! + h[3]! : ``}`
    if (h.length === 6 || h.length === 8) return `#${h}`
    return null
  }
  m = /^(rgba?|hsla?|oklch)\((.*)\)$/.exec(value)
  if (m) {
    const { parts, alpha } = args(m[2]!)
    if (parts.length !== 3) return null
    if (m[1]!.startsWith(`rgb`)) {
      const [r, g, b] = parts.map((p) => num(p, 255))
      return [r, g, b].every(Number.isFinite) ? toHex(r!, g!, b!, alpha) : null
    }
    if (m[1]!.startsWith(`hsl`)) {
      const [h, s, l] = [parseFloat(parts[0]!), num(parts[1]!, 1), num(parts[2]!, 1)]
      return [h, s, l].every(Number.isFinite) ? toHex(...hslToRgb(h, s, l), alpha) : null
    }
    const [L, C, H] = [num(parts[0]!, 1), parseFloat(parts[1]!), parseFloat(parts[2]!)]
    return [L, C, H].every(Number.isFinite) ? toHex(...oklchToRgb(L, C, H), alpha) : null
  }
  // shadcn v3: `--primary: 240 5.9% 10%;` (an hsl() without the function).
  m = /^(-?[\d.]+)\s+([\d.]+)%\s+([\d.]+)%$/.exec(value)
  if (m) return toHex(...hslToRgb(parseFloat(m[1]!), parseFloat(m[2]!) / 100, parseFloat(m[3]!) / 100))
  return null
}

/** A length → px (px, rem/em at 16, a bare number). */
function parsePx(raw: string): number | null {
  const m = /^(-?[\d.]+)(px|rem|em)?$/.exec(raw.trim().toLowerCase())
  if (!m) return null
  const n = parseFloat(m[1]!) * (m[2] === `rem` || m[2] === `em` ? 16 : 1)
  return Number.isFinite(n) ? Math.round(n * 100) / 100 : null
}

/** The first family of a font stack, unquoted. */
function firstFamily(raw: string): string | null {
  const first = raw.split(`,`)[0]?.trim().replace(/^["']|["']$/g, ``)
  return first ? first : null
}

// ── A theme under construction ────────────────────────────────────────────

class ThemeBuilder {
  colors: Record<`light` | `dark`, Record<string, string>> = { light: {}, dark: {} }
  radius: Record<string, number> = {}
  family: Record<string, string> = {}
  warnings: ImportWarning[] = []

  color(mode: `light` | `dark`, name: string, raw: string, path: string) {
    const hex = parseCssColor(raw)
    if (hex) this.colors[mode][name] = hex
    else this.warnings.push({ path, message: `Not a colour: ${raw.trim()}` })
  }

  build(extendsId: string = model.defaultTheme) {
    const theme: Record<string, unknown> & { extends: string } = { extends: extendsId }
    const modes: Record<string, unknown> = {}
    for (const mode of [`light`, `dark`] as const) {
      if (Object.keys(this.colors[mode]).length > 0) modes[mode] = { color: this.colors[mode] }
    }
    if (Object.keys(modes).length > 0) theme.modes = modes
    const tokens: Record<string, unknown> = {}
    if (Object.keys(this.radius).length > 0) tokens.radius = this.radius
    if (Object.keys(this.family).length > 0) tokens.type = { family: this.family }
    if (Object.keys(tokens).length > 0) theme.tokens = tokens
    return theme
  }
}

/** `name: value;` declarations of custom properties per block selector. */
function cssBlocks(content: string): { selector: string; decls: [string, string][] }[] {
  const out: { selector: string; decls: [string, string][] }[] = []
  const stripped = content.replace(/\/\*[\s\S]*?\*\//g, ``)
  const block = /([^{}]+)\{([^{}]*)\}/g
  let m: RegExpExecArray | null
  while ((m = block.exec(stripped))) {
    const decls: [string, string][] = []
    for (const decl of m[2]!.split(`;`)) {
      const d = /^\s*(--[\w-]+)\s*:\s*([\s\S]+?)\s*$/.exec(decl)
      if (d) decls.push([d[1]!, d[2]!])
    }
    out.push({ selector: m[1]!.trim(), decls })
  }
  return out
}

const isDarkSelector = (selector: string) => /\.dark\b|\[data-theme=["']?dark|prefers-color-scheme:\s*dark/.test(selector)

/** CSS variables (shadcn names; `--radius`; `--font-sans|mono`). */
export function importCss(content: string): { theme: ImportResult[`theme`]; warnings: ImportWarning[] } {
  const builder = new ThemeBuilder()
  const blocks = cssBlocks(content)
  let found = 0
  for (const { selector, decls } of blocks) {
    const mode = isDarkSelector(selector) ? `dark` : `light`
    for (const [name, value] of decls) {
      found++
      const key = name.slice(2)
      if (key in CSS_COLORS) builder.color(mode, CSS_COLORS[key]!, value, name)
      else if (key === `radius`) {
        const px = parsePx(value)
        if (px === null) builder.warnings.push({ path: name, message: `Not a length: ${value}` })
        else builder.radius.md = px
      } else if (key === `font-sans` || key === `font-mono`) {
        const family = firstFamily(value)
        if (family) builder.family[key.slice(5)] = family
      } else builder.warnings.push(unmapped(name))
    }
  }
  if (found === 0) builder.warnings.push({ path: ``, message: `No CSS variables found` })
  return { theme: builder.build(), warnings: builder.warnings }
}

const ONE_MODE: ImportWarning = { path: `theme.modes.dark`, message: `One value for both modes: check the dark colours` }

/** Tailwind: a v4 `@theme` block (`--color-*`, `--radius-*`, `--font-*`)
 *  or a v3 config's `colors`, `borderRadius` and `fontFamily`. One value
 *  serves both modes (Tailwind themes are single-mode). */
export function importTailwind(content: string): { theme: ImportResult[`theme`]; warnings: ImportWarning[] } {
  const builder = new ThemeBuilder()
  const themeBlock = /@theme[^{]*\{([^{}]*)\}/.exec(content)
  if (themeBlock) {
    for (const { decls } of cssBlocks(`x{${themeBlock[1]}}`)) {
      for (const [name, value] of decls) {
        let m: RegExpExecArray | null
        if ((m = /^--color-([\w-]+)$/.exec(name)) && m[1]! in CSS_COLORS) {
          builder.color(`light`, CSS_COLORS[m[1]!]!, value, name)
          builder.color(`dark`, CSS_COLORS[m[1]!]!, value, name)
        } else if ((m = /^--radius-(sm|md|lg|xl)$/.exec(name))) {
          const px = parsePx(value)
          if (px !== null) builder.radius[m[1]!] = px
          else builder.warnings.push({ path: name, message: `Not a length: ${value}` })
        } else if ((m = /^--font-(sans|mono)$/.exec(name))) {
          const family = firstFamily(value)
          if (family) builder.family[m[1]!] = family
        } else builder.warnings.push(unmapped(name))
      }
    }
  } else {
    const section = (key: string): string | null => {
      const start = new RegExp(`\\b${key}\\s*:\\s*\\{`).exec(content)
      if (!start) return null
      let depth = 0
      for (let i = start.index + start[0].length - 1; i < content.length; i++) {
        if (content[i] === `{`) depth++
        else if (content[i] === `}` && --depth === 0) return content.slice(start.index + start[0].length, i)
      }
      return null
    }
    /** The top-level `key: value` pairs of an object literal body; a nested
     *  object's value is null. */
    const pairs = (body: string): [string, string | null][] => {
      const out: [string, string | null][] = []
      let depth = 0
      let current = ``
      const flush = () => {
        const m = /^\s*["']?([\w-]+)["']?\s*:\s*([\s\S]*?)\s*$/.exec(current)
        if (m) out.push([m[1]!, m[2]!.startsWith(`{`) ? null : m[2]!])
        current = ``
      }
      for (const ch of body) {
        if (ch === `{` || ch === `[`) depth++
        if (ch === `}` || ch === `]`) depth--
        if (ch === `,` && depth === 0) flush()
        else current += ch
      }
      flush()
      return out
    }
    const unquote = (raw: string) => raw.trim().replace(/^["'`]|["'`]$/g, ``)
    for (const [key, value] of pairs(section(`colors`) ?? ``)) {
      if (value !== null && key in CSS_COLORS) {
        builder.color(`light`, CSS_COLORS[key]!, unquote(value), `colors.${key}`)
        builder.color(`dark`, CSS_COLORS[key]!, unquote(value), `colors.${key}`)
      } else builder.warnings.push(unmapped(`colors.${key}`))
    }
    for (const [key, value] of pairs(section(`borderRadius`) ?? ``)) {
      const px = value === null ? null : parsePx(unquote(value))
      if (px !== null && /^(sm|md|lg|xl)$/.test(key)) builder.radius[key] = px
      else builder.warnings.push(unmapped(`borderRadius.${key}`))
    }
    for (const [key, value] of pairs(section(`fontFamily`) ?? ``)) {
      const family = value === null ? null : firstFamily(value.replace(/^\[|\]$/g, ``).replace(/["']/g, ``))
      if (family && (key === `sans` || key === `mono`)) builder.family[key] = family
      else builder.warnings.push(unmapped(`fontFamily.${key}`))
    }
  }
  const theme = builder.build()
  if (theme.modes) builder.warnings.push(ONE_MODE)
  return { theme, warnings: builder.warnings }
}

/** An App Express package (format 7 envelope, or a format 6 app version):
 *  its theme (a built-in id or a theme file) and, for a `catalog`, ONE
 *  extension naming its components. */
export function importPackage(
  content: string,
  as: { kind: `app` | `package`; ref?: string | null }
): Omit<ImportResult, `ref` | `linked`> & { ref: string; linked: boolean } {
  let pkg: unknown
  try {
    pkg = JSON.parse(content)
  } catch {
    throw new DesignSystemImportError(fixture.imports.errors.json)
  }
  if (!isObj(pkg)) throw new DesignSystemImportError(fixture.imports.errors.json)
  const body = isObj(pkg.body) ? pkg.body : pkg
  const id = typeof pkg.id === `string` ? pkg.id : typeof pkg.name === `string` ? pkg.name : `package`
  const version = typeof pkg.packageVersion === `string` ? pkg.packageVersion : typeof pkg.version === `string` ? pkg.version : null
  const ref = as.ref ?? (version ? `${id}@${version}` : id)
  const warnings: ImportWarning[] = []
  let theme: ImportResult[`theme`] = { extends: model.defaultTheme }
  const raw = body.theme
  if (typeof raw === `string`) {
    if (model.builtinThemes.includes(raw)) theme = { extends: raw }
    else warnings.push({ path: `theme`, message: `Unknown theme ${raw}` })
  } else if (isObj(raw)) {
    const extendsId = typeof raw.extends === `string` && model.builtinThemes.includes(raw.extends) ? raw.extends : `neutral`
    theme = { extends: extendsId }
    for (const [key, value] of Object.entries(raw)) {
      if (key === `$schema` || key === `id` || key === `name` || key === `extends`) continue
      if (key === `modes` || key === `contrast`) {
        if (!isObj(value)) continue
        const modes: Record<string, unknown> = {}
        for (const [mode, layer] of Object.entries(value)) {
          if (!isObj(layer)) continue
          const kept: Record<string, unknown> = { ...layer }
          if (isObj(layer.color)) {
            const colors: Record<string, string> = {}
            for (const [name, color] of Object.entries(layer.color)) {
              const path = `theme.${key}.${mode}.color.${name}`
              const hex = typeof color === `string` ? parseCssColor(color) : null
              if (!COLOR_NAMES.has(name)) warnings.push(unmapped(path))
              else if (hex) colors[name] = hex
              else warnings.push({ path, message: `Not a colour: ${String(color)}` })
            }
            kept.color = colors
          }
          modes[mode] = kept
        }
        theme[key] = modes
      } else if ((model.themeKeys as string[]).includes(key)) theme[key] = value
      else if (key === `recipes`) warnings.push({ path: `theme.recipes`, message: `Recipes are not part of a design system yet` })
      else warnings.push(unmapped(`theme.${key}`))
    }
  }
  const extensions: DesignSystemExtension[] = []
  if (pkg.kind === `catalog` && isObj(body.components)) {
    extensions.push({
      name: id,
      version: version ?? `0.0.0`,
      requires: `^${model.catalogMajor}`,
      components: Object.keys(body.components),
      source: ref,
    })
  }
  return { ref, linked: as.kind === `package`, theme, extensions, warnings }
}

/** One import (fixture `imports.cases`) → the draft's parts and its source. */
export function runImport(kind: Exclude<DesignSystemImportKind, `screenshot`>, content: string, ref?: string | null): ImportResult {
  if (!content.trim()) throw new DesignSystemImportError(fixture.imports.errors.empty)
  if (new TextEncoder().encode(content).length > fixture.imports.contentMaxBytes) throw new DesignSystemImportError(fixture.imports.errors.tooLarge)
  if (kind === `app` || kind === `package`) return importPackage(content, { kind, ref })
  const read = kind === `css` ? importCss(content) : importTailwind(content)
  const defaults = fixture.imports.defaultRefs as Record<string, string>
  return { ref: ref || defaults[kind]!, linked: false, theme: read.theme, extensions: [], warnings: read.warnings }
}

/** The imported draft: the empty document with the imported theme and
 *  extensions and ONE source carrying the warnings (capped). */
export function importedDocument(kind: DesignSystemImportKind, result: ImportResult | null, ref: string, importedAt: string) {
  const sourceKind = (fixture.imports.sourceKind as Record<string, string>)[kind]!
  const warnings =
    kind === `screenshot` ? [{ ...fixture.imports.screenshotWarning }] : (result?.warnings ?? []).slice(0, model.limits.warningsMax)
  return {
    ...structuredClone(model.emptyDocument),
    theme: result?.theme ?? { extends: model.defaultTheme },
    extensions: result?.extensions ?? [],
    sources: [{ kind: sourceKind, ref, linked: result?.linked ?? false, importedAt, warnings }],
  }
}
