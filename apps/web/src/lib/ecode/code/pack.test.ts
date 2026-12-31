// @vitest-environment node
import { execFileSync } from "node:child_process"
import { mkdtempSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { afterAll, describe, expect, it } from "vitest"
import { entryAtCommit, packReader, peelToCommit, readCommit, readTree } from "@/lib/ecode/code/object-reader"
import { buildIndex, bufferSource, parseIndex, PackError, serializeIndex, shaAt } from "@/lib/ecode/code/pack"
import { makeRepo, packOf } from "@/lib/ecode/code/test-repo"

// #EXP-2226: the server's own pack reader against packs real git wrote
// (`git pack-objects`, ref deltas and offset deltas): every object git
// lists is found, resolves to git's own bytes and checks its sha; a
// corrupted pack is refused.

const repo = makeRepo()
afterAll(() => repo.cleanup())

for (const variant of [`ref deltas`, `offset deltas`] as const) {
  describe(`a git pack with ${variant}`, () => {
    const pack = packOf(repo.dir, [`HEAD`, `--tags`], variant === `offset deltas`)

    it(`indexes every object git lists, with git's own sha, type and bytes`, async () => {
      const index = parseIndex(serializeIndex(await buildIndex(bufferSource(pack))))
      const listed = repo.git(`rev-list`, `--objects`, `--all`).trim().split(`\n`).map((line) => line.split(` `)[0]!)
      expect(index.count).toBe(new Set(listed).size /* the annotated tag included */)
      const reader = packReader([{ id: `p`, source: bufferSource(pack), index: async () => index }])
      for (const sha of listed) {
        const object = await reader.read(sha)
        expect(object?.type).toBe(repo.git(`cat-file`, `-t`, sha).trim())
        const raw = execFileSync(`git`, [`cat-file`, object!.type, sha], { cwd: repo.dir })
        expect(Buffer.from(object!.data).equals(raw)).toBe(true)
      }
      // Deltas exist at all (else this proves nothing about them).
      expect([...index.bases].some((b) => b >= 0)).toBe(true)
    })

    it(`walks commits, trees and tags`, async () => {
      const index = await buildIndex(bufferSource(pack))
      const reader = packReader([{ id: `q`, source: bufferSource(pack), index: async () => index }])
      const head = repo.git(`rev-parse`, `HEAD`).trim()
      const commit = await readCommit(reader, head)
      expect(commit?.parents).toEqual([repo.git(`rev-parse`, `HEAD~1`).trim()])
      expect(commit?.message.trim()).toBe(`edit big`)
      expect((await readTree(reader, commit!.tree))?.map((i) => i.name)).toEqual([`README.md`, `big.txt`, `src`])
      const file = await entryAtCommit(reader, head, `src/lib/a.ts`)
      expect(file?.sha).toBe(repo.git(`rev-parse`, `HEAD:src/lib/a.ts`).trim())
      expect(await peelToCommit(reader, repo.git(`rev-parse`, `v1`).trim())).toBe(repo.git(`rev-parse`, `v1^{commit}`).trim())
      expect(await reader.expand(head.slice(0, 8))).toEqual([head])
    })
  })
}

describe(`a repository of many packs`, () => {
  it(`each pack's index is loaded once per reader, and a failed load is tried again`, async () => {
    const repo = makeRepo()
    try {
      const head = repo.git(`rev-parse`, `main`).trim()
      const pack = packOf(repo.dir, [`--all`], true)
      const index = await buildIndex(bufferSource(pack))
      const none = { ...index, count: 0, shas: new Uint8Array(0), fanout: new Uint32Array(256) }
      let loads = 0
      let broken = true
      // The objects are in the oldest pack, behind 80 pushes that lack them.
      const reader = packReader(
        Array.from({ length: 81 }, (_, i) => ({
          id: `many-${i}`,
          source: bufferSource(pack),
          index: async () => {
            loads++
            if (i === 0 && broken) throw new Error(`the database is away`)
            return i === 0 ? index : none
          },
        }))
      )
      await expect(readCommit(reader, head)).rejects.toThrow(/is away/)
      broken = false
      const commit = await readCommit(reader, head)
      expect(await readTree(reader, commit!.tree)).not.toBeNull()
      expect(await entryAtCommit(reader, head, `src/lib/a.ts`)).not.toBeNull()
      expect(await reader.expand(head.slice(0, 12))).toEqual([head])
      expect(loads).toBe(82)
    } finally {
      repo.cleanup()
    }
  })
})

describe(`a damaged pack`, () => {
  const pack = packOf(repo.dir, [`HEAD`], true)

  it(`is refused at indexing (the trailer)`, async () => {
    const bad = Buffer.from(pack)
    bad[200] = bad[200]! ^ 0xff
    await expect(buildIndex(bufferSource(bad))).rejects.toBeInstanceOf(PackError)
  })

  it(`fails an object's hash check at reading`, async () => {
    const index = await buildIndex(bufferSource(pack))
    // Swap two blobs' spans in the index: the bytes no longer match the sha.
    const blobs = [...Array(index.count).keys()].filter((i) => index.types[i] === 3 && index.bases[i]! < 0)
    const [a, b] = blobs
    ;[index.offsets[a!], index.offsets[b!]] = [index.offsets[b!]!, index.offsets[a!]!]
    ;[index.ends[a!], index.ends[b!]] = [index.ends[b!]!, index.ends[a!]!]
    const reader = packReader([{ id: `bad`, source: bufferSource(pack), index: async () => index }])
    await expect(reader.read(shaAt(index, a!))).rejects.toThrow(/hash check/)
  })
})

describe(`a thin pack`, () => {
  it(`is refused (every base must be in the pack)`, async () => {
    const dir = mkdtempSync(join(tmpdir(), `thin-`))
    try {
      const head = repo.git(`rev-parse`, `HEAD`).trim()
      const thin = execFileSync(`git`, [`pack-objects`, `--stdout`, `--revs`, `--thin`, `--quiet`], {
        cwd: repo.dir,
        input: `${head}\n^${head}~1\n`,
      })
      writeFileSync(join(dir, `t.pack`), thin)
      await expect(buildIndex(bufferSource(thin))).rejects.toThrow(/thin pack/)
    } finally {
      rmSync(dir, { recursive: true, force: true })
    }
  })
})
