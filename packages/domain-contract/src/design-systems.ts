// #EXP-2328 (phase 1 of #EXP-2323): team design systems, the pure reference
// (fixtures/design-systems.json is the spec). The server validates, versions
// and resolves with these functions; phase 2's editors (×4) replay the same
// fixture. Token-level theme checks beyond the structure here are eUI's
// `validateTheme` (packages/exponential-ui), run by the server.

import fixture from "../fixtures-runtime/design-systems.json" with { type: "json" }

export const DESIGN_SYSTEMS = fixture
export const DESIGN_SYSTEM_LIMITS = fixture.limits
export const DESIGN_SYSTEM_ERRORS = fixture.errors

export type DesignSystemErrorCode = keyof typeof fixture.errors
export type DesignSystemSourceKind = (typeof fixture.sourceKinds)[number]
export type DesignSystemPlatform = `web` | `desktop` | `ios` | `android`

export interface DesignSystemIssue {
  code: DesignSystemErrorCode
  path: string
}

export interface DesignSystemSource {
  kind: string
  ref: string
  linked: boolean
  upstreamHash?: string
  importedAt?: string
  label?: string
  warnings: { path: string; message: string }[]
}

export interface DesignSystemExtension {
  name: string
  version: string
  requires: string
  hash?: string
  platforms?: string[]
  components?: string[]
  source?: string
}

/** The serialized design system (one published version, or the draft). */
export interface DesignSystemDocument {
  format: number
  theme: Record<string, unknown> & { extends: string }
  density?: string
  icons?: { set: string; style: string; stroke: number }
  guidance?: string
  extensions?: DesignSystemExtension[]
  sources?: DesignSystemSource[]
}

/** A fresh copy of the document a new design system starts from. */
export function emptyDesignSystemDocument(): DesignSystemDocument {
  return structuredClone(fixture.emptyDocument) as DesignSystemDocument
}

const DOC_KEYS = [`format`, `theme`, `density`, `icons`, `guidance`, `extensions`, `sources`]
const isObj = (value: unknown): value is Record<string, unknown> =>
  typeof value === `object` && value !== null && !Array.isArray(value)
const utf8Bytes = (value: string) => new TextEncoder().encode(value).length
const re = (pattern: string) => new RegExp(pattern)
const COLOR = re(fixture.limits.colorPattern)
const EXT_NAME = re(fixture.limits.extensionNamePattern)
const VERSION = re(fixture.limits.versionPattern)
const REQUIRES = re(fixture.limits.requiresPattern)
const HASH = re(fixture.limits.hashPattern)

/** The byte size a document is capped by: its JSON, UTF-8. */
export function documentBytes(document: unknown): number {
  return utf8Bytes(JSON.stringify(document) ?? ``)
}

function checkModeTable(value: unknown, path: string, out: DesignSystemIssue[]) {
  if (!isObj(value)) return
  for (const [mode, table] of Object.entries(value)) {
    if (!fixture.modes.includes(mode)) {
      out.push({ code: `modeUnknown`, path: `${path}.${mode}` })
      continue
    }
    const color = isObj(table) ? table.color : undefined
    if (!isObj(color)) continue
    for (const [name, hex] of Object.entries(color)) {
      if (typeof hex !== `string` || !COLOR.test(hex)) out.push({ code: `colorInvalid`, path: `${path}.${mode}.color.${name}` })
    }
  }
}

function checkTheme(theme: unknown, out: DesignSystemIssue[]) {
  if (!isObj(theme)) {
    out.push({ code: `themeRequired`, path: `theme` })
    return
  }
  for (const key of Object.keys(theme)) {
    if (!fixture.themeKeys.includes(key)) out.push({ code: `themeKey`, path: `theme.${key}` })
  }
  if (typeof theme.extends !== `string` || !fixture.builtinThemes.includes(theme.extends))
    out.push({ code: `extendsUnknown`, path: `theme.extends` })
  checkModeTable(theme.modes, `theme.modes`, out)
  checkModeTable(theme.contrast, `theme.contrast`, out)
}

function checkExtensions(value: unknown, out: DesignSystemIssue[]) {
  if (value === undefined) return
  if (!Array.isArray(value)) {
    out.push({ code: `extensionInvalid`, path: `extensions` })
    return
  }
  if (value.length > fixture.limits.extensionsMax) {
    out.push({ code: `extensionsTooMany`, path: `extensions` })
    return
  }
  const seen = new Set<string>()
  value.forEach((ext, i) => {
    const at = `extensions[${i}]`
    if (!isObj(ext)) {
      out.push({ code: `extensionInvalid`, path: at })
      return
    }
    if (typeof ext.name !== `string` || !EXT_NAME.test(ext.name)) out.push({ code: `extensionInvalid`, path: `${at}.name` })
    if (typeof ext.version !== `string` || !VERSION.test(ext.version)) out.push({ code: `extensionInvalid`, path: `${at}.version` })
    if (typeof ext.requires !== `string` || !REQUIRES.test(ext.requires)) out.push({ code: `extensionInvalid`, path: `${at}.requires` })
    if (
      ext.platforms !== undefined &&
      (!Array.isArray(ext.platforms) || ext.platforms.some((p) => typeof p !== `string` || !fixture.platforms.includes(p)))
    )
      out.push({ code: `extensionInvalid`, path: `${at}.platforms` })
    if (ext.hash !== undefined && (typeof ext.hash !== `string` || !HASH.test(ext.hash)))
      out.push({ code: `extensionInvalid`, path: `${at}.hash` })
    if (
      ext.components !== undefined &&
      (!Array.isArray(ext.components) || ext.components.some((c) => typeof c !== `string` || c.length === 0 || c.length > 64))
    )
      out.push({ code: `extensionInvalid`, path: `${at}.components` })
    if (ext.source !== undefined && (typeof ext.source !== `string` || ext.source.length > fixture.limits.refMax))
      out.push({ code: `extensionInvalid`, path: `${at}.source` })
    if (typeof ext.name === `string`) {
      if (seen.has(ext.name)) out.push({ code: `extensionDuplicate`, path: `${at}.name` })
      seen.add(ext.name)
    }
  })
}

function checkSources(value: unknown, out: DesignSystemIssue[]) {
  if (value === undefined) return
  if (!Array.isArray(value)) {
    out.push({ code: `sourceInvalid`, path: `sources` })
    return
  }
  if (value.length > fixture.limits.sourcesMax) {
    out.push({ code: `sourcesTooMany`, path: `sources` })
    return
  }
  value.forEach((source, i) => {
    const at = `sources[${i}]`
    if (!isObj(source)) {
      out.push({ code: `sourceInvalid`, path: at })
      return
    }
    if (typeof source.kind !== `string` || !fixture.sourceKinds.includes(source.kind)) out.push({ code: `sourceInvalid`, path: `${at}.kind` })
    if (typeof source.ref !== `string` || source.ref.trim().length === 0 || source.ref.length > fixture.limits.refMax)
      out.push({ code: `sourceInvalid`, path: `${at}.ref` })
    if (typeof source.linked !== `boolean`) out.push({ code: `sourceInvalid`, path: `${at}.linked` })
    for (const key of [`upstreamHash`, `importedAt`, `label`] as const) {
      const v = source[key]
      if (v !== undefined && (typeof v !== `string` || v.length > fixture.limits.refMax)) out.push({ code: `sourceInvalid`, path: `${at}.${key}` })
    }
    const warnings = source.warnings ?? []
    if (!Array.isArray(warnings)) {
      out.push({ code: `sourceInvalid`, path: `${at}.warnings` })
      return
    }
    if (warnings.length > fixture.limits.warningsMax) {
      out.push({ code: `warningsTooMany`, path: `${at}.warnings` })
      return
    }
    warnings.forEach((warning, w) => {
      if (!isObj(warning) || typeof warning.path !== `string` || typeof warning.message !== `string`)
        out.push({ code: `sourceInvalid`, path: `${at}.warnings[${w}]` })
    })
  })
}

/** `validationCases`: the document's errors in document order ([] = valid). */
export function validateDesignSystemDocument(document: unknown): DesignSystemIssue[] {
  if (!isObj(document)) return [{ code: `themeRequired`, path: `theme` }]
  if (documentBytes(document) > fixture.limits.documentMaxBytes) return [{ code: `documentTooLarge`, path: `` }]
  const out: DesignSystemIssue[] = []
  for (const key of Object.keys(document)) if (!DOC_KEYS.includes(key)) out.push({ code: `unknownKey`, path: key })
  if (document.format !== fixture.format) out.push({ code: `format`, path: `format` })
  checkTheme(document.theme, out)
  if (document.density !== undefined && (typeof document.density !== `string` || !fixture.densities.includes(document.density)))
    out.push({ code: `densityInvalid`, path: `density` })
  if (document.icons !== undefined) {
    const icons = isObj(document.icons) ? document.icons : {}
    if (typeof icons.set !== `string` || !fixture.iconSets.includes(icons.set)) out.push({ code: `iconsInvalid`, path: `icons.set` })
    if (typeof icons.style !== `string` || !fixture.iconStyles.includes(icons.style)) out.push({ code: `iconsInvalid`, path: `icons.style` })
    if (
      typeof icons.stroke !== `number` ||
      !(icons.stroke >= fixture.limits.iconStrokeMin && icons.stroke <= fixture.limits.iconStrokeMax)
    )
      out.push({ code: `iconsInvalid`, path: `icons.stroke` })
  }
  if (document.guidance !== undefined) {
    if (typeof document.guidance !== `string` || utf8Bytes(document.guidance) > fixture.limits.guidanceMaxBytes)
      out.push({ code: `guidanceTooLong`, path: `guidance` })
  }
  checkExtensions(document.extensions, out)
  checkSources(document.sources, out)
  return out
}

/** `linkedCases`: a linked source leaves a document only through `unlink`
 *  (its `ref`); dropping it or turning `linked` off otherwise is refused. */
export function linkedSourceIssues(
  before: readonly DesignSystemSource[] | undefined,
  after: readonly DesignSystemSource[] | undefined,
  unlink: readonly string[] = []
): DesignSystemIssue[] {
  const kept = new Set((after ?? []).filter((s) => s.linked === true).map((s) => `${s.kind}\u0000${s.ref}`))
  const out: DesignSystemIssue[] = []
  ;(before ?? []).forEach((source, i) => {
    if (source.linked !== true || unlink.includes(source.ref)) return
    if (!kept.has(`${source.kind}\u0000${source.ref}`)) out.push({ code: `linkedSourceDropped`, path: `sources[${i}]` })
  })
  return out
}

/** RFC 7386 JSON merge patch: objects merge, null deletes, the rest replaces. */
export function mergePatch(target: unknown, patch: unknown): unknown {
  if (!isObj(patch)) return structuredClone(patch)
  const out: Record<string, unknown> = isObj(target) ? { ...target } : {}
  for (const [key, value] of Object.entries(patch)) {
    if (value === null) delete out[key]
    else out[key] = mergePatch(out[key], value)
  }
  return out
}

// ---------------------------------------------------------------------------
// Lifecycle: one editable draft, immutable published versions
// ---------------------------------------------------------------------------

export interface DesignSystemState {
  name: string
  description: string
  revision: number
  publishedVersion: number
  draft: unknown | null
  versions: { number: number; document: unknown }[]
}

export type DesignSystemOp =
  | { op: `update`; expectedRevision: number; document?: unknown; patch?: unknown; name?: string; description?: string; unlink?: string[] }
  | { op: `publish`; expectedRevision: number }

export type DesignSystemOpResult =
  | { ok: true; state: DesignSystemState; published?: number }
  | { ok: false; error: DesignSystemErrorCode; currentRevision?: number; issues?: DesignSystemIssue[] }

/** A new system: the given document (or the empty one) as its draft. */
export function createDesignSystemState(name: string, document: unknown | null, description = ``): DesignSystemState {
  return {
    name,
    description,
    revision: 1,
    publishedVersion: 0,
    draft: document ?? emptyDesignSystemDocument(),
    versions: [],
  }
}

/** The document an edit starts from: the draft, else the newest version. */
export function editBase(state: Pick<DesignSystemState, `draft` | `versions`>): unknown | null {
  if (state.draft !== null) return state.draft
  return state.versions.at(-1)?.document ?? null
}

/** `lifecycleCases`: one op over the state; refusals write nothing. The
 *  document checks are passed in (the server: `validateDesignSystemDocument`
 *  plus eUI's theme check; the fixture's toy documents use a stub). */
export function applyDesignSystemOp(
  state: DesignSystemState,
  op: DesignSystemOp,
  validate: (document: unknown) => DesignSystemIssue[] = validateDesignSystemDocument
): DesignSystemOpResult {
  if (op.expectedRevision !== state.revision) return { ok: false, error: `revisionConflict`, currentRevision: state.revision }
  if (op.op === `publish`) {
    if (state.draft === null) return { ok: false, error: `nothingToPublish` }
    const issues = validate(state.draft)
    if (issues.length > 0) return { ok: false, error: `invalidDocument`, issues }
    const number = state.publishedVersion + 1
    return {
      ok: true,
      published: number,
      state: {
        ...state,
        revision: state.revision + 1,
        publishedVersion: number,
        draft: null,
        versions: [...state.versions, { number, document: state.draft }],
      },
    }
  }
  let draft = state.draft
  if (op.document !== undefined) draft = structuredClone(op.document)
  else if (op.patch !== undefined) draft = mergePatch(editBase(state) ?? emptyDesignSystemDocument(), op.patch)
  if (draft !== state.draft) {
    const before = (editBase(state) as DesignSystemDocument | null)?.sources
    const linked = linkedSourceIssues(before, (draft as DesignSystemDocument | null)?.sources, op.unlink)
    if (linked.length > 0) return { ok: false, error: `linkedSourceDropped`, issues: linked }
  }
  return {
    ok: true,
    state: {
      ...state,
      name: op.name ?? state.name,
      description: op.description ?? state.description,
      revision: state.revision + 1,
      draft,
    },
  }
}

// ---------------------------------------------------------------------------
// Defaults: repository override → team default → none
// ---------------------------------------------------------------------------

export type RepositoryOverride =
  | { state: `inherit` }
  | { state: `none` }
  | { state: `pinned`; designSystemId: string; version: number }

export type ResolvedDesignSystem =
  | { source: `repository` | `team`; designSystemId: string; version: number }
  | { source: `none`; reason: `repository` | `unpublished` | `unset` | `missing` }

/** `resolutionCases`: `systems` = the team's systems → their published version. */
export function resolveDesignSystem(input: {
  repository: RepositoryOverride | null
  teamDefault: string | null
  systems: Readonly<Record<string, number>>
}): ResolvedDesignSystem {
  const { repository, teamDefault, systems } = input
  if (repository?.state === `none`) return { source: `none`, reason: `repository` }
  if (repository?.state === `pinned`) {
    const published = systems[repository.designSystemId]
    if (published === undefined || repository.version < 1 || repository.version > published)
      return { source: `none`, reason: `missing` }
    return { source: `repository`, designSystemId: repository.designSystemId, version: repository.version }
  }
  if (!teamDefault) return { source: `none`, reason: `unset` }
  const published = systems[teamDefault]
  if (published === undefined) return { source: `none`, reason: `missing` }
  if (published < 1) return { source: `none`, reason: `unpublished` }
  return { source: `team`, designSystemId: teamDefault, version: published }
}

// ---------------------------------------------------------------------------
// #EXP-2772: the composer's Design pick of a new session (`composerPick`)
// ---------------------------------------------------------------------------

export const DESIGN_PICK_NONE = fixture.composerPick.noneValue
export const DESIGN_PICK_COPY = fixture.composerPick.copy

export interface ComposerPickInput {
  systems: readonly { id: string; name: string; publishedVersion: number }[]
  teamDefault: string | null
  repository: RepositoryOverride | null
  /** The person's pick (a system id or `none`); null = untouched. */
  picked: string | null
}

export interface ComposerPick {
  visible: boolean
  options: { value: string; label: string }[]
  default: string
  value: string
  label: string
  /** The start's `designSystemPick`; null = left out. */
  send: string | null
}

/** `pickCases`: the + menu's Design row (options, value, what a start sends). */
export function composerPick(input: ComposerPickInput): ComposerPick {
  const published = input.systems
    .filter((system) => system.publishedVersion >= 1)
    .sort((a, b) => {
      const byName = byKey(a.name.toLowerCase(), b.name.toLowerCase())
      return byName !== 0 ? byName : byKey(a.id, b.id)
    })
  const options = [
    ...published.map((system) => ({ value: system.id, label: system.name })),
    { value: DESIGN_PICK_NONE, label: DESIGN_PICK_COPY.none },
  ]
  const resolved = resolveDesignSystem({
    repository: input.repository,
    teamDefault: input.teamDefault,
    systems: Object.fromEntries(input.systems.map((system) => [system.id, system.publishedVersion])),
  })
  const fallback = resolved.source === `none` ? DESIGN_PICK_NONE : resolved.designSystemId
  const defaultValue = options.some((option) => option.value === fallback) ? fallback : DESIGN_PICK_NONE
  const value = input.picked !== null && options.some((option) => option.value === input.picked) ? input.picked : defaultValue
  return {
    visible: published.length > 0,
    options,
    default: defaultValue,
    value,
    label: options.find((option) => option.value === value)!.label,
    send: value === defaultValue ? null : value,
  }
}

export type DefaultTarget =
  | { scope: `team`; designSystemId: string | null }
  | { scope: `repository`; state: `inherit` | `none` }
  | { scope: `repository`; state: `pinned`; designSystemId: string; version: number | null }

/** `defaultCases`: the refusal of a set_default, or null. */
export function checkDefault(target: DefaultTarget, systems: Readonly<Record<string, number>>): DesignSystemErrorCode | null {
  if (target.scope === `team`) {
    if (target.designSystemId === null) return null
    return target.designSystemId in systems ? null : `systemNotInTeam`
  }
  if (target.state !== `pinned`) return null
  const published = systems[target.designSystemId]
  if (published === undefined) return `systemNotInTeam`
  if (target.version === null || target.version < 1 || target.version > published) return `versionUnknown`
  return null
}

// ---------------------------------------------------------------------------
// Agent pickup: the compact, version-pinned prompt block
// ---------------------------------------------------------------------------

export interface PinnedDesignSystem {
  id: string
  name: string
  version: number
  source: `repository` | `team` | `picked`
  document: DesignSystemDocument
}

const fill = (template: string, values: Record<string, string | number>) =>
  template.replace(/\{(\w+)\}/g, (match, key: string) => (key in values ? String(values[key]) : match))
const byKey = (a: string, b: string) => (a < b ? -1 : a > b ? 1 : 0)

function colorTable(theme: Record<string, unknown>, mode: string): Record<string, unknown> {
  const modes = isObj(theme.modes) ? theme.modes : {}
  const table = isObj(modes[mode]) ? (modes[mode] as Record<string, unknown>) : {}
  return isObj(table.color) ? table.color : {}
}

/** `promptCases`: the `## Design system` section the brief appends to the
 *  team prompt layer, or null (no design system). */
export function designSystemPromptBlock(resolved: PinnedDesignSystem | null): string | null {
  if (!resolved) return null
  const t = fixture.promptBlock
  const doc = resolved.document
  const theme: Record<string, unknown> = isObj(doc.theme) ? doc.theme : { extends: fixture.defaultTheme }
  const icons = doc.icons ?? fixture.emptyDocument.icons
  const lines = [
    t.heading,
    fill(t.lead, { name: resolved.name, version: resolved.version, id: resolved.id, source: t.sourceLabels[resolved.source] }),
    fill(t.tokens, {
      extends: String(theme.extends),
      density: doc.density ?? fixture.emptyDocument.density,
      iconSet: icons.set,
      iconStyle: icons.style,
      iconStroke: icons.stroke,
    }),
  ]
  const light = colorTable(theme, `light`)
  const dark = colorTable(theme, `dark`)
  const colors = [...new Set([...Object.keys(light), ...Object.keys(dark)])].sort(byKey).slice(0, fixture.limits.promptColorsMax)
  if (colors.length > 0)
    lines.push(fill(t.colors, { list: colors.map((name) => `${name} ${light[name] ?? `-`}/${dark[name] ?? `-`}`).join(`, `) }))
  const tokens = isObj(theme.tokens) ? theme.tokens : {}
  const type = isObj(tokens.type) ? tokens.type : {}
  const family = isObj(type.family) ? type.family : {}
  const fonts = Object.keys(family).sort(byKey)
  if (fonts.length > 0) lines.push(fill(t.fonts, { list: fonts.map((key) => `${key} ${String(family[key])}`).join(`, `) }))
  const radius = isObj(tokens.radius) ? tokens.radius : {}
  const radii = Object.keys(radius).sort(byKey)
  if (radii.length > 0) lines.push(fill(t.radius, { list: radii.map((key) => `${key} ${String(radius[key])}`).join(`, `) }))
  const extensions = doc.extensions ?? []
  if (extensions.length > 0)
    lines.push(
      fill(t.extensions, {
        list: extensions
          .map((ext) => `${ext.name}@${ext.version}${ext.components?.length ? ` (${ext.components.join(`, `)})` : ``}`)
          .join(`, `),
      })
    )
  const guidance = (doc.guidance ?? ``).trim()
  if (guidance) {
    const max = fixture.limits.promptGuidanceMax
    const chars = [...guidance]
    lines.push(t.guidance, chars.length > max ? `${chars.slice(0, max).join(``)}${t.ellipsis}` : guidance)
  }
  return lines.join(`\n`)
}

// ---------------------------------------------------------------------------
// render_draft diagnostics
// ---------------------------------------------------------------------------

export interface RenderDiagnostic {
  severity: `error` | `warning` | `info`
  code: string
  path: string
  message: string
}

interface SurfaceNodeLike {
  component?: unknown
  children?: unknown
  slots?: unknown
}

/** `renderCases`: what render_draft reports beyond the theme check: unknown
 *  components (core `known` + every extension's), extension compatibility,
 *  then each source's import warnings. */
export function renderDiagnostics(root: unknown, document: DesignSystemDocument, known: readonly string[]): RenderDiagnostic[] {
  const out: RenderDiagnostic[] = []
  const extensions = document.extensions ?? []
  const names = new Set([...known, ...extensions.flatMap((ext) => ext.components ?? [])])
  const walk = (node: unknown, path: string) => {
    if (!isObj(node)) return
    const n = node as SurfaceNodeLike
    if (typeof n.component === `string` && !names.has(n.component))
      out.push({ severity: `error`, code: `unknownComponent`, path, message: n.component })
    if (Array.isArray(n.children)) n.children.forEach((child, i) => walk(child, `${path}.children[${i}]`))
    if (isObj(n.slots)) for (const [slot, child] of Object.entries(n.slots)) walk(child, `${path}.slots.${slot}`)
  }
  walk(root, `root`)
  extensions.forEach((ext, i) => {
    const major = Number(/^\^(\d+)/.exec(ext.requires ?? ``)?.[1] ?? NaN)
    if (ext.platforms) {
      const missing = fixture.platforms.filter((p) => !ext.platforms!.includes(p))
      if (missing.length > 0)
        out.push({ severity: `warning`, code: `extensionPlatforms`, path: `extensions[${i}]`, message: `${ext.name} does not support ${missing.join(`, `)}` })
    }
    if (major !== fixture.catalogMajor)
      out.push({
        severity: `warning`,
        code: `extensionIncompatible`,
        path: `extensions[${i}]`,
        message: `${ext.name} requires ${ext.requires}, the catalogue is ${fixture.catalogMajor}`,
      })
  })
  for (const source of document.sources ?? [])
    for (const warning of source.warnings ?? [])
      out.push({ severity: `info`, code: `sourceWarning`, path: warning.path, message: `${source.ref}: ${warning.message}` })
  return out
}
