// VAPP-91: catalog negotiation and declarative app packages (VAPP-82: a
// manifest + A2UI templates + bindings, data never code).

import { A2UI_BASIC_CATALOG_ID, CORE_CATALOG_ID, CORE_LITE_CATALOG_ID } from "../catalog"
import { checkEntry } from "../entry"
import { A2UI_VERSION } from "../catalog"
import type { ExtensionDef, FlatComponent } from "../types"
import type { ServerMessage } from "./contract"
import { INFERENCE_FORMATS_KEY } from "./contract"
import { matchesPattern } from "./policy"
import { parseSource } from "./sources"
import { RECORD_KIND_PATTERN, validateRecordRefs, validateRecordSchema } from "./records"
import { validateRecordPolicy } from "./record-policy"
import { validateRecordTransitions } from "./record-transitions"
import { validateMigrations } from "./record-migrations"
import type { RecordKind } from "./records"
import { RECORDS_SCHEME, parseRecordsJson } from "./query"
import { validateTools } from "./tools"
import type { PackageTool } from "./tools"
import { validatePackageExposes, validateUpstreams } from "./exposes"
import type { PackageExpose } from "./exposes"
import { recordRowType, validatePackageExpressions, validateRecordComputed } from "./expressions"
import { requiredType, type ExprType } from "../cel"
import { validatePackageActions, validatePackageEffects } from "./actions"
import { packageTestIssues, validatePackageTests } from "./tests"
import { validatePackageComponents } from "./components"
import { fillScreenParams, validatePackageScreens } from "./screens"
import { validatePackageShares } from "./share"
import { validatePackageCapabilities } from "./capabilities"
import type { PackageCapability } from "./capabilities"
import type { PackageShare } from "./share"
import { fillRecordMacros, usesRecordMacros, type RecordMacroOptions } from "./record-macros"
import type { PackageScreen } from "./screens"
import { packageCatalogs, packageThemeIssues } from "./catalogs"
import type { CatalogPackage } from "./catalogs"

/** VAPP-161: the package format version this host reads
 *  (catalog/host.json `package.formatVersion`; docs/package-format.md).
 *  A package names it, and it is exactly this one (round 9 §12). */
export const PACKAGE_FORMAT_VERSION = 6

/** The core, the core lite, the A2UI basic catalog, then every registered
 *  extension id in order, de-duplicated. */
export function supportedCatalogIds(extensionIds: readonly string[] = []): string[] {
  const out: string[] = []
  for (const id of [CORE_CATALOG_ID, CORE_LITE_CATALOG_ID, A2UI_BASIC_CATALOG_ID, ...extensionIds]) if (!out.includes(id)) out.push(id)
  return out
}

/** The renderer's negotiation object (round 9 §10): `supportedCatalogIds`
 *  plus, with `inline`, the generated 1.0 catalog definitions of the
 *  registered extensions, in registration order. */
export function rendererCapabilities(
  extensionIds: readonly string[] = [],
  options: { inline?: readonly unknown[]; inferenceFormats?: readonly string[] } = {}
): { [A2UI_VERSION]: { supportedCatalogIds: string[]; inlineCatalogs?: unknown[]; inferenceFormats?: string[] } } {
  // #AXC-12: `inferenceFormats` only when given (absent = JSON only).
  const formats = options.inferenceFormats?.length ? { [INFERENCE_FORMATS_KEY]: [...options.inferenceFormats] } : {}
  return { [A2UI_VERSION]: { supportedCatalogIds: supportedCatalogIds(extensionIds), ...(options.inline ? { inlineCatalogs: [...options.inline] } : {}), ...formats } }
}

export interface TemplateBinding {
  path: string
  source: string
}

export interface AppTemplate {
  components: FlatComponent[]
  data?: unknown
  bindings?: TemplateBinding[]
}

export interface AppPackage {
  id: string
  name: string
  version: string
  catalogId: string
  templates: Record<string, AppTemplate>
  /** Function patterns the package's surfaces may call (allowlist). */
  functions?: string[]
  /** VAPP-107: the binding sources the package's surfaces may follow
   *  (`exp:devices`, or a prefix `exp:*`); unset = any registered scheme.
   *  Set, a template binding or a later `bindDataModel` outside it is
   *  refused (`sourceAllowed`). */
  sources?: string[]
  /** A built-in theme id or a theme JSON. */
  theme?: unknown
  icon?: { glyph?: string; color?: string }
  description?: string
  /** VAPP-122: the app's own data, one JSON Schema subset per kind
   *  (`host/records.ts`); a record is validated against its kind before
   *  it is stored. A kind's name follows `RECORD_KIND_PATTERN`. */
  records?: Record<string, RecordKind>
  /** #VAPP-324: set by a host on a format 7 app's screens package
   *  (`@exp/eengine/express-host` `hostView`): the envelope's action names.
   *  An `actions_<name>` press runs the engine's action (the host's own
   *  path, never `actions` here), and its kinds are format 7 names
   *  (PascalCase, `EXPRESS_KIND_PATTERN`). */
  express?: { actions: string[] }
  /** VAPP-161: the format version the package was written for
   *  (`PACKAGE_FORMAT_VERSION`, required). */
  formatVersion: number
  /** VAPP-161: MCP servers and scripts its functions call (`tools_<id>…`),
   *  each behind the host's consent card (`host/tools.ts`). */
  tools?: Record<string, PackageTool>
  /** VAPP-161: the extension catalogs it needs beyond `catalogId`. */
  extensions?: PackageExtension[]
  /** VAPP-180: the MCP tools it exposes to a host's MCP broker
   *  (`host/exposes.ts`): declarative bindings over its records, the host's
   *  actions or its upstreams, run as the calling person. */
  exposes?: PackageExpose[]
  /** VAPP-180: the MCP server names (the host's, e.g. a team's servers) its
   *  `upstream` bindings call. */
  upstreams?: string[]
  /** VAPP-190: named JSON records queries (`parseRecordsJson`); a binding
   *  `records:<kind>?query=<name>&<params>` follows one, its `${param}`
   *  templates filled from the binding's other params. */
  queries?: Record<string, unknown>
  /** eApps R8 (VAPP-233): declarative record migrations from earlier
   *  versions (`host/record-migrations.ts`). */
  migrations?: import("./record-migrations").RecordMigration[]
  /** VAPP-194: named actions, the only place a package writes
   *  (`host/actions.ts`): `{params?, steps}`, run by `actions_<name>`. */
  actions?: Record<string, unknown>
  /** VAPP-196: the package's tests (`host/tests.ts`), run at install. */
  tests?: unknown[]
  /** VAPP-218 (U1): the navigation manifest (`host/screens.ts`): the
   *  templates a person can open, painted by the host as a sidebar or the
   *  phone bottom bar; `navigate {screen, params?}` opens one. */
  screens?: PackageScreen[]
  /** VAPP-241: the public link definitions an owner can turn on (`host/share.ts`). */
  share?: PackageShare[]
  /** VAPP-260 (format 5): the capability manifest (`host/capabilities.ts`),
   *  the ceiling of what its UI and agents reach through the Engine. */
  capabilities?: PackageCapability[]
  /** #VAPP-316: macro-only catalogs bundled with the package (`host/catalogs.ts`),
   *  pinned from `extensions` by `hash`. */
  catalogs?: CatalogPackage[]
}

/** A package query's name. */
export const QUERY_NAME_PATTERN = /^[a-z][A-Za-z0-9_]{0,31}$/

/** VAPP-161: an extension catalog a package needs: its id, the minimum
 *  `MAJOR.MINOR.PATCH` (caret) and the components it uses from it. */
export interface PackageExtension {
  id: string
  version: string
  components?: string[]
  /** #VAPP-316: the bundled catalog's content hash it pins (`catalogHash`). */
  hash?: string
}

/** An extension as a host registered it (`availableExtensions`). */
export interface AvailableExtension {
  id: string
  /** Unset = satisfies any version. */
  version?: string
  /** Unset = not checked. */
  components?: readonly string[]
  /** VAPP-203: its definition, so install checks its components' props
   *  (unset = its component names stay open). */
  def?: ExtensionDef
}

/** A host's extension catalogs as `validatePackage` checks them. */
export function availableExtensions(defs: readonly ExtensionDef[]): AvailableExtension[] {
  return defs.map((d) => ({ id: d.id, ...(d.version ? { version: d.version } : {}), components: [...Object.keys(d.components), ...Object.keys(d.macros ?? {})], def: d }))
}

const SEMVER = /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/

/** Caret: `have` has `want`'s major and is not lower. */
export function versionSatisfies(have: string, want: string): boolean {
  const h = SEMVER.exec(have)
  const w = SEMVER.exec(want)
  if (!h || !w) return false
  const [hM, hm, hp] = [Number(h[1]), Number(h[2]), Number(h[3])]
  const [wM, wm, wp] = [Number(w[1]), Number(w[2]), Number(w[3])]
  return hM === wM && (hm > wm || (hm === wm && hp >= wp))
}

export interface PackageIssue {
  path: string
  message: string
}

const isObject = (v: unknown): v is Record<string, unknown> => !!v && typeof v === `object` && !Array.isArray(v)
const POINTER = /^(\/([^/~]|~[01])*)*$/

/** Every problem with a package, each with a JSON pointer into it.
 *  `extensions` = the host's registered extensions (versions and
 *  components); unset, a declared extension only has to be in `catalogIds`. */
/** #VAPP-324: a format 7 record kind (`kindName7`: PascalCase). */
export const EXPRESS_KIND_PATTERN = /^[A-Z][A-Za-z0-9]{0,63}$/

/** #VAPP-324: a format 7 screens package's action names (`AppPackage.express`), else null. */
export function expressActions(pkg: unknown): string[] | null {
  const express = isObject(pkg) ? pkg.express : undefined
  return isObject(express) && Array.isArray(express.actions) ? express.actions.filter((a): a is string => typeof a === `string`) : null
}

export function validatePackage(pkg: unknown, hostCatalogIds: readonly string[] = supportedCatalogIds(), hostExtensions?: readonly AvailableExtension[]): PackageIssue[] {
  const issues: PackageIssue[] = []
  if (!isObject(pkg)) return [{ path: ``, message: `a package is an object` }]
  // #VAPP-316: the package's own macro-only catalogs join what the host
  // provides (ids, versions, definitions) for every check below.
  const builtIn = supportedCatalogIds()
  const openIds = hostCatalogIds.filter((id) => !builtIn.includes(id) && !(hostExtensions ?? []).some((e) => e.id === id))
  const bundled = packageCatalogs(pkg, hostExtensions ?? [], openIds)
  const catalogIds = [...hostCatalogIds, ...bundled.defs.map((d) => d.id)]
  const extensions: readonly AvailableExtension[] | undefined =
    bundled.defs.length === 0 ? hostExtensions : [...(hostExtensions ?? hostCatalogIds.filter((id) => !builtIn.includes(id)).map((id) => ({ id }))), ...availableExtensions(bundled.defs)]
  if (pkg.formatVersion === undefined) issues.push({ path: `/formatVersion`, message: `formatVersion is required (${PACKAGE_FORMAT_VERSION})` })
  else if (typeof pkg.formatVersion !== `number` || !Number.isInteger(pkg.formatVersion) || pkg.formatVersion < 1) issues.push({ path: `/formatVersion`, message: `formatVersion is a positive integer` })
  else if (pkg.formatVersion > PACKAGE_FORMAT_VERSION) issues.push({ path: `/formatVersion`, message: `format version ${pkg.formatVersion} is newer than this host (${PACKAGE_FORMAT_VERSION})` })
  else if (pkg.formatVersion < PACKAGE_FORMAT_VERSION) issues.push({ path: `/formatVersion`, message: `format version ${pkg.formatVersion} is no longer read; ${PACKAGE_FORMAT_VERSION} is required` })
  for (const key of [`id`, `name`, `version`, `catalogId`])
    if (typeof pkg[key] !== `string` || !(pkg[key] as string)) issues.push({ path: `/${key}`, message: `${key} is a required string` })
  if (typeof pkg.catalogId === `string` && pkg.catalogId && !catalogIds.includes(pkg.catalogId))
    issues.push({ path: `/catalogId`, message: `unsupported catalog ${pkg.catalogId}` })
  if (!isObject(pkg.templates) || !Object.keys(pkg.templates).length) issues.push({ path: `/templates`, message: `templates is a non-empty object` })
  else
    for (const [id, template] of Object.entries(pkg.templates)) {
      const at = `/templates/${id}`
      if (!isObject(template)) {
        issues.push({ path: at, message: `a template is an object` })
        continue
      }
      const components = template.components
      if (!Array.isArray(components) || !components.length) issues.push({ path: `${at}/components`, message: `components is a non-empty array` })
      else {
        const ids = new Set<string>()
        const catalogId = typeof pkg.catalogId === `string` ? pkg.catalogId : undefined
        components.forEach((c, i) => {
          // Round 9 §12: the §5.2 entry check is an install issue.
          const refused = checkEntry(c, { catalogId, extensions: (extensions ?? []).flatMap((e) => (e.def ? [e.def] : [])) })
          if (refused) issues.push({ path: `${at}/components/${i}${refused.pointer}`, message: refused.message })
          else {
            const entry = c as { id: string }
            if (ids.has(entry.id)) issues.push({ path: `${at}/components/${i}/id`, message: `duplicate id ${entry.id}` })
            else ids.add(entry.id)
          }
        })
        if (!ids.has(`root`)) issues.push({ path: `${at}/components`, message: `no component has the id root` })
      }
      if (template.data !== undefined && !isObject(template.data)) issues.push({ path: `${at}/data`, message: `data is an object` })
      if (template.bindings !== undefined) {
        if (!Array.isArray(template.bindings)) issues.push({ path: `${at}/bindings`, message: `bindings is an array` })
        else
          template.bindings.forEach((b, i) => {
            const bp = `${at}/bindings/${i}`
            if (!isObject(b) || typeof b.path !== `string` || !POINTER.test(b.path)) issues.push({ path: `${bp}/path`, message: `path is a JSON pointer` })
            if (!isObject(b) || typeof b.source !== `string` || !parseSource(b.source)) issues.push({ path: `${bp}/source`, message: `source is a scheme:name URI` })
          })
      }
    }
  if (pkg.functions !== undefined && (!Array.isArray(pkg.functions) || pkg.functions.some((f) => typeof f !== `string` || !f)))
    issues.push({ path: `/functions`, message: `functions is a list of names or prefix* patterns` })
  const express = expressActions(pkg) !== null
  if (pkg.records !== undefined) {
    if (!isObject(pkg.records)) issues.push({ path: `/records`, message: `records is an object of kinds` })
    else
      for (const kind of Object.keys(pkg.records).sort()) {
        const def = (pkg.records as Record<string, unknown>)[kind]
        const at = `/records/${kind}`
        if (!RECORD_KIND_PATTERN.test(kind) && !(express && EXPRESS_KIND_PATTERN.test(kind))) issues.push({ path: at, message: `a kind is lowercase letters, digits and underscores` })
        if (!isObject(def)) issues.push({ path: at, message: `a kind is {schema, title?, policy?}` })
        else {
          issues.push(...validateRecordSchema(def.schema, `${at}/schema`, { express }))
          // eApps R3: who may read, create, update and delete (record-policy.json).
          if (def.policy !== undefined) issues.push(...validateRecordPolicy(def.policy, `${at}/policy`))
          // VAPP-214 (Q3): computed fields, typed against the schema.
          issues.push(...validateRecordComputed(def, at))
          // eApps R5 (VAPP-219): refs name a string field and a declared kind.
          issues.push(...validateRecordRefs(def, at, pkg.records))
          // eApps R6 (VAPP-222): a state machine on one enum field.
          issues.push(...validateRecordTransitions(def, at, kind))
        }
      }
  }
  if (pkg.sources !== undefined && (!Array.isArray(pkg.sources) || pkg.sources.some((f) => typeof f !== `string` || !f)))
    issues.push({ path: `/sources`, message: `sources is a list of scheme:name sources or prefix* patterns` })
  else if (Array.isArray(pkg.sources) && isObject(pkg.templates))
    for (const [id, template] of Object.entries(pkg.templates)) {
      if (!isObject(template) || !Array.isArray(template.bindings)) continue
      template.bindings.forEach((b, i) => {
        if (isObject(b) && typeof b.source === `string` && parseSource(b.source) && !sourceAllowed(pkg.sources as string[], b.source))
          issues.push({ path: `/templates/${id}/bindings/${i}/source`, message: `source ${b.source} is not in the package's sources` })
      })
    }
  // eApps R8 (VAPP-233): declarative record migrations.
  issues.push(...validateMigrations(pkg))
  // VAPP-161: a `records:<kind>` binding names a declared kind.
  if (isObject(pkg.templates))
    for (const [id, template] of Object.entries(pkg.templates)) {
      if (!isObject(template) || !Array.isArray(template.bindings)) continue
      template.bindings.forEach((b, i) => {
        const parsed = isObject(b) && typeof b.source === `string` ? parseSource(b.source) : null
        if (parsed?.scheme !== RECORDS_SCHEME) return
        if (!isObject(pkg.records) || !Object.prototype.hasOwnProperty.call(pkg.records, parsed.name))
          issues.push({ path: `/templates/${id}/bindings/${i}/source`, message: `records:${parsed.name} names no declared kind` })
      })
    }
  // VAPP-190: the named queries parse clean, read a declared kind, and a
  // records binding's `query=` names one of them.
  if (pkg.queries !== undefined) {
    if (!isObject(pkg.queries)) issues.push({ path: `/queries`, message: `queries is an object of named queries` })
    else
      for (const name of Object.keys(pkg.queries).sort()) {
        const at = `/queries/${name}`
        if (!QUERY_NAME_PATTERN.test(name)) issues.push({ path: at, message: `a query name is a letter, then letters, digits and underscores` })
        const q = (pkg.queries as Record<string, unknown>)[name]
        for (const issue of parseRecordsJson(q).issues) issues.push({ path: `${at}${issue.path}`, message: issue.message })
        const from = isObject(q) && typeof q.from === `string` ? q.from.trim() : ``
        if (from && !from.includes(`\${`) && (!isObject(pkg.records) || !Object.prototype.hasOwnProperty.call(pkg.records, from)))
          issues.push({ path: `${at}/from`, message: `records:${from} names no declared kind` })
        else if (from && !from.includes(`\${`) && isObject(q)) issues.push(...queryFieldIssues(q, from, (pkg.records as Record<string, unknown>)[from], at))
        // eApps R5: an expanded field is a ref of the kind.
        if (from && isObject(q) && Array.isArray(q.expand) && isObject(pkg.records) && isObject((pkg.records as Record<string, unknown>)[from]))
          q.expand.forEach((f, i) => {
            const refs = ((pkg.records as Record<string, Record<string, unknown>>)[from]!.refs ?? {}) as Record<string, unknown>
            if (typeof f === `string` && f.trim() && !(isObject(refs) && Object.prototype.hasOwnProperty.call(refs, f.trim()))) issues.push({ path: `${at}/expand/${i}`, message: `${f.trim()} is not a ref of ${from}` })
          })
      }
  }
  // Dogfood G: an exposed records run's `query` names a package query of the run's kind.
  if (Array.isArray(pkg.exposes))
    pkg.exposes.forEach((expose, i) => {
      const run = isObject(expose) && isObject(expose.run) && isObject(expose.run.records) ? expose.run.records : null
      if (!run || typeof run.query !== `string`) return
      const at = `/exposes/${i}/run/records/query`
      const q = isObject(pkg.queries) && Object.prototype.hasOwnProperty.call(pkg.queries, run.query) ? (pkg.queries as Record<string, unknown>)[run.query] : undefined
      if (q === undefined) return void issues.push({ path: at, message: `query ${run.query} names no package query` })
      const from = isObject(q) && typeof q.from === `string` ? q.from.trim() : ``
      if (from && !from.includes(`\${`) && typeof run.kind === `string` && from !== run.kind)
        issues.push({ path: at, message: `query ${run.query} reads records:${from}, the tool's kind is ${run.kind}` })
    })
  if (isObject(pkg.templates))
    for (const [id, template] of Object.entries(pkg.templates)) {
      if (!isObject(template) || !Array.isArray(template.bindings)) continue
      template.bindings.forEach((b, i) => {
        const parsed = isObject(b) && typeof b.source === `string` ? parseSource(b.source) : null
        const name = parsed?.params.query
        if (!parsed || name === undefined || parsed.scheme !== RECORDS_SCHEME) return
        if (!isObject(pkg.queries) || !Object.prototype.hasOwnProperty.call(pkg.queries, name))
          issues.push({ path: `/templates/${id}/bindings/${i}/source`, message: `query ${name} names no package query` })
      })
    }
  // VAPP-217: a record macro's writes and rows need the package's allowlists.
  issues.push(...recordMacroIssues(pkg))
  // VAPP-203: every template reduces clean, as the host will render it.
  issues.push(...validatePackageComponents(pkg, catalogIds, (extensions ?? []).flatMap((e) => (e.def ? [e.def] : []))))
  // VAPP-191: every expression in a template parses and type-checks.
  issues.push(...validatePackageExpressions(pkg))
  // VAPP-194: bindings are pure; actions are checked step by step.
  issues.push(...validatePackageEffects(pkg))
  issues.push(...validatePackageActions(pkg))
  // VAPP-218: the screens, and every literal navigate target.
  issues.push(...validatePackageScreens(pkg))
  // VAPP-241: the public link definitions.
  issues.push(...validatePackageShares(pkg))
  // VAPP-260 (format 5): the capability manifest.
  issues.push(...validatePackageCapabilities(pkg))
  if (pkg.tools !== undefined) issues.push(...validateTools(pkg.tools))
  if (pkg.upstreams !== undefined) issues.push(...validateUpstreams(pkg.upstreams))
  if (pkg.exposes !== undefined) issues.push(...validatePackageExposes(pkg.exposes, pkg.records, pkg.upstreams))
  issues.push(...bundled.issues)
  issues.push(...packageThemeIssues(pkg.theme, (extensions ?? []).flatMap((e) => (e.def ? [e.def] : []))))
  if (pkg.extensions !== undefined) issues.push(...validateExtensions(pkg.extensions, catalogIds, extensions, bundled.defs))
  // VAPP-196: the package's tests: their shape, then (on an otherwise valid
  // package) every one run; a failing test is an issue like a type error.
  issues.push(...validatePackageTests(pkg))
  if (issues.length === 0) issues.push(...packageTestIssues(pkg))
  return issues
}

/** Dogfood G: a named query reads fields its kind has. Every field it filters,
 *  groups, aggregates, sums, sorts, buckets or runs on is a schema field, a
 *  computed field or a row key (a sort, a running value: or one of its
 *  aggregates, `count`), and `sum`/`avg` read a number. Else the query
 *  silently reads null. Issues at the query's top-level key. */
function queryFieldIssues(json: Record<string, unknown>, kind: string, def: unknown, at: string): PackageIssue[] {
  const { query } = parseRecordsJson(json, kind)
  const row = recordRowType(def) as Record<string, ExprType>
  const has = (f: string) => Object.prototype.hasOwnProperty.call(row, f)
  const outputs = new Set([`count`, ...query.aggregate.map((a) => a.name), ...query.group.map((g) => g.field)])
  const issues: PackageIssue[] = []
  const seen = new Set<string>()
  const unknown = (key: string, f: string, also?: boolean) => {
    if (has(f) || also || seen.has(`${key}\u0000${f}`)) return
    seen.add(`${key}\u0000${f}`)
    issues.push({ path: `${at}/${key}`, message: `${f} is no field of records:${kind}` })
  }
  const numeric = (key: string, op: string, f: string) => {
    const t = has(f) ? requiredType(row[f]!) : `dyn`
    if (t !== `number` && t !== `dyn`) issues.push({ path: `${at}/${key}`, message: `${op} reads a number: ${f} is ${typeof t === `string` ? t : Array.isArray(t) ? `list` : `map`}` })
  }
  for (const f of query.where) unknown(`where`, f.field)
  for (const alt of query.or) for (const f of alt) unknown(`or`, f.field)
  query.group.forEach((g, i) => unknown(Array.isArray(json.group) ? `group/${i}` : `group`, g.field))
  for (const a of query.aggregate) {
    if (a.field === null) continue
    unknown(`aggregate/${a.name}`, a.field)
    if ((a.op === `sum` || a.op === `avg`) && has(a.field)) numeric(`aggregate/${a.name}`, a.op, a.field)
  }
  if (query.sum !== null) {
    unknown(`sum`, query.sum)
    if (has(query.sum)) numeric(`sum`, `sum`, query.sum)
  }
  if (query.month) unknown(`month`, query.month.field)
  if (query.before) unknown(`before`, query.before.field)
  query.sort.forEach((s, i) => unknown(Array.isArray(json.sort) ? `sort/${i}` : `sort`, s.field, outputs.has(s.field)))
  for (const r of query.running) unknown(`running/${r.field}`, r.field, outputs.has(r.field))
  return issues
}

function validateExtensions(list: unknown, catalogIds: readonly string[], available: readonly AvailableExtension[] | undefined, bundled: readonly ExtensionDef[] = []): PackageIssue[] {
  if (!Array.isArray(list)) return [{ path: `/extensions`, message: `extensions is a list of {id, version, components?, hash?}` }]
  const issues: PackageIssue[] = []
  const seen = new Set<string>()
  list.forEach((ext, i) => {
    const at = `/extensions/${i}`
    if (!isObject(ext)) return void issues.push({ path: at, message: `an extension is {id, version, components?}` })
    const id = typeof ext.id === `string` && ext.id ? ext.id : null
    if (!id) issues.push({ path: `${at}/id`, message: `id is a required string` })
    const version = typeof ext.version === `string` && SEMVER.test(ext.version) ? ext.version : null
    if (!version) issues.push({ path: `${at}/version`, message: `version is MAJOR.MINOR.PATCH` })
    const components = ext.components === undefined ? [] : Array.isArray(ext.components) && ext.components.every((c) => typeof c === `string` && c) ? (ext.components as string[]) : null
    if (!components) issues.push({ path: `${at}/components`, message: `components is a list of component names` })
    // #VAPP-316: `hash` pins a bundled catalog's exact content.
    const hash = ext.hash
    if (hash !== undefined && typeof hash !== `string`) issues.push({ path: `${at}/hash`, message: `hash is blake3:<64 hex>` })
    if (!id) return
    const own = bundled.find((b) => b.id === id) as (ExtensionDef & { hash?: string }) | undefined
    if (typeof hash === `string` && own?.hash !== hash) issues.push({ path: `${at}/hash`, message: own ? `catalog ${id} is ${own.hash}, not ${hash}` : `only a bundled catalog is pinned by hash: ${id}` })
    if (seen.has(id)) return void issues.push({ path: `${at}/id`, message: `duplicate extension ${id}` })
    seen.add(id)
    const have = available?.find((a) => a.id === id)
    if (!catalogIds.includes(id) || (available && !have)) return void issues.push({ path: `${at}/id`, message: `extension ${id} is not available on this host` })
    if (!have) return
    if (version && have.version !== undefined && !versionSatisfies(have.version, version)) issues.push({ path: `${at}/version`, message: `extension ${id} ${have.version} does not satisfy ^${version}` })
    if (have.components)
      (components ?? []).forEach((name, j) => {
        if (!have.components!.includes(name)) issues.push({ path: `${at}/components/${j}`, message: `extension ${id} has no component ${name}` })
      })
  })
  return issues
}

/** VAPP-107: may a package whose `sources` list is `allowed` follow this
 *  source URI? Unset = yes; else the URI's `scheme:name` (scheme
 *  lower-cased, the query dropped) must match a listed source exactly or a
 *  `prefix*` pattern. */
export function sourceAllowed(allowed: readonly string[] | undefined, source: string): boolean {
  if (allowed === undefined) return true
  const parsed = parseSource(source)
  if (!parsed) return false
  const name = `${parsed.scheme}:${parsed.name}`
  return allowed.some((p) => matchesPattern(p, name) || matchesPattern(p, source))
}

/** Round 9 §2: a template as the messages that create it: ONE createSurface
 *  (components + the merged initial data, when defined) plus one
 *  bindDataModel per binding. */
export function templateMessages(pkg: AppPackage, templateId: string, surfaceId: string, data?: unknown, options: RecordMacroOptions = {}): ServerMessage[] | null {
  const raw = pkg.templates[templateId]
  if (!raw) return null
  // VAPP-217: RecordForm / RecordTable are filled from the package's kinds.
  const template = usesRecordMacros(raw.components) ? { ...raw, ...fillRecordMacros(raw.components as unknown as Record<string, unknown>[], raw.bindings ?? [], pkg.records, options) } : raw
  const version = A2UI_VERSION
  const merged = mergeData(template.data, data)
  const out: ServerMessage[] = [{ version, createSurface: { surfaceId, catalogId: pkg.catalogId, components: template.components as AppTemplate[`components`], ...(merged === undefined ? {} : { dataModel: merged as Record<string, unknown> }) } }]
  // VAPP-218: a screen's `${params.<key>}` in a source, from the data's params.
  const params = isObject(merged) ? merged.params : undefined
  for (const b of template.bindings ?? []) out.push({ version, bindDataModel: { surfaceId, path: b.path, source: fillScreenParams(b.source, params) } })
  return out
}

/** The template's data under the caller's (objects merge one level deep in
 *  key order; anything else: the caller's wins). */
export function mergeData(base: unknown, over: unknown): unknown {
  if (over === undefined) return base
  if (isObject(base) && isObject(over)) return { ...base, ...over }
  return over
}

/** VAPP-217: a RecordForm or an editable RecordTable writes through
 *  `records_upsert` (a table also `records_delete`), and a RecordTable
 *  follows `records:<kind>`: each must pass the package's `functions` and
 *  `sources` allowlists, at the macro's component. */
function recordMacroIssues(pkg: Record<string, unknown>): PackageIssue[] {
  const issues: PackageIssue[] = []
  if (!isObject(pkg.templates)) return issues
  const functions = Array.isArray(pkg.functions) ? (pkg.functions as unknown[]).filter((f): f is string => typeof f === `string`) : []
  const allows = (name: string) => functions.some((p) => matchesPattern(p, name))
  for (const [id, template] of Object.entries(pkg.templates)) {
    if (!isObject(template) || !Array.isArray(template.components)) continue
    template.components.forEach((c, i) => {
      if (!isObject(c) || (c.component !== `RecordForm` && c.component !== `RecordTable`)) return
      const at = `/templates/${id}/components/${i}`
      const writes = c.component === `RecordForm` ? c.readOnly !== true : c.editable !== false
      if (writes && !allows(`records_upsert`)) issues.push({ path: at, message: `${c.component} writes with records_upsert: list it in functions` })
      if (c.component === `RecordTable` && writes && !allows(`records_delete`)) issues.push({ path: at, message: `RecordTable deletes with records_delete: list it in functions` })
      if (c.component === `RecordTable` && typeof c.kind === `string` && Array.isArray(pkg.sources) && !sourceAllowed(pkg.sources as string[], `records:${c.kind}`))
        issues.push({ path: at, message: `RecordTable reads records:${c.kind}: list it in sources` })
    })
  }
  return issues
}
