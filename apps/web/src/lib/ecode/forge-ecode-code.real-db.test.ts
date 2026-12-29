// @vitest-environment node
import { afterAll, describe, expect, it } from "vitest"
import { eq, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { repoBlames, repoCommits, repoRefs, repositories, teams } from "@/db/schema"
import { probeRealDb } from "@/test/real-db"
import { packReader, type ObjectReader } from "@/lib/ecode/code/object-reader"
import { buildIndex, bufferSource } from "@/lib/ecode/code/pack"
import { makeRepo, packOf } from "@/lib/ecode/code/test-repo"

// #EXP-2226: the ecode forge's code reads against the real migrated
// Postgres and a real git history: refs, a folder with git's own last
// commit per entry (merge simplification included), a path's History in
// git log's order, blobs as bytes, and blame equal to git blame, computed
// once and read back from `repo_blames` on the second open. No device.

const ready = await probeRealDb(`SELECT to_regclass('public.repo_commits') IS NOT NULL AS ok`)
if (!ready.ok) console.info(`[forge-ecode-code.real-db] skipped: ${ready.reason}`)

const { ecodeCodeReads } = await import(`@/lib/ecode/forge-ecode-code`)
const { indexRepository } = await import(`@/lib/ecode/code/commit-index`)

const git = makeRepo()
const made: string[] = []
afterAll(async () => {
  git.cleanup()
  if (!ready.ok || made.length === 0) return
  await db.execute(sql`DELETE FROM teams WHERE id IN ${sql.raw(`('${made.join(`','`)}')`)}`)
})

async function setup(): Promise<{ repo: { id: string; fullName: string; provider: `ecode` }; reader: ObjectReader & { reads: number } }> {
  const slug = `cr-${crypto.randomUUID().slice(0, 8)}`
  const [team] = await db.insert(teams).values({ name: slug, slug }).returning({ id: teams.id })
  made.push(team!.id)
  const [row] = await db
    .insert(repositories)
    .values({ teamId: team!.id, provider: `ecode`, fullName: `${slug}/app`, remoteUrl: `exp://${slug}/app`, defaultBranch: `main` })
    .returning({ id: repositories.id })
  for (const ref of [`refs/heads/main`, `refs/heads/feature`, `refs/tags/v1`]) {
    await db.insert(repoRefs).values({ repositoryId: row!.id, ref, sha: git.git(`rev-parse`, ref).trim() })
  }
  const pack = packOf(git.dir, [`--all`], true)
  const index = await buildIndex(bufferSource(pack))
  const inner = packReader([{ id: row!.id, source: bufferSource(pack), index: async () => index }])
  const reader = Object.assign(
    {
      reads: 0,
      read: (sha: string) => {
        reader.reads++
        return inner.read(sha)
      },
    },
    { stat: inner.stat, expand: inner.expand }
  )
  return { repo: { id: row!.id, fullName: `${slug}/app`, provider: `ecode` }, reader }
}

const gitLast = (path: string) => git.git(`log`, `-1`, `--format=%H`, `main`, `--`, path).trim()

describe.skipIf(!ready.ok)(`ecode code reads`, () => {
  it(`answers refs, tree, last commits, log, blob and blame from the packs`, async () => {
    const { repo, reader } = await setup()
    const reads = ecodeCodeReads({ defaultBranch: async () => `main`, objects: async () => reader })
    const head = git.git(`rev-parse`, `main`).trim()

    const refs = await reads.refs(repo)
    expect(refs.refs.map((r) => `${r.kind}:${r.name}`)).toEqual([`branch:main`, `branch:feature`, `tag:v1`])
    expect(refs.refs[2]!.sha).toBe(git.git(`rev-parse`, `v1^{commit}`).trim())
    expect([refs.branchCount, refs.tagCount]).toEqual([2, 1])
    // #EXP-2236: a query's page and counts; a lookup per name.
    const found = await reads.refs(repo, { query: `FEAT` })
    expect([found.refs.map((r) => r.name), found.branchCount, found.tagCount]).toEqual([[`feature`], 1, 0])
    expect((await reads.lookupRefs(repo, [`feature`, `v1`, `nope`])).map((r) => r && `${r.kind}:${r.name}`)).toEqual([`branch:feature`, `tag:v1`, null])
    expect(await reads.resolveRef(repo, `main`)).toBe(head)
    expect(await reads.resolveRef(repo, head.slice(0, 7))).toBe(head)
    expect(await reads.resolveRef(repo, `nope`)).toBeNull()

    const root = await reads.tree(repo, { commit: head, path: `` })
    expect(root!.entries.map((e) => `${e.kind}:${e.name}`)).toEqual([`dir:src`, `file:README.md`, `file:big.txt`])
    expect(root!.entries[2]!.size).toBe(Number(git.git(`cat-file`, `-s`, `main:big.txt`).trim()))
    expect(await reads.tree(repo, { commit: head, path: `big.txt` })).toBeNull()

    // The push hook's backfill (lazily: the first read does the same).
    await indexRepository(repo.id, reader)
    const [{ n }] = (await db.execute(sql`SELECT count(*)::int AS n FROM repo_commits WHERE repository_id = ${repo.id}`)).rows as Array<{ n: number }>
    expect(n).toBe(Number(git.git(`rev-list`, `--count`, `--all`).trim()))
    // The merge changed nothing relative to BOTH parents: no paths.
    const merge = git.git(`rev-parse`, `main~1`).trim()
    const [mergeRow] = await db.select({ paths: repoCommits.paths }).from(repoCommits).where(eq(repoCommits.sha, merge))
    expect(mergeRow!.paths).toEqual([])

    const last = await reads.lastCommits(repo, { commit: head, path: ``, entries: [`src`, `README.md`, `big.txt`] })
    expect(Object.fromEntries(Object.entries(last.entries).map(([k, v]) => [k, v?.sha]))).toEqual({
      src: gitLast(`src`),
      "README.md": gitLast(`README.md`),
      "big.txt": gitLast(`big.txt`),
    })
    expect(last.folder?.sha).toBe(head)
    expect(last.count).toBe(Number(git.git(`rev-list`, `--count`, `main`).trim()))
    const lib = await reads.lastCommits(repo, { commit: head, path: `src/lib`, entries: [`a.ts`] })
    expect(lib.entries[`a.ts`]?.sha).toBe(gitLast(`src/lib/a.ts`))
    expect(lib.entries[`a.ts`]?.message).toBe(`feature: a`)
    // At an older commit, newer commits do not count.
    const v1 = git.git(`rev-parse`, `v1^{commit}`).trim()
    const old = await reads.lastCommits(repo, { commit: v1, path: ``, entries: [`big.txt`] })
    expect(old.entries[`big.txt`]?.message).toBe(`init`)

    const gitLog = (path: string) => git.git(`log`, `--format=%H`, `main`, `--`, ...(path ? [path] : [])).trim().split(`\n`)
    for (const path of [``, `src`, `big.txt`, `src/lib/a.ts`]) {
      const page1 = await reads.log(repo, { commit: head, path, limit: 2 })
      const all = [...page1.commits]
      let next = page1.next
      while (next) {
        const page = await reads.log(repo, { commit: head, path, cursor: next, limit: 2 })
        all.push(...page.commits)
        next = page.next
      }
      expect(all.map((c) => c.sha)).toEqual(gitLog(path))
      // #EXP-2233: the first page carries the path's whole count
      expect(page1.count).toBe(gitLog(path).length)
    }

    const blob = await reads.blob(repo, { commit: head, path: `README.md` })
    expect(Buffer.from(blob!.bytes).toString()).toBe(git.git(`show`, `main:README.md`))
    expect(await reads.blob(repo, { commit: head, path: `src` })).toBeNull()
    expect(await reads.blob(repo, { commit: head, path: `missing` })).toBeNull()
    await expect(reads.tree(repo, { commit: head, path: `../x` })).rejects.toThrow(/Invalid path/)

    // Blame: git's answer; the second open reads the kept ranges.
    const before = reader.reads
    const blame = await reads.blame(repo, { commit: head, path: `big.txt` })
    const firstReads = reader.reads - before
    expect(blame!.ranges.map((r) => [r.startLine, r.endLine, r.commit.sha])).toEqual(gitBlameRanges(`big.txt`))
    const kept = await db.select().from(repoBlames).where(eq(repoBlames.repositoryId, repo.id))
    expect(kept).toHaveLength(1)
    const again = reader.reads
    const second = await reads.blame(repo, { commit: head, path: `big.txt` })
    expect(second).toEqual(blame)
    expect(reader.reads - again).toBeLessThan(firstReads)

    const files = await reads.listPaths(repo, { commit: head })
    expect(files.paths).toEqual(git.git(`ls-tree`, `-r`, `--name-only`, `main`).trim().split(`\n`).sort())
  })

  // #FEED-418: git's own answer for every pair, un-indexed at first; two
  // equal merge bases (criss-cross) give one of git's.
  it(`names the merge base of two commits`, async () => {
    const at = (parents: string[], n: number) =>
      git.git(`-c`, `user.name=Ada`, `commit-tree`, `main^{tree}`, ...parents.flatMap((p) => [`-p`, p]), `-m`, `c${n}`).trim()
    const main = git.git(`rev-parse`, `main`).trim()
    const [left, right] = [at([main], 1), at([main], 2)]
    const [x, y, alone] = [at([left, right], 3), at([right, left], 4), at([], 5)]
    for (const [name, sha] of Object.entries({ left, right, x, y, alone })) git.git(`branch`, `-f`, name, sha)
    const { repo, reader } = await setup()
    const reads = ecodeCodeReads({ defaultBranch: async () => `main`, objects: async () => reader })
    const shas = git.git(`rev-list`, `main`).trim().split(`\n`)
    for (const [a, b] of [[left, right], [main, left], [right, main], [x, left], ...shas.map((sha) => [sha, git.git(`rev-parse`, `feature`).trim()])]) {
      expect(await reads.mergeBase(repo, a!, b!)).toBe(git.git(`merge-base`, a!, b!).trim())
    }
    expect([left, right]).toContain(await reads.mergeBase(repo, x, y))
    expect(await reads.mergeBase(repo, main, alone)).toBeNull()
    await expect(reads.mergeBase(repo, main, `0`.repeat(40))).rejects.toThrow(/No such commit/)
  })
})

function gitBlameRanges(path: string): Array<[number, number, string]> {
  const owners: string[] = []
  for (const line of git.git(`blame`, `--porcelain`, `main`, `--`, path).split(`\n`)) {
    const m = /^([0-9a-f]{40}) \d+ (\d+)/.exec(line)
    if (m) owners[Number(m[2]) - 1] = m[1]!
  }
  const ranges: Array<[number, number, string]> = []
  owners.forEach((sha, i) => {
    const last = ranges[ranges.length - 1]
    if (last && last[2] === sha && last[1] === i) last[1] = i + 1
    else ranges.push([i + 1, i + 1, sha])
  })
  return ranges
}
