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

/** #EXP-2422: modules no page may load before its own chunk: each pulled
 *  0.3–2 MB into the entry chunk every page loads (/auth/login and share
 *  links included) for a constant, a context or a page title. */
export const entryHeavyModules = [
  `/packages/exponential-ui-react/src/index.ts`,
  `/packages/exponential-ui/src/index.ts`,
  `/packages/exponential-ui/src/host/runtime.ts`,
  `/packages/etalk/fixtures/`,
  `/packages/domain-contract/src/session-tree.ts`,
  `/packages/domain-contract/src/agent-settings.ts`,
  `/packages/domain-contract/src/apps.ts`,
  `/packages/domain-contract/src/needs-you.ts`,
  `/apps/web/src/hooks/use-session-tree.ts`,
  `/apps/web/src/lib/app-link.ts`,
] as const

/** #EXP-2422: the entry chunk and its static imports (what the root route
 *  preloads on EVERY page), minified bytes. 2026-12-12: 3.62 MB before the
 *  split, ≈1.5 MB after; the rest is React, the router, the auth client and
 *  the sync layer every app page starts with. */
export const ENTRY_BUDGET_BYTES = 1_800_000

interface ChunkLike {
  type: string
  fileName: string
  isEntry?: boolean
  imports?: readonly string[]
  moduleIds?: readonly string[]
  code?: string
}

/** The entry chunks' static closure: its files, bytes and module ids. */
export function entryClosure(bundle: Record<string, ChunkLike>): { files: string[]; bytes: number; moduleIds: string[] } {
  const chunks = Object.values(bundle).filter((output) => output.type === `chunk`)
  const byFile = new Map(chunks.map((chunk) => [chunk.fileName, chunk]))
  const seen = new Set<string>()
  const queue = chunks.filter((chunk) => chunk.isEntry).map((chunk) => chunk.fileName)
  while (queue.length > 0) {
    const file = queue.pop()!
    if (seen.has(file) || !byFile.has(file)) continue
    seen.add(file)
    queue.push(...(byFile.get(file)!.imports ?? []))
  }
  const files = [...seen].sort()
  return {
    files,
    bytes: files.reduce((sum, file) => sum + (byFile.get(file)!.code?.length ?? 0), 0),
    moduleIds: files.flatMap((file) => [...(byFile.get(file)!.moduleIds ?? [])]),
  }
}

/** What is wrong with the entry closure (empty = fine). */
export function entryProblems(bundle: Record<string, ChunkLike>, budget = ENTRY_BUDGET_BYTES): string[] {
  const closure = entryClosure(bundle)
  const problems: string[] = []
  for (const id of closure.moduleIds) {
    const path = id.replaceAll(`\\`, `/`)
    const heavy = entryHeavyModules.find((pattern) => path.includes(pattern))
    if (heavy) problems.push(`${heavy} is in the entry chunk (${path})`)
  }
  if (closure.bytes > budget) problems.push(`the entry chunk and its static imports are ${closure.bytes} B, over the budget of ${budget} B`)
  return problems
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
      // #EXP-2422: what every page loads first.
      const entry = entryProblems(bundle as Record<string, ChunkLike>)
      if (entry.length > 0) {
        const chain = (pattern: string) => {
          const id = Object.values(bundle).flatMap((output) => (output.type === `chunk` ? output.moduleIds : [])).find((moduleId) => moduleId.replaceAll(`\\`, `/`).includes(pattern))
          return id ? importerChain(id, (moduleId) => this.getModuleInfo(moduleId)?.importers).map((path) => path.replace(/^.*\/(apps|packages|node_modules)\//, `$1/`)).join(` ← `) : ``
        }
        this.error(
          `#EXP-2422: the entry chunk (every page, /auth/login included) carries what only a page needs. Import it from a lean module (lib/route-copy.ts, a subpath) or \`import()\` it.\n${entry.map((problem) => { const heavy = entryHeavyModules.find((pattern) => problem.startsWith(pattern)); return heavy ? `${problem}\n  via ${chain(heavy)}` : problem }).join(`\n`)}`
        )
      }
    },
  }
}
