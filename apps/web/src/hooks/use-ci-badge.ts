import { useMemo } from "react"
import { inArray, or, useLiveQuery } from "@tanstack/react-db"
import { ciBadge, type CiPageRun } from "@exp/domain-contract/ci-page"
import {
  ciJobCollection,
  ciRunCollection,
  mergeTrainEventCollection,
  pullRequestCollection,
  sessionCollection,
} from "@/lib/collections"
import { toCiPageJob, toCiPagePr, toCiPageRun, toCiPageTrainEvent, useCiRepos } from "@/hooks/use-ci-page"
import { ciBadgeDecidingRuns, RELEASE_TRIGGERS } from "@/lib/ci-badge"

// #EXP-2423 (perf audit item 4): the sidebar's CI row is on every page. It
// used to build the CI page's whole input (every run, job, PR, session,
// device, user, train and train event) and re-run `ciBadge` on any write to
// any of them: every agent message (a session's digest) and every CI tick.
// The badge now reads only what can change its count (lib/ci-badge.ts):
// the open PRs, their root sessions' starters, those PRs' merge queue
// events, the PR + release runs, and the jobs of the runs that decide.

const OPEN_STATES = [`open`, `draft`]
const NEEDS_EVENT_KINDS = [`conflict`, `held`, `failing`]

/** A stable key for a set of ids (a memo dependency that only moves when
 *  the set does). */
const keyOf = (ids: Iterable<string>) => [...new Set(ids)].sort().join(`,`)

/** nav-badges.json destination `ci` (#EXP-2247: the CI page's Needs you
 *  rows, none = no badge). */
export function useCiBadge(viewerId: string): { count: number; tone: `attention` } {
  const repos = useCiRepos()

  const { data: openPrRows } = useLiveQuery((query) =>
    query.from({ p: pullRequestCollection }).where(({ p }) => inArray(p.state, OPEN_STATES))
  )
  const rootKey = keyOf((openPrRows ?? []).flatMap((pr) => (pr.rootSessionId ? [pr.rootSessionId] : [])))
  // Only the starter matters: a digest or status write on a session never
  // moves the key below.
  const { data: roots } = useLiveQuery(
    (query) =>
      rootKey === ``
        ? undefined
        : query
            .from({ s: sessionCollection })
            .where(({ s }) => inArray(s.id, rootKey.split(`,`)))
            .select(({ s }) => ({ id: s.id, userId: s.userId }))
  )
  const mineKey = keyOf((roots ?? []).flatMap((s) => (s.userId === viewerId ? [s.id] : [])))

  const pullRequests = useMemo(() => {
    const mine = new Set(mineKey === `` ? [] : mineKey.split(`,`))
    return (openPrRows ?? []).filter((pr) => pr.rootSessionId != null && mine.has(pr.rootSessionId)).map(toCiPagePr)
  }, [openPrRows, mineKey])
  const prKey = keyOf(pullRequests.map((pr) => pr.id))

  const { data: eventRows } = useLiveQuery(
    (query) =>
      prKey === ``
        ? undefined
        : query
            .from({ e: mergeTrainEventCollection })
            .where(({ e }) => inArray(e.pullRequestId, prKey.split(`,`)))
            .where(({ e }) => inArray(e.kind, NEEDS_EVENT_KINDS))
  )

  const { data: runRows } = useLiveQuery(
    (query) =>
      query
        .from({ r: ciRunCollection })
        .where(({ r }) =>
          prKey === ``
            ? inArray(r.trigger, [...RELEASE_TRIGGERS])
            : or(inArray(r.trigger, [...RELEASE_TRIGGERS]), inArray(r.pullRequestId, prKey.split(`,`)))
        )
  )
  const runs = useMemo<CiPageRun[]>(() => {
    const prIds = new Set(prKey === `` ? [] : prKey.split(`,`))
    return ciBadgeDecidingRuns((runRows ?? []).map(toCiPageRun), prIds, repos)
  }, [runRows, prKey, repos])
  const runKey = keyOf(runs.map((run) => run.id))

  const { data: jobRows } = useLiveQuery(
    (query) =>
      runKey === `` ? undefined : query.from({ j: ciJobCollection }).where(({ j }) => inArray(j.runId, runKey.split(`,`)))
  )

  return useMemo(
    () =>
      ciBadge({
        viewerId,
        repos,
        pullRequests,
        sessions: (mineKey === `` ? [] : mineKey.split(`,`)).map((id) => ({ id, userId: viewerId })),
        trainEvents: (eventRows ?? []).map(toCiPageTrainEvent),
        runs,
        jobs: (jobRows ?? []).map(toCiPageJob),
      }),
    [viewerId, repos, pullRequests, mineKey, eventRows, runs, jobRows]
  )
}
