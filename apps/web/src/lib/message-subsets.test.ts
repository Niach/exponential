import { describe, expect, it } from "vitest"
import { and, eq, gte, inArray, IR, isNull, lt, not } from "@tanstack/react-db"
import { createSubsetCoverage, subsetScope, withSubsetCoverage, type SubsetDemand } from "./message-subsets"

type Row = { id: string; rootId: string; sessionId: string | null; createdAt: Date }

// The IR the query builder hands a collection: `eq(ref, value)` over refs
// that carry the alias first, as a live query's `where` does.
const ref = (column: string) => new IR.PropRef([`messages`, column]) as never
const whereRoot = (id: string) => eq(ref(`rootId`), id)
const whereSessions = (ids: string[]) => inArray(ref(`sessionId`), ids)

/** `SLACK` more rows than asked are fetched with every page. */
const SLACK = 2
const T0 = Date.parse(`2026-12-01T00:00:00.000Z`)
const whereTies = (scope: unknown, at: number) =>
  and(scope as never, and(gte(ref(`createdAt`), new Date(at)), lt(ref(`createdAt`), new Date(at + 1))))

function rig(sessions: Record<string, string> = {}) {
  const rows = new Map<string, Row>()
  const asked: SubsetDemand[] = []
  const answers: (() => void)[] = []
  /** What the server holds: the rows a request brings when it is answered. */
  const server: Row[] = []
  const matches = (demand: SubsetDemand, row: Row) => {
    const scope = subsetScope(demand.where)
    if (scope?.root && row.rootId !== scope.root) return false
    if (scope?.sessions && !(row.sessionId !== null && scope.sessions.includes(row.sessionId))) return false
    return true
  }
  const coverage = createSubsetCoverage(
    {
      rows: () => rows.values(),
      has: (id) => rows.has(id),
      rootOf: (id) => sessions[id],
    },
    SLACK
  )
  const load = coverage.wrap<SubsetDemand>((demand) => {
    asked.push(demand)
    return new Promise<void>((resolve) => {
      answers.push(() => {
        // Newest first, as every page here is ordered.
        const found = server.filter((row) => matches(demand, row)).sort((left, right) => right.createdAt.getTime() - left.createdAt.getTime())
        for (const row of demand.limit === undefined ? found : found.slice(0, demand.limit)) rows.set(row.id, row)
        resolve()
      })
    })
  })
  const answer = async () => {
    answers.shift()!()
    await new Promise((resolve) => setTimeout(resolve, 0))
  }
  return { rows, asked, server, coverage, load, answer }
}

let clock = 0
/** A message, each one a second after the one before (or at `at`). */
const message = (id: string, rootId: string, sessionId: string | null = rootId, at = T0 + ++clock * 1000): Row => ({
  id,
  rootId,
  sessionId,
  createdAt: new Date(at),
})

describe(`subsetScope`, () => {
  it(`reads what a messages where narrows by`, () => {
    expect(subsetScope(whereRoot(`r`))).toEqual({ root: `r`, pure: true })
    expect(subsetScope(whereSessions([`b`, `a`]))).toEqual({ sessions: [`a`, `b`], pure: true })
    expect(subsetScope(inArray(ref(`id`), [`m1`]))).toEqual({ ids: [`m1`], pure: true })
    expect(subsetScope(and(whereRoot(`r`), not(isNull(ref(`card`)))))).toEqual({ root: `r`, pure: false })
  })

  it(`knows nothing about any other where`, () => {
    expect(subsetScope(undefined)).toBeNull()
    expect(subsetScope(not(isNull(ref(`card`))))).toBeNull()
    expect(subsetScope(eq(ref(`rootId`), 5))).toBeNull()
  })
})

describe(`createSubsetCoverage`, () => {
  it(`a short tree's newest page answers every other reader of the tree`, async () => {
    const { server, load, asked, answer } = rig({ r: `r`, child: `r` })
    server.push(message(`m1`, `r`), message(`m2`, `r`, `child`))
    const first = load({ where: whereRoot(`r`), limit: 200 })
    // Asked while the page is on its way: they wait for it, none is sent.
    const session = load({ where: whereSessions([`r`]), limit: 200 })
    const results = load({ where: and(whereRoot(`r`), not(isNull(ref(`card`)))) })
    expect(asked).toHaveLength(1)
    await answer()
    await Promise.all([first, session, results])
    expect(asked).toHaveLength(1)
    // And afterwards: the page's "is there more" request, a child's page.
    expect(load({ where: whereRoot(`r`), limit: 200, cursor: {} })).toBe(true)
    expect(load({ where: whereSessions([`child`]), limit: 200 })).toBe(true)
    expect(asked).toHaveLength(1)
  })

  it(`a page is asked for with the slack on top`, async () => {
    const { load, asked } = rig()
    void load({ where: whereRoot(`r`), limit: 200 })
    void load({ where: and(whereRoot(`r`), not(isNull(ref(`card`)))), limit: 10 })
    expect(asked.map((demand) => demand.limit)).toEqual([200 + SLACK])
  })

  it(`a long tree: its page proves what is above its floor, nothing below`, async () => {
    const { server, load, asked, answer } = rig({ r: `r`, child: `r` })
    // 10 messages: the root's own, every third one a child's.
    const all = Array.from({ length: 10 }, (_, index) => message(`m${index}`, `r`, index % 3 === 0 ? `child` : `r`))
    server.push(...all)
    const first = load({ where: whereRoot(`r`), limit: 3 })
    await answer()
    await first
    // 5 came (3 + slack): m9..m5; the floor is m5's time.
    const at = (index: number) => all[index]!.createdAt.getTime()
    // The library's follow-up, "the rows that tie with my page's last one"
    // (m7), is above the floor: answered here.
    expect(load({ where: whereTies(whereRoot(`r`), at(7)) })).toBe(true)
    // At the floor itself more ties may exist on the server: asked for.
    void load({ where: whereTies(whereRoot(`r`), at(5)) })
    expect(asked).toHaveLength(2)
    // The other readers of the tree are asked for too (the tree is longer).
    void load({ where: and(whereRoot(`r`), not(isNull(ref(`card`)))) })
    expect(asked).toHaveLength(3)
    // The root's own page of 3: m8, m7 and m5 are here, but m5 is AT the
    // floor (a row of its millisecond may be missing): only 2 are proven.
    void load({ where: whereSessions([`r`]), limit: 3 })
    expect(asked).toHaveLength(4)
    // Its page of 2 is proven (m8, m7), and so are that page's ties.
    expect(load({ where: whereSessions([`r`]), limit: 2 })).toBe(true)
    expect(load({ where: whereTies(whereSessions([`r`]), at(7)) })).toBe(true)
    expect(asked).toHaveLength(4)
  })

  it(`a chat without children: the tree's page is the session's, one request`, async () => {
    const { server, load, asked, answer } = rig()
    for (let index = 0; index < 10; index++) server.push(message(`m${index}`, `r`))
    const first = load({ where: whereRoot(`r`), limit: 3 })
    const session = load({ where: whereSessions([`r`]), limit: 3 })
    await answer()
    await Promise.all([first, session])
    expect(asked).toHaveLength(1)
  })

  it(`rows another request brought below the page do not lower its floor`, async () => {
    const { server, rows, load, asked, answer } = rig({ r: `r` })
    const all = Array.from({ length: 10 }, (_, index) => message(`m${index}`, `r`))
    server.push(...all)
    // An old row is here already (a waiting card loaded by its id).
    rows.set(`m0`, all[0]!)
    const first = load({ where: whereRoot(`r`), limit: 3 })
    await answer()
    await first
    // m9..m5 came; m4's ties are below the floor although m0 is here.
    void load({ where: whereTies(whereRoot(`r`), all[4]!.createdAt.getTime()) })
    expect(asked).toHaveLength(2)
  })

  it(`a page cut inside one millisecond proves nothing about that millisecond`, async () => {
    const { server, load, asked, answer } = rig({ r: `r` })
    // 8 messages written in one transaction share their time.
    for (let index = 0; index < 8; index++) server.push(message(`t${index}`, `r`, `r`, T0))
    const first = load({ where: whereRoot(`r`), limit: 3 })
    await answer()
    await first
    void load({ where: whereTies(whereRoot(`r`), T0) })
    expect(asked).toHaveLength(2)
  })

  it(`a full page of a session's own proves its ties, and a wider page lowers the floor`, async () => {
    const { server, load, asked, answer } = rig()
    const all = Array.from({ length: 12 }, (_, index) => message(`m${index}`, `r`, `s`))
    server.push(...all)
    const first = load({ where: whereSessions([`s`]), limit: 3 })
    await answer()
    await first
    const at = (index: number) => all[index]!.createdAt.getTime()
    expect(load({ where: whereTies(whereSessions([`s`]), at(9)) })).toBe(true)
    void load({ where: whereTies(whereSessions([`s`]), at(5)) })
    expect(asked).toHaveLength(2)
    await answer()
    // Load earlier: a page of 6 (8 with the slack) reaches m4.
    const wider = load({ where: whereSessions([`s`]), limit: 6 })
    await answer()
    await wider
    expect(load({ where: whereTies(whereSessions([`s`]), at(5)) })).toBe(true)
    expect(asked).toHaveLength(3)
  })

  it(`a session of an unknown tree is asked for`, async () => {
    const { server, load, asked, answer } = rig()
    server.push(message(`m1`, `r`, `child`))
    const first = load({ where: whereRoot(`r`), limit: 200 })
    await answer()
    await first
    void load({ where: whereSessions([`child`]), limit: 200 })
    expect(asked).toHaveLength(2)
  })

  it(`a root whose session row is not here yet is placed by its own messages`, async () => {
    const { server, load, asked, answer } = rig()
    server.push(message(`m1`, `r`))
    const first = load({ where: whereRoot(`r`), limit: 200 })
    // Asked before the tree's page is back: it waits for that page.
    const session = load({ where: whereSessions([`r`]), limit: 200 })
    expect(asked).toHaveLength(1)
    await answer()
    await Promise.all([first, session])
    expect(asked).toHaveLength(1)
    expect(load({ where: whereSessions([`r`]), limit: 200, cursor: {} })).toBe(true)
  })

  it(`an id that is no tree's root (an empty answer) places nobody`, async () => {
    const { load, asked, answer } = rig()
    const first = load({ where: whereRoot(`child`), limit: 200 })
    const session = load({ where: whereSessions([`child`]), limit: 200 })
    await answer()
    await first
    expect(asked).toHaveLength(2)
    await answer()
    await session
  })

  it(`a session's own short page answers its follow-up request`, async () => {
    const { server, load, asked, answer } = rig()
    server.push(message(`m1`, `r`, `s`))
    const first = load({ where: whereSessions([`s`]), limit: 200 })
    await answer()
    await first
    expect(load({ where: whereSessions([`s`]), limit: 200, cursor: {} })).toBe(true)
    expect(asked).toHaveLength(1)
  })

  it(`message ids that are all here are not asked for`, async () => {
    const { rows, load, asked } = rig()
    rows.set(`m1`, message(`m1`, `r`))
    expect(load({ where: inArray(ref(`id`), [`m1`]) })).toBe(true)
    void load({ where: inArray(ref(`id`), [`m1`, `m2`]) })
    expect(asked).toHaveLength(1)
  })

  it(`a refetch and an unknown where always reach the server`, async () => {
    const { server, load, asked, answer } = rig({ r: `r` })
    server.push(message(`m1`, `r`))
    const first = load({ where: whereRoot(`r`), limit: 200 })
    await answer()
    await first
    void load({ where: whereRoot(`r`), limit: 200, refetch: true })
    void load({ where: not(isNull(ref(`card`))) })
    expect(asked).toHaveLength(3)
  })

  it(`a failed page proves nothing and fails only its own reader`, async () => {
    const coverage = createSubsetCoverage({ rows: () => [], has: () => false, rootOf: () => `r` })
    let calls = 0
    const load = coverage.wrap<SubsetDemand>(() => {
      calls += 1
      return calls === 1 ? Promise.reject(new Error(`offline`)) : Promise.resolve()
    })
    const first = load({ where: whereRoot(`r`), limit: 200 })
    const session = load({ where: whereSessions([`r`]), limit: 200 })
    await expect(first).rejects.toThrow(`offline`)
    await session
    expect(calls).toBe(2)
  })

  it(`forgets what it proved when the rows go away`, async () => {
    const { server, rows, load, asked, answer, coverage } = rig({ r: `r` })
    server.push(message(`m1`, `r`))
    const first = load({ where: whereRoot(`r`), limit: 200 })
    await answer()
    await first
    rows.clear()
    coverage.reset()
    void load({ where: whereSessions([`r`]), limit: 200 })
    expect(asked).toHaveLength(2)
  })

  it(`a page answered after a reset proves nothing`, async () => {
    const { server, load, asked, answer, coverage } = rig({ r: `r` })
    server.push(message(`m1`, `r`))
    const first = load({ where: whereRoot(`r`), limit: 200 })
    coverage.reset()
    await answer()
    await first
    void load({ where: whereRoot(`r`), limit: 200, cursor: {} })
    expect(asked).toHaveLength(2)
  })
})

describe(`withSubsetCoverage`, () => {
  it(`wraps the sync run's loadSubset and resets on truncate and cleanup`, async () => {
    const rows = new Map<string, Row>()
    let sent = 0
    let truncated = 0
    let inner: { truncate: () => void } | undefined
    const config = withSubsetCoverage(
      {
        id: `messages`,
        sync: {
          sync: (params: never) => {
            inner = params as { truncate: () => void }
            return {
              loadSubset: () => {
                sent += 1
                return Promise.resolve()
              },
              cleanup: () => undefined,
            }
          },
        },
      },
      () => ({ rows: () => rows.values(), has: (id) => rows.has(id), rootOf: () => `r` })
    )
    expect(config.id).toBe(`messages`)
    const sync = config.sync.sync as unknown as (params: { collection: unknown; truncate: () => void }) => {
      loadSubset: (demand: SubsetDemand) => true | Promise<void>
      cleanup: () => void
    }
    const run = sync({ collection: null, truncate: () => (truncated += 1) })
    await run.loadSubset({ where: whereRoot(`r`), limit: 200 })
    expect(run.loadSubset({ where: whereSessions([`r`]), limit: 200 })).toBe(true)
    expect(sent).toBe(1)
    inner!.truncate()
    expect(truncated).toBe(1)
    await run.loadSubset({ where: whereSessions([`r`]), limit: 200 })
    expect(sent).toBe(2)
    run.cleanup()
    await run.loadSubset({ where: whereSessions([`r`]), limit: 200, cursor: {} })
    expect(sent).toBe(3)
  })

  it(`leaves a sync run without loadSubset alone`, () => {
    const config = withSubsetCoverage({ sync: { sync: (_params: never) => undefined } }, () => ({
      rows: () => [],
      has: () => false,
      rootOf: () => undefined,
    }))
    const sync = config.sync.sync as unknown as (params: { collection: unknown; truncate: () => void }) => unknown
    expect(sync({ collection: null, truncate: () => undefined })).toBeUndefined()
  })
})
