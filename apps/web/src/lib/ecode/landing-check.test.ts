// @vitest-environment node
import { afterAll, describe, expect, it, vi } from "vitest"
import { packReader } from "@/lib/ecode/code/object-reader"
import { buildIndex, bufferSource } from "@/lib/ecode/code/pack"
import { emptyRepo, packOf, type TestRepo } from "@/lib/ecode/code/test-repo"
import { checkLanding, mergeBase, mergeBases, withinBudget } from "@/lib/ecode/landing-check"

// #EXP-2866: the server's check of the commit a device reports for a landing,
// on real git histories (the device's own `merge-tree` + `commit-tree`).

const repos: TestRepo[] = []
afterAll(() => repos.forEach((r) => r.cleanup()))

function world() {
  const repo = emptyRepo()
  repos.push(repo)
  repo.write(`README.md`, `# Demo\n`)
  repo.write(`src/a.ts`, `export const a = 1\n`)
  repo.write(`src/b.ts`, `export const b = 1\n`)
  repo.write(`src/c.ts`, `export const c = 1\n`)
  const root = repo.commit(`init`, 1_700_000_000)
  repo.git(`checkout`, `-q`, `-b`, `feature`)
  repo.write(`src/a.ts`, `export const a = 2\n`)
  repo.write(`src/c.ts`, `export const c = 2\n`)
  const head = repo.commit(`feature`, 1_700_000_100)
  repo.git(`checkout`, `-q`, `main`)
  /** A commit like the device's: `tree` with `parents`. */
  const commitTree = (tree: string, parents: string[], message: string) =>
    repo.git(`commit-tree`, tree, ...parents.flatMap((p) => [`-p`, p]), `-m`, message).trim()
  const treeOf = (rev: string) => repo.git(`rev-parse`, `${rev}^{tree}`).trim()
  const mergeTree = (base: string, theirs: string) => repo.git(`merge-tree`, `--write-tree`, `--no-messages`, base, theirs).split(`\n`)[0]!.trim()
  /** A tree = `rev`'s with `path` set to `text`. */
  const treeWith = (rev: string, path: string, text: string, more: Record<string, string> = {}) => {
    repo.git(`checkout`, `-q`, `--detach`, rev)
    repo.write(path, text)
    for (const [p, t] of Object.entries(more)) repo.write(p, t)
    repo.git(`add`, `-A`)
    const tree = repo.git(`write-tree`).trim()
    repo.git(`checkout`, `-q`, `-f`, `main`)
    return tree
  }
  const reader = async () => {
    const pack = packOf(repo.dir, [`--all`, ...extra], true)
    const index = await buildIndex(bufferSource(pack))
    return packReader([{ id: crypto.randomUUID(), source: bufferSource(pack), index: async () => index }])
  }
  const extra: string[] = []
  return { repo, root, head, commitTree, treeOf, mergeTree, treeWith, reader, keep: (sha: string) => extra.push(sha) }
}

describe(`checkLanding (#EXP-2866)`, () => {
  it(`an up-to-date PR: the squash commit is exactly the head's tree on the base`, async () => {
    const w = world()
    const good = w.commitTree(w.treeOf(w.head), [w.root], `Feature (#1)`)
    const bad = w.commitTree(w.treeWith(w.head, `src/b.ts`, `export const b = 666\n`), [w.root], `Feature (#1)`)
    const orphan = w.commitTree(w.treeOf(w.head), [], `Feature (#1)`)
    const merge = w.commitTree(w.treeOf(w.head), [w.root, w.head], `Feature (#1)`)
    ;[good, bad, orphan, merge].forEach(w.keep)
    const r = await w.reader()
    const input = { method: `squash` as const, base: w.root, head: w.head, message: `Feature (#1)` }
    expect(await checkLanding(r, { ...input, sha: good })).toEqual({ ok: true, upToDate: true, both: [] })
    expect(await checkLanding(r, { ...input, sha: bad })).toMatchObject({ ok: false, reason: `its tree is not the head's` })
    expect(await checkLanding(r, { ...input, sha: orphan })).toMatchObject({ ok: false, reason: expect.stringMatching(/^its parents are none/) })
    expect(await checkLanding(r, { ...input, sha: good, message: `Something else (#1)` })).toMatchObject({ ok: false, reason: `its message is not the one the job asked for` })
    expect(await checkLanding(r, { ...input, sha: `f`.repeat(40) })).toMatchObject({ ok: false, reason: expect.stringMatching(/is not in the repository$/) })
    // A merge commit: the base, then the head.
    expect(await checkLanding(r, { ...input, method: `merge`, sha: merge })).toMatchObject({ ok: true, upToDate: true })
    expect(await checkLanding(r, { ...input, method: `merge`, sha: good })).toMatchObject({ ok: false })
  })

  it(`a PR behind its base: paths only it changed are its own, paths only the base changed stay the base's`, async () => {
    const w = world()
    w.repo.write(`README.md`, `# Demo\n\nMore.\n`)
    const base = w.repo.commit(`readme`, 1_700_000_200)
    expect(await mergeBase(await w.reader(), base, w.head)).toBe(w.root)
    const right = w.commitTree(w.mergeTree(base, w.head), [base], `Feature (#2)`)
    // Writes into a file the PR never touched.
    const smuggled = w.commitTree(w.treeWith(right, `src/b.ts`, `export const b = 666\n`), [base], `Feature (#2)`)
    // Rewrites a file the PR touched with other content.
    const rewritten = w.commitTree(w.treeWith(right, `src/a.ts`, `export const a = 666\n`), [base], `Feature (#2)`)
    // Takes back the base's own change.
    const reverted = w.commitTree(w.treeWith(right, `README.md`, `# Demo\n`), [base], `Feature (#2)`)
    ;[right, smuggled, rewritten, reverted].forEach(w.keep)
    const r = await w.reader()
    const input = { method: `squash` as const, base, head: w.head, message: `Feature (#2)` }
    expect(await checkLanding(r, { ...input, sha: right })).toEqual({ ok: true, upToDate: false, both: [] })
    expect(await checkLanding(r, { ...input, sha: smuggled })).toMatchObject({ ok: false, paths: [`src/b.ts`] })
    expect(await checkLanding(r, { ...input, sha: rewritten })).toMatchObject({ ok: false, paths: [`src/a.ts`] })
    expect(await checkLanding(r, { ...input, sha: reverted })).toMatchObject({ ok: false, paths: [`README.md`] })
  })

  it(`a path both sides changed is accepted and named for the log`, async () => {
    const w = world()
    w.repo.write(`src/c.ts`, `// base\nexport const c = 1\n`)
    const base = w.repo.commit(`c on main`, 1_700_000_200)
    const merged = w.commitTree(w.treeWith(base, `src/c.ts`, `// base\nexport const c = 2\n`, { "src/a.ts": `export const a = 2\n` }), [base], `Feature (#3)`)
    w.keep(merged)
    const r = await w.reader()
    expect(await checkLanding(r, { method: `squash`, base, head: w.head, sha: merged, message: `Feature (#3)` })).toEqual({ ok: true, upToDate: false, both: [`src/c.ts`] })
  })

  it(`the merge-base walks both sides at once: a history longer than the cap still finds it`, async () => {
    const w = world()
    let tip = w.root
    for (let i = 0; i < 40; i++) {
      w.repo.write(`log.txt`, `${i}\n`)
      tip = w.repo.commit(`c${i}`, 1_700_001_000 + i * 10)
    }
    w.repo.git(`checkout`, `-q`, `-b`, `short`, tip)
    w.repo.write(`src/b.ts`, `export const b = 3\n`)
    const pr = w.repo.commit(`short`, 1_700_002_000)
    w.repo.git(`checkout`, `-q`, `main`)
    w.repo.write(`log.txt`, `base moved\n`)
    const base = w.repo.commit(`moved`, 1_700_002_100)
    const r = await w.reader()
    // 42 commits of history, a cap of 10: the walk stops at the fork.
    expect(await mergeBase(r, base, pr, 10)).toBe(tip)
    expect(await mergeBase(r, pr, base, 10)).toBe(tip)
    // An ancestor is its own merge-base; past the cap is `cap`, never a pass.
    expect(await mergeBase(r, tip, base, 10)).toBe(tip)
    expect(await mergeBase(r, base, w.head, 10)).toBe(`cap`)
    expect(await mergeBase(r, base, w.head)).toBe(w.root)
  })

  it(`a criss-cross history names both bases; the check counts it as a failure`, async () => {
    const w = world()
    w.repo.git(`checkout`, `-q`, `-b`, `left`, w.root)
    w.repo.write(`l.txt`, `1\n`)
    const l1 = w.repo.commit(`l1`, 1_700_000_200)
    w.repo.git(`checkout`, `-q`, `-b`, `right`, w.root)
    w.repo.write(`r.txt`, `1\n`)
    const r1 = w.repo.commit(`r1`, 1_700_000_210)
    const m1 = w.commitTree(w.mergeTree(l1, r1), [l1, r1], `merge right into left`)
    const m2 = w.commitTree(w.mergeTree(r1, l1), [r1, l1], `merge left into right`)
    w.keep(m1)
    w.keep(m2)
    w.repo.git(`checkout`, `-q`, `-f`, `main`)
    const r = await w.reader()
    const bases = await mergeBases(r, m1, m2)
    expect(Array.isArray(bases) ? [...bases].sort() : bases).toEqual([l1, r1].sort())
    expect(await mergeBase(r, m1, m2)).toBe(`many`)
    const sha = w.commitTree(w.mergeTree(m1, m2), [m1], `Feature (#3)`)
    w.keep(sha)
    const check = await checkLanding(await w.reader(), { method: `squash`, base: m1, head: m2, sha, message: `Feature (#3)` })
    expect(check).toMatchObject({ ok: false, reason: expect.stringContaining(`criss-cross`) })
  })

  it(`withinBudget: a throw or a hang is a failed check, never a throw or a wait`, async () => {
    expect(await withinBudget(async () => ({ ok: true }), 50)).toEqual({ ok: true })
    expect(await withinBudget(async () => Promise.reject(new Error(`boom`)), 50)).toEqual({ ok: false, reason: `the check failed`, threw: `boom` })
    const started = Date.now()
    expect(await withinBudget(() => new Promise<{ ok: boolean }>(() => {}), 50)).toEqual({ ok: false, reason: `timeout`, timeout: true })
    expect(Date.now() - started).toBeLessThan(1_000)
  })

  it(`cached reads give way to other work, and an abandoned check stops reading`, async () => {
    // The clock moves 1 ms per read, so the machine's speed decides nothing.
    vi.useFakeTimers({ toFake: [`Date`], now: 0 })
    try {
      let reads = 0
      let others = 0
      const cached = { read: async () => (reads++, vi.setSystemTime(Date.now() + 1), null), stat: async () => null, expand: async () => [] }
      const other = () => void (others++, (next = setImmediate(other)))
      let next = setImmediate(other)
      let reading: Promise<never> | undefined
      const check = await withinBudget<{ ok: boolean }>((bind) => {
        const reader = bind(cached)
        return (reading = (async () => {
          for (;;) await reader.read(`x`)
        })())
      }, 100)
      expect(check).toEqual({ ok: false, reason: `timeout`, timeout: true })
      // The reading itself ends at the deadline, not only the wait for it.
      await expect(reading).rejects.toThrow()
      clearImmediate(next)
      expect(reads).toBe(101)
      expect(others).toBeGreaterThan(0)
    } finally {
      vi.useRealTimers()
    }
  })

  it(`a folder is read once per tree, however many of its files changed`, async () => {
    const w = world()
    w.repo.git(`checkout`, `-q`, `feature`)
    for (let i = 0; i < 300; i++) w.repo.write(`vendor/lib/f${i}.txt`, `${i}\n`)
    const head = w.repo.commit(`vendor`, 1_700_000_200)
    w.repo.git(`checkout`, `-q`, `main`)
    w.repo.write(`src/b.ts`, `export const b = 2\n`)
    const base = w.repo.commit(`main`, 1_700_000_300)
    const sha = w.commitTree(w.mergeTree(base, head), [base], `Feature (#4)`)
    w.keep(sha)
    const reader = await w.reader()
    let reads = 0
    const counted = { ...reader, read: (id: string) => (reads++, reader.read(id)) }
    expect(await checkLanding(counted, { method: `squash`, base, head, sha, message: `Feature (#4)` })).toEqual({ ok: true, upToDate: false, both: [] })
    expect(reads).toBeLessThan(60)
  })
})
