// #EXP-2245: which `messages` subsets a chat still has to ask the server for.
//
// `messages` is ON DEMAND (#EXP-1380): every live query on it asks the
// Electric adapter for the rows its `where` names (`loadSubset`), and the
// adapter of TanStack DB 1.0 RC sends those requests ONE AFTER THE OTHER
// (one stream cursor per shape) and no longer skips a request another one
// covers. A chat open is several readers (the tree's newest page, the
// session's own newest page, the results' cards, each ordered page's
// follow-up "is there more" request), so it paid one round trip per reader,
// in a row, before its transcript showed.
//
// Most of those requests can bring nothing, and this sits in front of the
// adapter's `loadSubset` and answers a request itself when the rows it names
// are provably in the collection already (the shape's stream keeps them
// current from there):
//
// * a PAGE: a request that is nothing but `root_id = R` or
//   `session_id in (S…)` with a limit (no cursor) is sent with `PAGE_SLACK`
//   more rows than asked. Fewer rows than that came back: the scope is
//   COMPLETE, every row of it is here. Otherwise every row of the scope
//   NEWER than the oldest one that came back is here (its floor);
// * a request is COVERED when one of its conjuncts is a complete scope, or
//   its sessions all belong to complete trees, or it asks for message ids
//   that are all here;
// * the library's follow-up to an ordered page, "every row that ties with
//   the page's last one" (`created_at` within that row's millisecond), is
//   covered when that millisecond is newer than the scope's floor: this is
//   what the slack is for (a full page of 200 otherwise costs a second round
//   trip before the library shows its rows);
// * a session's own page is covered when its tree's page already holds that
//   many of its rows above the tree's floor (a chat without children: the
//   tree's page IS the session's);
// * a request that a page still in flight might cover waits for that page
//   instead of queueing its own.
//
// What is not provable is asked for as before. A must-refetch (the
// collection truncates) and a sync restart forget everything proven.

/** The slice of TanStack DB's query IR a `where` is made of. */
type Expression =
  | { type: `func`; name: string; args: readonly Expression[] }
  | { type: `ref`; path: readonly string[] }
  | { type: `val`; value: unknown }
  | { type: string }

/** The slice of `LoadSubsetOptions` read here. */
export interface SubsetDemand {
  where?: unknown
  limit?: number
  cursor?: unknown
  offset?: number
  refetch?: boolean
}

export interface SubsetScope {
  /** `root_id = <id>` is one of the conjuncts. */
  root?: string
  /** `session_id = <id>` / `session_id in (<ids>)` is one of them. */
  sessions?: string[]
  /** `id in (<ids>)` is one of them. */
  ids?: string[]
  /** `created_at >= <ms>` is one of them (a page's tie follow-up). */
  from?: number
  /** The `where` is exactly ONE of the above, nothing else. */
  pure: boolean
}

const isFunc = (node: Expression): node is Extract<Expression, { type: `func`; name: string }> =>
  node.type === `func` && Array.isArray((node as { args?: unknown }).args)

function conjuncts(node: Expression): Expression[] {
  if (isFunc(node) && node.name === `and`) return node.args.flatMap(conjuncts)
  return [node]
}

/** `[column, value]` of `column = value` / `column in (values)`. */
function columnTest(node: Expression): { column: string; values: unknown[] } | null {
  if (!isFunc(node) || node.args.length !== 2) return null
  if (node.name !== `eq` && node.name !== `in`) return null
  const [ref, value] = node.args as [{ type: string; path?: readonly string[] }, { type: string; value?: unknown }]
  if (ref.type !== `ref` || !ref.path || ref.path.length === 0 || value.type !== `val`) return null
  const column = ref.path[ref.path.length - 1]!
  if (node.name === `eq`) return { column, values: [value.value] }
  return Array.isArray(value.value) ? { column, values: value.value } : null
}

/** The epoch ms of a `created_at` value (a Date, or its ISO text). */
function ms(value: unknown): number | null {
  const at = value instanceof Date ? value.getTime() : typeof value === `string` ? Date.parse(value) : NaN
  return Number.isFinite(at) ? at : null
}

/** The ms of `created_at >= <value>`. */
function createdFrom(node: Expression): number | null {
  if (!isFunc(node) || node.name !== `gte` || node.args.length !== 2) return null
  const [ref, value] = node.args as [{ type: string; path?: readonly string[] }, { type: string; value?: unknown }]
  if (ref.type !== `ref` || ref.path?.[ref.path.length - 1] !== `createdAt` || value.type !== `val`) return null
  return ms(value.value)
}

const allStrings = (values: unknown[]): values is string[] =>
  values.length > 0 && values.every((value) => typeof value === `string`)

/** What a `where` on `messages` narrows by; null = nothing known here. */
export function subsetScope(where: unknown): SubsetScope | null {
  if (!where || typeof where !== `object`) return null
  const parts = conjuncts(where as Expression)
  const scope: SubsetScope = { pure: false }
  let known = 0
  for (const part of parts) {
    const from = createdFrom(part)
    if (from !== null) scope.from = Math.max(scope.from ?? from, from)
    const test = columnTest(part)
    if (!test || !allStrings(test.values)) continue
    if (test.column === `rootId` && test.values.length === 1 && !scope.root) scope.root = test.values[0]
    else if (test.column === `sessionId` && !scope.sessions) scope.sessions = [...test.values].sort()
    else if (test.column === `id` && !scope.ids) scope.ids = test.values
    else continue
    known += 1
  }
  if (known === 0) return null
  scope.pure = parts.length === 1
  return scope
}

type LoadSubset<TDemand extends SubsetDemand> = (demand: TDemand) => true | Promise<void>

/** How many more rows a page is asked with than the library asked for. */
export const PAGE_SLACK = 50

export interface SubsetCoverageSource {
  /** Every message in the collection. */
  rows: () => Iterable<{ rootId?: string | null; sessionId?: string | null; createdAt?: unknown }>
  /** Whether the message `id` is in the collection. */
  has: (id: string) => boolean
  /** The root of session `id`, if its row is known. */
  rootOf: (id: string) => string | null | undefined
}

export interface SubsetCoverage {
  /** `loadSubset` with the covered requests answered here. */
  wrap: <TDemand extends SubsetDemand>(forward: LoadSubset<TDemand>) => LoadSubset<TDemand>
  /** Forget what was proven (the rows went away). */
  reset: () => void
}

const rootKey = (id: string) => `root:${id}`
const sessionsKey = (ids: readonly string[]) => `sessions:${ids.join(`,`)}`

export function createSubsetCoverage(source: SubsetCoverageSource, slack: number = PAGE_SLACK): SubsetCoverage {
  /** The scopes whose every row is in the collection. */
  const complete = new Set<string>()
  /** Scope → its floor: every row of it newer than this ms is here. */
  const floors = new Map<string, number>()
  /** The pages in flight. */
  const pending = new Map<string, Promise<void>>()
  /** Ids that are a tree's root: a message here names them as its root. */
  const roots = new Set<string>()
  let generation = 0

  /** A root session's own id is its tree's (`root_id = id`), so a session
   *  whose row is not here yet is still placed once its tree's rows are. */
  const rootOf = (id: string): string | undefined => {
    const known = source.rootOf(id)
    return typeof known === `string` ? known : roots.has(id) ? id : undefined
  }

  /** The ONE tree every session belongs to, if known. */
  const treeOf = (sessions: readonly string[]): string | undefined => {
    const first = rootOf(sessions[0]!)
    return first !== undefined && sessions.every((id) => rootOf(id) === first) ? first : undefined
  }

  /** Every session's tree is known and complete. */
  const treesComplete = (sessions: readonly string[]): boolean =>
    sessions.every((id) => {
      const root = rootOf(id)
      return root !== undefined && complete.has(rootKey(root))
    })

  /** When each of the scope's rows here was created (null = unreadable). */
  const times = (scope: SubsetScope): (number | null)[] => {
    const sessions = scope.root ? null : new Set(scope.sessions)
    const found: (number | null)[] = []
    for (const row of source.rows()) {
      if (sessions ? typeof row.sessionId === `string` && sessions.has(row.sessionId) : row.rootId === scope.root) found.push(ms(row.createdAt))
    }
    return found
  }

  /** How many of the scope's rows here are newer than `after` ms. */
  const newerThan = (scope: SubsetScope, after: number): number => times(scope).filter((at) => at !== null && at > after).length

  /** The floors that hold for every row of `scope`: its own page's, its
   *  tree's page's. */
  const floorsOf = (scope: SubsetScope): number[] => {
    const keys: string[] = []
    if (scope.root) keys.push(rootKey(scope.root))
    if (scope.sessions) {
      keys.push(sessionsKey(scope.sessions))
      const tree = treeOf(scope.sessions)
      if (tree !== undefined) keys.push(rootKey(tree))
    }
    return keys.map((key) => floors.get(key)).filter((floor): floor is number => floor !== undefined)
  }

  const covered = (scope: SubsetScope, demand: SubsetDemand): boolean => {
    if (scope.root !== undefined && complete.has(rootKey(scope.root))) return true
    if (scope.sessions !== undefined && (complete.has(sessionsKey(scope.sessions)) || treesComplete(scope.sessions))) return true
    if (scope.ids !== undefined && scope.ids.every((id) => source.has(id))) return true
    // A page's ties: rows no older than `from`, which is above a floor.
    if (scope.from !== undefined && floorsOf(scope).some((floor) => floor < scope.from!)) return true
    // A session's own page inside its tree's page.
    if (isPage(scope, demand) && scope.sessions) {
      const tree = treeOf(scope.sessions)
      const floor = tree === undefined ? undefined : floors.get(rootKey(tree))
      if (floor !== undefined && newerThan(scope, floor) >= demand.limit!) return true
    }
    return false
  }

  /** The pages in flight that could come to cover `scope`. */
  const waitsFor = (scope: SubsetScope): Promise<void>[] => {
    const keys = new Set<string>()
    if (scope.root) keys.add(rootKey(scope.root))
    if (scope.sessions) {
      keys.add(sessionsKey(scope.sessions))
      // A session that may itself be the root of a tree on its way.
      for (const id of scope.sessions) keys.add(rootKey(rootOf(id) ?? id))
    }
    return [...keys].map((key) => pending.get(key)).filter((wait): wait is Promise<void> => wait !== undefined)
  }

  const wrap =
    <TDemand extends SubsetDemand>(forward: LoadSubset<TDemand>): LoadSubset<TDemand> =>
    (demand) => {
      const scope = demand.refetch ? null : subsetScope(demand.where)
      if (!scope) return forward(demand)
      if (covered(scope, demand)) return true

      const run = (): true | Promise<void> => {
        const whole = scope.pure && !demand.cursor && !demand.offset && (scope.root ?? scope.sessions) !== undefined
        if (!whole) return forward(demand)
        const asked = demand.limit === undefined ? undefined : demand.limit + slack
        const result = forward(asked === undefined ? demand : { ...demand, limit: asked })
        const key = scope.root ? rootKey(scope.root) : sessionsKey(scope.sessions!)
        const at = generation
        const settle = () => {
          if (at !== generation) return
          const found = times(scope)
          if (scope.root && found.length > 0) roots.add(scope.root)
          if (asked === undefined || found.length < asked) {
            complete.add(key)
            return
          }
          // The answer was the `asked` newest rows of the scope, so every
          // row newer than the `asked`-th newest one here is here (other
          // requests may have brought older rows: they prove nothing).
          if (found.some((at) => at === null)) return
          const floor = (found as number[]).sort((left, right) => right - left)[asked - 1]!
          floors.set(key, Math.min(floors.get(key) ?? floor, floor))
        }
        if (result === true) {
          settle()
          return true
        }
        const tracked = result.then(settle).catch(() => undefined)
        pending.set(key, tracked)
        void tracked.finally(() => {
          if (pending.get(key) === tracked) pending.delete(key)
        })
        return result
      }

      const waits = waitsFor(scope)
      if (waits.length === 0) return run()
      const at = generation
      return Promise.all(waits).then(() => {
        if (at === generation && covered(scope, demand)) return
        const result = run()
        return result === true ? undefined : result
      })
    }

  return {
    wrap,
    reset: () => {
      complete.clear()
      floors.clear()
      roots.clear()
      pending.clear()
      generation += 1
    },
  }
}

/** A page: nothing but a scope, a limit, no cursor. */
function isPage(scope: SubsetScope, demand: SubsetDemand): boolean {
  return scope.pure && demand.limit !== undefined && !demand.cursor && !demand.offset
}

/** The slice of a collection's sync config wrapped here. */
type SyncParams = { collection: unknown; truncate: () => void }
type SyncResult = { loadSubset?: LoadSubset<SubsetDemand>; cleanup?: () => unknown } | void | (() => void)

/**
 * `config` (an on-demand Electric collection's options) with its
 * `loadSubset` behind a `createSubsetCoverage`. `sourceOf` reads the
 * collection the sync run belongs to.
 */
export function withSubsetCoverage<TConfig extends { sync: { sync: (params: never) => unknown } }>(
  config: TConfig,
  sourceOf: (collection: unknown) => SubsetCoverageSource
): TConfig {
  const inner = config.sync.sync as unknown as (params: SyncParams) => SyncResult
  const sync = (params: SyncParams): SyncResult => {
    const coverage = createSubsetCoverage(sourceOf(params.collection))
    const result = inner({
      ...params,
      truncate: () => {
        coverage.reset()
        params.truncate()
      },
    })
    if (!result || typeof result !== `object` || !result.loadSubset) return result
    const cleanup = result.cleanup
    return {
      ...result,
      loadSubset: coverage.wrap(result.loadSubset),
      ...(cleanup
        ? {
            cleanup: () => {
              coverage.reset()
              return cleanup()
            },
          }
        : {}),
    }
  }
  return { ...config, sync: { ...config.sync, sync } }
}
