// VAPP-85: the catalog as data. `catalog/core.catalog.json` is the source;
// this module loads it, names the catalog ids and answers lookups across the
// core plus any registered extensions. VAPP-106: what loads here is the
// RUNTIME catalog `generated/core.runtime.json` (the source minus every
// description, example and `$comment`), what a renderer needs and nothing a
// model reads; `src/catalog.described.ts` attaches the text for the prompt,
// the schema emitter and the docs.

import coreJson from "../generated/core.runtime.json" with { type: "json" }
import tokensJson from "../catalog/tokens.json" with { type: "json" }
import basicMapJson from "../catalog/basic-map.json" with { type: "json" }
import macrosJson from "../catalog/macros.json" with { type: "json" }
import { A2UI_VERSION as GENERATED_A2UI_VERSION } from "./catalog.generated"
import type {
  CatalogSource,
  ComponentDef,
  DefSchema,
  ExtensionDef,
  MacroDef,
} from "./types"

/** The runtime catalog: no descriptions or examples until `describeCatalog()`
 *  (src/catalog.described.ts; the `./prompt` and `./schema` entries) attaches them. */
export const coreCatalog = coreJson as unknown as CatalogSource

/** `https://ui.exponential.at/catalogs/core/v1` */
export const CORE_CATALOG_ID: string = coreCatalog.id
/** The prompt-sized subset: the app-shaped vocabulary (no overlays, media,
 *  Chart, data tables or the rarer controls). A lite surface is a valid core
 *  surface, so it is a second id over the same definitions. */
export const CORE_LITE_CATALOG_ID: string = coreCatalog.liteId
/** #CHRM-4: the micro profile (a microcontroller screen, the ARC), a third id
 *  over the same definitions: `coreCatalog.micro.components`. Not in
 *  `SUPPORTED_CATALOG_IDS`: only a micro host offers it. */
export const CORE_MICRO_CATALOG_ID: string = coreCatalog.micro.id
/** The vendored A2UI basic catalog (vendor/a2ui/v1_0). */
export const A2UI_BASIC_CATALOG_ID: string = basicMapJson.from
/** The A2UI wire `version` (round 9: `"1.0"`, generated from catalog/host.json `a2uiVersion`). */
export const A2UI_VERSION: string = GENERATED_A2UI_VERSION
/** What a client sends as `supportedCatalogIds`. */
export const SUPPORTED_CATALOG_IDS: readonly string[] = [
  CORE_CATALOG_ID,
  CORE_LITE_CATALOG_ID,
  A2UI_BASIC_CATALOG_ID,
]
export const UNKNOWN_COMPONENT: string = coreCatalog.unknownComponent

export const coreMacros = macrosJson.macros as unknown as Record<
  string,
  MacroDef
>

/** Token groups → names, flattened (`type.size`, not a nested object), so a
 *  reference `$<group>.<name>` resolves by one lookup. */
export const TOKEN_GROUPS: Record<string, readonly string[]> = (() => {
  const out: Record<string, readonly string[]> = {}
  for (const [group, value] of Object.entries(tokensJson)) {
    if (group.startsWith(`$`)) continue
    if (Array.isArray(value)) out[group] = value
    else
      for (const [sub, names] of Object.entries(value as Record<string, string[]>))
        out[`${group}.${sub}`] = names
  }
  return out
})()

const TOKEN_REF = /^\$([a-z][a-zA-Z0-9]*(?:\.[a-z][a-zA-Z0-9]*)*)\.([a-zA-Z0-9]+)$/

/** `$spacing.md` → `{ group: "spacing", name: "md" }`, or null when it is not
 *  a well-formed reference. */
export function parseTokenRef(
  value: unknown
): { group: string; name: string } | null {
  if (typeof value !== `string`) return null
  const match = TOKEN_REF.exec(value)
  if (!match) return null
  return { group: match[1], name: match[2] }
}

/** True when the reference names a token group AND a name in it. */
export function isKnownToken(value: unknown): boolean {
  const ref = parseTokenRef(value)
  return ref !== null && (TOKEN_GROUPS[ref.group]?.includes(ref.name) ?? false)
}

export interface CatalogView {
  components: Record<string, ComponentDef>
  enums: Record<string, readonly string[]>
  defs: Record<string, DefSchema>
  macros: Record<string, MacroDef>
}

/** A prototype-less copy of a table: a lookup by an agent-chosen name
 *  (`constructor`, `__proto__`, `valueOf`) finds nothing instead of
 *  `Object.prototype`'s members (VAPP-107, property-tested). */
function ownTable<T>(source: Record<string, T>): Record<string, T> {
  return Object.assign(Object.create(null) as Record<string, T>, source)
}

/** The core merged with the given extensions. Extension names never shadow a
 *  core name (defineExtension refuses that), so a plain spread is exact. */
export function catalogView(extensions: readonly ExtensionDef[] = []): CatalogView {
  const view: CatalogView = {
    components: ownTable(coreCatalog.components),
    enums: ownTable(coreCatalog.enums),
    defs: ownTable(coreCatalog.defs),
    macros: ownTable(coreMacros),
  }
  for (const ext of extensions) {
    Object.assign(view.components, ext.components)
    Object.assign(view.enums, ext.enums ?? {})
    Object.assign(view.defs, ext.defs ?? {})
    Object.assign(view.macros, ext.macros ?? {})
  }
  return view
}

let coreView: CatalogView | undefined
const views = new WeakMap<readonly ExtensionDef[], CatalogView>()

/** `catalogView`, built once per extension list and SHARED (VAPP-152: the
 *  reducer and the macro expander asked for a fresh copy of every table on
 *  each streamed `updateComponents`). Read-only; an empty list is the
 *  core's. */
export function sharedCatalogView(extensions: readonly ExtensionDef[] = []): CatalogView {
  if (extensions.length === 0) return (coreView ??= catalogView())
  let view = views.get(extensions)
  if (!view) views.set(extensions, (view = catalogView(extensions)))
  return view
}

export function componentDef(
  name: string,
  extensions: readonly ExtensionDef[] = []
): ComponentDef | undefined {
  return catalogView(extensions).components[name]
}

/** True for a component a model is offered: anything but the hidden
 *  placeholder. */
export function isOffered(def: ComponentDef): boolean {
  return !def.hidden
}

/** Component names in source order, optionally the lite subset, never the
 *  hidden placeholder. */
export function componentNames(options: { lite?: boolean } = {}): string[] {
  return Object.entries(coreCatalog.components)
    .filter(([, def]) => isOffered(def) && (!options.lite || def.lite))
    .map(([name]) => name)
}

/** #CHRM-4: the core-micro names, in the profile's order. */
export function coreMicro(): string[] {
  return Object.keys(coreCatalog.micro.components)
}

/** The lite subset's names. */
export function coreLite(): string[] {
  return componentNames({ lite: true })
}
