// @vitest-environment node
import { randomBytes } from "node:crypto"
import { afterAll, describe, expect, it } from "vitest"
import { eq, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { repoBlames, repoPacks, repoRefs, repositories, teams } from "@/db/schema"
import { probeRealDb } from "@/test/real-db"
import { bigLines, emptyRepo, packOf } from "@/lib/ecode/code/test-repo"

// #EXP-2226's done-when, measured against a REAL bucket (the dev stack's
// Garage, S3_* env) and the real migrated Postgres, no device anywhere:
// a ~50 MB repository opens its tree (refs, the branch resolved, the root
// folder and its last commits) in under a second from a cold process
// cache (the push hook built the pack index and repo_commits), and blame
// of a 2,000-line file answers from `repo_blames` on the second open.
// Opt-in: ECODE_BUCKET_BENCH=1 (CI has no bucket).

const enabled = process.env.ECODE_BUCKET_BENCH === `1`
const ready = enabled ? await probeRealDb(`SELECT to_regclass('public.repo_commits') IS NOT NULL AS ok`) : { ok: false, reason: `ECODE_BUCKET_BENCH unset` }
if (!ready.ok) console.info(`[bucket-bench] skipped: ${ready.reason}`)

const made: { teams: string[]; keys: string[] } = { teams: [], keys: [] }
afterAll(async () => {
  if (!ready.ok) return
  const { deleteObject } = await import(`@/lib/storage`)
  for (const key of made.keys) await deleteObject(key).catch(() => {})
  if (made.teams.length > 0) await db.execute(sql`DELETE FROM teams WHERE id IN ${sql.raw(`('${made.teams.join(`','`)}')`)}`)
})

const ms = (start: number) => Math.round(performance.now() - start)

describe.skipIf(!ready.ok)(`a 50 MB exp:// repository from the bucket`, () => {
  it(`opens its tree in under a second and blames from cache on the second open`, { timeout: 600_000 }, async () => {
    // The repository: ~1,700 incompressible files over 40 commits, and a
    // 2,000-line file edited in most of them.
    const git = emptyRepo()
    try {
      const big = bigLines(2000)
      for (let c = 0; c < 40; c++) {
        const files = c === 0 ? 1700 : 40
        for (let f = 0; f < files; f++) {
          const n = c === 0 ? f : (c * 37 + f * 11) % 1700
          git.write(`data/d${n % 20}/f${n}.txt`, randomBytes(c === 0 ? 30_000 : 2_000).toString(`base64`))
        }
        for (let e = 0; e < 5; e++) big[(c * 131 + e * 397) % big.length] = `edited in ${c}.${e}`
        if (c % 3 === 1) big.splice((c * 53) % big.length, 1)
        if (c % 3 === 2) big.splice((c * 71) % big.length, 0, `inserted in ${c}`)
        git.write(`src/big.ts`, big.join(`\n`) + `\n`)
        git.write(`README.md`, `# Bench ${c}\n`)
        git.commit(`commit ${c}`, 1_700_000_000 + c * 600)
      }
      while (big.length < 2000) big.push(`pad ${big.length}`)
      git.write(`src/big.ts`, big.join(`\n`) + `\n`)
      git.commit(`pad to 2,000 lines`, 1_700_000_000 + 41 * 600)
      const pack = packOf(git.dir, [`HEAD`], true)
      const head = git.git(`rev-parse`, `HEAD`).trim()
      console.info(`[bucket-bench] pack ${(pack.length / 1024 / 1024).toFixed(1)} MB`)
      expect(pack.length).toBeGreaterThan(45 * 1024 * 1024)

      // A push as the wire records it: the pack in the bucket, its row, the ref.
      const slug = `bb-${crypto.randomUUID().slice(0, 8)}`
      const [team] = await db.insert(teams).values({ name: slug, slug }).returning({ id: teams.id })
      made.teams.push(team!.id)
      const [row] = await db
        .insert(repositories)
        .values({ teamId: team!.id, provider: `ecode`, fullName: `${slug}/app`, remoteUrl: `exp://${slug}/app`, defaultBranch: `main` })
        .returning({ id: repositories.id })
      const repoId = row!.id
      const key = `ecode/${team!.id}/${repoId}/packs/${crypto.randomUUID()}.pack`
      made.keys.push(key)
      const { uploadObject } = await import(`@/lib/storage`)
      await uploadObject({ key, body: pack, contentLength: pack.length, contentType: `application/octet-stream` })
      await db.insert(repoPacks).values({ teamId: team!.id, repositoryId: repoId, kind: `pack`, key, bytes: pack.length })
      await db.insert(repoRefs).values({ repositoryId: repoId, ref: `refs/heads/main`, sha: head })

      const { indexAfterPush, clearPackIndexesForTests } = await import(`@/lib/ecode/code/object-store`)
      const { clearObjectCacheForTests } = await import(`@/lib/ecode/code/object-reader`)
      let t = performance.now()
      await indexAfterPush(repoId)
      console.info(`[bucket-bench] push hook (pack index + repo_commits): ${ms(t)} ms`)

      // A fresh process: nothing parsed, nothing cached.
      clearPackIndexesForTests()
      clearObjectCacheForTests()
      const { ecodeCodeReads } = await import(`@/lib/ecode/forge-ecode-code`)
      const reads = ecodeCodeReads({ defaultBranch: async () => `main` })
      const repo = { id: repoId, fullName: `${slug}/app`, provider: `ecode` as const }
      t = performance.now()
      const refs = await reads.refs(repo)
      const commit = await reads.resolveRef(repo, refs.defaultBranch!)
      const tree = await reads.tree(repo, { commit: commit!, path: `` })
      const last = await reads.lastCommits(repo, { commit: commit!, path: ``, entries: tree!.entries.map((e) => e.name) })
      const open = ms(t)
      console.info(`[bucket-bench] tree open (cold): ${open} ms, ${tree!.entries.length} entries`)
      expect(tree!.entries.map((e) => e.name)).toEqual([`data`, `src`, `README.md`])
      expect(last.entries[`README.md`]?.message).toBe(`commit 39`)
      expect(open).toBeLessThan(1000)
      t = performance.now()
      const sub = await reads.tree(repo, { commit: commit!, path: `data/d7` })
      await reads.lastCommits(repo, { commit: commit!, path: `data/d7`, entries: sub!.entries.map((e) => e.name) })
      console.info(`[bucket-bench] a folder of ${sub!.entries.length} files with last commits: ${ms(t)} ms`)

      t = performance.now()
      const blame = await reads.blame(repo, { commit: commit!, path: `src/big.ts` })
      const first = ms(t)
      expect(blame!.ranges.at(-1)!.endLine).toBe(2000)
      expect(await db.select({ n: repoBlames.path }).from(repoBlames).where(eq(repoBlames.repositoryId, repoId))).toHaveLength(1)
      // The second open from a cold process: only repo_blames is warm.
      clearPackIndexesForTests()
      clearObjectCacheForTests()
      t = performance.now()
      const again = await reads.blame(repo, { commit: commit!, path: `src/big.ts` })
      const second = ms(t)
      console.info(`[bucket-bench] blame of 2,000 lines: first ${first} ms, second (from repo_blames) ${second} ms, ${blame!.ranges.length} ranges`)
      expect(again).toEqual(blame)
      expect(second).toBeLessThan(first)
      // git's own answer.
      const owners: string[] = []
      for (const line of git.git(`blame`, `--porcelain`, `HEAD`, `--`, `src/big.ts`).split(`\n`)) {
        const m = /^([0-9a-f]{40}) \d+ (\d+)/.exec(line)
        if (m) owners[Number(m[2]) - 1] = m[1]!
      }
      const ours: string[] = []
      for (const r of blame!.ranges) for (let l = r.startLine; l <= r.endLine; l++) ours[l - 1] = r.commit.sha
      expect(ours).toEqual(owners)
    } finally {
      git.cleanup()
    }
  })
})
