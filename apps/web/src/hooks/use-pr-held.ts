import { useMemo } from "react"
import { and, eq, inArray, useLiveQuery } from "@tanstack/react-db"
import { prHeld, type CiHeld } from "@exp/domain-contract/pr-checks"
import { ciJobCollection, ciRunCollection } from "@/lib/collections"

/** #EXP-2512 (pr-checks.json HELD `prHeld`): the PR's wait on a runner that
 *  declined its job (a game, a full-screen app, an update), from the synced
 *  CI runs + jobs: `checks` = its own pending runs, `testing` = its train's. */
export function usePrHeld(pr: { id: string; mergeTrainId?: string | null }, state: string): CiHeld | null {
  const trainId = state === `testing` ? (pr.mergeTrainId ?? null) : null
  const active = state === `checks` || trainId !== null
  const { data: runs } = useLiveQuery(
    (q) =>
      !active
        ? undefined
        : trainId
          ? q.from({ r: ciRunCollection }).where(({ r }) => eq(r.mergeTrainId, trainId))
          : q.from({ r: ciRunCollection }).where(({ r }) => and(eq(r.pullRequestId, pr.id), eq(r.state, `pending`)))
  )
  const runIds = useMemo(
    () =>
      [...(runs ?? [])]
        .sort((a, b) => String(b.createdAt).localeCompare(String(a.createdAt)))
        .map((run) => run.id),
    [runs]
  )
  const { data: jobs } = useLiveQuery(
    (q) =>
      runIds.length > 0
        ? q.from({ j: ciJobCollection }).where(({ j }) => and(inArray(j.runId, runIds), eq(j.status, `queued`)))
        : undefined
  )
  return useMemo(() => {
    if (!active) return null
    const byId = new Map((runs ?? []).map((run) => [run.id, run]))
    return prHeld(
      { state, pullRequestId: pr.id, mergeTrainId: pr.mergeTrainId ?? null },
      runIds.map((id) => byId.get(id)!).filter(Boolean),
      (jobs ?? []).map((job) => ({
        runId: job.runId,
        status: String(job.status),
        position: job.position,
        heldBy: job.heldBy ?? null,
        heldReason: job.heldReason ?? null,
      }))
    )
  }, [active, state, pr.id, pr.mergeTrainId, runs, runIds, jobs])
}
