import { useMemo } from "react"
import { eq, useLiveQuery } from "@tanstack/react-db"
import { ciRunningJobs } from "@exp/domain-contract/ci-page"
import { ciJobCollection, ciRunCollection } from "@/lib/collections"

// #EXP-2665 (nav-badges.json destination `ci`, ci-page.json `ciRunningJobs`):
// the sidebar's CI badge = the jobs running right now, muted, none at 0
// (Danny: "a NON-yellow normal badge which shows the amount of currently
// running jobs"). It reads only the pending runs' ids and the in-progress
// jobs, so a write to a finished run, a session or a PR never recomputes it.

export function useCiBadge(): { count: number; tone: `muted` } {
  const { data: live } = useLiveQuery((query) =>
    query
      .from({ r: ciRunCollection })
      .where(({ r }) => eq(r.state, `pending`))
      .select(({ r }) => ({ id: r.id }))
  )
  const { data: running } = useLiveQuery((query) =>
    query
      .from({ j: ciJobCollection })
      .where(({ j }) => eq(j.status, `in_progress`))
      .select(({ j }) => ({ id: j.id, runId: j.runId }))
  )
  return useMemo(
    () =>
      ciRunningJobs({
        runs: (live ?? []).map((run) => ({ id: run.id, state: `pending` })),
        jobs: (running ?? []).map((job) => ({ runId: job.runId, status: `in_progress` })),
      }),
    [live, running]
  )
}
