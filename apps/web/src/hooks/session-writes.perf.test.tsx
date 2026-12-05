// #EXP-2423 (perf audit item 8): hooks that read the sessions shape for a
// fact a digest write cannot change (has the team started a session, a
// root's starter) must not re-derive when an agent streams into a session.
// Real TanStack DB live queries over local collections; counts each hook's
// renders and its derive per session digest write.
import { act, renderHook } from "@testing-library/react"
import { describe, expect, it, vi } from "vitest"

const calls = vi.hoisted(() => ({ derive: 0 }))

vi.mock(`@/lib/collections`, async () => {
  const { createCollection, localOnlyCollectionOptions } = await import(`@tanstack/react-db`)
  const make = (id: string) =>
    createCollection(
      // eslint-disable-next-line @typescript-eslint/no-explicit-any
      localOnlyCollectionOptions<any>({ id: `perf-sw-${id}`, getKey: (row: { id: string }) => row.id })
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
vi.mock(`@/components/getting-started/getting-started-model`, async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/components/getting-started/getting-started-model")>()
  return {
    ...actual,
    deriveGettingStarted: (...args: Parameters<typeof actual.deriveGettingStarted>) => {
      calls.derive++
      return actual.deriveGettingStarted(...args)
    },
  }
})
const SESSION = { data: { user: { id: `u-viewer` } } }
vi.mock(`@/hooks/use-session`, () => ({ useSession: () => SESSION }))
const MEMBERS = { members: [{ userId: `u-viewer` }] }
vi.mock(`@/hooks/use-team-data`, () => ({
  useTeamUsers: () => MEMBERS,
  useTeamInvites: () => [],
  useTeamBoards: () => [],
}))
const PERMISSIONS = { isMember: true, canManageMembers: true, canManageWidgets: false }
vi.mock(`@/hooks/use-team-permissions`, () => ({ useTeamPermissions: () => PERMISSIONS }))
vi.mock(`@exp/ui`, () => ({ useIsMobile: () => false }))
vi.mock(`@/lib/trpc-client`, () => {
  const answer: Record<string, unknown> = {
    hasCode: { hasCode: true },
    status: { installed: true },
    list: [],
    hasAny: { hasAny: true },
    listPersonalApiKeys: { keys: [] },
  }
  const node = (name: string): unknown =>
    new Proxy(() => {}, {
      get: (_t, key: string) => (key === `query` ? async () => answer[name] : node(key)),
    })
  return { trpc: node(`trpc`) }
})

import * as collections from "@/lib/collections"
import { useGettingStartedProgress } from "@/hooks/use-getting-started-progress"
import { useCiPageRows } from "@/hooks/use-ci-page"

const SESSIONS = 2000
// eslint-disable-next-line @typescript-eslint/no-explicit-any
type Row = any

const flush = async () => {
  for (let i = 0; i < 3; i++) await act(async () => await new Promise((resolve) => setTimeout(resolve, 0)))
}

describe(`session digest writes`, () => {
  it(`re-derive nothing that cannot change`, async () => {
    const rows: Row[] = []
    for (let i = 0; i < SESSIONS; i++) {
      rows.push({ id: `s${i}`, rootId: `s${i - (i % 4)}`, parentId: i % 4 === 0 ? null : `s${i - (i % 4)}`, teamId: `t1`, userId: `u${i % 7}`, digest: { n: 0 } })
    }
    collections.sessionCollection.insert(rows)

    const team = { id: `t1` } as never
    const renders = { gettingStarted: 0, ciPage: 0 }
    const started = renderHook(() => {
      renders.gettingStarted++
      return useGettingStartedProgress(team)
    })
    const ci = renderHook(() => {
      renders.ciPage++
      return useCiPageRows(`u-viewer`)
    })
    await flush()
    expect(started.result.current.signals.hasCodingSession).toBe(true)
    expect(ci.result.current.sessions).toHaveLength(SESSIONS / 4)
    const ciRowsBefore = ci.result.current

    const before = { ...renders, derive: calls.derive }
    const WRITES = 100
    for (let i = 0; i < WRITES; i++) {
      collections.sessionCollection.update(`s${(i * 13) % SESSIONS}`, (draft: Row) => void (draft.digest = { n: i + 1 }))
      await flush()
    }
    const out = {
      writes: WRITES,
      gettingStartedRenders: renders.gettingStarted - before.gettingStarted,
      gettingStartedDerives: calls.derive - before.derive,
      ciPageRenders: renders.ciPage - before.ciPage,
      ciPageRowsRebuilt: ci.result.current !== ciRowsBefore,
    }
    process.stderr.write(`[session-writes perf] ${JSON.stringify(out)}\n`)
    expect(out.gettingStartedDerives).toBe(0)
    expect(out.ciPageRenders).toBe(0)

    // A real change still lands: a new root shows on the CI page.
    collections.sessionCollection.insert({ id: `new`, rootId: `new`, parentId: null, teamId: `t1`, userId: `u-viewer`, digest: null } as Row)
    await flush()
    expect(ci.result.current.sessions).toContainEqual({ id: `new`, userId: `u-viewer` })
  }, 120_000)
})
