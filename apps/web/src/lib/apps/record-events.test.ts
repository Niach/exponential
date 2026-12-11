// #VAPP-349: the event graph loads WITH the record writer, never on its first
// write. A lazy `import()` inside `emitRecordEventsInTx` loaded sessions,
// triggers and watches inside the write's transaction: seconds on a cold
// process (vitest's transform under load timed out the first write of
// records-transitions-read and share-links), with the row locks and txid held.
import { describe, expect, it, vi } from "vitest"

const loaded = vi.hoisted(() => ({ events: false, emitted: [] as string[] }))
vi.mock(`@/lib/events`, () => {
  loaded.events = true
  return { emitEventInTx: async (_tx: unknown, input: { name: string }) => void loaded.emitted.push(input.name) }
})

describe(`emitRecordEventsInTx`, () => {
  it(`has the event emitter before any write runs`, async () => {
    const { emitRecordEventsInTx } = await import(`@/lib/apps/record-events`)
    expect(loaded.events).toBe(true)
    await emitRecordEventsInTx({} as never, { id: `a`, slug: `hours`, teamId: `t` }, [{ kind: `entry`, op: `create`, recordId: `r` }], `u`)
    expect(loaded.emitted).toEqual([`app.hours.record.create`])
  })
})
