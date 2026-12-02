// #EXP-2330 (phase 3 of #EXP-2323): design system EXPORTS, the pure
// reference (fixtures/design-systems-export.json is the spec). One version
// of a design system → a target's source files + a loss report. The server
// resolves the stamped theme with eUI `loadTheme` and calls
// `exportDesignSystem`; nothing here touches I/O, clocks or randomness, so
// the same input always gives byte-identical files.

import fixture from "../fixtures/design-systems-export.json" with { type: "json" }
import systems from "../fixtures/design-systems.json" with { type: "json" }
import type { DesignSystemDocument } from "./design-systems"

export const DESIGN_SYSTEM_EXPORT = fixture

export type ExportTarget = `css` | `tailwind` | `swiftui` | `compose` | `tokens`
export const EXPORT_TARGETS = fixture.targets.map((t) => t.id) as ExportTarget[]
export type ExportLossCode = keyof typeof fixture.losses
export type ExportLossKind = `dropped` | `approximated` | `metadata`

export interface ExportShadowLayer {
  x: number
  y: number
  blur: number
  spread: number
  color: string
}

export interface ExportModeTable {
  color: Record<string, string>
  shadow: Record<string, ExportShadowLayer[]>
}

/** The RESOLVED stamped theme (eUI `ResolvedTheme`'s data, `extends` flattened). */
export interface ExportTheme {
  id: string
  extends?: string
  modes: Record<`light` | `dark`, ExportModeTable>
  contrast?: Partial<Record<`light` | `dark`, Partial<ExportModeTable>>>
  tokens: Record<string, unknown>
  fonts?: Record<string, { fallback?: string; weights?: number[]; source?: string }>
}

export interface ExportInput {
  system: { id: string; name: string; version: number | `draft` }
  document: Pick<DesignSystemDocument, `density` | `icons` | `guidance` | `extensions`> & Partial<DesignSystemDocument>
  theme: ExportTheme
}

export interface ExportFile {
  path: string
  mediaType: string
  content: string
}

export interface ExportLoss {
  code: ExportLossCode
  kind: ExportLossKind
  path: string
  message: string
}

export interface ExportResult {
  target: ExportTarget
  files: ExportFile[]
  losses: ExportLoss[]
}

// ---------------------------------------------------------------------------
// Shared helpers
// ---------------------------------------------------------------------------

type Mode = `light` | `dark`
const MODES: Mode[] = [`light`, `dark`]
type Group = (typeof fixture.groups)[number]
type TokenValue = number | string | number[]

const isObj = (value: unknown): value is Record<string, unknown> =>
  typeof value === `object` && value !== null && !Array.isArray(value)
const byCode = (a: string, b: string) => (a < b ? -1 : a > b ? 1 : 0)
const fill = (template: string, values: Record<string, string>) =>
  template.replace(/\{(\w+)\}/g, (match, key: string) => (key in values ? values[key] : match))
const kebab = (name: string) => name.replace(/[A-Z]/g, (c) => `-${c.toLowerCase()}`)
const num = (n: number) => String(n)
const round4 = (n: number) => Math.round(n * 10000) / 10000
const oneLine = (text: string) => text.replace(/\s+/g, ` `).trim()

function orderBy(list: readonly string[]) {
  return (a: string, b: string) => {
    const ia = list.indexOf(a)
    const ib = list.indexOf(b)
    if (ia >= 0 && ib >= 0) return ia - ib
    if (ia >= 0) return -1
    if (ib >= 0) return 1
    return byCode(a, b)
  }
}
const byColor = orderBy(fixture.colorOrder)
const byScale = orderBy(fixture.scaleOrder)

const unitOf = (group: Group) =>
  (Object.entries(fixture.units).find(([, groups]) => groups.includes(group))?.[0] ?? `number`) as keyof typeof fixture.units

/** One token group's entries in export order (numbers by value, the rest by scale). */
function groupEntries(theme: ExportTheme, group: Group): [string, TokenValue][] {
  let table: unknown = theme.tokens
  for (const key of group.split(`.`)) table = isObj(table) ? table[key] : undefined
  if (!isObj(table)) return []
  const unit = unitOf(group)
  const entries = Object.entries(table).filter(([, v]) =>
    unit === `family` ? typeof v === `string` : unit === `cubicBezier` ? Array.isArray(v) && v.length === 4 : typeof v === `number` && Number.isFinite(v)
  ) as [string, TokenValue][]
  if (unit === `family` || unit === `cubicBezier`) return entries.sort(([a], [b]) => byScale(a, b))
  return entries.sort(([a, va], [b, vb]) => (va as number) - (vb as number) || byCode(a, b))
}

interface Ctx {
  input: ExportInput
  theme: ExportTheme
  target: ExportTarget
  density: string
  /** Spacing and control at the document's density. */
  groups: Map<Group, [string, TokenValue][]>
  /** Each mode's full colour + shadow table (the other mode fills a gap). */
  modes: Record<Mode, ExportModeTable>
  /** Each mode with its contrast overlay applied, or null without overlays. */
  contrast: Record<Mode, ExportModeTable | null>
  overlays: Record<Mode, ExportModeTable>
  colorNames: string[]
  shadowNames: string[]
  typeName: string
  header: string
}

function densityFactor(theme: ExportTheme, density: string): number | null {
  if (density === `default`) return 1
  const table = isObj(theme.tokens.density) ? theme.tokens.density : {}
  const factor = table[density]
  return typeof factor === `number` ? factor : null
}

const scaleBy = (entries: [string, TokenValue][], factor: number): [string, TokenValue][] =>
  factor === 1 ? entries : entries.map(([k, v]) => [k, Math.round((v as number) * factor)])

/** `typeName`: PascalCase letters and digits + `Theme`. */
export function exportTypeName(name: string): string {
  const words = name.split(/[^A-Za-z0-9]+/).filter(Boolean)
  const pascal = words.map((w) => `${w[0].toUpperCase()}${w.slice(1)}`).join(``)
  return `${pascal && !/^\d/.test(pascal) ? pascal : `DesignSystem`}Theme`
}

const versionLabel = (version: number | `draft`) => (version === `draft` ? `draft` : `v${version}`)

function context(input: ExportInput, target: ExportTarget): Ctx {
  const theme = input.theme
  const density = input.document.density ?? `default`
  const factor = densityFactor(theme, density) ?? 1
  const groups = new Map<Group, [string, TokenValue][]>()
  for (const group of fixture.groups as Group[]) {
    const entries = groupEntries(theme, group)
    groups.set(group, group === `spacing` || group === `control` ? scaleBy(entries, factor) : entries)
  }
  const raw = (mode: Mode): ExportModeTable => ({
    color: isObj(theme.modes?.[mode]?.color) ? theme.modes[mode].color : {},
    shadow: isObj(theme.modes?.[mode]?.shadow) ? theme.modes[mode].shadow : {},
  })
  const light = raw(`light`)
  const dark = raw(`dark`)
  const colorNames = [...new Set([...Object.keys(light.color), ...Object.keys(dark.color)])].sort(byColor)
  const shadowNames = [...new Set([...Object.keys(light.shadow), ...Object.keys(dark.shadow)])].sort(byScale)
  const full = (own: ExportModeTable, other: ExportModeTable): ExportModeTable => ({
    color: Object.fromEntries(colorNames.map((n) => [n, own.color[n] ?? other.color[n]])),
    shadow: Object.fromEntries(shadowNames.map((n) => [n, own.shadow[n] ?? other.shadow[n] ?? []])),
  })
  const modes = { light: full(light, dark), dark: full(dark, light) }
  const overlay = (mode: Mode): ExportModeTable => {
    const table = theme.contrast?.[mode] ?? {}
    return { color: isObj(table.color) ? table.color : {}, shadow: isObj(table.shadow) ? table.shadow : {} }
  }
  const overlays = { light: overlay(`light`), dark: overlay(`dark`) }
  const withOverlay = (mode: Mode): ExportModeTable | null => {
    const o = overlays[mode]
    if (Object.keys(o.color).length === 0 && Object.keys(o.shadow).length === 0) return null
    return {
      color: Object.fromEntries(colorNames.map((n) => [n, o.color[n] ?? modes[mode].color[n]])),
      shadow: Object.fromEntries(shadowNames.map((n) => [n, o.shadow[n] ?? modes[mode].shadow[n]])),
    }
  }
  return {
    input,
    theme,
    target,
    density,
    groups,
    modes,
    contrast: { light: withOverlay(`light`), dark: withOverlay(`dark`) },
    overlays,
    colorNames,
    shadowNames,
    typeName: exportTypeName(input.system.name),
    header: fill(fixture.header, { name: oneLine(input.system.name), version: versionLabel(input.system.version), themeId: theme.id }),
  }
}

const hasContrast = (ctx: Ctx) => ctx.contrast.light !== null || ctx.contrast.dark !== null

function hex(color: string) {
  const h = color.replace(/^#/, ``).toLowerCase()
  const rgb = h.slice(0, 6).padEnd(6, `0`)
  const alpha = h.length >= 8 ? h.slice(6, 8) : `ff`
  return {
    rgb,
    alpha,
    r: parseInt(rgb.slice(0, 2), 16),
    g: parseInt(rgb.slice(2, 4), 16),
    b: parseInt(rgb.slice(4, 6), 16),
    a: parseInt(alpha, 16),
  }
}

function fontStack(ctx: Ctx, family: string): string[] {
  const fallback = ctx.theme.fonts?.[family]?.fallback ?? ``
  return [family, ...fallback.split(`,`).map((part) => part.trim().replace(/^["']|["']$/g, ``)).filter(Boolean)]
}

// ---------------------------------------------------------------------------
// Losses
// ---------------------------------------------------------------------------

function loss(code: ExportLossCode, values: Record<string, string> = {}): ExportLoss {
  const spec = fixture.losses[code]
  return { code, kind: spec.kind as ExportLossKind, path: spec.path, message: fill(spec.message, values) }
}

const shadowNamesWhere = (ctx: Ctx, test: (layer: ExportShadowLayer) => boolean) =>
  ctx.shadowNames.filter((name) =>
    MODES.some((mode) => [ctx.modes[mode], ctx.contrast[mode]].some((table) => (table?.shadow[name] ?? []).some(test)))
  )

function hostFamilies(ctx: Ctx): string[] {
  const names = (ctx.groups.get(`type.family`) ?? []).map(([, family]) => family as string)
  return [...new Set(names)].filter((family) => ctx.theme.fonts?.[family]?.source !== `system`).sort(byCode)
}

function densityList(ctx: Ctx): string {
  const table = isObj(ctx.theme.tokens.density) ? ctx.theme.tokens.density : {}
  return (ctx.groups.get(`density`) ?? []).filter(([k]) => k in table).map(([k, v]) => `${k} ${num(v as number)}`).join(`, `)
}

function lossesFor(ctx: Ctx): ExportLoss[] {
  const out: ExportLoss[] = []
  const t = ctx.target
  const nonEmptyShadows = shadowNamesWhere(ctx, () => true)
  if (t === `swiftui`) {
    const spread = shadowNamesWhere(ctx, (l) => l.spread !== 0)
    if (spread.length) out.push(loss(`shadowSpread`, { list: spread.join(`, `) }))
    const blurred = shadowNamesWhere(ctx, (l) => l.blur !== 0)
    if (blurred.length) out.push(loss(`shadowBlur`, { list: blurred.join(`, `) }))
  }
  if (t === `compose` && nonEmptyShadows.length) out.push(loss(`shadowLayers`, { list: nonEmptyShadows.join(`, `) }))
  if (t === `swiftui`) {
    const odd = (ctx.groups.get(`type.weight`) ?? []).filter(([, w]) => swiftWeight(w as number).exact === false)
    if (odd.length) out.push(loss(`fontWeight`, { list: odd.map(([k, w]) => `${k} ${num(w as number)} → ${swiftWeight(w as number).name}`).join(`, `) }))
  }
  if (t === `swiftui` || t === `compose`) {
    const families = hostFamilies(ctx)
    if (families.length) out.push(loss(`fontFiles`, { list: families.join(`, `) }))
  }
  if (t === `swiftui` || t === `compose` || t === `tokens`) {
    const list = densityList(ctx)
    const sized = (ctx.groups.get(`spacing`) ?? []).length + (ctx.groups.get(`control`) ?? []).length > 0
    if (list && sized) out.push(loss(`densityVariants`, { density: ctx.density, list }))
  }
  if (t === `tailwind`) {
    const plain = (fixture.groups as Group[]).filter(
      (g) => !fixture.names.tailwindV4Namespaces.includes(g) && (ctx.groups.get(g) ?? []).length > 0
    )
    if (plain.length) out.push(loss(`tailwindNamespace`, { list: plain.join(`, `) }))
    if (ctx.colorNames.length) out.push(loss(`colorOpacityModifier`))
  }
  if (t === `tokens`) {
    const types = [
      nonEmptyShadows.length || ctx.shadowNames.length ? `shadow` : null,
      (ctx.groups.get(`motion`) ?? []).length ? `duration` : null,
      (ctx.groups.get(`ease`) ?? []).length ? `cubicBezier` : null,
    ].filter(Boolean)
    if (types.length) out.push(loss(`figmaTypes`, { list: types.join(`, `) }))
  }
  const icons = ctx.input.document.icons
  if (icons) out.push(loss(`icons`, { list: `${icons.set} ${icons.style}, stroke ${num(icons.stroke)}` }))
  const extensions = ctx.input.document.extensions ?? []
  if (extensions.length) out.push(loss(`extensions`, { list: extensions.map((e) => `${e.name}@${e.version}`).join(`, `) }))
  const order = Object.keys(fixture.losses)
  return out.sort((a, b) => order.indexOf(a.code) - order.indexOf(b.code))
}

// ---------------------------------------------------------------------------
// CSS custom properties (also Tailwind's tokens.css and theme.css)
// ---------------------------------------------------------------------------

const cssName = (group: string, name: string) =>
  fill((fixture.names.css as Record<string, string>)[group], { name: kebab(name) })

function cssLineHeightName(ctx: Ctx, name: string): string {
  const paired = (ctx.groups.get(`type.size`) ?? []).some(([k]) => k === name)
  return cssName(paired ? `type.lineHeightPaired` : `type.lineHeight`, name)
}

const px = (n: number) => `${num(n)}px`
const cssShadow = (layers: ExportShadowLayer[]) =>
  layers.length === 0 ? `none` : layers.map((l) => `${px(l.x)} ${px(l.y)} ${px(l.blur)} ${px(l.spread)} ${l.color}`).join(`, `)

/** CSS generic families: a keyword, never quoted (`ui-serif`, `system-ui`). */
const CSS_GENERIC = new Set(`serif sans-serif monospace cursive fantasy system-ui ui-serif ui-sans-serif ui-monospace ui-rounded math emoji fangsong`.split(` `))

function cssFamily(ctx: Ctx, family: string): string {
  const [name, ...fallback] = [family, ...(ctx.theme.fonts?.[family]?.fallback ?? ``).split(`,`).map((s) => s.trim()).filter(Boolean)]
  return [CSS_GENERIC.has(name) ? name : `"${name.replace(/["\\]/g, `\\$&`)}"`, ...fallback].join(`, `)
}

function cssValue(ctx: Ctx, group: Group, value: TokenValue): string {
  const unit = unitOf(group)
  if (unit === `px`) return px(value as number)
  if (unit === `ms`) return `${num(value as number)}ms`
  if (unit === `family`) return cssFamily(ctx, value as string)
  if (unit === `cubicBezier`) return `cubic-bezier(${(value as number[]).map(num).join(`, `)})`
  return num(value as number)
}

/** [property, value] for one token group (line heights pair with sizes). */
function cssGroup(ctx: Ctx, group: Group, entries = ctx.groups.get(group) ?? []): [string, string][] {
  return entries.map(([name, value]) => [
    group === `type.lineHeight` ? cssLineHeightName(ctx, name) : cssName(group, name),
    cssValue(ctx, group, value),
  ])
}

function cssMode(table: Partial<ExportModeTable>, ctx: Ctx): [string, string][] {
  const colors = Object.keys(table.color ?? {}).sort(byColor)
  const shadows = Object.keys(table.shadow ?? {}).sort(byScale)
  return [
    ...colors.map((n): [string, string] => [cssName(`color`, n), table.color![n]]),
    ...shadows.map((n): [string, string] => [cssName(`shadow`, n), cssShadow(table.shadow![n])]),
  ]
}

function cssBlock(selector: string, vars: [string, string][], indent = ``): string[] {
  if (vars.length === 0) return []
  return [`${indent}${selector} {`, ...vars.map(([k, v]) => `${indent}  ${k}: ${v};`), `${indent}}`]
}

function cssMedia(query: string, selector: string, vars: [string, string][]): string[] {
  if (vars.length === 0) return []
  return [`@media ${query} {`, ...cssBlock(selector, vars, `  `), `}`]
}

const DARK = `.dark,\n[data-mode="dark"]`
const SYSTEM_DARK = `:root:where(:not(.light, [data-mode="light"]))`

/** The blocks after the first: contrast, dark, density (fixture order). */
function cssOverrides(ctx: Ctx): string[][] {
  const blocks: string[][] = [
    cssMedia(`(prefers-contrast: more)`, `:root`, cssMode(ctx.overlays.light, ctx)),
    cssBlock(DARK, cssMode(ctx.modes.dark, ctx)),
    cssMedia(`(prefers-color-scheme: dark)`, SYSTEM_DARK, cssMode(ctx.modes.dark, ctx)),
    cssMedia(`(prefers-contrast: more)`, DARK.replace(`\n`, `\n  `), cssMode(ctx.overlays.dark, ctx)),
    cssMedia(`(prefers-contrast: more) and (prefers-color-scheme: dark)`, SYSTEM_DARK, cssMode(ctx.overlays.dark, ctx)),
  ]
  for (const density of systems.densities) {
    if (density === ctx.density) continue
    const factor = densityFactor(ctx.theme, density)
    if (factor === null) continue
    const vars = ([`spacing`, `control`] as const).flatMap((g) => cssGroup(ctx, g, scaleBy(groupEntries(ctx.theme, g), factor)))
    blocks.push(cssBlock(`[data-density="${density}"]`, vars))
  }
  return blocks.filter((b) => b.length > 0)
}

function iconVars(ctx: Ctx): [string, string][] {
  const icons = ctx.input.document.icons
  return icons ? [[fixture.names.css.iconStroke, num(icons.stroke)]] : []
}

const cssComment = (text: string) => `/* ${text.replace(/\*\//g, `* /`)} */`

function tokensCss(ctx: Ctx): string {
  const root = [
    ...cssMode(ctx.modes.light, ctx),
    ...(fixture.groups as Group[]).flatMap((g) => cssGroup(ctx, g)),
    ...iconVars(ctx),
  ]
  const blocks = [[cssComment(ctx.header)], cssBlock(`:root`, root), ...cssOverrides(ctx)].filter((b) => b.length > 0)
  return `${blocks.map((b) => b.join(`\n`)).join(`\n\n`)}\n`
}

function tailwindThemeCss(ctx: Ctx): string {
  const namespaced = (fixture.groups as Group[]).filter((g) => fixture.names.tailwindV4Namespaces.includes(g))
  const plain = (fixture.groups as Group[]).filter((g) => !fixture.names.tailwindV4Namespaces.includes(g))
  const theme = [...cssMode(ctx.modes.light, ctx), ...namespaced.flatMap((g) => cssGroup(ctx, g))]
  const root = [...plain.flatMap((g) => cssGroup(ctx, g)), ...iconVars(ctx)]
  const blocks = [[cssComment(ctx.header)], cssBlock(`@theme`, theme), cssBlock(`:root`, root), ...cssOverrides(ctx)].filter(
    (b) => b.length > 0
  )
  return `${blocks.map((b) => b.join(`\n`)).join(`\n\n`)}\n`
}

function tailwindConfig(ctx: Ctx): string {
  const lines = [`// ${ctx.header}`, `// Tailwind v3: include tokens.css; every value follows its variables (modes, contrast, density).`, ``]
  lines.push(`/** @type {import('tailwindcss').Config} */`, `module.exports = {`, `  theme: {`, `    extend: {`)
  const keys = fixture.names.tailwindV3 as Record<string, string>
  const sections: [string, [string, string][]][] = []
  if (ctx.colorNames.length) sections.push([keys.color, ctx.colorNames.map((n) => [kebab(n), `var(${cssName(`color`, n)})`])])
  if (ctx.shadowNames.length) sections.push([keys.shadow, ctx.shadowNames.map((n) => [kebab(n), `var(${cssName(`shadow`, n)})`])])
  for (const group of fixture.groups as Group[]) {
    const key = keys[group]
    const entries = ctx.groups.get(group) ?? []
    if (!key || entries.length === 0) continue
    sections.push([
      key,
      entries.map(([name, value]) => [
        kebab(name),
        // media queries cannot read variables: breakpoints stay literal
        group === `breakpoint` ? px(value as number) : `var(${group === `type.lineHeight` ? cssLineHeightName(ctx, name) : cssName(group, name)})`,
      ]),
    ])
  }
  sections.forEach(([key, entries]) => {
    lines.push(`      ${key}: {`)
    for (const [name, value] of entries) lines.push(`        ${JSON.stringify(name)}: ${JSON.stringify(value)},`)
    lines.push(`      },`)
  })
  lines.push(`    },`, `  },`, `}`)
  return `${lines.join(`\n`)}\n`
}

// ---------------------------------------------------------------------------
// SwiftUI
// ---------------------------------------------------------------------------

const SWIFT_KEYWORDS = new Set(
  `associatedtype class deinit enum extension fileprivate func import init inout internal let open operator private precedencegroup protocol public rethrows static struct subscript typealias var break case catch continue default defer do else fallthrough for guard if in repeat return throw switch where while Any as await false is nil self Self super throws true try`.split(
    ` `
  )
)
const KOTLIN_KEYWORDS = new Set(
  `as break class continue do else false for fun if in interface is null object package return super this throw true try typealias typeof val var when while`.split(` `)
)

function ident(name: string, keywords: Set<string>): string {
  let id = name.replace(/[^A-Za-z0-9_]/g, `_`)
  if (/^\d/.test(id) || id === ``) id = `_${id}`
  return keywords.has(id) ? `\`${id}\`` : id
}
const swiftId = (name: string) => ident(name, SWIFT_KEYWORDS)
const ktId = (name: string) => ident(name, KOTLIN_KEYWORDS)
const swiftStr = (text: string) => JSON.stringify(text)

function swiftWeight(weight: number): { name: string; exact: boolean } {
  const table = fixture.names.swiftWeights as Record<string, string>
  const nearest = Math.min(900, Math.max(100, Math.round(weight / 100) * 100))
  return { name: table[String(nearest)], exact: nearest === weight }
}

const swiftColor = (color: string) => {
  const c = hex(color)
  return `Color(rgba: 0x${c.rgb}${c.alpha})`
}

function swiftPalette(ctx: Ctx, name: string, table: ExportModeTable): string[] {
  const args: string[] = ctx.colorNames.map((n) => `${swiftId(n)}: ${swiftColor(table.color[n])}`)
  if (ctx.shadowNames.length) {
    const shadows = ctx.shadowNames.map((n) => {
      const layers = table.shadow[n] ?? []
      const items = layers.map(
        (l) => `ShadowLayer(color: ${swiftColor(l.color)}, radius: ${num(l.blur / 2)}, x: ${num(l.x)}, y: ${num(l.y)})`
      )
      return `${swiftId(n)}: [${items.join(`, `)}]`
    })
    args.push(`shadows: Shadows(\n            ${shadows.join(`,\n            `)}\n        )`)
  }
  return [`    public static let ${name} = Palette(`, `        ${args.join(`,\n        `)}`, `    )`, ``]
}

function swiftSource(ctx: Ctx): string {
  const out: string[] = [`// ${ctx.header}`, ``, `import SwiftUI`, ``, `public enum ${ctx.typeName} {`]
  out.push(`    public static let themeId = ${swiftStr(ctx.theme.id)}`, `    public static let density = ${swiftStr(ctx.density)}`)
  const icons = ctx.input.document.icons
  if (icons)
    out.push(
      `    public static let iconSet = ${swiftStr(icons.set)}`,
      `    public static let iconStyle = ${swiftStr(icons.style)}`,
      `    public static let iconStroke: CGFloat = ${num(icons.stroke)}`
    )
  out.push(``)
  const palette = ctx.colorNames.length > 0 || ctx.shadowNames.length > 0
  if (ctx.shadowNames.length) {
    out.push(
      `    public struct ShadowLayer: Sendable {`,
      `        public let color: Color`,
      `        public let radius: CGFloat`,
      `        public let x: CGFloat`,
      `        public let y: CGFloat`,
      `    }`,
      ``,
      `    public struct Shadows: Sendable {`,
      ...ctx.shadowNames.map((n) => `        public let ${swiftId(n)}: [ShadowLayer]`),
      `    }`,
      ``
    )
  }
  if (palette) {
    out.push(`    public struct Palette: Sendable {`)
    for (const n of ctx.colorNames) out.push(`        public let ${swiftId(n)}: Color`)
    if (ctx.shadowNames.length) out.push(`        public let shadows: Shadows`)
    out.push(`    }`, ``)
    out.push(...swiftPalette(ctx, `light`, ctx.modes.light), ...swiftPalette(ctx, `dark`, ctx.modes.dark))
    if (hasContrast(ctx)) {
      out.push(
        ...swiftPalette(ctx, `lightHighContrast`, ctx.contrast.light ?? ctx.modes.light),
        ...swiftPalette(ctx, `darkHighContrast`, ctx.contrast.dark ?? ctx.modes.dark)
      )
      out.push(
        `    public static func palette(_ scheme: ColorScheme, contrast: ColorSchemeContrast = .standard) -> Palette {`,
        `        switch (scheme, contrast) {`,
        `        case (.dark, .increased): return darkHighContrast`,
        `        case (.dark, _): return dark`,
        `        case (_, .increased): return lightHighContrast`,
        `        default: return light`,
        `        }`,
        `    }`,
        ``
      )
    } else {
      out.push(`    public static func palette(_ scheme: ColorScheme) -> Palette {`, `        scheme == .dark ? dark : light`, `    }`, ``)
    }
  }
  const names = fixture.names.native as Record<string, string>
  for (const group of fixture.groups as Group[]) {
    const entries = ctx.groups.get(group) ?? []
    if (entries.length === 0) continue
    if (group === `ease`) {
      out.push(
        `    public struct Curve: Sendable {`,
        `        public let x1: Double`,
        `        public let y1: Double`,
        `        public let x2: Double`,
        `        public let y2: Double`,
        ``,
        `        public func animation(duration: Double) -> Animation {`,
        `            .timingCurve(x1, y1, x2, y2, duration: duration)`,
        `        }`,
        `    }`,
        ``
      )
    }
    const unit = unitOf(group)
    out.push(`    public enum ${names[group]} {`)
    for (const [name, value] of entries) {
      const id = swiftId(name)
      if (group === `type.weight`) out.push(`        public static let ${id}: Font.Weight = .${swiftWeight(value as number).name}`)
      else if (unit === `px`) out.push(`        public static let ${id}: CGFloat = ${num(value as number)}`)
      else if (unit === `ms`) out.push(`        public static let ${id}: Double = ${num((value as number) / 1000)}`)
      else if (unit === `family`) out.push(`        public static let ${id} = ${swiftStr(value as string)}`)
      else if (unit === `cubicBezier`) {
        const [x1, y1, x2, y2] = (value as number[]).map(num)
        out.push(`        public static let ${id} = Curve(x1: ${x1}, y1: ${y1}, x2: ${x2}, y2: ${y2})`)
      } else out.push(`        public static let ${id}: Double = ${num(value as number)}`)
    }
    out.push(`    }`, ``)
  }
  while (out.at(-1) === ``) out.pop()
  out.push(`}`)
  if (palette)
    out.push(
      ``,
      `private extension Color {`,
      `    init(rgba: UInt32) {`,
      `        self.init(`,
      `            .sRGB,`,
      `            red: Double((rgba >> 24) & 0xff) / 255,`,
      `            green: Double((rgba >> 16) & 0xff) / 255,`,
      `            blue: Double((rgba >> 8) & 0xff) / 255,`,
      `            opacity: Double(rgba & 0xff) / 255`,
      `        )`,
      `    }`,
      `}`
    )
  return `${out.join(`\n`)}\n`
}

// ---------------------------------------------------------------------------
// Jetpack Compose
// ---------------------------------------------------------------------------

const ktColor = (color: string) => {
  const c = hex(color)
  return `Color(0x${`${c.alpha}${c.rgb}`.toUpperCase()})`
}
const ktFloat = (n: number) => `${num(n)}f`
const ktUnit = (n: number, unit: `dp` | `sp`) => (n < 0 ? `(${num(n)}).${unit}` : `${num(n)}.${unit}`)

/** Compose's companion classes: `<typeName without Theme>Palette`, …. */
const ktBase = (ctx: Ctx) => ctx.typeName.replace(/Theme$/, ``)

function ktPalette(ctx: Ctx, name: string, table: ExportModeTable): string[] {
  const t = ktBase(ctx)
  const args: string[] = ctx.colorNames.map((n) => `${ktId(n)} = ${ktColor(table.color[n])},`)
  if (ctx.shadowNames.length) {
    args.push(`shadows = ${t}Shadows(`)
    for (const n of ctx.shadowNames) {
      const layers = table.shadow[n] ?? []
      const items = layers.map(
        (l) => `${t}ShadowLayer(${ktColor(l.color)}, ${ktUnit(l.x, `dp`)}, ${ktUnit(l.y, `dp`)}, ${ktUnit(l.blur, `dp`)}, ${ktUnit(l.spread, `dp`)})`
      )
      args.push(`    ${ktId(n)} = ${items.length ? `listOf(${items.join(`, `)})` : `emptyList()`},`)
    }
    args.push(`),`)
  }
  return [`    val ${name} = ${t}Palette(`, ...args.map((a) => `        ${a}`), `    )`, ``]
}

function ktScheme(ctx: Ctx, fn: string, name: string, palette: string): string[] {
  const roles = Object.entries(fixture.names.material3 as Record<string, string>).filter(([color]) => ctx.colorNames.includes(color))
  if (roles.length === 0) return []
  return [`    val ${name}: ColorScheme = ${fn}(`, ...roles.map(([color, role]) => `        ${role} = ${palette}.${ktId(color)},`), `    )`, ``]
}

function composeSource(ctx: Ctx): string {
  const t = ktBase(ctx)
  const palette = ctx.colorNames.length > 0 || ctx.shadowNames.length > 0
  const groups = (fixture.groups as Group[]).filter((g) => (ctx.groups.get(g) ?? []).length > 0)
  const icons = ctx.input.document.icons
  const schemes = palette && Object.keys(fixture.names.material3).some((c) => ctx.colorNames.includes(c))
  const imports = new Set<string>()
  if (groups.includes(`ease`)) imports.add(`androidx.compose.animation.core.CubicBezierEasing`)
  if (schemes)
    [`androidx.compose.material3.ColorScheme`, `androidx.compose.material3.darkColorScheme`, `androidx.compose.material3.lightColorScheme`].forEach((i) =>
      imports.add(i)
    )
  if (palette) [`androidx.compose.runtime.Immutable`, `androidx.compose.ui.graphics.Color`].forEach((i) => imports.add(i))
  if (groups.includes(`type.weight`)) imports.add(`androidx.compose.ui.text.font.FontWeight`)
  if (ctx.shadowNames.length) imports.add(`androidx.compose.ui.unit.Dp`)
  const usesDp = ctx.shadowNames.length > 0 || !!icons || groups.some((g) => unitOf(g) === `px` && !g.startsWith(`type.`))
  if (usesDp) imports.add(`androidx.compose.ui.unit.dp`)
  if (groups.includes(`type.size`) || groups.includes(`type.lineHeight`)) imports.add(`androidx.compose.ui.unit.sp`)
  const out: string[] = [`// ${ctx.header}`, ``, `package designsystem`, ``, ...[...imports].sort(byCode).map((i) => `import ${i}`), ``]
  if (ctx.shadowNames.length) {
    out.push(`@Immutable`, `data class ${t}ShadowLayer(val color: Color, val x: Dp, val y: Dp, val blur: Dp, val spread: Dp)`, ``)
    out.push(`@Immutable`, `data class ${t}Shadows(`, ...ctx.shadowNames.map((n) => `    val ${ktId(n)}: List<${t}ShadowLayer>,`), `)`, ``)
  }
  if (palette) {
    out.push(`@Immutable`, `data class ${t}Palette(`, ...ctx.colorNames.map((n) => `    val ${ktId(n)}: Color,`))
    if (ctx.shadowNames.length) out.push(`    val shadows: ${t}Shadows,`)
    out.push(`)`, ``)
  }
  out.push(`object ${ctx.typeName} {`, `    const val THEME_ID = ${JSON.stringify(ctx.theme.id)}`, `    const val DENSITY = ${JSON.stringify(ctx.density)}`)
  if (icons)
    out.push(
      `    const val ICON_SET = ${JSON.stringify(icons.set)}`,
      `    const val ICON_STYLE = ${JSON.stringify(icons.style)}`,
      `    val IconStroke = ${ktUnit(icons.stroke, `dp`)}`
    )
  out.push(``)
  if (palette) {
    out.push(...ktPalette(ctx, `Light`, ctx.modes.light), ...ktPalette(ctx, `Dark`, ctx.modes.dark))
    if (hasContrast(ctx)) {
      out.push(
        ...ktPalette(ctx, `LightHighContrast`, ctx.contrast.light ?? ctx.modes.light),
        ...ktPalette(ctx, `DarkHighContrast`, ctx.contrast.dark ?? ctx.modes.dark),
        `    fun palette(dark: Boolean, highContrast: Boolean = false): ${t}Palette = when {`,
        `        dark && highContrast -> DarkHighContrast`,
        `        dark -> Dark`,
        `        highContrast -> LightHighContrast`,
        `        else -> Light`,
        `    }`,
        ``
      )
    } else {
      out.push(`    fun palette(dark: Boolean): ${t}Palette = if (dark) Dark else Light`, ``)
    }
    out.push(...ktScheme(ctx, `lightColorScheme`, `LightColorScheme`, `Light`), ...ktScheme(ctx, `darkColorScheme`, `DarkColorScheme`, `Dark`))
  }
  const names = fixture.names.native as Record<string, string>
  for (const group of groups) {
    const unit = unitOf(group)
    out.push(`    object ${names[group]} {`)
    for (const [name, value] of ctx.groups.get(group) ?? []) {
      const id = ktId(name)
      if (group === `type.weight`) out.push(`        val ${id} = FontWeight(${num(value as number)})`)
      else if (unit === `px`) out.push(`        val ${id} = ${ktUnit(value as number, group.startsWith(`type.`) ? `sp` : `dp`)}`)
      else if (unit === `ms`) out.push(`        const val ${id} = ${num(Math.round(value as number))}`)
      else if (unit === `family`) out.push(`        const val ${id} = ${JSON.stringify(value)}`)
      else if (unit === `cubicBezier`) out.push(`        val ${id} = CubicBezierEasing(${(value as number[]).map(ktFloat).join(`, `)})`)
      else out.push(`        const val ${id} = ${ktFloat(value as number)}`)
    }
    out.push(`    }`, ``)
  }
  while (out.at(-1) === ``) out.pop()
  out.push(`}`)
  return `${out.join(`\n`)}\n`
}

// ---------------------------------------------------------------------------
// W3C design tokens (DTCG 2025.10; Figma, Style Dictionary)
// ---------------------------------------------------------------------------

const DTCG_TYPES: Record<string, string> = { px: `dimension`, ms: `duration`, family: `fontFamily`, cubicBezier: `cubicBezier`, number: `number` }

function dtcgColor(color: string) {
  const c = hex(color)
  return { colorSpace: `srgb`, components: [c.r, c.g, c.b].map((v) => round4(v / 255)), alpha: round4(c.a / 255), hex: `#${c.rgb}` }
}

function dtcgShadow(layers: ExportShadowLayer[]) {
  const dim = (value: number) => ({ value, unit: `px` })
  const list = layers.length ? layers : [{ x: 0, y: 0, blur: 0, spread: 0, color: `#00000000` }]
  return list.map((l) => ({ color: dtcgColor(l.color), offsetX: dim(l.x), offsetY: dim(l.y), blur: dim(l.blur), spread: dim(l.spread) }))
}

function dtcgValue(ctx: Ctx, group: Group, value: TokenValue): unknown {
  const unit = unitOf(group)
  if (unit === `px`) return { value, unit: `px` }
  if (unit === `ms`) return { value, unit: `ms` }
  if (unit === `family`) return fontStack(ctx, value as string)
  return value
}

/** Pretty JSON with every token (`{$value}`) and the metadata's leaves on one line. */
function jsonLines(value: unknown, indent: string): string {
  if (!isObj(value) || `$value` in value) return JSON.stringify(value)
  const entries = Object.entries(value)
  if (entries.length === 0) return `{}`
  const inner = `${indent}  `
  return `{\n${entries.map(([k, v]) => `${inner}${JSON.stringify(k)}: ${jsonLines(v, inner)}`).join(`,\n`)}\n${indent}}`
}
const json = (value: unknown) => `${jsonLines(value, ``)}\n`

function dtcgBase(ctx: Ctx): string {
  const root: Record<string, unknown> = { $description: ctx.header }
  const names = fixture.names.tokens as Record<string, string>
  for (const group of fixture.groups as Group[]) {
    const entries = ctx.groups.get(group) ?? []
    if (entries.length === 0) continue
    const path = names[group].split(`.`)
    let at = root
    for (const key of path) at = (at[key] ??= {}) as Record<string, unknown>
    at.$type = group === `type.weight` ? `fontWeight` : DTCG_TYPES[unitOf(group)]
    for (const [name, value] of entries) at[name] = { $value: dtcgValue(ctx, group, value) }
  }
  const doc = ctx.input.document
  root.$extensions = {
    "at.exponential.design-system": {
      id: ctx.input.system.id,
      name: ctx.input.system.name,
      version: ctx.input.system.version,
      themeId: ctx.theme.id,
      extends: ctx.theme.extends ?? null,
      density: ctx.density,
      icons: doc.icons ? { set: doc.icons.set, style: doc.icons.style, stroke: doc.icons.stroke } : null,
      guidance: doc.guidance ?? ``,
      // a stored document's keys come back in jsonb order: write them in the spec's
      extensions: (doc.extensions ?? []).map((ext) =>
        Object.fromEntries(
          ([`name`, `version`, `requires`, `hash`, `platforms`, `components`, `source`] as const)
            .filter((key) => ext[key] !== undefined)
            .map((key) => [key, ext[key]])
        )
      ),
    },
  }
  return json(root)
}

function dtcgMode(ctx: Ctx, mode: string, table: ExportModeTable): string {
  const names = fixture.names.tokens as Record<string, string>
  const root: Record<string, unknown> = { $description: `${ctx.header} Mode: ${mode}.` }
  if (ctx.colorNames.length)
    root[names.color] = { $type: `color`, ...Object.fromEntries(ctx.colorNames.map((n) => [n, { $value: dtcgColor(table.color[n]) }])) }
  if (ctx.shadowNames.length)
    root[names.shadow] = { $type: `shadow`, ...Object.fromEntries(ctx.shadowNames.map((n) => [n, { $value: dtcgShadow(table.shadow[n] ?? []) }])) }
  return json(root)
}

// ---------------------------------------------------------------------------
// DESIGN.md (every target)
// ---------------------------------------------------------------------------

function designMd(ctx: Ctx, losses: ExportLoss[]): string {
  const doc = ctx.input.document
  const label = fixture.targets.find((t) => t.id === ctx.target)?.label ?? ctx.target
  const lines = [
    `# ${oneLine(ctx.input.system.name) || `Design system`}`,
    ``,
    `Design system ${versionLabel(ctx.input.system.version)} (theme ${ctx.theme.id}${ctx.theme.extends ? `, extends ${ctx.theme.extends}` : ``}), exported for ${label} by Exponential. Re-export to update; edits to these files are not imported back.`,
    ``,
    `- Density: ${ctx.density}`,
  ]
  if (doc.icons) lines.push(`- Icons: ${doc.icons.set} ${doc.icons.style}, stroke ${num(doc.icons.stroke)}`)
  const guidance = (doc.guidance ?? ``).trim()
  if (guidance) lines.push(``, `## Guidance`, ``, guidance)
  const extensions = doc.extensions ?? []
  if (extensions.length) {
    lines.push(``, `## Catalogue extensions`, ``)
    for (const ext of extensions) {
      const detail = [
        ext.components?.length ? ext.components.join(`, `) : null,
        `requires ${ext.requires}`,
        ext.platforms ? ext.platforms.join(`, `) : `every platform`,
        ext.source ? `from ${ext.source}` : null,
      ].filter(Boolean)
      lines.push(`- ${ext.name} ${ext.version} (${detail.join(`; `)})`)
    }
  }
  if (losses.length) {
    lines.push(``, `## Not exported as-is`, ``)
    for (const l of losses) lines.push(`- ${l.code} (${l.kind}): ${l.message}`)
  }
  return `${lines.join(`\n`)}\n`
}

// ---------------------------------------------------------------------------
// The entry point
// ---------------------------------------------------------------------------

function mediaType(path: string): string {
  const ext = path.slice(path.lastIndexOf(`.`))
  return (fixture.mediaTypes as Record<string, string>)[ext] ?? `text/plain`
}

/** `cases`: one version of a design system as a target's files + losses. */
export function exportDesignSystem(input: ExportInput, target: ExportTarget): ExportResult {
  if (!EXPORT_TARGETS.includes(target)) throw new Error(`Unknown export target: ${target}`)
  const ctx = context(input, target)
  const losses = lossesFor(ctx)
  const contents: Record<string, string | null> = {}
  if (target === `css`) contents[`tokens.css`] = tokensCss(ctx)
  if (target === `tailwind`) {
    contents[`theme.css`] = tailwindThemeCss(ctx)
    contents[`tokens.css`] = tokensCss(ctx)
    contents[`tailwind.config.js`] = tailwindConfig(ctx)
  }
  if (target === `swiftui`) contents[`${ctx.typeName}.swift`] = swiftSource(ctx)
  if (target === `compose`) contents[`${ctx.typeName}.kt`] = composeSource(ctx)
  if (target === `tokens`) {
    contents[`base.tokens.json`] = dtcgBase(ctx)
    contents[`light.tokens.json`] = dtcgMode(ctx, `light`, ctx.modes.light)
    contents[`dark.tokens.json`] = dtcgMode(ctx, `dark`, ctx.modes.dark)
    contents[`light-high-contrast.tokens.json`] = ctx.contrast.light ? dtcgMode(ctx, `light-high-contrast`, ctx.contrast.light) : null
    contents[`dark-high-contrast.tokens.json`] = ctx.contrast.dark ? dtcgMode(ctx, `dark-high-contrast`, ctx.contrast.dark) : null
  }
  contents[`DESIGN.md`] = designMd(ctx, losses)
  const order = fixture.targets.find((t) => t.id === target)!.files.map((f) => fill(f, { typeName: ctx.typeName }))
  const files = order
    .filter((path) => typeof contents[path] === `string`)
    .map((path) => ({ path, mediaType: mediaType(path), content: contents[path] as string }))
  return { target, files, losses }
}
