// #EXP-2423 (perf audit item 4): the sidebar's CI badge is mounted on every
// page. It must not re-run the CI model (`ciBadge`) for writes that cannot
// change it: an agent streaming into a session's digest, a job ticking on an
// old run nobody's badge reads. Real TanStack DB live queries over local
// collections shaped like the synced ones; counts `ciBadge` calls and the
// hook's renders per sync event, and checks the count against the full
// model (`ciBadge` over every row, the CI page's own input).
import { act, renderHook } from "@testing-library/react"
import { describe, expect, it, vi } from "vitest"

const calls = vi.hoisted(() => ({ ciBadge: 0 }))

vi.mock(`@exp/domain-contract/ci-page`, async (importOriginal) => {
  const actual = await importOriginal<typeof import("@exp/domain-contract/ci-page")>()
  return {
    ...actual,
    ciBadge: (...args: Parameters<typeof actual.ciBadge>) => {
      calls.ciBadge++
      return actual.ciBadge(...args)
    },
  }
})

vi.mock(`@/lib/collections`, async () => {
  const { createCollection, localOnlyCollectionOptions } = await import(`@tanstack/react-db`)
  const make = (id: string) =>
    createCollection(
      // eslint-disable-next-line @typescript-eslint/no-explicit-any
      localOnlyCollectionOptions<any>({ id: `perf-ci-${id}`, getKey: (row: { id: string }) => row.id })
    )
  return {
    ciRunCollection: make(`runs`),
    ciJobCollection: make(`jobs`),
    pullRequestCollection: make(`prs`),
    sessionCollection: make(`sessions`),
    deviceCollection: make(`devices`),
    userCollection: make(`users`),
    mergeTrainCollection: make(`trains`),
    mergeTrainEventCollection: make(`events`),
    repositoryCollection: make(`repos`),
  }
})

import * as collections from "@/lib/collections"
import { ciBadge } from "@exp/domain-contract/ci-page"
import { toCiPageJob, toCiPagePr, toCiPageRun, toCiPageTrainEvent } from "@/hooks/use-ci-page"
import { useCiBadge } from "@/hooks/use-ci-badge"

const VIEWER = `u-viewer`
const REPOS = [`repo-a`, `repo-b`, `repo-c`]
const SESSIONS = 2000
const PRS = 300
const RUNS = 500
const JOBS_PER_RUN = 10

// eslint-disable-next-line @typescript-eslint/no-explicit-any
type Row = any
const at = (minute: number) => new Date(Date.UTC(2026, 11, 1, 0, minute)).toISOString()

function seed() {
  const sessions: Row[] = []
  for (let i = 0; i < SESSIONS; i++) {
    const root = i % 4 === 0 ? `s${i}` : `s${i - (i % 4)}`
    sessions.push({ id: `s${i}`, rootId: root, teamId: `t1`, userId: i % 8 === 0 ? VIEWER : `u-other`, digest: { n: 0 } })
  }
  const prs: Row[] = []
  for (let i = 0; i < PRS; i++) {
    prs.push({
      id: `pr${i}`,
      number: 1000 + i,
      title: `PR ${i}`,
      repositoryId: REPOS[i % 3],
      rootSessionId: `s${(i * 4) % SESSIONS}`,
      base: `master`,
      state: i % 3 === 0 ? `merged` : `open`,
      mergeState: i % 17 === 0 ? `conflict` : i % 23 === 0 ? `failing` : null,
      mergeHold: null,
      mergeAttempts: 0,
      mergeNow: false,
    })
  }
  const runs: Row[] = []
  const jobs: Row[] = []
  for (let i = 0; i < RUNS; i++) {
    const release = i % 5 === 0
    const failed = i % 3 === 0
    runs.push({
      id: `r${i}`,
      repositoryId: REPOS[i % 3],
      number: i,
      name: release ? `release-${i % 4}` : `checks-${i % 2}`,
      sha: `sha${i}`,
      ref: release ? `main` : `exp/b${i}`,
      trigger: release ? `push` : `pull_request`,
      state: failed ? `failure` : `success`,
      pullRequestId: release ? null : `pr${i % PRS}`,
      createdByUserId: null,
      provider: `exponential`,
      startedAt: at(i),
      completedAt: at(i + 1),
      createdAt: at(i),
      title: `run ${i}`,
      mergeTrainId: null,
    })
    for (let j = 0; j < JOBS_PER_RUN; j++) {
      jobs.push({
        id: `j${i}-${j}`,
        runId: `r${i}`,
        check: `check-${j}`,
        status: `completed`,
        conclusion: failed && j === 0 ? `failure` : `success`,
        runsOn: [],
        runnerDeviceId: null,
        provider: `exponential`,
      })
    }
  }
  const events: Row[] = prs
    .filter((pr) => pr.mergeState === `failing` || pr.mergeState === `conflict`)
    .map((pr, i) => ({
      id: `e${i}`,
      repositoryId: pr.repositoryId,
      pullRequestId: pr.id,
      mergeTrainId: null,
      kind: pr.mergeState,
      base: `master`,
      attempt: 1,
      reason: null,
      checks: [`check-0`],
      ciJobId: null,
      jobUrl: null,
      files: [`a.ts`],
      sha: null,
      byUserId: null,
      createdAt: at(i),
    }))
  collections.sessionCollection.insert(sessions)
  collections.pullRequestCollection.insert(prs)
  collections.ciRunCollection.insert(runs)
  collections.ciJobCollection.insert(jobs)
  collections.mergeTrainEventCollection.insert(events)
  collections.repositoryCollection.insert(REPOS.map((id): Row => ({ id, fullName: `org/${id}`, defaultBranch: `main` })))
}

/** The full model's count: `ciBadge` over every synced row (the CI page's input). */
function fullCount(): number {
  const rows = <T,>(c: { toArray: T[] }) => c.toArray as Row[]
  return ciBadge({
    viewerId: VIEWER,
    runs: rows(collections.ciRunCollection).map(toCiPageRun),
    jobs: rows(collections.ciJobCollection).map(toCiPageJob),
    pullRequests: rows(collections.pullRequestCollection).map(toCiPagePr),
    trainEvents: rows(collections.mergeTrainEventCollection).map(toCiPageTrainEvent),
    sessions: rows(collections.sessionCollection)
      .filter((s) => s.rootId === s.id)
      .map((s) => ({ id: s.id, userId: s.userId })),
    repos: rows(collections.repositoryCollection).map((r) => ({ id: r.id, fullName: r.fullName, defaultBranch: r.defaultBranch })),
  }).count
}

const flush = async () => {
  for (let i = 0; i < 3; i++) await act(async () => await new Promise((resolve) => setTimeout(resolve, 0)))
}

describe(`useCiBadge recomputes per sync event`, () => {
  it(`runs the CI model only for writes that can change the badge`, async () => {
    seed()
    let renders = 0
    const { result } = renderHook(() => {
      renders++
      return useCiBadge(VIEWER)
    })
    await flush()
    const expected = fullCount()
    expect(expected).toBeGreaterThan(0)
    expect(result.current.count).toBe(expected)

    const measure = async (label: string, write: (i: number) => void, n: number) => {
      const before = { ciBadge: calls.ciBadge, renders }
      for (let i = 0; i < n; i++) {
        write(i)
        await flush()
      }
      const out = { label, events: n, ciBadge: calls.ciBadge - before.ciBadge, renders: renders - before.renders }
      process.stderr.write(`[ci-badge perf] ${JSON.stringify(out)}\n`)
      return out
    }

    // An agent streaming: digest writes on the viewer's own PR root sessions.
    const digest = await measure(
      `session digest writes`,
      (i) => collections.sessionCollection.update(`s${(i % 50) * 8}`, (draft: Row) => void (draft.digest = { n: i + 1 })),
      100
    )
    // CI ticking on old runs (not the newest of their pipeline).
    const oldJobs = await measure(
      `job writes on superseded runs`,
      (i) => collections.ciJobCollection.update(`j${i % 50}-1`, (draft: Row) => void (draft.runnerDeviceId = `d${i}`)),
      100
    )
    expect(result.current.count).toBe(fullCount())

    // A write that DOES change it: the newest release run of a pipeline goes green.
    const newestRelease = (collections.ciRunCollection.toArray as Row[])
      .filter((r) => r.trigger === `push` && r.state === `failure`)
      .sort((a, b) => (a.startedAt < b.startedAt ? 1 : -1))[0]
    collections.ciRunCollection.update(newestRelease.id, (draft: Row) => void (draft.state = `success`))
    await flush()
    expect(result.current.count).toBe(fullCount())
    expect(result.current.count).toBe(expected - 1)

    expect(digest.ciBadge).toBe(0)
    expect(oldJobs.ciBadge).toBe(0)
  }, 120_000)
})
