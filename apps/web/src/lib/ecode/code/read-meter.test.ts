import { describe, expect, it, vi } from "vitest"
import { bucketSource, PACK_CHUNK_BYTES } from "@/lib/ecode/code/object-store"
import { ReadMeter, waiting } from "@/lib/ecode/code/read-meter"

vi.mock(`@/db/connection`, () => ({ db: {} }))
vi.mock(`@/lib/storage`, () => ({
  getObject: async (_key: string, { range }: { range: string }) => {
    const [from, to] = range.slice(`bytes=`.length).split(`-`).map(Number) as [number, number]
    return { Body: { transformToByteArray: async () => new Uint8Array(to - from + 1) } }
  },
}))

describe(`ReadMeter (#EXP-2866)`, () => {
  it(`counts overlapping waits once in ms, each in n, and the longest in max`, () => {
    let now = 0
    const meter = new ReadMeter(() => now)
    const a = meter.start(`storage`)
    now = 10
    const b = meter.start(`storage`)
    now = 30
    a()
    now = 50
    b()
    now = 100
    const c = meter.start(`storage`)
    now = 105
    c()
    c()
    expect(meter.report()).toEqual({ storage: { ms: 55, n: 3, max: 40 }, any: { ms: 55, n: 3, max: 40 } })
  })

  it(`a wait still open counts up to now`, () => {
    let now = 0
    const meter = new ReadMeter(() => now)
    meter.start(`index`)
    now = 70
    expect(meter.report()).toEqual({ index: { ms: 70, n: 1, max: 70 }, any: { ms: 70, n: 1, max: 70 } })
  })

  it(`waits of different kinds that overlap count once in any`, () => {
    let now = 0
    const meter = new ReadMeter(() => now)
    const build = meter.start(`build`)
    now = 10
    const storage = meter.start(`storage`)
    now = 30
    build()
    now = 40
    storage()
    expect(meter.report()).toEqual({ build: { ms: 30, n: 1, max: 30 }, storage: { ms: 30, n: 1, max: 30 }, any: { ms: 40, n: 2, max: 30 } })
  })

  it(`a blocked process shows as lag, a slow read does not`, async () => {
    const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms))
    const block = (ms: number) => {
      const end = performance.now() + ms
      while (performance.now() < end);
    }
    const blocked = new ReadMeter()
    await blocked.run(() =>
      waiting(`storage`, async () => {
        await sleep(1)
        block(300)
      })
    )
    // The wait looks long too: only the lag tells why.
    expect(blocked.report().storage!.ms).toBeGreaterThanOrEqual(290)
    expect(blocked.report().lag!.ms).toBeGreaterThanOrEqual(250)
    // Steady short pieces of work add up as well.
    const busy = new ReadMeter()
    await busy.run(async () => {
      for (let i = 0; i < 12; i++) {
        block(25)
        await new Promise((resolve) => setImmediate(resolve))
      }
    })
    expect(busy.report().lag!.ms).toBeGreaterThanOrEqual(100)
    const slow = new ReadMeter()
    await slow.run(() => waiting(`storage`, () => sleep(300)))
    expect(slow.report().storage!.ms).toBeGreaterThanOrEqual(290)
    expect(slow.report().lag?.ms ?? 0).toBeLessThan(slow.report().storage!.ms)
  })

  it(`reads find the meter of their own check; without one, or on a throw, nothing breaks`, async () => {
    const [one, two] = [new ReadMeter(), new ReadMeter()]
    const read = () => waiting(`storage`, async () => 1)
    await Promise.all([
      one.run(async () => (await read(), await read())),
      two.run(() => waiting(`packs`, async () => Promise.reject(new Error(`boom`))).catch(() => null)),
      read(),
    ])
    expect(one.report()).toMatchObject({ storage: { n: 2 } })
    expect(one.report()).not.toHaveProperty(`packs`)
    expect(two.report()).toMatchObject({ packs: { n: 1 } })
  })

  it(`a pack's bytes count when they come from the bucket, not from memory`, async () => {
    const meter = new ReadMeter()
    const source = bucketSource(`packs/${crypto.randomUUID()}`, 10 * PACK_CHUNK_BYTES)
    await meter.run(async () => {
      await source.read(0, 10)
      await source.read(20, 10)
      expect(meter.report()).toMatchObject({ storage: { n: 1 } })
      await source.read(PACK_CHUNK_BYTES, 5 * PACK_CHUNK_BYTES)
    })
    expect(meter.report()).toMatchObject({ storage: { n: 2 } })
  })
})
