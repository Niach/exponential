// #EXP-2226: production's packs for the code reads. A repo's live packs
// (`repo_packs`) read with RANGE reads on the bucket; each pack's index is
// built ONCE by the server (the pack downloaded to a temp file, both passes
// on disk, `buildIndex` checks the trailer and every sha), stored in
// `repo_pack_indexes` and kept parsed in memory. No device is involved.
import { open, mkdtemp, rm } from "node:fs/promises"
import { createWriteStream } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { Readable } from "node:stream"
import { pipeline } from "node:stream/promises"
import { eq, inArray } from "drizzle-orm"
import { db } from "@/db/connection"
import { repoPackIndexes } from "@/db/schema"
import { livePacks, type PackRow } from "@/lib/ecode/git-store"
import { packReader, type ObjectReader, type PackHandle } from "@/lib/ecode/code/object-reader"
import { waiting } from "@/lib/ecode/code/read-meter"
import { buildIndex, ByteLru, parseIndex, serializeIndex, PackError, type ByteSource, type PackIndex } from "@/lib/ecode/code/pack"

/** The largest pack the server indexes (a repack makes one pack of the
 *  whole repo: past this the Code tab says the repo is too large). */
export const PACK_INDEX_MAX_BYTES = 2 * 1024 * 1024 * 1024

/** A pack past `PACK_INDEX_MAX_BYTES`: the server never reads this repo. */
export class PackTooLarge extends PackError {}

/** Parsed indexes by pack id, kept by size, not number: a push's pack takes
 *  a few KB, a whole repo's about 10 MB, and one busy repo has dozens. */
const parsed = new ByteLru<string, { index: PackIndex; length: number }>(256 * 1024 * 1024)
const building = new Map<string, Promise<PackIndex>>()

function remember(packId: string, index: PackIndex): PackIndex {
  // An object's index entry takes 37 bytes, the fanout 1 KB.
  parsed.set(packId, { index, length: 1024 + index.count * 37 })
  return index
}

/** Bucket reads go by aligned chunks, kept in one process-wide budget:
 *  git writes a pack's commits and trees together (and a version's blobs
 *  beside its neighbours), so a folder, a History step or blame's next
 *  version mostly lands in a chunk already here instead of another GET. */
export const PACK_CHUNK_BYTES = 256 * 1024
const chunks = new ByteLru<string, Uint8Array>(Number(process.env.ECODE_PACK_CHUNK_CACHE_BYTES) || 256 * 1024 * 1024)
const chunkLoads = new Map<string, Promise<Uint8Array>>()

async function rangeRead(key: string, size: number, offset: number, length: number): Promise<Uint8Array> {
  const { getObject } = await import(`@/lib/storage`)
  const end = Math.min(size, offset + length) - 1
  const out = await getObject(key, { range: `bytes=${offset}-${end}` })
  if (!out?.Body) throw new PackError(`pack ${key} is not in the bucket`)
  const bytes = await out.Body.transformToByteArray()
  if (bytes.length !== end - offset + 1) throw new PackError(`short range read on ${key}`)
  return bytes
}

function chunk(key: string, size: number, n: number): Promise<Uint8Array> {
  const id = `${key}:${n}`
  const hit = chunks.get(id)
  if (hit) return Promise.resolve(hit)
  return waiting(`storage`, () => loadChunk(id, key, size, n))
}

function loadChunk(id: string, key: string, size: number, n: number): Promise<Uint8Array> {
  let load = chunkLoads.get(id)
  if (!load) {
    load = rangeRead(key, size, n * PACK_CHUNK_BYTES, PACK_CHUNK_BYTES)
      .then((bytes) => {
        chunks.set(id, bytes)
        return bytes
      })
      .finally(() => chunkLoads.delete(id))
    chunkLoads.set(id, load)
  }
  return load
}

/** Range reads on one bucket object (a pack: immutable under its key). */
export function bucketSource(key: string, size: number): ByteSource {
  return {
    size,
    async read(offset, length) {
      const end = Math.min(size, offset + length)
      if (end <= offset) return new Uint8Array(0)
      // A big object's span goes straight to the bucket.
      if (end - offset > 4 * PACK_CHUNK_BYTES) return waiting(`storage`, () => rangeRead(key, size, offset, end - offset))
      const first = Math.floor(offset / PACK_CHUNK_BYTES)
      const last = Math.floor((end - 1) / PACK_CHUNK_BYTES)
      const parts = await Promise.all(Array.from({ length: last - first + 1 }, (_, i) => chunk(key, size, first + i)))
      if (parts.length === 1) return parts[0]!.subarray(offset - first * PACK_CHUNK_BYTES, end - first * PACK_CHUNK_BYTES)
      const out = new Uint8Array(end - offset)
      let at = 0
      parts.forEach((part, i) => {
        const base = (first + i) * PACK_CHUNK_BYTES
        const from = Math.max(offset, base) - base
        const to = Math.min(end, base + part.length) - base
        out.set(part.subarray(from, to), at)
        at += to - from
      })
      return out
    },
  }
}

/** A local file's bytes (the index build runs on a downloaded copy). */
async function fileSource(path: string): Promise<{ source: ByteSource; close(): Promise<void> }> {
  const handle = await open(path, `r`)
  const { size } = await handle.stat()
  return {
    source: {
      size,
      async read(offset, length) {
        const n = Math.max(0, Math.min(length, size - offset))
        const buf = Buffer.alloc(n)
        let got = 0
        while (got < n) {
          const { bytesRead } = await handle.read(buf, got, n - got, offset + got)
          if (bytesRead === 0) break
          got += bytesRead
        }
        return buf.subarray(0, got)
      },
    },
    close: () => handle.close(),
  }
}

/** Builds (or loads) one pack's index. */
export async function ensurePackIndex(repositoryId: string, pack: PackRow): Promise<PackIndex> {
  const cached = parsed.get(pack.id)
  if (cached) return cached.index
  const inflight = building.get(pack.id)
  if (inflight) return waiting(`joined`, () => inflight)
  const job = (async () => {
    const [row] = await waiting(`index`, async () => db.select({ data: repoPackIndexes.data }).from(repoPackIndexes).where(eq(repoPackIndexes.packId, pack.id)).limit(1))
    if (row) return remember(pack.id, parseIndex(row.data))
    if (pack.bytes > PACK_INDEX_MAX_BYTES) throw new PackTooLarge(`pack too large to browse (${pack.bytes} bytes)`)
    const index = await waiting(`build`, () => indexFromBucket(pack.key))
    await waiting(`index`, async () =>
      db
        .insert(repoPackIndexes)
        .values({ packId: pack.id, repositoryId, objects: index.count, data: serializeIndex(index) })
        .onConflictDoNothing()
    )
    return remember(pack.id, index)
  })()
  building.set(pack.id, job)
  try {
    return await job
  } finally {
    building.delete(pack.id)
  }
}

async function indexFromBucket(key: string): Promise<PackIndex> {
  const dir = await mkdtemp(join(tmpdir(), `ecode-pack-`))
  try {
    const { getObject } = await import(`@/lib/storage`)
    const out = await getObject(key)
    if (!out?.Body) throw new PackError(`pack ${key} is not in the bucket`)
    const file = join(dir, `pack`)
    const body = out.Body as unknown as Readable | ReadableStream<Uint8Array>
    const stream = body instanceof Readable ? body : Readable.fromWeb(body as never)
    await pipeline(stream, createWriteStream(file))
    const local = await fileSource(file)
    try {
      return await buildIndex(local.source)
    } finally {
      await local.close()
    }
  } finally {
    await rm(dir, { recursive: true, force: true })
  }
}

/** The objects of one `ecode` repo: its live packs, each indexed. */
export async function repoObjects(repositoryId: string): Promise<ObjectReader> {
  const packs = await waiting(`packs`, () => livePacks(repositoryId))
  const handles: PackHandle[] = packs.map((pack) => ({
    id: pack.id,
    source: bucketSource(pack.key, pack.bytes),
    index: () => ensurePackIndex(repositoryId, pack),
  }))
  return packReader(handles)
}

/** After a push: index every live pack not indexed yet (the first code read
 *  then pays nothing). */
export async function indexLivePacks(repositoryId: string): Promise<number> {
  const packs = await livePacks(repositoryId)
  if (packs.length === 0) return 0
  const have = await db
    .select({ id: repoPackIndexes.packId })
    .from(repoPackIndexes)
    .where(inArray(repoPackIndexes.packId, packs.map((p) => p.id)))
  const known = new Set(have.map((r) => r.id))
  let built = 0
  for (const pack of packs) {
    if (known.has(pack.id)) continue
    await ensurePackIndex(repositoryId, pack)
    built++
  }
  return built
}

/** Tests: forget the parsed indexes. */
export function clearPackIndexesForTests(): void {
  parsed.clear()
  chunks.clear()
}

/** The push hook (`git-routes.ts` afterPush, in the background): the new
 *  pack indexed and the new commits written to `repo_commits`, so the next
 *  code read pays for neither. A failure only defers the work to the first
 *  read (both are also done lazily). */
export async function indexAfterPush(repositoryId: string): Promise<void> {
  await indexLivePacks(repositoryId)
  const { indexRepository } = await import(`@/lib/ecode/code/commit-index`)
  await indexRepository(repositoryId, await repoObjects(repositoryId))
}
