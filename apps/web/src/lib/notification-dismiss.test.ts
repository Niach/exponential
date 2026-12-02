import { beforeEach, describe, expect, it, vi } from "vitest"

// #EXP-1815 (notification-delivery.json CLEARING): the rows a read write
// turned read go out as ONE silent push to the reader's devices.
const { selectResults } = vi.hoisted(() => ({ selectResults: [] as unknown[][] }))

vi.mock(`@/db/connection`, () => ({
  db: {
    select: () => {
      const p = Promise.resolve(selectResults.shift() ?? []) as Promise<unknown[]> & Record<string, () => unknown>
      for (const m of [`from`, `where`]) p[m] = () => p
      return p
    },
  },
}))
vi.mock(`@/lib/integrations/fcm`, () => ({ sendToUsers: vi.fn(async () => {}) }))

import { sendToUsers } from "@/lib/integrations/fcm"
import { dismissReadNotifications, readCardNotificationsInTx } from "./notification-dismiss"

const row = (id: string, extra: Partial<{ issueId: string; sessionId: string; type: string }> = {}) => ({
  id,
  type: extra.type ?? `agent_message`,
  issueId: extra.issueId ?? null,
  sessionId: extra.sessionId ?? null,
  deviceId: null,
})

beforeEach(() => {
  selectResults.length = 0
  vi.mocked(sendToUsers).mockClear()
})

describe(`dismissReadNotifications`, () => {
  it(`nothing turned read: no push`, async () => {
    await dismissReadNotifications({ userId: `u1`, rows: [] })
    expect(sendToUsers).not.toHaveBeenCalled()
  })

  it(`a few rows: one silent push naming their ids`, async () => {
    selectResults.push([{ id: `s1`, rootId: `r1` }])
    await dismissReadNotifications({ userId: `u1`, rows: [row(`n1`, { sessionId: `s1` }), row(`n2`, { issueId: `i1` })] })
    expect(sendToUsers).toHaveBeenCalledWith([{ userId: `u1` }], {
      title: ``,
      data: { type: `dismiss`, ids: `n1,n2` },
      silent: true,
    })
  })

  it(`many rows: the distinct threads, a session row's chat = its root`, async () => {
    selectResults.push([{ id: `s1`, rootId: `r1` }])
    const rows = Array.from({ length: 61 }, (_, i) => row(`n${i}`, i % 2 ? { sessionId: `s1` } : { issueId: `i1` }))
    await dismissReadNotifications({ userId: `u1`, rows })
    expect(vi.mocked(sendToUsers).mock.calls[0]![1].data).toEqual({ type: `dismiss`, threads: `issue:i1,session:r1` })
  })

  it(`one team's mark all read: all of that team`, async () => {
    await dismissReadNotifications({ userId: `u1`, rows: [row(`n1`)], all: true, teamId: `t1` })
    expect(vi.mocked(sendToUsers).mock.calls[0]![1].data).toEqual({ type: `dismiss`, all: `1`, teamId: `t1` })
  })
})

// #EXP-2292 (notification-actions.json CLEARS): a card that stops waiting
// reads its rows; their push leaves the phones once the write committed.
describe(`readCardNotificationsInTx`, () => {
  const tx = (returned: unknown[]) => {
    const calls: unknown[] = []
    const chain = {
      set: (v: unknown) => (calls.push(v), chain),
      where: () => chain,
      returning: async () => returned,
    }
    return { tx: { update: () => chain } as never, calls }
  }

  it(`no rows of the card: nothing scheduled`, async () => {
    vi.useFakeTimers()
    const { tx: t } = tx([])
    await readCardNotificationsInTx(t, [`m1`], new Date())
    await vi.runAllTimersAsync()
    expect(sendToUsers).not.toHaveBeenCalled()
    vi.useRealTimers()
  })

  it(`committed: one dismiss per reader naming its rows`, async () => {
    vi.useFakeTimers()
    const { tx: t } = tx([{ ...row(`n1`, { sessionId: `s1` }), userId: `u1` }])
    selectResults.push([{ id: `n1` }], [{ id: `s1`, rootId: `r1` }])
    await readCardNotificationsInTx(t, [`m1`], new Date())
    await vi.advanceTimersByTimeAsync(1_000)
    expect(sendToUsers).toHaveBeenCalledWith([{ userId: `u1` }], {
      title: ``,
      data: { type: `dismiss`, ids: `n1` },
      silent: true,
    })
    vi.useRealTimers()
  })

  it(`rolled back (still unread on both looks): nothing pulled`, async () => {
    vi.useFakeTimers()
    const { tx: t } = tx([{ ...row(`n1`), userId: `u1` }])
    selectResults.push([], [])
    await readCardNotificationsInTx(t, [`m1`], new Date())
    await vi.runAllTimersAsync()
    expect(sendToUsers).not.toHaveBeenCalled()
    vi.useRealTimers()
  })
})
