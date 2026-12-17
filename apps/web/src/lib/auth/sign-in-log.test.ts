// @vitest-environment node
import { afterEach, describe, expect, it, vi } from "vitest"
import { logRefusedKey } from "./sign-in-log"

const noRow = { select: () => ({ from: () => ({ where: () => ({ limit: async () => [] }) }) }) }

afterEach(() => {
  vi.useRealTimers()
  vi.restoreAllMocks()
})

describe(`refused keys with no row`, () => {
  it(`are one counted line per place and minute, never the key`, async () => {
    vi.useFakeTimers({ toFake: [`Date`] })
    const start = Date.now()
    const info = vi.spyOn(console, `info`).mockImplementation(() => {})
    const lines = () => info.mock.calls.map(([line]) => JSON.parse(String(line).slice(10)) as Record<string, unknown>)
    for (let i = 0; i < 5; i++) await logRefusedKey(noRow as never, `expu_random${i}`, `/count-test`)
    await logRefusedKey(noRow as never, `expu_other`, `/other-place`)
    expect(lines().map((l) => [l.where, l.count])).toEqual([[`/count-test`, 1], [`/other-place`, 1]])
    vi.setSystemTime(start + 61_000)
    await logRefusedKey(noRow as never, `expu_random9`, `/count-test`)
    expect(lines().at(-1)).toMatchObject({ kind: `key-refused`, where: `/count-test`, userId: null, keyId: null, count: 5 })
    expect(JSON.stringify(info.mock.calls)).not.toContain(`expu_`)
  })
})
