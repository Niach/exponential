// #EXP-2245: an Electric collection whose rows live on disk: TanStack DB's
// persisted collection over the account's SQLite database (account.ts),
// configured the one way the app uses it (collections.ts `onDisk`).

import { persistedCollectionOptions, type PersistedCollectionPersistence } from "@tanstack/browser-db-sqlite-persistence"

/** What the Electric adapter keeps as its cursor. */
const RESUME_KEY = `electric:resume`
type ResumeAware = {
  markReady: () => void
  metadata?: { collection: { get: (key: string) => unknown } }
}

/**
 * The Electric sync as a persisted collection runs it: READY at once when
 * the store holds its cursor. The restored rows are complete as of that
 * cursor, an EMPTY collection included (the library's own `initialRender`
 * only vouches for a restore that holds a row, so a collection that is
 * legitimately empty would wait for the server, forever while offline). The
 * persisted wrapper still lets nothing through before its restore is done.
 * Everything else, the sync metadata included, passes through untouched.
 */
export function electricOnDisk<TSync extends { sync: (params: never) => unknown }>(source: TSync): TSync {
  const start = source.sync as unknown as (params: ResumeAware) => unknown
  const sync = (params: ResumeAware) => {
    const result = start(params)
    const cursor = params.metadata?.collection.get(RESUME_KEY) as { kind?: string } | undefined
    if (cursor?.kind === `resume`) params.markReady()
    return result
  }
  return { ...source, sync: sync as unknown as TSync[`sync`] }
}

/**
 * `options` (an `electricCollectionOptions` result) as a persisted
 * collection: restored from `persistence` and READY from it without waiting
 * for the network; `schemaVersion` names what its stored rows hold (another
 * value drops them and syncs afresh).
 */
export function onDiskOptions<TOptions>(options: TOptions, persistence: PersistedCollectionPersistence, schemaVersion: number): TOptions {
  const source = options as TOptions & { sync: { sync: (params: never) => unknown } }
  return persistedCollectionOptions({
    ...({ ...source, sync: electricOnDisk(source.sync) } as never as Parameters<typeof persistedCollectionOptions>[0]),
    persistence,
    schemaVersion,
    initialRender: { strategy: `network-first`, networkTimeoutMs: 0 },
  } as never) as never as TOptions
}
