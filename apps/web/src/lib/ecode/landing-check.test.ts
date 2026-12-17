// @vitest-environment node
import { afterAll, describe, expect, it } from "vitest"
import { packReader } from "@/lib/ecode/code/object-reader"
import { buildIndex, bufferSource } from "@/lib/ecode/code/pack"
import { emptyRepo, packOf, type TestRepo } from "@/lib/ecode/code/test-repo"
import { checkLanding, mergeBase } from "@/lib/ecode/landing-check"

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
})
