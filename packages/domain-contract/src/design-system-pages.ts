// #EXP-2329 (phase 2 of #EXP-2323): THE DESIGN SYSTEM SCREENS ×4, the pure
// reference (fixtures/design-system-pages.json is the spec). Web replays it
// here; desktop (Rust), iOS (ExpCore) and Android mirror these functions and
// replay the same cases. The imports below the screens are server-only
// (`design-system-imports.ts`).

import fixture from "../fixtures-runtime/design-system-pages.json" with { type: "json" }
import model from "../fixtures-runtime/design-systems.json" with { type: "json" }
import type { DesignSystemDocument, DesignSystemExtension } from "./design-systems"

export const DESIGN_SYSTEM_PAGES = fixture
export const DESIGN_SYSTEM_PAGES_COPY = fixture.copy
export const DESIGN_SYSTEM_PAGES_TEST_IDS = fixture.testIds
export const DESIGN_SYSTEM_SPECIMEN = fixture.specimen
export const DESIGN_SYSTEM_TOKEN_GROUPS = fixture.tokenGroups as readonly TokenGroup[]
export const DESIGN_SYSTEM_MODES = fixture.modes as readonly DesignSystemMode[]
export const DESIGN_SYSTEM_DEFAULT_MODE = fixture.defaultMode as DesignSystemMode
export const DESIGN_SYSTEM_EDITOR_TABS = fixture.tabs
export const DESIGN_SYSTEM_EDITOR_PANES = fixture.panes

export type DesignSystemMode = `light` | `dark`
export type DesignSystemEditorTab = `chat` | `preview` | `tokens` | `details`

export interface TokenField {
  path: string
  label: string
  kind: `select` | `color` | `number`
  options?: string
  min?: number
  max?: number
  step?: number
  unit?: string
  resettable?: boolean
}
export interface TokenGroup {
  id: string
  modeSwitch?: boolean
  fields: TokenField[]
}

const fill = (template: string, values: Record<string, string | number>) =>
  template.replace(/\{(\w+)\}/g, (whole, key: string) => (key in values ? String(values[key]) : whole))

// ── The list ──────────────────────────────────────────────────────────────

export interface DesignSystemListInput {
  id: string
  name: string
  description: string
  publishedVersion: number
  hasDraft: boolean
}
export interface DesignSystemListRow {
  id: string
  title: string
  caption: string | null
  pill: string | null
  meta: string
}

/** The meta label: `Draft` (never published), `v{n}`, `v{n} · Draft`. */
export function versionLabel(publishedVersion: number, hasDraft: boolean): string {
  if (publishedVersion <= 0) return fixture.copy.draft
  return fill(hasDraft ? fixture.copy.versionWithDraft : fixture.copy.version, { n: publishedVersion })
}

// ── The routes ────────────────────────────────────────────────────────────

const route = (template: string, team: string, id = ``) => fill(template, { team: encodeURIComponent(team), id: encodeURIComponent(id) })
/** THE LIST's path. */
export const designSystemsPath = (team: string) => route(fixture.routes.list, team)
/** THE SPECIMEN PAGE's path. */
export const designSystemPath = (team: string, id: string) => route(fixture.routes.page, team, id)
/** THE EDITOR's path. */
export const designSystemEditorPath = (team: string, id: string) => route(fixture.routes.editor, team, id)

const byName = (a: { name: string; id: string }, b: { name: string; id: string }) => {
  const x = a.name.toLowerCase()
  const y = b.name.toLowerCase()
  if (x !== y) return x < y ? -1 : 1
  return a.id < b.id ? -1 : a.id > b.id ? 1 : 0
}

/** THE LIST's rows (`listCases`). */
export function listRows(systems: readonly DesignSystemListInput[], teamDefaultId: string | null): DesignSystemListRow[] {
  return [...systems].sort(byName).map((system) => ({
    id: system.id,
    title: system.name,
    caption: system.description.trim() ? system.description : null,
    pill: system.id === teamDefaultId ? fixture.copy.defaultPill : null,
    meta: versionLabel(system.publishedVersion, system.hasDraft),
  }))
}

// ── The specimen page ─────────────────────────────────────────────────────

export type DesignSystemVersionPick = number | `draft`

/** The version Select (`versionCases`): Draft first, then newest first. */
export function versionOptions(publishedVersion: number, hasDraft: boolean): { value: DesignSystemVersionPick; label: string }[] {
  const out: { value: DesignSystemVersionPick; label: string }[] = []
  if (hasDraft) out.push({ value: `draft`, label: fixture.copy.draft })
  for (let n = publishedVersion; n >= 1; n--) out.push({ value: n, label: fill(fixture.copy.version, { n }) })
  return out
}

export type DesignSystemMenuItem = `publish` | `setDefault` | `clearDefault` | `separator` | `delete`

/** The `…` menu (`menuCases`); the editor's has no publish (its header has). */
export function detailMenu(state: { hasDraft: boolean; isDefault: boolean; editor: boolean }): DesignSystemMenuItem[] {
  const out: DesignSystemMenuItem[] = []
  if (state.hasDraft && !state.editor) out.push(`publish`)
  out.push(state.isDefault ? `clearDefault` : `setDefault`)
  out.push(`separator`, `delete`)
  return out
}

/** A source's warning count (`warningCountCases`); none at 0. */
export function warningCount(n: number): string | null {
  if (n <= 0) return null
  return n === 1 ? fixture.copy.warnings.one : fill(fixture.copy.warnings.other, { n })
}

/** An extension's one warning line (`extensionCases`), or null. */
export function extensionWarning(extension: Pick<DesignSystemExtension, `requires` | `platforms`>): string | null {
  const major = Number(/^\^(\d+)/.exec(extension.requires)?.[1] ?? NaN)
  if (major !== model.catalogMajor) {
    return fill(fixture.copy.extensionIncompatible, { requires: extension.requires, major: model.catalogMajor })
  }
  if (extension.platforms) {
    const missing = model.platforms.filter((platform) => !extension.platforms!.includes(platform))
    if (missing.length > 0) return fill(fixture.copy.extensionPlatforms, { platforms: missing.join(`, `) })
  }
  return null
}

// ── The editor ────────────────────────────────────────────────────────────

/** The tab an editor opens (`tabCases`): a requested tab of this width, else the default. */
export function editorTab(phone: boolean, requested: string | null | undefined): DesignSystemEditorTab {
  const tabs = (phone ? fixture.tabs.phone : fixture.tabs.wide) as DesignSystemEditorTab[]
  if (requested && (tabs as string[]).includes(requested)) return requested as DesignSystemEditorTab
  return (phone ? fixture.tabs.phoneDefault : fixture.tabs.default) as DesignSystemEditorTab
}

/** The editor chat's title and brief section. */
export function editorTitle(name: string): string {
  return fill(fixture.editorTitle, { name: name || fixture.copy.untitled })
}
export function editorBrief(system: { id: string; name: string }): string {
  return fill(fixture.brief, { id: system.id, name: system.name || fixture.copy.untitled })
}

// ── The themed render ─────────────────────────────────────────────────────

/** The eUI theme file a renderer paints a version with (`stampCases`). */
export function stampTheme(
  document: Pick<DesignSystemDocument, `theme`>,
  systemId: string,
  name: string,
  version: DesignSystemVersionPick
): Record<string, unknown> {
  const stamped: Record<string, unknown> = {
    $schema: fixture.themeSchema,
    id: `ds-${systemId.slice(0, 8).toLowerCase()}-${version === `draft` ? `draft` : `v${version}`}`,
    name: name || fixture.copy.untitled,
    ...document.theme,
  }
  // FONTS: every named family gets an entry (eUI refuses one without).
  const tokens = document.theme.tokens as { type?: { family?: Record<string, unknown> } } | undefined
  const families = tokens?.type?.family ?? {}
  const declared = (document.theme.fonts ?? {}) as Record<string, unknown>
  const fonts: Record<string, unknown> = { ...declared }
  for (const [slot, family] of Object.entries(families)) {
    if (typeof family !== `string` || family in fonts) continue
    const known = (fixture.fontSpecs as Record<string, unknown>)[family]
    fonts[family] = known ?? { fallback: slot === `mono` ? fixture.fontFallbacks.mono : fixture.fontFallbacks.sans, source: `system` }
  }
  if (Object.keys(fonts).length > 0) stamped.fonts = fonts
  return stamped
}

// ── The token editor ──────────────────────────────────────────────────────

/** A typed colour (`hexCases`): `#rgb` / `#rrggbb`, any case, trimmed →
 *  lowercase `#rrggbb`; anything else → null (not applied). */
export function normalizeHex(input: string): string | null {
  const m = /^#([0-9a-f]{3}|[0-9a-f]{6})$/i.exec(input.trim())
  if (!m) return null
  const hex = m[1]!.toLowerCase()
  return `#${hex.length === 3 ? [...hex].map((c) => c + c).join(``) : hex}`
}

const isObj = (value: unknown): value is Record<string, unknown> =>
  typeof value === `object` && value !== null && !Array.isArray(value)

const segments = (path: string, mode: DesignSystemMode) => path.replace(`{mode}`, mode).split(`.`)

/** A field's options (`$builtinThemes`, … → the fixture list). */
export function fieldOptions(field: TokenField): string[] {
  switch (field.options) {
    case `$builtinThemes`:
      return [...model.builtinThemes]
    case `$densities`:
      return [...model.densities]
    case `$iconStyles`:
      return [...model.iconStyles]
    case `$fontFamilies`:
      return [...fixture.fontFamilies]
    case `$monoFamilies`:
      return [...fixture.monoFamilies]
    default:
      return []
  }
}

/** The document's value at a field path (`{mode}` substituted), or null. */
export function fieldValue(document: unknown, path: string, mode: DesignSystemMode): unknown {
  let at: unknown = document
  for (const key of segments(path, mode)) {
    if (!isObj(at) || !(key in at)) return null
    at = at[key]
  }
  return at ?? null
}

/** The token field of a path (for its clamp), if any. */
export function tokenField(path: string): TokenField | null {
  for (const group of DESIGN_SYSTEM_TOKEN_GROUPS) {
    const hit = group.fields.find((field) => field.path === path)
    if (hit) return hit
  }
  return null
}

/** An edit (`fieldCases`): a copy with the value set (numbers clamped to
 *  the field), or deleted when null, pruning the objects left empty. */
export function setField<T>(document: T, path: string, mode: DesignSystemMode, value: unknown): T {
  const field = tokenField(path)
  let next = value
  if (typeof value === `number` && field) {
    let clamped = value
    if (field.min !== undefined) clamped = Math.max(field.min, clamped)
    if (field.max !== undefined) clamped = Math.min(field.max, clamped)
    next = clamped
  }
  const copy = structuredClone(document) as unknown as Record<string, unknown>
  const keys = segments(path, mode)
  const walk = (obj: Record<string, unknown>, i: number): void => {
    const key = keys[i]!
    if (i === keys.length - 1) {
      if (next === null || next === undefined) delete obj[key]
      else obj[key] = next
      return
    }
    if (!isObj(obj[key])) {
      if (next === null || next === undefined) return
      obj[key] = {}
    }
    const child = obj[key] as Record<string, unknown>
    walk(child, i + 1)
    if (Object.keys(child).length === 0) delete obj[key]
  }
  walk(copy, 0)
  return copy as unknown as T
}
