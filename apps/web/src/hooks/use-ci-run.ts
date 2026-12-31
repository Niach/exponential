import { useEffect, useMemo, useState } from "react"
import { eq, useLiveQuery } from "@tanstack/react-db"
import { CI_RUN_LIVE_TAIL_MS } from "@exp/domain-contract/ci-run"
import { ciRunContext } from "@exp/domain-contract/ci-page"
import {
  ciJobCollection,
  ciRunCollection,
  deviceCollection,
  mergeTrainCollection,
  mergeTrainEventCollection,
  pullRequestCollection,
  userCollection,
} from "@/lib/collections"
import { toCiPageJob, toCiPagePr, toCiPageRun, toCiPageTrain, toCiPageTrainEvent, useCiRepos } from "@/hooks/use-ci-page"
import { useIsTeamOwner } from "@/hooks/use-team-permissions"
import { useTeamRepos } from "@/hooks/use-team-repos"
import { appendLogChunk, EMPTY_LOG, type CiLogState, type CiRunModel } from "@/lib/ci-run-view"
import { trpc } from "@/lib/trpc-client"

// #EXP-1617 / #EXP-1804 (ci-run.json DATA): the run page's synced rows (the
// `ci_runs` row, its `ci_jobs`, the runner devices' labels) and the selected
// job's log, read on demand: once from 0, then from `nextOffset` every
// `liveTailMs` while not `complete`. #EXP-2724: the ci-jobs shape keeps only
// open jobs + the last 24–30 h, so a FINISHED run also reads `ci.runJobs`
// once and shows the union by id (a synced row wins).

const toIso = (value: Date | string | null | undefined): string | null =>
  value == null ? null : typeof value === `string` ? value : value.toISOString()

type ReadJob = Awaited<ReturnType<typeof trpc.ci.runJobs.query>>[`jobs`][number]

/** #EXP-2724: a finished run's jobs from the server, read once per run (a
 *  pending run's open jobs are all synced). */
function useReadJobs(runId: string | null | undefined, finished: boolean): ReadJob[] {
  const [read, setRead] = useState<{ runId: string; jobs: ReadJob[] } | null>(null)
  useEffect(() => {
    if (!runId || !finished) return
    let stopped = false
    trpc.ci.runJobs
      .query({ runId })
      .then((answer) => {
        if (!stopped) setRead({ runId, jobs: answer.jobs })
      })
      .catch((error) => console.warn(`[ci] run jobs read failed`, error))
    return () => {
      stopped = true
    }
  }, [runId, finished])
  return read && read.runId === runId ? read.jobs : EMPTY_JOBS
}

const EMPTY_JOBS: ReadJob[] = []

/** The run as the page reads it (null = not synced / not visible). */
export function useCiRun(runId: string | null | undefined): { model: CiRunModel | null; ready: boolean } {
  const { data: runs, isReady } = useLiveQuery(
    (query) => (runId ? query.from({ r: ciRunCollection }).where(({ r }) => eq(r.id, runId)) : undefined)
  )
  const { data: synced } = useLiveQuery(
    (query) => (runId ? query.from({ j: ciJobCollection }).where(({ j }) => eq(j.runId, runId)) : undefined)
  )
  const readJobs = useReadJobs(runId, Boolean(runs?.[0] && runs[0].state !== `pending`))
  const jobs = useMemo(() => {
    const live = synced ?? []
    if (readJobs.length === 0) return live
    const have = new Set(live.map((job) => job.id))
    return [...live, ...(readJobs.filter((job) => !have.has(job.id)) as unknown as typeof live)]
  }, [synced, readJobs])
  const { data: devices } = useLiveQuery((query) => query.from({ d: deviceCollection }))
  const run0 = runs?.[0]
  const repos = useTeamRepos(run0?.teamId)
  const prId = run0?.pullRequestId ?? null
  const { data: prs } = useLiveQuery(
    (query) => (prId ? query.from({ p: pullRequestCollection }).where(({ p }) => eq(p.id, prId)) : undefined)
  )
  // #EXP-2214 (ci-page.json `ciRunContext`): its kind, and a merge queue
  // run's train, the train's history and the repository's PRs.
  const ciRepos = useCiRepos()
  const trainId = run0?.mergeTrainId ?? null
  const repositoryId = run0?.repositoryId ?? null
  const { data: trains } = useLiveQuery(
    (query) => (trainId ? query.from({ t: mergeTrainCollection }).where(({ t }) => eq(t.id, trainId)) : undefined)
  )
  const { data: trainEvents } = useLiveQuery(
    (query) => (trainId ? query.from({ e: mergeTrainEventCollection }).where(({ e }) => eq(e.mergeTrainId, trainId)) : undefined)
  )
  const { data: repoPrs } = useLiveQuery(
    (query) => (trainId && repositoryId ? query.from({ p: pullRequestCollection }).where(({ p }) => eq(p.repositoryId, repositoryId)) : undefined)
  )
  const pr0 = prs?.[0]
  const firstById = pr0?.checksFirstAt ? (pr0.checksFirstBy ?? null) : null
  const { data: choosers } = useLiveQuery(
    (query) => (firstById ? query.from({ u: userCollection }).where(({ u }) => eq(u.id, firstById)) : undefined)
  )
  const isOwner = useIsTeamOwner(run0?.teamId)
  const authorId = run0?.createdByUserId ?? null
  const { data: authors } = useLiveQuery(
    (query) => (authorId ? query.from({ u: userCollection }).where(({ u }) => eq(u.id, authorId)) : undefined)
  )
  const model = useMemo<CiRunModel | null>(() => {
    const run = runs?.[0]
    if (!run) return null
    // #EXP-2994: only our own runners' order can be changed.
    const live = pr0 && (pr0.state === `open` || pr0.state === `draft`) && (run.provider ?? `exponential`) === `exponential` ? pr0 : null
    const first = live?.checksFirstAt ? { by: choosers?.[0]?.name ?? null } : null
    const labels = new Map((devices ?? []).map((device) => [device.id, device.label]))
    return {
      run: {
        id: run.id,
        number: run.number,
        name: run.name,
        state: run.state,
        conclusion: run.conclusion ?? null,
        error: run.error ?? null,
        sha: run.sha,
        startedAt: toIso(run.startedAt),
        completedAt: toIso(run.completedAt),
        createdAt: toIso(run.createdAt) ?? ``,
        title: run.title ?? null,
        ref: run.ref ?? null,
        provider: run.provider ?? `exponential`,
        externalUrl: run.externalUrl ?? null,
        externalAccess: run.externalAccess ?? null,
      },
      repository: repos?.find((repo) => repo.id === run.repositoryId)?.fullName ?? null,
      pullRequest: prs?.[0] ? { id: prs[0].id, number: prs[0].number, base: prs[0].base } : null,
      author: authors?.[0]?.name ?? null,
      first,
      mayFirst: isOwner && live !== null && (first !== null || run.state === `pending`),
      context: ciRunContext(toCiPageRun(run), {
        repos: ciRepos,
        pullRequests: [...(repoPrs ?? prs ?? [])].map(toCiPagePr),
        trains: (trains ?? []).map(toCiPageTrain),
        trainEvents: (trainEvents ?? []).map(toCiPageTrainEvent),
        jobs: (jobs ?? []).map(toCiPageJob),
        runs: [],
      }),
      jobs: (jobs ?? []).map((job) => ({
        id: job.id,
        key: job.key,
        needs: job.needs ?? [],
        check: job.check,
        position: job.position,
        status: String(job.status),
        conclusion: job.conclusion == null ? null : String(job.conclusion),
        reason: job.reason ?? null,
        runnerLabel: job.runnerDeviceId ? (labels.get(job.runnerDeviceId) ?? null) : null,
        startedAt: toIso(job.startedAt),
        completedAt: toIso(job.completedAt),
        steps: job.steps ?? [],
      })),
    }
  }, [runs, jobs, devices, repos, prs, pr0, choosers, isOwner, authors, ciRepos, trains, trainEvents, repoPrs])
  return { model, ready: Boolean(isReady) }
}

/** The selected job's log, tailed live while the server says it is not
 *  complete. `enabled` false = no reads (a specimen). */
export function useCiLog(jobId: string | null, enabled = true): CiLogState {
  const [state, setState] = useState<CiLogState>(EMPTY_LOG)
  useEffect(() => {
    if (!enabled || !jobId) {
      setState(EMPTY_LOG)
      return
    }
    let stopped = false
    let timer: ReturnType<typeof setTimeout> | null = null
    let current: CiLogState = { ...EMPTY_LOG, jobId }
    setState(current)
    const read = async () => {
      const from = current.offset
      try {
        const chunk = await trpc.ci.log.query({ jobId, offset: from })
        if (stopped) return
        current = appendLogChunk(current, jobId, from, chunk)
        setState(current)
      } catch (error) {
        if (stopped) return
        console.warn(`[ci] log read failed`, error)
      }
      if (!stopped && !current.complete) timer = setTimeout(() => void read(), CI_RUN_LIVE_TAIL_MS)
    }
    void read()
    return () => {
      stopped = true
      if (timer) clearTimeout(timer)
    }
  }, [jobId, enabled])
  return state
}
