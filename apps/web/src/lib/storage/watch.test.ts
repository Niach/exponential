import { describe, expect, it, vi } from "vitest"

vi.mock(`@/lib/storage/index`, () => ({ getObject: vi.fn(), uploadObject: vi.fn() }))
vi.mock(`./index`, () => ({ getObject: vi.fn(), uploadObject: vi.fn() }))
vi.mock(`@/lib/metrics/registry`, () => ({ reportSchedulerRun: vi.fn() }))
vi.mock(`@/lib/memory-watch`, () => ({ memoryWatchEnabled: () => false }))

import { callStatsLine, isStorageStall, outcomeOf, recordCall, recordPresign, takeCallStats } from "./call-stats"
import { StorageThrottledError } from "./errors"
import { STORAGE_WATCH_SLOW_MS, storageWatchTick, type StorageWatchDeps } from "./watch"

function clock(steps: number[]) {
  let t = 0
  let i = 0
  return () => {
    const now = t
    t += steps[i++] ?? 0
    return now
  }
}

const noStats = () => ({ commands: [], presigned: { put: 0, get: 0 } })

describe(`call stats (#PERF-33)`, () => {
  it(`counts calls per command with their failures, then starts over`, () => {
    takeCallStats()
    recordCall(`PutObjectCommand`, 100, `ok`)
    recordCall(`PutObjectCommand`, 5_000, `timeout`)
    recordCall(`GetObjectCommand`, 40, `ok`)
    recordCall(`PutObjectCommand`, 300, `throttled`)
    recordPresign(`get`)
    recordPresign(`get`)
    const stats = takeCallStats()
    expect(stats.commands).toEqual([
      { command: `PutObjectCommand`, calls: 3, avgMs: 1800, maxMs: 5000, bytes: 0, timeout: 1, throttled: 1, error: 0 },
      { command: `GetObjectCommand`, calls: 1, avgMs: 40, maxMs: 40, bytes: 0, timeout: 0, throttled: 0, error: 0 },
    ])
    expect(callStatsLine(stats)).toBe(`PutObject 3 avg 1800 max 5000 ms (1 timeout, 1 throttled); GetObject 1 avg 40 max 40 ms; presigned put 0 get 2`)
    expect(takeCallStats()).toEqual({ commands: [], presigned: { put: 0, get: 0 } })
  })

  it(`counts bytes sent and shares one counter across module copies`, async () => {
    takeCallStats()
    recordCall(`PutObjectCommand`, 10, `ok`, 262_144)
    vi.resetModules()
    const copy = await import(`./call-stats`)
    copy.recordCall(`PutObjectCommand`, 30, `timeout`, 262_144)
    const stats = takeCallStats()
    expect(stats.commands).toEqual([{ command: `PutObjectCommand`, calls: 2, avgMs: 20, maxMs: 30, bytes: 524_288, timeout: 1, throttled: 0, error: 0 }])
    expect(callStatsLine(stats)).toBe(`PutObject 2 512 KB avg 20 max 30 ms (1 timeout); presigned put 0 get 0`)
  })

  it(`tells a timeout and a throttle from other failures`, () => {
    expect(outcomeOf({ name: `TimeoutError` })).toBe(`timeout`)
    expect(outcomeOf({ code: `ETIMEDOUT` })).toBe(`timeout`)
    expect(outcomeOf({ name: `SlowDown`, $metadata: { httpStatusCode: 503 } })).toBe(`throttled`)
    expect(outcomeOf({ $metadata: { httpStatusCode: 429 } })).toBe(`throttled`)
    expect(outcomeOf({ name: `AccessDenied`, $metadata: { httpStatusCode: 403 } })).toBe(`error`)
    expect(outcomeOf(null)).toBe(`error`)
    expect(isStorageStall({ name: `TimeoutError` })).toBe(true)
    expect(isStorageStall(new StorageThrottledError())).toBe(true)
    expect(isStorageStall({ name: `AccessDenied`, $metadata: { httpStatusCode: 403 } })).toBe(false)
  })
})

describe(`storage watch tick (#PERF-33)`, () => {
  const deps = (over: Partial<StorageWatchDeps>): StorageWatchDeps => ({
    put: async () => {},
    get: async () => {},
    stats: noStats,
    now: clock([30, 0, 20, 0]),
    ...over,
  })

  it(`a healthy minute is one info line with both latencies and the minute's calls`, async () => {
    const out = await storageWatchTick(deps({}))
    expect(out.slow).toBe(false)
    expect(out.line).toBe(`[storage-watch] probe put 30 ms, get 20 ms | last minute: presigned put 0 get 0`)
  })

  it(`a slow 256 KB put counts as slow and is named in the line`, async () => {
    const out = await storageWatchTick(deps({ now: clock([30, 0, 20, 0, 5_000, 0]), putLarge: async () => {} }))
    expect(out.slow).toBe(true)
    expect(out.line).toBe(`[storage-watch] probe put 30 ms, get 20 ms, put 256 KB 5000 ms | last minute: presigned put 0 get 0`)
  })

  it(`a slow put counts as slow, not broken (no warning)`, async () => {
    const out = await storageWatchTick(deps({ now: clock([STORAGE_WATCH_SLOW_MS, 0, 10, 0]) }))
    expect(out.slow).toBe(true)
    expect(out.broken).toBe(false)
  })

  it(`a failed put names its error and skips the get`, async () => {
    const get = vi.fn(async () => {})
    const err = Object.assign(new Error(`t`), { name: `TimeoutError` })
    const out = await storageWatchTick(deps({ put: async () => Promise.reject(err), get, now: clock([5_000]) }))
    expect(get).not.toHaveBeenCalled()
    expect(out.slow).toBe(true)
    expect(out.broken).toBe(false)
    expect(out.line).toContain(`probe put 5000 ms (TimeoutError), get 0 ms (skipped)`)
  })

  it(`a put the store refuses is broken (the warning)`, async () => {
    const err = Object.assign(new Error(`t`), { name: `AccessDenied`, $metadata: { httpStatusCode: 403 } })
    const out = await storageWatchTick(deps({ put: async () => Promise.reject(err), now: clock([20]) }))
    expect(out.broken).toBe(true)
  })
})
