// #EXP-2241: per-mount reads answer from the page-life cache.
import { describe, expect, it, vi } from "vitest"
import { cachedQuery, clearCachedQueries } from "./cached-query"

describe(`cachedQuery`, () => {
  it(`asks once while the answer is fresh, again once it is old`, async () => {
    let clock = 0
    const cache = cachedQuery<number>(1000, () => clock)
    const read = vi.fn(async () => 1)
    expect(cache.peek(`a`)).toBeUndefined()
    expect(await cache.load(`a`, read)).toBe(1)
    expect(await cache.load(`a`, read)).toBe(1)
    expect(read).toHaveBeenCalledTimes(1)
    expect(cache.peek(`a`)).toBe(1)
    clock = 1000
    read.mockResolvedValueOnce(2)
    expect(await cache.load(`a`, read)).toBe(2)
    expect(read).toHaveBeenCalledTimes(2)
  })

  it(`keeps one request per key in flight and separate answers per key`, async () => {
    const cache = cachedQuery<string>(1000)
    const read = vi.fn(async () => `x`)
    const [first, second, other] = await Promise.all([cache.load(`a`, read), cache.load(`a`, read), cache.load(`b`, async () => `y`)])
    expect([first, second, other]).toEqual([`x`, `x`, `y`])
    expect(read).toHaveBeenCalledTimes(1)
  })

  it(`asks again when forced`, async () => {
    const cache = cachedQuery<number>(1000)
    const read = vi.fn(async () => 1)
    await cache.load(`a`, read)
    await cache.load(`a`, read, { force: true })
    expect(read).toHaveBeenCalledTimes(2)
  })

  it(`keeps the last answer when a later read fails`, async () => {
    let clock = 0
    const cache = cachedQuery<number>(1000, () => clock)
    await cache.load(`a`, async () => 1)
    clock = 5000
    await expect(cache.load(`a`, async () => Promise.reject(new Error(`offline`)))).rejects.toThrow(`offline`)
    expect(cache.peek(`a`)).toBe(1)
  })

  it(`forgets everything on a sign-out, also an answer still in flight`, async () => {
    const cache = cachedQuery<number>(1000)
    await cache.load(`a`, async () => 1)
    let answer: (value: number) => void = () => undefined
    const slow = cache.load(`b`, () => new Promise<number>((resolve) => (answer = resolve)))
    clearCachedQueries()
    answer(2)
    await slow
    expect(cache.peek(`a`)).toBeUndefined()
    expect(cache.peek(`b`)).toBeUndefined()
  })
})
