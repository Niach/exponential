// #EXP-2226 (#EXP-2173 Phase 3): eCode's packs read BY THE SERVER, no git
// and no device. A pack in the bucket is what `git pack-objects --stdout`
// wrote on a device (`crates/ecode/src/exp_git.rs`: never thin, no `.idx`
// beside it), so the server builds its own index once per pack (`buildIndex`:
// one pass for the entry spans, one resolving every delta, the trailer and
// every object's sha checked) and afterwards reads ONE object by its exact
// byte span(s) (`readPackObject`, range reads on the bucket). Every object
// read is checked against its sha again (`hashObject`). Pure: the bytes
// come from a `ByteSource` (a file, the bucket, a buffer in tests).
import { createHash } from "node:crypto"
import { inflateSync } from "node:zlib"

export type ObjectType = `commit` | `tree` | `blob` | `tag`

const TYPES: Record<number, ObjectType> = { 1: `commit`, 2: `tree`, 3: `blob`, 4: `tag` }
const TYPE_CODES: Record<ObjectType, number> = { commit: 1, tree: 2, blob: 3, tag: 4 }
const OFS_DELTA = 6
const REF_DELTA = 7

/** Random access to a pack's bytes. */
export interface ByteSource {
  readonly size: number
  read(offset: number, length: number): Promise<Uint8Array>
}

export class PackError extends Error {
  constructor(message: string) {
    super(message)
    this.name = `PackError`
  }
}

export const bufferSource = (bytes: Uint8Array): ByteSource => ({
  size: bytes.length,
  read: async (offset, length) => bytes.subarray(offset, Math.min(bytes.length, offset + length)),
})

/** git's object id: sha1 over `<type> <size>\0<content>`. */
export function hashObject(type: ObjectType, content: Uint8Array): string {
  return createHash(`sha1`).update(`${type} ${content.length}\0`).update(content).digest(`hex`)
}

/** The largest zlib stream deflate can make of `size` bytes (stored blocks:
 *  5 bytes per 16 KB block, the 2-byte header and the 4-byte adler). */
export function deflateBound(size: number): number {
  return size + Math.ceil(size / 16_000) * 5 + 64
}

interface EntryHeader {
  /** The raw pack type (1-4, 6 ofs delta, 7 ref delta). */
  code: number
  /** The inflated size of THIS entry's data (a delta's instructions). */
  size: number
  /** Where the zlib stream starts. */
  dataOffset: number
  /** An ofs delta's base entry offset. */
  baseOffset: number | null
  /** A ref delta's base sha. */
  baseSha: string | null
}

/** One entry's header, parsed from bytes starting at the entry (`at` = its pack offset). */
function parseHeader(bytes: Uint8Array, at: number): EntryHeader {
  let i = 0
  let c = bytes[i++]!
  const code = (c >> 4) & 7
  let size = c & 15
  let shift = 4
  while (c & 0x80) {
    if (i >= bytes.length) throw new PackError(`truncated entry header at ${at}`)
    c = bytes[i++]!
    size += (c & 0x7f) * 2 ** shift
    shift += 7
  }
  let baseOffset: number | null = null
  let baseSha: string | null = null
  if (code === OFS_DELTA) {
    c = bytes[i++]!
    let off = c & 0x7f
    while (c & 0x80) {
      c = bytes[i++]!
      off = (off + 1) * 128 + (c & 0x7f)
    }
    baseOffset = at - off
    if (baseOffset < 12) throw new PackError(`bad delta base at ${at}`)
  } else if (code === REF_DELTA) {
    baseSha = Buffer.from(bytes.subarray(i, i + 20)).toString(`hex`)
    i += 20
  } else if (!TYPES[code]) {
    throw new PackError(`unknown entry type ${code} at ${at}`)
  }
  return { code, size, dataOffset: at + i, baseOffset, baseSha }
}

/** Inflates one zlib stream at the head of `bytes`: the data and the
 *  compressed bytes it consumed. */
function inflateHead(bytes: Uint8Array, expected: number, at: number): { data: Buffer; consumed: number } {
  try {
    const out = inflateSync(bytes, { info: true }) as unknown as { buffer: Buffer; engine: { bytesWritten: number } }
    if (out.buffer.length !== expected) throw new PackError(`entry at ${at}: ${out.buffer.length} bytes, header said ${expected}`)
    return { data: out.buffer, consumed: out.engine.bytesWritten }
  } catch (err) {
    if (err instanceof PackError) throw err
    throw new PackError(`entry at ${at} does not inflate: ${(err as Error).message}`)
  }
}

function readVarint(delta: Uint8Array, pos: { i: number }): number {
  let value = 0
  let shift = 0
  let c: number
  do {
    c = delta[pos.i++]!
    value += (c & 0x7f) * 2 ** shift
    shift += 7
  } while (c & 0x80)
  return value
}

/** git's delta: `base` + copy/insert instructions → the target. */
export function applyDelta(base: Uint8Array, delta: Uint8Array): Uint8Array {
  const pos = { i: 0 }
  const baseSize = readVarint(delta, pos)
  if (baseSize !== base.length) throw new PackError(`delta base is ${base.length} bytes, expected ${baseSize}`)
  const size = readVarint(delta, pos)
  const out = new Uint8Array(size)
  let o = 0
  while (pos.i < delta.length) {
    const op = delta[pos.i++]!
    if (op & 0x80) {
      let off = 0
      let len = 0
      if (op & 1) off |= delta[pos.i++]!
      if (op & 2) off |= delta[pos.i++]! << 8
      if (op & 4) off |= delta[pos.i++]! << 16
      if (op & 8) off += delta[pos.i++]! * 2 ** 24
      if (op & 16) len |= delta[pos.i++]!
      if (op & 32) len |= delta[pos.i++]! << 8
      if (op & 64) len |= delta[pos.i++]! << 16
      if (len === 0) len = 0x10000
      if (off + len > base.length || o + len > size) throw new PackError(`delta copy out of range`)
      out.set(base.subarray(off, off + len), o)
      o += len
    } else if (op > 0) {
      if (o + op > size || pos.i + op > delta.length) throw new PackError(`delta insert out of range`)
      out.set(delta.subarray(pos.i, pos.i + op), o)
      pos.i += op
      o += op
    } else {
      throw new PackError(`delta opcode 0`)
    }
  }
  if (o !== size) throw new PackError(`delta made ${o} bytes, expected ${size}`)
  return out
}

// ── the index ────────────────────────────────────────────────────────────
//
// Binary, stored per pack (`repo_pack_indexes.data`): `EXPI`, version 1,
// count N, then N-long arrays in sha order: shas (20 B), entry offsets (u32),
// entry ends (u32: the next entry's offset), final types (u8), delta bases
// (i32: the base's position in sha order, -1 = none), final sizes (u32), and
// the pack's own trailer sha (20 B).

export interface PackIndex {
  count: number
  shas: Uint8Array
  offsets: Uint32Array
  ends: Uint32Array
  types: Uint8Array
  bases: Int32Array
  sizes: Uint32Array
  checksum: string
  /** fanout[b] = how many shas start below byte b+1. */
  fanout: Uint32Array
}

const MAGIC = 0x45585049 // EXPI

export function serializeIndex(index: PackIndex): Uint8Array {
  const n = index.count
  const out = Buffer.alloc(12 + n * (20 + 4 + 4 + 1 + 4 + 4) + 20)
  out.writeUInt32BE(MAGIC, 0)
  out.writeUInt32BE(1, 4)
  out.writeUInt32BE(n, 8)
  let p = 12
  out.set(index.shas, p)
  p += n * 20
  for (const arr of [index.offsets, index.ends]) {
    for (let i = 0; i < n; i++) out.writeUInt32BE(arr[i]!, p + i * 4)
    p += n * 4
  }
  out.set(index.types, p)
  p += n
  for (let i = 0; i < n; i++) out.writeInt32BE(index.bases[i]!, p + i * 4)
  p += n * 4
  for (let i = 0; i < n; i++) out.writeUInt32BE(index.sizes[i]!, p + i * 4)
  p += n * 4
  out.write(index.checksum, p, `hex`)
  return out
}

export function parseIndex(data: Uint8Array): PackIndex {
  const buf = Buffer.from(data.buffer, data.byteOffset, data.byteLength)
  if (buf.length < 32 || buf.readUInt32BE(0) !== MAGIC || buf.readUInt32BE(4) !== 1) throw new PackError(`not a pack index`)
  const n = buf.readUInt32BE(8)
  if (buf.length !== 12 + n * 37 + 20) throw new PackError(`pack index size mismatch`)
  let p = 12
  const shas = new Uint8Array(buf.subarray(p, p + n * 20))
  p += n * 20
  const u32 = () => {
    const arr = new Uint32Array(n)
    for (let i = 0; i < n; i++) arr[i] = buf.readUInt32BE(p + i * 4)
    p += n * 4
    return arr
  }
  const offsets = u32()
  const ends = u32()
  const types = new Uint8Array(buf.subarray(p, p + n))
  p += n
  const bases = new Int32Array(n)
  for (let i = 0; i < n; i++) bases[i] = buf.readInt32BE(p + i * 4)
  p += n * 4
  const sizes = u32()
  const checksum = buf.subarray(p, p + 20).toString(`hex`)
  return { count: n, shas, offsets, ends, types, bases, sizes, checksum, fanout: fanoutOf(shas, n) }
}

function fanoutOf(shas: Uint8Array, n: number): Uint32Array {
  const fanout = new Uint32Array(256)
  for (let i = 0; i < n; i++) fanout[shas[i * 20]!]!++
  for (let b = 1; b < 256; b++) fanout[b]! += fanout[b - 1]!
  return fanout
}

/** The position of `sha` (40 hex) in the index, -1 = not in this pack. */
export function findInIndex(index: PackIndex, sha: string): number {
  if (!/^[0-9a-f]{40}$/.test(sha)) return -1
  const key = Buffer.from(sha, `hex`)
  let lo = key[0] === 0 ? 0 : index.fanout[key[0]! - 1]!
  let hi = index.fanout[key[0]!]!
  while (lo < hi) {
    const mid = (lo + hi) >>> 1
    const cmp = Buffer.compare(index.shas.subarray(mid * 20, mid * 20 + 20), key)
    if (cmp === 0) return mid
    if (cmp < 0) lo = mid + 1
    else hi = mid
  }
  return -1
}

/** Every sha starting with `prefix` (abbreviated shas), at most `max`. */
export function findPrefix(index: PackIndex, prefix: string, max = 2): string[] {
  const out: string[] = []
  if (!/^[0-9a-f]{4,40}$/.test(prefix)) return out
  const first = Number.parseInt(prefix.slice(0, 2), 16)
  for (let i = first === 0 ? 0 : index.fanout[first - 1]!; i < index.fanout[first]! && out.length < max; i++) {
    const hex = Buffer.from(index.shas.subarray(i * 20, i * 20 + 20)).toString(`hex`)
    if (hex.startsWith(prefix)) out.push(hex)
  }
  return out
}

export const shaAt = (index: PackIndex, i: number) => Buffer.from(index.shas.subarray(i * 20, i * 20 + 20)).toString(`hex`)
export const typeAt = (index: PackIndex, i: number): ObjectType => TYPES[index.types[i]!]!

/** A tiny LRU by byte budget. */
export class ByteLru<K, V extends { length: number }> {
  private map = new Map<K, V>()
  private bytes = 0
  constructor(private readonly budget: number) {}
  get(key: K): V | undefined {
    const value = this.map.get(key)
    if (value !== undefined) {
      this.map.delete(key)
      this.map.set(key, value)
    }
    return value
  }
  set(key: K, value: V): void {
    if (value.length > this.budget / 4) return
    const old = this.map.get(key)
    if (old) {
      this.bytes -= old.length
      this.map.delete(key)
    }
    this.map.set(key, value)
    this.bytes += value.length
    for (const [k, v] of this.map) {
      if (this.bytes <= this.budget) break
      this.map.delete(k)
      this.bytes -= v.length
    }
  }
  clear(): void {
    this.map.clear()
    this.bytes = 0
  }
}

/** Reads one entry's inflated data given its exact span. */
async function readSpan(source: ByteSource, offset: number, end: number): Promise<{ header: EntryHeader; data: Buffer }> {
  const bytes = await source.read(offset, end - offset)
  const header = parseHeader(bytes, offset)
  const { data } = inflateHead(bytes.subarray(header.dataOffset - offset), header.size, offset)
  return { header, data }
}

/** Builds a pack's index: every entry's span, its resolved type, size and
 *  sha, the trailer checked. `maxObjects` caps a hostile header. */
export async function buildIndex(source: ByteSource, opts: { cacheBytes?: number } = {}): Promise<PackIndex> {
  if (source.size < 32) throw new PackError(`pack too small`)
  const head = Buffer.from(await source.read(0, 12))
  if (head.toString(`latin1`, 0, 4) !== `PACK`) throw new PackError(`not a pack`)
  const version = head.readUInt32BE(4)
  if (version !== 2 && version !== 3) throw new PackError(`pack version ${version}`)
  const n = head.readUInt32BE(8)
  const dataEnd = source.size - 20
  if (n > dataEnd / 2) throw new PackError(`pack claims ${n} objects`)

  // The trailer: sha1 over everything before it.
  const trailer = createHash(`sha1`)
  const CHUNK = 8 * 1024 * 1024
  for (let at = 0; at < dataEnd; at += CHUNK) trailer.update(await source.read(at, Math.min(CHUNK, dataEnd - at)))
  const checksum = Buffer.from(await source.read(dataEnd, 20)).toString(`hex`)
  if (trailer.digest(`hex`) !== checksum) throw new PackError(`pack checksum mismatch`)

  // Pass 1: spans, headers; non-delta objects hashed on the way.
  const offsets: number[] = new Array(n)
  const ends: number[] = new Array(n)
  const codes = new Uint8Array(n)
  const baseOffsets: Array<number | null> = new Array(n)
  const baseShas: Array<string | null> = new Array(n)
  const shas: Array<string | null> = new Array(n).fill(null)
  const types = new Uint8Array(n)
  const sizes = new Uint32Array(n)
  const byOffset = new Map<number, number>()
  let at = 12
  for (let i = 0; i < n; i++) {
    if (at >= dataEnd) throw new PackError(`pack ends after ${i} of ${n} objects`)
    const peek = await source.read(at, Math.min(64, dataEnd - at))
    const header = parseHeader(peek, at)
    const window = await source.read(header.dataOffset, Math.min(deflateBound(header.size), dataEnd - header.dataOffset))
    const { data, consumed } = inflateHead(window, header.size, at)
    offsets[i] = at
    ends[i] = header.dataOffset + consumed
    codes[i] = header.code
    baseOffsets[i] = header.baseOffset
    baseShas[i] = header.baseSha
    byOffset.set(at, i)
    if (TYPES[header.code]) {
      types[i] = header.code
      sizes[i] = data.length
      shas[i] = hashObject(TYPES[header.code]!, data)
    }
    at = ends[i]!
  }
  if (at !== dataEnd) throw new PackError(`pack has ${dataEnd - at} trailing bytes`)

  // Pass 2: resolve every delta (bases cached by entry, re-read when evicted).
  const bySha = new Map<string, number>()
  for (let i = 0; i < n; i++) if (shas[i]) bySha.set(shas[i]!, i)
  const cache = new ByteLru<number, Uint8Array>(opts.cacheBytes ?? 64 * 1024 * 1024)
  const baseIndex = new Int32Array(n).fill(-1)
  const baseOf = (i: number): number => {
    if (baseOffsets[i] != null) {
      const b = byOffset.get(baseOffsets[i]!)
      if (b === undefined) throw new PackError(`delta at ${offsets[i]} has no base entry`)
      return b
    }
    const b = bySha.get(baseShas[i]!)
    if (b === undefined) throw new PackError(`thin pack: base ${baseShas[i]} is not in it`)
    return b
  }
  const content = async (i: number): Promise<Uint8Array> => {
    const hit = cache.get(i)
    if (hit) return hit
    // Walk down to a cached entry or a full object, then apply up.
    const chain: number[] = []
    let j = i
    let base: Uint8Array | undefined
    for (;;) {
      const cached = j === i ? undefined : cache.get(j)
      if (cached) {
        base = cached
        break
      }
      chain.push(j)
      if (TYPES[codes[j]!]) break
      j = baseOf(j)
      if (chain.length > 10_000) throw new PackError(`delta chain too deep`)
    }
    for (let k = chain.length - 1; k >= 0; k--) {
      const e = chain[k]!
      const { data } = await readSpan(source, offsets[e]!, ends[e]!)
      base = TYPES[codes[e]!] ? data : applyDelta(base!, data)
      cache.set(e, base)
    }
    return base!
  }
  const rootType = (i: number): number => {
    let j = i
    for (let guard = 0; !TYPES[codes[j]!]; guard++) {
      if (guard > 10_000) throw new PackError(`delta chain too deep`)
      j = baseOf(j)
    }
    return codes[j]!
  }
  // Ref deltas may point at deltas resolved later: loop until stable.
  let pending = [...Array(n).keys()].filter((i) => !shas[i])
  while (pending.length > 0) {
    const next: number[] = []
    for (const i of pending) {
      if (baseOffsets[i] == null && !bySha.has(baseShas[i]!)) {
        next.push(i)
        continue
      }
      const data = await content(i)
      types[i] = rootType(i)
      sizes[i] = data.length
      shas[i] = hashObject(TYPES[types[i]!]!, data)
      bySha.set(shas[i]!, i)
      baseIndex[i] = baseOf(i)
    }
    if (next.length === pending.length) throw new PackError(`thin pack: ${next.length} deltas without a base`)
    pending = next
  }

  // Sort by sha.
  const order = [...Array(n).keys()].sort((a, b) => (shas[a]! < shas[b]! ? -1 : shas[a]! > shas[b]! ? 1 : 0))
  const position = new Int32Array(n)
  order.forEach((orig, pos) => (position[orig] = pos))
  const index: PackIndex = {
    count: n,
    shas: new Uint8Array(n * 20),
    offsets: new Uint32Array(n),
    ends: new Uint32Array(n),
    types: new Uint8Array(n),
    bases: new Int32Array(n),
    sizes: new Uint32Array(n),
    checksum,
    fanout: new Uint32Array(256),
  }
  order.forEach((orig, pos) => {
    index.shas.set(Buffer.from(shas[orig]!, `hex`), pos * 20)
    index.offsets[pos] = offsets[orig]!
    index.ends[pos] = ends[orig]!
    index.types[pos] = types[orig]!
    index.bases[pos] = baseIndex[orig]! < 0 ? -1 : position[baseIndex[orig]!]!
    index.sizes[pos] = sizes[orig]!
  })
  index.fanout = fanoutOf(index.shas, n)
  return index
}

/** The spans one object's read needs (itself and its delta bases, leaf
 *  first), stopping at an entry `have` already holds. */
export function chainOf(index: PackIndex, i: number, have: (pos: number) => boolean): number[] {
  const chain: number[] = []
  let j = i
  while (j >= 0) {
    if (chain.length > 0 && have(j)) break
    chain.push(j)
    j = index.bases[j]!
    if (chain.length > 10_000) throw new PackError(`delta chain too deep`)
  }
  return chain
}

/** Reads object `i` of a pack: the spans of its chain (fetched together,
 *  one coalesced range when they sit close), the deltas applied, the
 *  result hash-checked. `cache` holds resolved entries by position. */
export async function readPackObject(
  source: ByteSource,
  index: PackIndex,
  i: number,
  cache?: { get(pos: number): Uint8Array | undefined; set(pos: number, data: Uint8Array): void }
): Promise<{ type: ObjectType; data: Uint8Array }> {
  const type = typeAt(index, i)
  const hit = cache?.get(i)
  if (hit) return { type, data: hit }
  const chain = chainOf(index, i, (pos) => cache?.get(pos) !== undefined)
  const last = chain[chain.length - 1]!
  let base: Uint8Array | undefined = index.bases[last]! >= 0 ? cache?.get(index.bases[last]!) : undefined
  // One coalesced read when the chain's spans fit in 4 MB, else one each.
  const lo = Math.min(...chain.map((p) => index.offsets[p]!))
  const hi = Math.max(...chain.map((p) => index.ends[p]!))
  const spans = new Map<number, Uint8Array>()
  if (hi - lo <= 4 * 1024 * 1024) {
    const all = await source.read(lo, hi - lo)
    for (const p of chain) spans.set(p, all.subarray(index.offsets[p]! - lo, index.ends[p]! - lo))
  } else {
    const parts = await Promise.all(chain.map((p) => source.read(index.offsets[p]!, index.ends[p]! - index.offsets[p]!)))
    chain.forEach((p, k) => spans.set(p, parts[k]!))
  }
  for (let k = chain.length - 1; k >= 0; k--) {
    const p = chain[k]!
    const bytes = spans.get(p)!
    const header = parseHeader(bytes, index.offsets[p]!)
    const { data } = inflateHead(bytes.subarray(header.dataOffset - index.offsets[p]!), header.size, index.offsets[p]!)
    base = TYPES[header.code] ? data : applyDelta(base!, data)
    // Every object on the chain is checked against its own sha.
    if (hashObject(typeAt(index, p), base) !== shaAt(index, p)) throw new PackError(`object ${shaAt(index, p)} fails its hash check`)
    cache?.set(p, base)
  }
  return { type, data: base! }
}

export { TYPE_CODES }
