import { useEffect, useMemo, useState } from "react"
import { and, eq, isNull, useLiveQuery } from "@tanstack/react-db"
import type { DesignSystemDocument } from "@exp/domain-contract/design-systems"
import { listRows, type DesignSystemVersionPick } from "@exp/domain-contract/design-system-pages"
import { designSystemCollection, designSystemDefaultCollection, designSystemVersionCollection } from "@/lib/collections"
import { trpc } from "@/lib/trpc-client"
import { SKIP_ERROR_TOAST } from "@/lib/action-error"

// #EXP-2329 (fixtures/design-system-pages.json): a team's DESIGN SYSTEMS off
// the three synced shapes (the draft rides along; a published document is
// tRPC `designSystems.get`).

export interface DesignSystemRow {
  id: string
  teamId: string
  name: string
  description: string
  draft: Record<string, unknown> | null
  revision: number
  publishedVersion: number
}

/** The team's systems as THE LIST's rows + the team default. */
export function useDesignSystems(teamId: string | null | undefined) {
  const { data, isReady } = useLiveQuery((query) =>
    teamId ? query.from({ d: designSystemCollection }).where(({ d }) => eq(d.teamId, teamId)) : undefined
  )
  const teamDefaultId = useTeamDefaultDesignSystem(teamId)
  const systems = (data ?? []) as unknown as DesignSystemRow[]
  const rows = useMemo(
    () =>
      listRows(
        systems.map((row) => ({
          id: row.id,
          name: row.name,
          description: row.description,
          publishedVersion: row.publishedVersion,
          hasDraft: row.draft !== null,
        })),
        teamDefaultId
      ),
    [systems, teamDefaultId]
  )
  return { rows, systems, teamDefaultId, isReady: Boolean(teamId) && isReady }
}

/** The team default's system id (null = none). */
export function useTeamDefaultDesignSystem(teamId: string | null | undefined): string | null {
  const { data } = useLiveQuery((query) =>
    teamId
      ? query
          .from({ d: designSystemDefaultCollection })
          .where(({ d }) => and(eq(d.teamId, teamId), isNull(d.repositoryId)))
      : undefined
  )
  return ((data?.[0] as { designSystemId?: string | null } | undefined)?.designSystemId ?? null) as string | null
}

/** One system's synced row (null while loading or gone). */
export function useDesignSystem(id: string | null | undefined) {
  const { data, isReady } = useLiveQuery((query) =>
    id ? query.from({ d: designSystemCollection }).where(({ d }) => eq(d.id, id)) : undefined
  )
  const { data: versionRows } = useLiveQuery((query) =>
    id ? query.from({ v: designSystemVersionCollection }).where(({ v }) => eq(v.designSystemId, id)) : undefined
  )
  return {
    system: ((data?.[0] as unknown as DesignSystemRow | undefined) ?? null) as DesignSystemRow | null,
    versionCount: versionRows?.length ?? 0,
    isReady: Boolean(id) && isReady,
  }
}

/** A version's document: the synced draft, or the published one fetched
 *  through `designSystems.get` (cached per id + number). */
const published = new Map<string, DesignSystemDocument>()
export function useDesignSystemDocument(system: DesignSystemRow | null, version: DesignSystemVersionPick | null) {
  const key = system && typeof version === `number` ? `${system.id}:${version}` : null
  const [fetched, setFetched] = useState<{ key: string; document: DesignSystemDocument | null; failed: boolean } | null>(null)
  useEffect(() => {
    if (!key || !system || typeof version !== `number`) return
    const hit = published.get(key)
    if (hit) {
      setFetched({ key, document: hit, failed: false })
      return
    }
    let live = true
    trpc.designSystems.get
      .query({ id: system.id, version }, SKIP_ERROR_TOAST)
      .then((result) => {
        published.set(key, result.document as DesignSystemDocument)
        if (live) setFetched({ key, document: result.document as DesignSystemDocument, failed: false })
      })
      .catch(() => live && setFetched({ key, document: null, failed: true }))
    return () => {
      live = false
    }
  }, [key, system, version])
  if (!system || version === null) return { document: null, loading: !system, failed: false }
  if (version === `draft`) return { document: system.draft as DesignSystemDocument | null, loading: false, failed: false }
  if (!fetched || fetched.key !== key) return { document: null, loading: true, failed: false }
  return { document: fetched.document, loading: false, failed: fetched.failed }
}
