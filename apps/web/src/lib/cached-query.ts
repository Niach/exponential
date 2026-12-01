// #EXP-2241: the answer of a read a screen asks on every mount
// (`appAccess.mine`, `devices.latestVersions`), kept for the page life. A
// screen starts from the last answer (`peek`) instead of its default, and
// `load` asks the server again only once that answer is older than
// `maxAgeMs` (one request per key at a time). A failed read keeps the last
// answer and rejects, so the caller's own handling stays.

export interface CachedQuery<T> {
  /** The last answer for `key`, however old (undefined = never answered). */
  peek: (key: string) => T | undefined
  /** The answer for `key`: the cached one while fresh, else `read`'s. */
  load: (key: string, read: () => Promise<T>, options?: { force?: boolean }) => Promise<T>
  /** Forget every answer (a sign-out, a test). */
  clear: () => void
}

const caches: CachedQuery<unknown>[] = []

export function cachedQuery<T>(maxAgeMs: number, now: () => number = Date.now): CachedQuery<T> {
  const answers = new Map<string, { value: T; at: number }>()
  const inflight = new Map<string, Promise<T>>()
  let generation = 0
  const cache: CachedQuery<T> = {
    peek: (key) => answers.get(key)?.value,
    load: (key, read, options) => {
      const hit = answers.get(key)
      if (hit && !options?.force && now() - hit.at < maxAgeMs) return Promise.resolve(hit.value)
      const running = inflight.get(key)
      if (running) return running
      const started = generation
      const request = read()
        .then((value) => {
          // An answer from before a `clear` describes the old account.
          if (started === generation) answers.set(key, { value, at: now() })
          return value
        })
        .finally(() => {
          if (inflight.get(key) === request) inflight.delete(key)
        })
      inflight.set(key, request)
      return request
    },
    clear: () => {
      generation += 1
      answers.clear()
      inflight.clear()
    },
  }
  caches.push(cache as CachedQuery<unknown>)
  return cache
}

/** Forget every cached answer of every cache (a sign-out). */
export function clearCachedQueries(): void {
  for (const cache of caches) cache.clear()
}
