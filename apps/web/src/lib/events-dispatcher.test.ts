// @vitest-environment node
// #EXP-2678: the node's one live fan-out, over fakes (the real LISTEN + rows
// run in lib/emcp/events-mcp.real-db.test.ts): a subscription catches up
// from its cursor to the loop's position, then gets each matching row of a
// batched read once and in order; the horizon advances every cursor.
import { describe, expect, it, vi } from "vitest"

vi.mock(`@/db/connection`, () => ({ db: {} }))
vi.mock(`@/lib/events`, () => ({ EVENTS_SEQ_CHANNEL: `events_seq` }))

const { EventDispatcher } = await import(`./events-dispatcher`)
type Pos = { txId: string; seq: number }

const row = (seq: number, txId: string, extra: Record<string, unknown> = {}) =>
  ({ id: `e${seq}`, teamId: `t1`, name: `issue.updated`, boardId: `b1`, subject: null, sessionId: null, payload: {}, seq, txId, createdAt: new Date(), ...extra }) as never

const after = (a: Pos, b: Pos) => (BigInt(a.txId) !== BigInt(b.txId) ? BigInt(a.txId) > BigInt(b.txId) : a.seq > b.seq)

function harness(table: any[]) {
  let horizon: Pos = { txId: `100`, seq: 0 }
  const dispatcher = new EventDispatcher({
    listen: () => () => {},
    horizon: async () => horizon,
    readAfter: async (from: Pos, teams: readonly string[], h: Pos) =>
      table.filter((r) => teams.includes(r.teamId) && BigInt(r.txId) < BigInt(h.txId) && after({ txId: r.txId, seq: r.seq }, from)).sort((a, b) => (after(a, b) ? 1 : -1)),
    readBetween: async (names: readonly string[], _f: unknown, teams: readonly string[], from: Pos, to: Pos) =>
      table.filter((r) => names.includes(r.name) && teams.includes(r.teamId) && after(r, from) && !after(r, to)).sort((a, b) => (after(a, b) ? 1 : -1)),
  })
  return { dispatcher, setHorizon: (h: Pos) => (horizon = h) }
}

describe(`EventDispatcher`, () => {
  it(`a subscription from now feeds live rows once and in (tx_id, seq) order`, async () => {
    const table: any[] = [row(1, `50`), row(2, `60`)]
    const { dispatcher, setHorizon } = harness(table)
    const got: string[] = []
    // From now = the horizon (100): the rows below it are history.
    await dispatcher.subscribe({ teamIds: [`t1`], names: [`issue.updated`], filter: {}, cursor: { txId: `100`, seq: 0 }, deliver: (r: any) => got.push(r.id) })
    expect(got).toEqual([])
    table.push(row(4, `120`), row(3, `110`))
    setHorizon({ txId: `130`, seq: 0 })
    await dispatcher.flush()
    expect(got).toEqual([`e3`, `e4`])
    await dispatcher.flush()
    expect(got).toEqual([`e3`, `e4`])
    dispatcher.stop()
  })

  it(`an old cursor gets the rows between it and the loop position before the live ones`, async () => {
    const table: any[] = [row(1, `50`), row(2, `60`, { boardId: `b2` })]
    const { dispatcher, setHorizon } = harness(table)
    const got: string[] = []
    await dispatcher.subscribe({ teamIds: [`t1`], names: [`issue.updated`], filter: { boardId: `b1` }, cursor: { txId: `0`, seq: 0 }, deliver: (r: any) => got.push(r.id) })
    // readBetween is the fake's unfiltered twin; the board filter is the dispatcher's on live rows.
    expect(got).toEqual([`e1`, `e2`])
    table.push(row(5, `140`, { boardId: `b2` }), row(6, `141`))
    setHorizon({ txId: `200`, seq: 0 })
    await dispatcher.flush()
    expect(got).toEqual([`e1`, `e2`, `e6`])
    dispatcher.stop()
  })

  it(`a row of a transaction still running (at or above the horizon) waits for the next pass`, async () => {
    const table: any[] = []
    const { dispatcher, setHorizon } = harness(table)
    const got: string[] = []
    const advanced: Pos[] = []
    await dispatcher.subscribe({ teamIds: [`t1`], names: [`issue.updated`], filter: {}, cursor: { txId: `100`, seq: 0 }, deliver: (r: any) => got.push(r.id), advanced: (p: Pos) => advanced.push(p) })
    table.push(row(9, `150`), row(8, `140`))
    setHorizon({ txId: `145`, seq: 0 })
    await dispatcher.flush()
    expect(got).toEqual([`e8`])
    setHorizon({ txId: `160`, seq: 0 })
    await dispatcher.flush()
    expect(got).toEqual([`e8`, `e9`])
    expect(advanced.at(-1)).toEqual({ txId: `160`, seq: 0 })
    dispatcher.stop()
  })

  it(`another team's rows reach nobody, and an unsubscribe stops delivery`, async () => {
    const table: any[] = []
    const { dispatcher, setHorizon } = harness(table)
    const got: string[] = []
    const off = await dispatcher.subscribe({ teamIds: [`t1`], names: [`issue.updated`], filter: {}, cursor: { txId: `100`, seq: 0 }, deliver: (r: any) => got.push(r.id) })
    table.push(row(1, `110`, { teamId: `t2` }))
    setHorizon({ txId: `120`, seq: 0 })
    await dispatcher.flush()
    off()
    expect(dispatcher.size).toBe(0)
    expect(got).toEqual([])
  })
})
