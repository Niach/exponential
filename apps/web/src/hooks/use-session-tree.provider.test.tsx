import { act, render } from "@testing-library/react"
import { describe, expect, it, vi } from "vitest"
import type { ReactNode } from "react"

// #PERF-26: every list under the app layout (the sidebar, the work tabs,
// the Assistant, a chat's Results, the Needs you counts…) read the team's
// sessions through its OWN live query and mapped every row again; a
// navigation mounted a dozen of them. Locked: under `TeamSessionsProvider`
// a covered scope runs no session query of its own and every reader of one
// scope gets the same arrays; outside it, each read still runs its own.
// `useLiveQuery` is a counting fake over one store version.

const db = vi.hoisted(() => ({
  version: 0,
  listeners: new Set<() => void>(),
  data: {} as Record<string, unknown[]>,
  sessionQueries: 0,
}))

function bump(mutate: () => void) {
  mutate()
  db.version += 1
  for (const listener of db.listeners) listener()
}

vi.mock(`@tanstack/react-db`, async () => {
  const React = await import(`react`)
  const op = (...args: unknown[]) => args
  const subscribe = (listener: () => void) => {
    db.listeners.add(listener)
    return () => db.listeners.delete(listener)
  }
  return {
    and: op,
    or: op,
    eq: op,
    inArray: op,
    isNull: op,
    not: op,
    gt: op,
    useLiveQuery: (fn: unknown) => {
      React.useSyncExternalStore(subscribe, () => db.version)
      let from: string | null = null
      const chain: Record<string, unknown> = {}
      for (const name of [`where`, `select`, `orderBy`, `limit`, `join`, `fn`]) chain[name] = () => chain
      const query = {
        from: (source: Record<string, { __name: string }>) => {
          from = Object.values(source)[0]?.__name ?? null
          return chain
        },
      }
      const built = typeof fn === `function` ? (fn as (q: typeof query) => unknown)(query) : fn
      if (built === undefined || from === null) return { data: undefined, isReady: true }
      if (from === `sessionCollection`) db.sessionQueries += 1
      return { data: db.data[from] ?? [], isReady: true }
    },
  }
})
vi.mock(`@/lib/collections`, () => {
  const named = (name: string) => ({ __name: name, get: () => undefined, utils: {} })
  return {
    sessionCollection: named(`sessionCollection`),
    agentCollection: named(`agentCollection`),
    sessionIssueCollection: named(`sessionIssueCollection`),
    issueCollection: named(`issueCollection`),
    sessionReadsCollection: named(`sessionReadsCollection`),
    pullRequestCollection: named(`pullRequestCollection`),
    messageCollection: named(`messageCollection`),
  }
})
vi.mock(`@/lib/enet/sealed-open`, async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/enet/sealed-open")>()),
  openDigestMessages: (_id: string, messages: unknown[]) => messages,
}))
vi.mock(`@/lib/enet/use-key-holder`, () => ({ useKeyVersion: () => 0 }))
vi.mock(`@/lib/chat-store/client`, () => ({ recordMessages: () => {} }))

import { TeamSessionsProvider, useChatsList, useTeamSessions } from "@/hooks/use-session-tree"

const ME = `u-me`

function seed() {
  db.data = {
    sessionCollection: [`t0`, `t1`].flatMap((teamId) =>
      Array.from({ length: 30 }, (_, n) => ({
        id: `${teamId}-s${n}`,
        teamId,
        rootId: `${teamId}-s${n}`,
        parentId: null,
        userId: ME,
        status: `idle`,
        shared: true,
        // Every third chat is untitled: its title reads its first prompt.
        title: n % 3 === 0 ? null : `Chat ${n}`,
        createdAt: `2026-11-20T10:00:00.000Z`,
        updatedAt: `2026-11-20T10:${String(n).padStart(2, `0`)}:00.000Z`,
        digest: null,
      }))
    ),
    agentCollection: [],
    sessionIssueCollection: [],
    issueCollection: [],
    sessionReadsCollection: [],
  }
}

type Reads = {
  all?: ReturnType<typeof useTeamSessions>
  t0?: ReturnType<typeof useTeamSessions>
  t0Again?: ReturnType<typeof useTeamSessions>
  chats?: ReturnType<typeof useChatsList>
}

function Readers({ out }: { out: Reads }) {
  out.all = useTeamSessions([`t1`, `t0`])
  out.t0 = useTeamSessions(`t0`)
  out.t0Again = useTeamSessions(`t0`)
  out.chats = useChatsList([`t0`, `t1`])
  return null
}

function mount(withProvider: boolean, out: Reads) {
  const wrap = (children: ReactNode) =>
    withProvider ? <TeamSessionsProvider teamIds={[`t0`, `t1`]}>{children}</TeamSessionsProvider> : children
  return render(<>{wrap(<Readers out={out} />)}</>)
}

describe(`#PERF-26 the layout's one read of the team sessions`, () => {
  it(`runs one session query for every covered reader, however many`, () => {
    seed()
    db.sessionQueries = 0
    const shared: Reads = {}
    const view = mount(true, shared)
    const withProvider = db.sessionQueries
    view.unmount()

    db.sessionQueries = 0
    const own: Reads = {}
    mount(false, own).unmount()
    // The provider's query (+ its digests): the four readers add none.
    expect(withProvider).toBeLessThan(db.sessionQueries)
    expect(withProvider).toBeLessThanOrEqual(1)
  })

  it(`hands every reader of one scope the same rows, and only that scope's`, () => {
    seed()
    const out: Reads = {}
    mount(true, out)
    expect(out.t0!.rows.every((row) => row.teamId === `t0`)).toBe(true)
    expect(out.t0!.rows).toHaveLength(30)
    expect(out.t0!.tree).toBe(out.t0Again!.tree)
    expect(out.all!.rows).toHaveLength(60)
  })

  it(`derives the same Chats list as a reader's own query`, () => {
    seed()
    const shared: Reads = {}
    mount(true, shared).unmount()
    const own: Reads = {}
    mount(false, own).unmount()
    expect(shared.chats!.groups).toEqual(own.chats!.groups)
    expect(shared.chats!.groups.flatMap((group) => group.rows).length).toBeGreaterThan(0)
  })

  it(`re-maps only what a synced write changed`, () => {
    seed()
    const out: Reads = {}
    mount(true, out)
    const before = out.all!.tree
    act(() =>
      bump(() => {
        db.data.sessionCollection = (db.data.sessionCollection as { id: string }[]).map((row) =>
          row.id === `t0-s4` ? { ...row, title: `Renamed` } : row
        )
      })
    )
    const after = out.all!.tree
    expect(after).not.toBe(before)
    expect(after.find((session) => session.id === `t0-s4`)!.title).toBe(`Renamed`)
    // Unchanged rows keep their tree form.
    expect(after.find((session) => session.id === `t0-s5`)).toBe(before.find((session) => session.id === `t0-s5`))
  })
})

// #EXP-2744: the children's on-demand loads are no-ops here; the union collection is mocked above.
vi.mock(`@/lib/session-children`, () => ({
  childIdsToLoad: () => [],
  preloadSessionTree: () => {},
  useSessionTreeLoad: () => true,
  useSessionRowsLoad: () => true,
}))
