import { useEffect, useMemo, useState } from "react"
import { and, eq, isNull, useLiveQuery } from "@tanstack/react-db"
import { composerPick, type DesignSystemDocument, type RepositoryOverride } from "@exp/domain-contract/design-systems"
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

/** #EXP-2772 (design-systems.json `composerPick`): the New composer's Design
 *  pick of a new session: the team's published systems + None, opening on
 *  the repository's or team's default; `pick.send` = the start's
 *  `designSystemPick` (null = left out). A team change resets the pick. */
export function useComposerDesignPick(teamId: string | null | undefined, repositoryId: string | null | undefined) {
  const { systems } = useDesignSystems(teamId)
  const teamDefault = useTeamDefaultDesignSystem(teamId)
  const { data: overrideRows } = useLiveQuery((query) =>
    repositoryId
      ? query.from({ d: designSystemDefaultCollection }).where(({ d }) => eq(d.repositoryId, repositoryId))
      : undefined
  )
  const { data: pinnedVersions } = useLiveQuery((query) => {
    const override = overrideRows?.[0] as { versionId?: string | null } | undefined
    return override?.versionId
      ? query.from({ v: designSystemVersionCollection }).where(({ v }) => eq(v.id, override.versionId!))
      : undefined
  })
  const [picked, setPickedState] = useState<{ teamId: string | null | undefined; value: string } | null>(null)
  const override = overrideRows?.[0] as { state: string; designSystemId: string | null } | undefined
  const pinned = pinnedVersions?.[0] as { number: number } | undefined
  const repository: RepositoryOverride | null = !override
    ? null
    : override.state === `none`
      ? { state: `none` }
      : override.state === `pinned`
        ? { state: `pinned`, designSystemId: override.designSystemId ?? ``, version: pinned?.number ?? 0 }
        : { state: `inherit` }
  const pick = composerPick({
    systems,
    teamDefault,
    repository,
    picked: picked && picked.teamId === teamId ? picked.value : null,
  })
  return { pick, setPicked: (value: string) => setPickedState({ teamId, value }) }
}

/** #EXP-2772 (composer-context-row.json `design`): a session's design
 *  system for its context row (tRPC `sessions.designSystem`; null = none or
 *  not readable). */
export function useSessionDesignSystem(sessionId: string | null | undefined, enabled = true) {
  const [state, setState] = useState<{ sessionId: string; designSystem: { id: string; name: string; version: number } | null } | null>(null)
  useEffect(() => {
    if (!enabled || !sessionId) return
    let active = true
    trpc.sessions.designSystem
      .query({ sessionId }, SKIP_ERROR_TOAST)
      .then((result) => active && setState({ sessionId, designSystem: result.designSystem }))
      .catch(() => undefined)
    return () => {
      active = false
    }
  }, [enabled, sessionId])
  return enabled && state && state.sessionId === sessionId ? state.designSystem : null
}
