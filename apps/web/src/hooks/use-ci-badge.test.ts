// #EXP-2722 / #EXP-2423: the sidebar's CI badge reads only the pending runs'
// in-progress jobs, never every job; no pending run = no jobs query at all.
import { act, renderHook, waitFor } from "@testing-library/react"
import { createCollection, localOnlyCollectionOptions } from "@tanstack/react-db"
import { describe, expect, it, vi } from "vitest"

type Run = { id: string; state: string }
type Job = { id: string; runId: string; status: string }

const collections = vi.hoisted(() => ({}) as { ciRunCollection: unknown; ciJobCollection: unknown })
/** Every job row any of the badge's live queries handed back. */
const seenJobs = vi.hoisted(() => new Set<string>())

vi.mock(`@/lib/collections`, () => collections)
vi.mock(`@tanstack/react-db`, async (importOriginal) => {
  const actual = (await importOriginal()) as typeof import("@tanstack/react-db")
  return {
    ...actual,
    useLiveQuery: ((...args: Parameters<typeof actual.useLiveQuery>) => {
      const result = actual.useLiveQuery(...args)
      for (const row of (result.data ?? []) as Array<{ id?: string; runId?: string }>) {
        if (row.runId) seenJobs.add(String(row.id))
      }
      return result
    }) as typeof actual.useLiveQuery,
  }
})

const runs = createCollection(localOnlyCollectionOptions<Run>({ id: `exp2722-runs`, getKey: (r) => r.id }))
const jobs = createCollection(localOnlyCollectionOptions<Job>({ id: `exp2722-jobs`, getKey: (j) => j.id }))
collections.ciRunCollection = runs
collections.ciJobCollection = jobs

const { useCiBadge } = await import(`./use-ci-badge`)

describe(`useCiBadge (#EXP-2722)`, () => {
  it(`counts the pending runs' running jobs and never reads anyone else's`, async () => {
    // Many finished runs; one left a job stuck `in_progress` (a dead runner).
    runs.insert(Array.from({ length: 50 }, (_, n) => ({ id: `done-${n}`, state: `success` })))
    jobs.insert(Array.from({ length: 500 }, (_, n) => ({ id: `old-${n}`, runId: `done-${n % 50}`, status: `completed` })))
    jobs.insert({ id: `stuck`, runId: `done-0`, status: `in_progress` })

    const { result } = renderHook(() => useCiBadge())
    await waitFor(() => expect(result.current.count).toBe(0))
    expect([...seenJobs]).toEqual([])

    act(() => {
      runs.insert({ id: `live`, state: `pending` })
      jobs.insert([
        { id: `live-1`, runId: `live`, status: `in_progress` },
        { id: `live-2`, runId: `live`, status: `in_progress` },
        { id: `live-3`, runId: `live`, status: `queued` },
      ])
    })
    await waitFor(() => expect(result.current).toEqual({ count: 2, tone: `muted` }))
    expect([...seenJobs].sort()).toEqual([`live-1`, `live-2`])
  })
})
