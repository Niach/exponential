// #EXP-2744: THE sessions collection the app reads is one view over two
// synced ones:
// * the ROOTS (`session-roots`), synced whole and kept on disk;
// * the CHILDREN, loaded on demand from `sessions` (the live ones at start,
//   a tree when its chat opens, a row a link names: `lib/session-children`).
// A row is in the view while either source holds it (a root also streams
// into the children's collection once it changes: the same row, whichever
// wrote last). Readers keep `sessionCollection.get`, its live queries and
// `utils.awaitTxId` as before; a reader of ended children loads them first.

interface ChangeLike<T> {
  type: `insert` | `update` | `delete`
  key: string | number
  value: T
}

/** What the view reads of a source collection. */
export interface UnionSource<T> {
  get: (key: string) => T | undefined
  values: () => Iterable<T>
  subscribeChanges: (
    callback: (changes: ChangeLike<T>[]) => void,
    options?: { includeInitialState?: boolean }
  ) => { unsubscribe: () => void }
}

interface SyncParams<T> {
  begin: () => void
  write: (message: { type: `insert` | `update`; value: T } | { type: `delete`; key: string }) => void
  commit: () => unknown
  markReady: () => void
}

/** A row as its source hands it out, without TanStack DB's `$` virtual
 *  props (they belong to the collection a row is read from). */
function plain<T extends object>(row: T): T {
  let copy: Record<string, unknown> | null = null
  for (const key of Object.keys(row)) {
    if (!key.startsWith(`$`)) continue
    copy ??= { ...(row as Record<string, unknown>) }
    delete copy[key]
  }
  return (copy ?? row) as T
}

/**
 * The view's sync: every row of `eager` (its initial state included) and of
 * `onDemand` (only what its own readers loaded: subscribing here never asks
 * it for rows), ready once `ready` resolves (the eager source's first fill).
 */
export function unionSync<T extends object>(
  eager: UnionSource<T>,
  onDemand: UnionSource<T>,
  getKey: (row: T) => string,
  ready: () => Promise<unknown>
) {
  return (params: SyncParams<T>) => {
    const { begin, write, commit, markReady } = params
    const present = new Set<string>()
    let open = true
    const upsert = (row: T) => {
      const key = getKey(row)
      write({ type: present.has(key) ? `update` : `insert`, value: plain(row) })
      present.add(key)
    }
    const apply = (changes: ChangeLike<T>[]) => {
      if (!open || changes.length === 0) return
      begin()
      for (const change of changes) {
        const key = String(change.key)
        if (change.type !== `delete`) {
          upsert(change.value)
          continue
        }
        // Gone from one source: still the other's row?
        const kept = eager.get(key) ?? onDemand.get(key)
        if (kept) upsert(kept)
        else if (present.delete(key)) write({ type: `delete`, key })
      }
      commit()
    }
    const subscriptions = [eager.subscribeChanges(apply, { includeInitialState: true })]
    // What the on-demand source holds already (its subscription below only
    // carries changes from here on).
    const held = [...onDemand.values()]
    if (held.length > 0) {
      begin()
      for (const row of held) upsert(row)
      commit()
    }
    subscriptions.push(onDemand.subscribeChanges(apply, { includeInitialState: false }))
    void ready().then(
      () => open && markReady(),
      () => open && markReady()
    )
    return () => {
      open = false
      for (const subscription of subscriptions) subscription.unsubscribe()
    }
  }
}
