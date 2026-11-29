// #EXP-2225: the code reads' in-process cache. A read keyed by an object
// sha (or a commit sha + path) never changes, so it lives until the byte
// budget evicts it (LRU); a ref → sha answer carries a TTL. Pure.

interface Entry<V> {
  value: V
  bytes: number
  /** epoch ms; null = immutable. */
  expiresAt: number | null
}

export class CodeCache<V> {
  private readonly entries = new Map<string, Entry<V>>()
  private total = 0

  constructor(
    private readonly opts: {
      /** The byte budget across entries (estimated by `size`). */
      maxBytes: number
      /** An entry's estimated bytes. */
      size: (value: V) => number
      /** A single entry above this is not kept (defaults to a quarter of the budget). */
      maxEntryBytes?: number
      now?: () => number
    }
  ) {}

  get bytes(): number {
    return this.total
  }

  get size(): number {
    return this.entries.size
  }

  get(key: string): V | undefined {
    const entry = this.entries.get(key)
    if (!entry) return undefined
    if (entry.expiresAt !== null && entry.expiresAt <= this.now()) {
      this.delete(key)
      return undefined
    }
    // LRU touch
    this.entries.delete(key)
    this.entries.set(key, entry)
    return entry.value
  }

  /** `ttlMs` unset = immutable (an object sha's answer). */
  set(key: string, value: V, ttlMs?: number): void {
    const bytes = Math.max(1, this.opts.size(value))
    this.delete(key)
    if (bytes > (this.opts.maxEntryBytes ?? this.opts.maxBytes / 4)) return
    this.entries.set(key, { value, bytes, expiresAt: ttlMs === undefined ? null : this.now() + ttlMs })
    this.total += bytes
    while (this.total > this.opts.maxBytes) {
      const oldest = this.entries.keys().next().value
      if (oldest === undefined) break
      this.delete(oldest)
    }
  }

  delete(key: string): void {
    const entry = this.entries.get(key)
    if (!entry) return
    this.entries.delete(key)
    this.total -= entry.bytes
  }

  clear(): void {
    this.entries.clear()
    this.total = 0
  }

  private now(): number {
    return this.opts.now?.() ?? Date.now()
  }
}

/** A rough JSON size: enough for a byte budget. */
export function jsonBytes(value: unknown): number {
  try {
    return JSON.stringify(value)?.length ?? 1
  } catch {
    return 1
  }
}
