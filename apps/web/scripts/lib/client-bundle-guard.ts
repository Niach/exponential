import type { Plugin } from "vite"

/** #EXP-2467: packages that must never reach a browser chunk. The Drizzle
 *  tables and drizzle-zod cost every route 851 KB when `lib/collections.ts`
 *  read its row schemas through `@/db/schema`; client code reads
 *  `@exp/db-schema/rows` (generated from the tables, drizzle-free). */
export const serverOnlyPackages = [`drizzle-orm`, `drizzle-zod`] as const

/** The ids among `moduleIds` that belong to a server-only package. */
export function serverOnlyModules(moduleIds: Iterable<string>): string[] {
  const hits: string[] = []
  for (const id of moduleIds) {
    const path = id.replaceAll(`\\`, `/`)
    if (serverOnlyPackages.some((name) => path.includes(`/node_modules/${name}/`))) hits.push(id)
  }
  return hits
}

/** The shortest importer chain from `id` up to a module outside
 *  node_modules, plus the app file that imported it: the import to fix. */
export function importerChain(
  id: string,
  importersOf: (id: string) => readonly string[] | undefined
): string[] {
  const inApp = (path: string) => !path.includes(`/node_modules/`)
  const via = new Map<string, string>([[id, id]])
  const queue = [id]
  let found: string | undefined
  while (queue.length > 0 && !found) {
    const cur = queue.shift()!
    for (const importer of importersOf(cur) ?? []) {
      if (via.has(importer)) continue
      via.set(importer, cur)
      if (inApp(importer)) { found = importer; break }
      queue.push(importer)
    }
  }
  if (!found) return [id]
  const chain = [found]
  for (let cur = found; cur !== id; ) { cur = via.get(cur)!; chain.unshift(cur) }
  const next = (importersOf(found) ?? [])[0]
  if (next) chain.push(next)
  return chain
}

/** Fails the CLIENT build when a server-only package lands in a chunk. */
export function clientBundleGuard(): Plugin {
  return {
    name: `exp:client-bundle-guard`,
    apply: `build`,
    applyToEnvironment: (environment) => environment.name === `client`,
    generateBundle(_options, bundle) {
      const problems: string[] = []
      for (const output of Object.values(bundle)) {
        if (output.type !== `chunk`) continue
        const hits = serverOnlyModules(output.moduleIds)
        if (hits.length === 0) continue
        const chain = importerChain(hits[0]!, (id) => this.getModuleInfo(id)?.importers)
        problems.push(`${output.fileName}: ${hits.length} server-only module(s), via ${chain.map((path) => path.replace(/^.*\/node_modules\//, ``)).join(` ← `)}`)
      }
      if (problems.length > 0) {
        this.error(
          `#EXP-2467: ${serverOnlyPackages.join(`/`)} reached the client bundle. Import row schemas from @exp/db-schema/rows and types with \`import type\`.\n${problems.join(`\n`)}`
        )
      }
    },
  }
}
