// #VAPP-316: catalogue extensions shipped IN a package (app-express-stack.md
// §1.5, decision 8: "catalogue extensions are macros only"). A package may
// bundle `catalogs`: extension catalogs of kind `catalog` whose components are
// all MACROS over the core (and the extensions they `use`), so every renderer
// paints them with the painters it already has (#FEED-325 holds by
// construction: no new native ever arrives in a package). Each one is
// content-addressed (`hash` = blake3 over "exp.catalog.v1" + the RFC 8785
// JSON of the catalog without `hash`), and the app pins it in `extensions`
// (`{id, version, hash}`: `uses-catalog name@major (hash)`). In format 7 a
// catalog is its own envelope (kind `catalog`, body = the definition): an app
// pins it in `uses` and delivers it in `body.catalogs`; `resolveCatalogUses`
// checks the pins (`checkUses`) and turns each into the screens' form above. A catalog is pure: props are data (CEL
// expressions and bindings the AUTHOR passes), its templates read only their
// props (no `@path`, no host or write functions, no literal URL), re-emit only
// the events their component declares, style with theme tokens only (no
// colour literal) and stay under the expansion caps. The package's `theme`
// may be a theme JSON that `extends` a built-in theme. The Rust core mirrors
// every rule (`host/catalogs.rs`); fixtures/host-package.json `catalogs`
// replays both. docs/package-format.md "Catalogs" is the prose.

import { coreCatalog, CORE_CATALOG_ID } from "../catalog"
import { validateExtension } from "../extension"
import { tryLoadTheme } from "../theme"
import { BUILTIN_THEMES } from "../themes"
import type { ExtensionDef, MacroDef } from "../types"
import type { AvailableExtension, PackageIssue } from "./package"
import { blake3Hash } from "./blake3"
import { checkEnvelope, checkUses, envelopeHash, type EnvelopeUse } from "./envelope"
import { canonicalJson } from "./signature"

/** The package kind of a catalog (format 7's envelope `kind`). */
export const CATALOG_KIND = `catalog`
/** The content hash's algorithm prefix and domain. */
export const CATALOG_HASH_PREFIX = `blake3:`
export const CATALOG_HASH_DOMAIN = `exp.catalog.v1`
/** At most this many catalogs in one package. */
export const MAX_PACKAGE_CATALOGS = 8
/** At most this many template parts in one catalog macro (every part,
 *  alternative roots, slot and data-template parts included). */
export const MAX_CATALOG_PARTS = 200
/** At most this many of a catalog's own macros nested inside each other. */
export const MAX_CATALOG_CHAIN = 4
/** Functions a catalog template may not call: writes, navigation, sources. */
const IMPURE_FUNCTIONS = [`set`, `openUrl`, `bind`]

const SEMVER = /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/
const HASH = /^blake3:[0-9a-f]{64}$/
const COLOR_LITERAL = /^\s*(#[0-9a-fA-F]{3,8}|(rgba?|hsla?|hwb|lab|lch|oklab|oklch|color)\s*\()/
const URL_LITERAL = /^\s*([a-zA-Z][a-zA-Z0-9+.-]*:)?\/\//
const COLOR_KEY = /^(color|[A-Za-z]+Color)$/
const COLOR_KEYWORDS = [`transparent`, `currentColor`, `inherit`]

const isObject = (v: unknown): v is Record<string, unknown> => !!v && typeof v === `object` && !Array.isArray(v)
const esc = (key: string) => key.replace(/~/g, `~0`).replace(/\//g, `~1`)

/** A bundled catalog: an extension definition plus its package identity. */
export interface CatalogPackage extends ExtensionDef {
  kind: `catalog`
  version: string
  /** `catalogHash`: blake3 of the catalog's canonical JSON without `hash`. */
  hash: string
  /** Other catalogs (bundled before it, or the host's) its macros use. */
  uses?: { id: string; version: string }[]
}

/** The content hash of a catalog: `blake3:` + hex over "exp.catalog.v1" +
 *  its RFC 8785 JSON without `hash`. */
export function catalogHash(catalog: Record<string, unknown>): string {
  const { hash: _hash, ...rest } = catalog
  return blake3Hash(new TextEncoder().encode(CATALOG_HASH_DOMAIN + canonicalJson(rest)))
}

/** Caret: same major, not lower. */
function satisfies(have: string, want: string): boolean {
  const h = SEMVER.exec(have)
  const w = SEMVER.exec(want)
  if (!h || !w) return false
  const [hM, hm, hp] = [Number(h[1]), Number(h[2]), Number(h[3])]
  const [wM, wm, wp] = [Number(w[1]), Number(w[2]), Number(w[3])]
  return hM === wM && (hm > wm || (hm === wm && hp >= wp))
}

/** Every template part of a macro (roots, children, slot parts, data-template
 *  items), with its JSON pointer below the macro. */
function macroParts(def: MacroDef): { part: Record<string, unknown>; at: string }[] {
  const out: { part: Record<string, unknown>; at: string }[] = []
  const walk = (node: unknown, at: string) => {
    if (!isObject(node) || typeof node.component !== `string`) return
    out.push({ part: node, at })
    if (Array.isArray(node.children)) node.children.forEach((c, i) => walk(c, `${at}/children/${i}`))
    if (isObject(node.slots)) for (const [name, s] of Object.entries(node.slots)) walk(s, `${at}/slots/${esc(name)}`)
    if (isObject(node.$template)) walk(node.$template.item, `${at}/$template/item`)
  }
  walk(def.root, `/root`)
  ;(def.alternatives ?? []).forEach((a, i) => walk(a.root, `/alternatives/${i}/root`))
  return out
}

/** The first impure value under `value`: a data binding, a forbidden call,
 *  an action, a colour or URL literal. */
function impurity(value: unknown, at: string, key: string | null): PackageIssue | null {
  if (typeof value === `string`) {
    if (COLOR_LITERAL.test(value)) return { path: at, message: `a catalog styles with theme tokens only ($color.*): ${value}` }
    if (URL_LITERAL.test(value)) return { path: at, message: `a catalog reaches no network: ${value}` }
    if (key !== null && COLOR_KEY.test(key) && !value.startsWith(`$`) && !value.includes(`{`) && !COLOR_KEYWORDS.includes(value))
      return { path: at, message: `a catalog styles with theme tokens only ($color.*): ${value}` }
    return null
  }
  if (Array.isArray(value)) {
    for (let i = 0; i < value.length; i++) {
      const hit = impurity(value[i], `${at}/${i}`, null)
      if (hit) return hit
    }
    return null
  }
  if (!isObject(value)) return null
  // A relative `@path` reads the current item of a data template (a prop's list).
  if (`@path` in value && (typeof value[`@path`] !== `string` || (value[`@path`] as string).startsWith(`/`)))
    return { path: `${at}/@path`, message: `a catalog reads only its props: no data bindings` }
  if (`functionCall` in value) return { path: `${at}/functionCall`, message: `a catalog has no actions of its own` }
  if (`@call` in value) {
    const name = value[`@call`]
    if (typeof name !== `string` || IMPURE_FUNCTIONS.includes(name) || !coreCatalog.functions.names.includes(name))
      return { path: `${at}/@call`, message: `a catalog calls pure core functions only: ${String(name)}` }
  }
  for (const [k, v] of Object.entries(value)) {
    const hit = impurity(v, `${at}/${esc(k)}`, k)
    if (hit) return hit
  }
  return null
}

/** One bundled catalog's issues (pointers under `at`). `provided` = the
 *  extensions it may `use` (the host's, then the catalogs bundled before it;
 *  `availableExtensions`); `open` = host catalog ids known without a
 *  definition. A use of one without `components` leaves the component names
 *  its macros use open. */
export function validateCatalogPackage(catalog: unknown, at: string, provided: readonly AvailableExtension[], open: readonly string[] = []): PackageIssue[] {
  if (!isObject(catalog)) return [{ path: at, message: `a catalog is {kind: "catalog", id, name, version, extends, components, macros, hash}` }]
  const issues: PackageIssue[] = []
  if (catalog.kind !== CATALOG_KIND) issues.push({ path: `${at}/kind`, message: `kind is "${CATALOG_KIND}"` })
  if (typeof catalog.version !== `string` || !SEMVER.test(catalog.version)) issues.push({ path: `${at}/version`, message: `version is MAJOR.MINOR.PATCH` })
  if (typeof catalog.hash !== `string` || !HASH.test(catalog.hash)) issues.push({ path: `${at}/hash`, message: `hash is blake3:<64 hex>` })
  else if (catalog.hash !== catalogHash(catalog)) issues.push({ path: `${at}/hash`, message: `hash does not match the catalog's content (${catalogHash(catalog)})` })
  if (!isObject(catalog.components) || (catalog.macros !== undefined && !isObject(catalog.macros)) || typeof catalog.id !== `string` || typeof catalog.extends !== `string`) {
    issues.push({ path: at, message: `a catalog is {kind: "catalog", id, name, version, extends, components, macros, hash}` })
    return issues
  }
  const def = catalog as unknown as CatalogPackage
  if (provided.some((p) => p.id === def.id) || open.includes(def.id)) return [...issues, { path: `${at}/id`, message: `catalog ${def.id} is already provided` }]
  for (const error of validateExtension(def)) issues.push({ path: at, message: error })
  // `uses`: what its macros may name beyond the core and itself.
  const used: AvailableExtension[] = []
  let opened = false
  if (catalog.uses !== undefined) {
    if (!Array.isArray(catalog.uses)) issues.push({ path: `${at}/uses`, message: `uses is a list of {id, version}` })
    else
      catalog.uses.forEach((u, i) => {
        const ua = `${at}/uses/${i}`
        if (!isObject(u) || typeof u.id !== `string` || typeof u.version !== `string` || !SEMVER.test(u.version)) return void issues.push({ path: ua, message: `a use is {id, version}` })
        const have = provided.find((p) => p.id === u.id)
        if (!have && open.includes(u.id)) return void (opened = true)
        if (!have) return void issues.push({ path: `${ua}/id`, message: `catalog ${u.id} is not available` })
        if (have.version !== undefined && !satisfies(have.version, u.version)) issues.push({ path: `${ua}/version`, message: `catalog ${u.id} ${have.version} does not satisfy ^${u.version}` })
        if (have.components === undefined) opened = true
        used.push(have)
      })
  }
  const names = new Set<string>()
  for (const other of provided) for (const n of other.components ?? []) names.add(n)
  const own = Object.keys(def.components)
  for (const name of own) {
    if (names.has(name)) issues.push({ path: `${at}/components/${esc(name)}`, message: `${name} is already defined by another catalog` })
    const component = def.components[name]!
    if (component.kind !== `macro`) issues.push({ path: `${at}/components/${esc(name)}/kind`, message: `a catalog ships macros only: ${name} is ${String(component.kind)}` })
    for (const [prop, schema] of Object.entries(component.props ?? {}))
      if (schema.type === `componentId`) issues.push({ path: `${at}/components/${esc(name)}/props/${esc(prop)}/type`, message: `a catalog prop is data: components arrive through slots and children` })
      else if (schema.host === true) issues.push({ path: `${at}/components/${esc(name)}/props/${esc(prop)}/host`, message: `a catalog prop is never host-filled` })
  }
  const allowed = new Set<string>([...Object.keys(coreCatalog.components), ...own])
  for (const u of used) for (const n of u.components ?? []) allowed.add(n)
  // Parts, events, purity, caps.
  const refs = new Map<string, Set<string>>()
  for (const [name, macro] of Object.entries(def.macros ?? {})) {
    const ma = `${at}/macros/${esc(name)}`
    if (!isObject(macro)) continue
    const parts = macroParts(macro)
    if (parts.length > MAX_CATALOG_PARTS) issues.push({ path: ma, message: `${name} has ${parts.length} parts; a catalog macro has at most ${MAX_CATALOG_PARTS}` })
    const mine = new Set<string>()
    refs.set(name, mine)
    const events = def.components[name]?.events ?? []
    for (const { part, at: pa } of parts) {
      const component = part.component as string
      if (!allowed.has(component) && !opened) issues.push({ path: `${ma}${pa}/component`, message: `${component} is no core component and no component of a catalog it uses` })
      if (own.includes(component)) mine.add(component)
      if (`on` in part) issues.push({ path: `${ma}${pa}/on`, message: `a catalog has no actions of its own` })
      if (isObject(part.$on))
        for (const [partEvent, route] of Object.entries(part.$on)) {
          const event = typeof route === `string` ? route : isObject(route) ? route.event : undefined
          if (typeof event !== `string` || event.includes(`{`) || partEvent.includes(`{`)) issues.push({ path: `${ma}${pa}/$on/${esc(partEvent)}`, message: `a catalog routes literal event names only` })
          else if (!events.includes(event)) issues.push({ path: `${ma}${pa}/$on/${esc(partEvent)}`, message: `${name} re-emits only the events it declares: ${event}` })
        }
      if (isObject(part.$template) && !(typeof part.$template.path === `string` && part.$template.path.startsWith(`{props.`)))
        issues.push({ path: `${ma}${pa}/$template/path`, message: `a catalog reads only its props: the path is a prop expression` })
      for (const key of [`props`, `style`, `$context`, `$recipe`, `$a11y`, `$on`, `$set`, `$if`, `$any`, `$each`, `$wrap`]) {
        const hit = impurity(part[key], `${ma}${pa}/${esc(key)}`, null)
        if (hit) issues.push(hit)
      }
    }
    ;(macro.$pass ?? []).forEach((pass, i) => {
      if (!allowed.has(pass.component) && !opened) issues.push({ path: `${ma}/$pass/${i}/component`, message: `${pass.component} is no core component and no component of a catalog it uses` })
      const hit = impurity({ props: pass.props, style: pass.style, $if: pass.$if }, `${ma}/$pass/${i}`, null)
      if (hit) issues.push(hit)
    })
  }
  // Its own macros nest at most MAX_CATALOG_CHAIN deep, never in a cycle.
  const depth = new Map<string, number>()
  const visiting = new Set<string>()
  const chain = (name: string): number => {
    if (depth.has(name)) return depth.get(name)!
    if (visiting.has(name)) return Infinity
    visiting.add(name)
    let d = 1
    for (const next of refs.get(name) ?? []) d = Math.max(d, 1 + chain(next))
    visiting.delete(name)
    depth.set(name, d)
    return d
  }
  for (const name of refs.keys()) {
    const d = chain(name)
    if (d === Infinity) issues.push({ path: `${at}/macros/${esc(name)}`, message: `${name} expands into itself` })
    else if (d > MAX_CATALOG_CHAIN) issues.push({ path: `${at}/macros/${esc(name)}`, message: `${name} nests ${d} catalog macros; at most ${MAX_CATALOG_CHAIN}` })
  }
  return issues
}

/** What a definition provides to a later catalog (`availableExtensions`). */
function provides(d: ExtensionDef): AvailableExtension {
  return { id: d.id, ...(d.version ? { version: d.version } : {}), components: [...Object.keys(d.components), ...Object.keys(d.macros ?? {})], def: d }
}

/** A package's bundled catalogs: their issues (under `/catalogs`) and the
 *  definitions of the valid ones, in order (what a host registers before it
 *  installs the package). `host` = the host's own extensions. */
export function packageCatalogs(pkg: unknown, host: readonly AvailableExtension[] = [], open: readonly string[] = []): { defs: ExtensionDef[]; issues: PackageIssue[] } {
  const list = isObject(pkg) ? pkg.catalogs : undefined
  if (list === undefined) return { defs: [], issues: [] }
  if (!Array.isArray(list)) return { defs: [], issues: [{ path: `/catalogs`, message: `catalogs is a list of catalog packages` }] }
  const issues: PackageIssue[] = []
  if (list.length > MAX_PACKAGE_CATALOGS) issues.push({ path: `/catalogs`, message: `at most ${MAX_PACKAGE_CATALOGS} catalogs` })
  const defs: ExtensionDef[] = []
  list.slice(0, MAX_PACKAGE_CATALOGS).forEach((catalog, i) => {
    const found = validateCatalogPackage(catalog, `/catalogs/${i}`, [...host, ...defs.map(provides)], open)
    issues.push(...found)
    if (found.length === 0) defs.push(catalog as ExtensionDef)
  })
  return { defs, issues }
}

/** The package's `theme` when it is a theme JSON: it `extends` a built-in
 *  theme and loads clean (tokens, recipes for the core and `extensions`). A
 *  string stays the host's to resolve (a built-in id, else its default). */
export function packageThemeIssues(theme: unknown, extensions: readonly ExtensionDef[] = []): PackageIssue[] {
  if (theme === undefined || typeof theme === `string`) return []
  if (!isObject(theme)) return [{ path: `/theme`, message: `theme is a built-in theme id or a theme JSON` }]
  if (typeof theme.extends !== `string`) return [{ path: `/theme/extends`, message: `a package theme extends a built-in theme` }]
  const { issues } = tryLoadTheme(theme, { themes: BUILTIN_THEMES, extensions })
  return issues.map((i) => ({ path: `/theme/${i.path.split(`.`).map(esc).join(`/`)}`, message: i.message }))
}

/** #VAPP-316: what constrained generation for a package's screens may use:
 *  the core catalog id plus every extension (the host's and the package's
 *  bundled catalogs, in that order) with its prop schemas. The grammar is
 *  built from these at run time (`extensionSchema` per entry), so a model
 *  only writes components and props that exist where the package runs. */
export function packageGrammarCatalogs(pkg: unknown, host: readonly ExtensionDef[] = []): { core: string; extensions: ExtensionDef[] } {
  return { core: CORE_CATALOG_ID, extensions: [...host, ...packageCatalogs(pkg, host.map(provides)).defs] }
}

// ---- format 7: catalog envelopes (kind `catalog`) ---------------------------

/** The extension catalog id a catalog package `id`, major `major` renders as
 *  (what a template's `@catalogId` names). */
export function catalogExtensionId(id: string, major: number): string {
  return `https://ui.exponential.at/catalogs/packages/${id}/v${major}`
}

const majorOf = (version: string) => Number(version.split(`.`)[0])

/** A catalog envelope as the screens' catalog (the form above): its body
 *  (`components`, `macros?`, `enums?`, `defs?`, `instructions?`) under the id
 *  `catalogExtensionId(id, major)`, its catalog `uses` as `uses`, hashed. */
export function catalogFromEnvelope(env: Record<string, unknown>): CatalogPackage {
  const body = isObject(env.body) ? env.body : {}
  const version = typeof env.packageVersion === `string` ? env.packageVersion : `0.0.0`
  const out: Record<string, unknown> = {
    kind: CATALOG_KIND,
    id: catalogExtensionId(String(env.id), majorOf(version)),
    name: typeof env.name === `string` ? env.name : String(env.id),
    version: version.replace(/-.*$/, ``),
    extends: CORE_CATALOG_ID,
    components: isObject(body.components) ? body.components : {},
  }
  for (const key of [`macros`, `enums`, `defs`, `instructions`]) if (body[key] !== undefined) out[key] = body[key]
  const uses = Array.isArray(env.uses) ? (env.uses as EnvelopeUse[]).filter((u) => isObject(u) && u.kind === `catalog`) : []
  if (uses.length > 0) out.uses = uses.map((u) => ({ id: catalogExtensionId(u.id, u.major), version: `${u.major}.0.0` }))
  out.hash = catalogHash(out)
  return out as unknown as CatalogPackage
}

export type CatalogResolution =
  | { ok: true; catalogs: CatalogPackage[]; extensions: { id: string; version: string; hash: string }[]; theme?: unknown }
  | { refused: string; detail?: string }

/** #VAPP-316: an app envelope's catalogs. `installed` = the catalog envelopes
 *  this host has (v1: the app's own `body.catalogs`): each loads
 *  (`checkEnvelope`, kind `catalog`) and carries its content address
 *  (`hash` = `envelopeHash`, refused `catalogHash` otherwise), and every
 *  catalog `uses` pin of the app and of each catalog names one of them with
 *  that hash and major (`checkUses`). The result is what the screens' package
 *  carries: `catalogs` (the used ones and what they use, in `installed`
 *  order), their `extensions` pins, and the first used catalog's `theme`. */
export function resolveCatalogUses(app: Record<string, unknown>, installed: readonly unknown[]): CatalogResolution {
  const envs: Record<string, unknown>[] = []
  for (const env of installed) {
    if (!isObject(env)) return { refused: `catalogs` }
    const check = checkEnvelope(env)
    if (`refused` in check) return { refused: `catalogs`, detail: `${String(env.id)}: ${check.refused}` }
    if (env.kind !== CATALOG_KIND) return { refused: `catalogs`, detail: `${String(env.id)}: kind` }
    if (env.hash !== envelopeHash(env)) return { refused: `catalogHash`, detail: String(env.id) }
    envs.push(env)
  }
  const pinned = (e: Record<string, unknown>) => (Array.isArray(e.uses) ? (e.uses as EnvelopeUse[]).filter((u) => u.kind === `catalog`) : [])
  const list = envs.map((e) => ({ kind: String(e.kind), id: String(e.id), packageVersion: String(e.packageVersion), hash: String(e.hash) }))
  for (const e of [app, ...envs]) {
    const check = checkUses({ uses: pinned(e) }, list)
    if (`refused` in check) return check
  }
  // What the app uses, transitively, in `installed` order.
  const wanted = new Set<string>()
  const visit = (e: Record<string, unknown>) => {
    for (const u of pinned(e)) {
      if (wanted.has(u.id)) continue
      wanted.add(u.id)
      const dep = envs.find((x) => x.id === u.id)
      if (dep) visit(dep)
    }
  }
  visit(app)
  const used = envs.filter((e) => wanted.has(String(e.id)))
  const catalogs = used.map(catalogFromEnvelope)
  const extensions = pinned(app).map((u) => {
    const c = catalogs.find((x) => x.id === catalogExtensionId(u.id, u.major))!
    return { id: c.id, version: c.version, hash: c.hash }
  })
  const themed = used.find((e) => isObject(e.body) && e.body.theme !== undefined)
  return { ok: true, catalogs, extensions, ...(themed ? { theme: (themed.body as Record<string, unknown>).theme } : {}) }
}
