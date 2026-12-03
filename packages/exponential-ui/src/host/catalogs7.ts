// #VAPP-316: format 7 catalogs (docs/package-format.md "Catalogs", Format 7):
// a catalog is its own envelope (kind `catalog`); an app pins it in `uses`
// and delivers it in `body.catalogs`. Kept out of `./catalogs` so the format 6
// entries (`@exponential_app/eui`, `/host`) do not carry the envelope reader;
// exported from `./package7`.

import { CORE_CATALOG_ID } from "../catalog"
import { CATALOG_KIND, catalogHash, type CatalogPackage } from "./catalogs"
import { checkEnvelope, checkUses, envelopeHash, type EnvelopeUse } from "./envelope"

const isObject = (v: unknown): v is Record<string, unknown> => !!v && typeof v === `object` && !Array.isArray(v)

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
