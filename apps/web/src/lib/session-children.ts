// #EXP-2744: the child sessions a screen reads beyond the live ones (the
// view holds the roots and the live children: `lib/collections.ts`). Each
// hook keeps its rows loaded while it is mounted; the view
// (`sessionCollection`) then holds them like any other row.

import { useEffect, useState } from "react"
import { eq, inArray, useLiveQuery } from "@tanstack/react-db"
import { sessionChildCollection, sessionRootCollection } from "@/lib/collections"
import { sharedLiveQuery } from "@/lib/shared-live-query"

/** The ids worth asking the children's shape for: not a root this page
 *  already holds (those never come from there). Sorted, so the same set is
 *  the same request. */
export function childIdsToLoad(ids: readonly (string | null | undefined)[], isRoot: (id: string) => boolean): string[] {
  return [...new Set(ids.filter((id): id is string => Boolean(id) && !isRoot(id as string)))].sort()
}

/** The shared live query of `rootId`'s children: a chat's screen and its
 *  route's loader ask the same subset once, and a chat reopened within
 *  `SHARED_GC_MS` loads nothing again. */
function treeChildren(rootId: string) {
  return sharedLiveQuery(`session-tree:${rootId}`, (query) =>
    query.from({ children: sessionChildCollection }).where(({ children }) => eq(children.rootId, rootId))
  )
}

/** Starts loading `rootId`'s tree (a chat's URL is known: the route's
 *  loader). A child's id loads its own tree once its row is here. */
export function preloadSessionTree(rootId: string): void {
  if (typeof window === `undefined`) return
  void treeChildren(rootId).preload().catch(() => undefined)
}

/** Loads every session of `rootId`'s tree; true once they are here. */
export function useSessionTreeLoad(rootId: string | null | undefined): boolean {
  const { isReady } = useLiveQuery(() => (rootId ? treeChildren(rootId) : undefined))
  return !rootId || isReady
}

/** Loads the sessions `ids` names (a link's, a card's, an author's); true
 *  once they are here. */
export function useSessionRowsLoad(ids: readonly (string | null | undefined)[]): boolean {
  // Until the roots are here every id looks like a child's: wait for them.
  const rootsReady = useRootsReady()
  const wanted = rootsReady ? childIdsToLoad(ids, (id) => sessionRootCollection.has(id)) : []
  const { isReady } = useLiveQuery(
    (query) =>
      wanted.length > 0
        ? query.from({ children: sessionChildCollection }).where(({ children }) => inArray(children.id, wanted))
        : undefined
  )
  return rootsReady && (wanted.length === 0 || isReady)
}

/** The roots' first fill is in (from disk or the server). */
function useRootsReady(): boolean {
  const [ready, setReady] = useState(() => sessionRootCollection.isReady())
  useEffect(() => {
    if (ready) return
    let live = true
    sessionRootCollection.onFirstReady(() => live && setReady(true))
    return () => {
      live = false
    }
  }, [ready])
  return ready
}
