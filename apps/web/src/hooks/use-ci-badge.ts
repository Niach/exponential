import { useMemo } from "react"
import { and, eq, inArray, useLiveQuery } from "@tanstack/react-db"
import { ciRunningJobs } from "@exp/domain-contract/ci-page"
import { ciJobCollection, ciRunCollection } from "@/lib/collections"

// #EXP-2665 (nav-badges.json destination `ci`, ci-page.json `ciRunningJobs`):
// the sidebar's CI badge = the jobs running right now, muted, none at 0
// (Danny: "a NON-yellow normal badge which shows the amount of currently
// running jobs"). It reads only the pending runs' ids and THEIR in-progress
// jobs (#EXP-2722, #EXP-2423: never a whole-table read of `ci_jobs`; no
// pending run = no jobs query at all), so a write to a finished run, a
// session or a PR never recomputes it.

export function useCiBadge(): { count: number; tone: `muted` } {
  const { data: live } = useLiveQuery((query) =>
    query
      .from({ r: ciRunCollection })
      .where(({ r }) => eq(r.state, `pending`))
      .select(({ r }) => ({ id: r.id }))
  )
  const runIds = useMemo(() => (live ?? []).map((run) => run.id).sort(), [live])
  const { data: running } = useLiveQuery((query) =>
    runIds.length > 0
      ? query
          .from({ j: ciJobCollection })
          .where(({ j }) => and(inArray(j.runId, runIds), eq(j.status, `in_progress`)))
          .select(({ j }) => ({ id: j.id, runId: j.runId }))
      : undefined
  )
  return useMemo(
    () =>
      ciRunningJobs({
        runs: runIds.map((id) => ({ id, state: `pending` })),
        jobs: (running ?? []).map((job) => ({ runId: job.runId, status: `in_progress` })),
      }),
    [runIds, running]
  )
}
