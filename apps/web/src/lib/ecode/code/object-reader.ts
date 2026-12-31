// #EXP-2226: one repo's git objects across its live packs, by sha. Pure
// over `PackHandle`s (production's come from `object-store.ts`: the bucket +
// `repo_pack_indexes`; tests hand buffers). Resolved objects are cached by
// (pack, position) in one process-wide byte budget; every object is
// hash-checked when it is first resolved (`readPackObject`).
import { ByteLru, findInIndex, findPrefix, readPackObject, typeAt, type ByteSource, type ObjectType, type PackIndex } from "@/lib/ecode/code/pack"
import { parseCommit, parseTag, parseTree, type Commit, type TreeItem } from "@/lib/ecode/code/objects"

export interface PackHandle {
  /** Stable per pack (the `repo_packs` id): the cache key. */
  id: string
  source: ByteSource
  index(): Promise<PackIndex>
}

export interface GitObject {
  type: ObjectType
  data: Uint8Array
}

export interface ObjectReader {
  read(sha: string): Promise<GitObject | null>
  /** Type and size without reading the object (the index holds both). */
  stat(sha: string): Promise<{ type: ObjectType; size: number } | null>
  /** Every object id starting with `prefix` (at most 2: ambiguity check). */
  expand(prefix: string): Promise<string[]>
}

/** Resolved objects of every repo, by `<pack>:<position>`. */
const objectCache = new ByteLru<string, Uint8Array>(Number(process.env.ECODE_OBJECT_CACHE_BYTES) || 128 * 1024 * 1024)

/** Tests: start cold. */
export function clearObjectCacheForTests(): void {
  objectCache.clear()
}

export function packReader(packs: PackHandle[]): ObjectReader {
  // Newest first: a fresh push's objects are where a fresh read looks.
  const ordered = [...packs].reverse()
  // Each pack's index is asked for once per reader: a pack never changes, and
  // a shared cache too small for all of them would load every one again on
  // every lookup (#EXP-2866).
  const held = new Map<string, Promise<PackIndex>>()
  const indexOf = (pack: PackHandle): Promise<PackIndex> => {
    let index = held.get(pack.id)
    if (!index) {
      index = pack.index()
      held.set(pack.id, index)
      // A failed load is not kept: the next read tries again.
      index.catch(() => held.delete(pack.id))
    }
    return index
  }
  const locate = async (sha: string): Promise<{ pack: PackHandle; index: PackIndex; pos: number } | null> => {
    for (const pack of ordered) {
      const index = await indexOf(pack)
      const pos = findInIndex(index, sha)
      if (pos >= 0) return { pack, index, pos }
    }
    return null
  }
  return {
    async read(sha) {
      const hit = await locate(sha)
      if (!hit) return null
      const { pack, index, pos } = hit
      return readPackObject(pack.source, index, pos, {
        get: (p) => objectCache.get(`${pack.id}:${p}`),
        set: (p, data) => objectCache.set(`${pack.id}:${p}`, data),
      })
    },
    async stat(sha) {
      const hit = await locate(sha)
      return hit ? { type: typeAt(hit.index, hit.pos), size: hit.index.sizes[hit.pos]! } : null
    },
    async expand(prefix) {
      const found = new Set<string>()
      for (const pack of ordered) for (const sha of findPrefix(await indexOf(pack), prefix)) found.add(sha)
      return [...found].slice(0, 2)
    },
  }
}

// ── typed reads ──────────────────────────────────────────────────────────

async function readTyped(reader: ObjectReader, sha: string, type: ObjectType): Promise<Uint8Array | null> {
  const object = await reader.read(sha)
  return object && object.type === type ? object.data : null
}

export async function readCommit(reader: ObjectReader, sha: string): Promise<Commit | null> {
  const data = await readTyped(reader, sha, `commit`)
  return data ? parseCommit(data) : null
}

export async function readTree(reader: ObjectReader, sha: string): Promise<TreeItem[] | null> {
  const data = await readTyped(reader, sha, `tree`)
  return data ? parseTree(data) : null
}

/** A tag (annotated, possibly nested) or commit → the commit sha. */
export async function peelToCommit(reader: ObjectReader, sha: string): Promise<string | null> {
  let current = sha
  for (let depth = 0; depth < 8; depth++) {
    const object = await reader.read(current)
    if (!object) return null
    if (object.type === `commit`) return current
    if (object.type !== `tag`) return null
    current = parseTag(object.data).object
  }
  return null
}

/** Splits a repo path into segments ('' = the root). */
export const segments = (path: string) => path.split(`/`).filter((s) => s.length > 0)

/** The entry at `path` under tree `root` (the root itself for ''). */
export async function entryAt(reader: ObjectReader, root: string, path: string): Promise<TreeItem | null> {
  const parts = segments(path)
  let current: TreeItem = { mode: `040000`, name: ``, sha: root }
  for (const part of parts) {
    if (current.mode !== `040000`) return null
    const items = await readTree(reader, current.sha)
    const next = items?.find((item) => item.name === part)
    if (!next) return null
    current = next
  }
  return current
}

/** The entry at `path` in `commit`'s tree. */
export async function entryAtCommit(reader: ObjectReader, commit: string, path: string): Promise<TreeItem | null> {
  const parsed = await readCommit(reader, commit)
  return parsed ? entryAt(reader, parsed.tree, path) : null
}
