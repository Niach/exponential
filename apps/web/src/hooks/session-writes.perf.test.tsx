// #EXP-2423 (perf audit item 8): hooks that read the sessions shape for a
// fact a digest write cannot change (has the team started a session, a
// ...) must not re-derive when an agent streams into a session.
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
    issueCollection: make(`issues`),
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
const BOARDS = [{ id: `b1`, teamId: `t1`, deletedAt: null }]
vi.mock(`@/hooks/use-team-data`, () => ({
  useTeamUsers: () => MEMBERS,
  useTeamInvites: () => [],
  useTeamBoards: () => BOARDS,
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
      rows.push({ id: `s${i}`, rootId: `s${i - (i % 4)}`, parentId: i % 4 === 0 ? null : `s${i - (i % 4)}`, agentId: null, appId: null, teamId: `t1`, userId: `u${i % 7}`, digest: { n: 0 } })
    }
    collections.sessionCollection.insert(rows)

    const team = { id: `t1` } as never
    const renders = { gettingStarted: 0 }
    const started = renderHook(() => {
      renders.gettingStarted++
      return useGettingStartedProgress(team)
    })
    await flush()
    expect(started.result.current.signals.hasCodingSession).toBe(true)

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
    }
    process.stderr.write(`[session-writes perf] ${JSON.stringify(out)}\n`)
    expect(out.gettingStartedDerives).toBe(0)
  }, 120_000)
})

// #EXP-2973: a synced issue names its board, never its team (`team_id` stays
// behind the shape's allowlist), so the hook finds it through the boards.
describe(`the team's first issue`, () => {
  it(`counts through its board, another team's does not`, async () => {
    const team = { id: `t1` } as never
    const hook = renderHook(() => useGettingStartedProgress(team))
    collections.issueCollection.insert({ id: `i0`, boardId: `b-other`, title: `Elsewhere` } as Row)
    await flush()
    expect(hook.result.current.signals.hasIssue).toBe(false)
    collections.issueCollection.insert({ id: `i1`, boardId: `b1`, title: `First` } as Row)
    await flush()
    expect(hook.result.current.signals.hasIssue).toBe(true)
  })
})
