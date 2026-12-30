// @vitest-environment node
import { afterAll, describe, expect, it } from "vitest"
import type { TrainPipelineUnit, TrainUnitOutcome } from "@exp/domain-contract/merge-train"
import { globMatch } from "@exp/domain-contract/merge-train"
import { packReader } from "@/lib/ecode/code/object-reader"
import { buildIndex, bufferSource } from "@/lib/ecode/code/pack"
import { emptyRepo, packOf, type TestRepo } from "@/lib/ecode/code/test-repo"
import { checkCompose, fileNumber, globMatcher, GLOB_CHARS_MAX, type ComposePolicy } from "@/lib/ecode/compose-check"

// #EXP-2866: the server's check of a composed train chain, on real git
// histories composed like the device does (`merge --squash`, one commit per PR).

const repos: TestRepo[] = []
afterAll(() => repos.forEach((r) => r.cleanup()))

const journalOf = (tags: string[]) => `${JSON.stringify({ version: `7`, entries: tags.map((tag, idx) => ({ idx, tag })) }, null, 2)}\n`

const POLICY: ComposePolicy = {
  generated: [
    { name: `changelog`, paths: [`CHANGELOG.md`], strategy: `prepend-union` },
    { name: `migrations`, paths: [`db/*.sql`, `db/meta/**`], strategy: `renumber`, command: `true`, verify: [`db/*.sql`] },
  ],
}

function world() {
  const repo = emptyRepo()
  repos.push(repo)
  repo.write(`README.md`, `# Demo\n`)
  repo.write(`src/a.ts`, `export const a = 1\n`)
  repo.write(`src/b.ts`, `export const b = 1\n`)
  repo.write(`CHANGELOG.md`, `- one\n`)
  repo.write(`db/0001_init.sql`, `CREATE TABLE t (id int);\n`)
  repo.write(`db/meta/_journal.json`, journalOf([`0001_init`]))
  const root = repo.commit(`init`, 1_700_000_000)
  let clock = 1_700_000_100
  /** A branch off `from` with `files` changed (null = deleted). */
  const branch = (name: string, from: string, files: Record<string, string | null>) => {
    repo.git(`checkout`, `-q`, `-B`, name, from)
    for (const [path, text] of Object.entries(files)) {
      if (text === null) repo.git(`rm`, `-q`, path)
      else repo.write(path, text)
    }
    const sha = repo.commit(name, clock++)
    repo.git(`checkout`, `-q`, `-f`, `main`)
    return sha
  }
  /** The device's step: `head` squashed onto `tip`, `edit` applied, one commit. */
  const squash = (tip: string, head: string, message: string, edit: Record<string, string | null> = {}) => {
    repo.git(`checkout`, `-q`, `--detach`, tip)
    repo.git(`merge`, `--squash`, `-q`, head)
    for (const [path, text] of Object.entries(edit)) {
      if (text === null) repo.git(`rm`, `-q`, `-f`, path)
      else repo.write(path, text)
    }
    repo.git(`add`, `-A`)
    repo.git(`-c`, `user.name=t`, `-c`, `user.email=t@t`, `commit`, `-q`, `--no-verify`, `-m`, message)
    const sha = repo.git(`rev-parse`, `HEAD`).trim()
    repo.git(`checkout`, `-q`, `-f`, `main`)
    extra.push(sha)
    return sha
  }
  const extra: string[] = []
  const reader = async () => {
    const pack = packOf(repo.dir, [`--all`, ...extra], true)
    const index = await buildIndex(bufferSource(pack))
    return packReader([{ id: crypto.randomUUID(), source: bufferSource(pack), index: async () => index }])
  }
  return { repo, root, branch, squash, reader, keep: (...shas: string[]) => extra.push(...shas) }
}

const unit = (number: number, head: string, title = `PR ${number}`): TrainPipelineUnit => ({ prs: [{ number, head_sha: head, title }] })
const composed = (...numbers: number[]): TrainUnitOutcome[] => numbers.map((n) => ({ prs: [n], outcome: `composed`, files: [], resolved: [] }))
const conflict = (n: number): TrainUnitOutcome => ({ prs: [n], outcome: `conflict`, files: [`src/a.ts`], resolved: [] })

describe(`checkCompose (#EXP-2866)`, () => {
  it(`one commit per kept PR, in queue order, each the PR on the previous tip`, async () => {
    const w = world()
    const one = w.branch(`one`, w.root, { "src/a.ts": `export const a = 2\n` })
    const two = w.branch(`two`, w.root, { "src/b.ts": `export const b = 2\n` })
    const c1 = w.squash(w.root, one, `PR 1 (#1)`)
    const c2 = w.squash(c1, two, `PR 2 (#2)`)
    const r = await w.reader()
    const input = { baseSha: w.root, head: c2, units: [unit(1, one), unit(2, two)], outcome: composed(1, 2), policy: POLICY }
    expect(await checkCompose(r, input)).toEqual({ ok: true, commits: 2, both: [], generated: [] })
    // Out of order, or a head that does not lead back to the base: refused.
    expect((await checkCompose(r, { ...input, units: [unit(2, two), unit(1, one)], outcome: composed(2, 1) })).ok).toBe(false)
    expect(await checkCompose(r, { ...input, baseSha: one })).toMatchObject({ ok: false, reason: expect.stringContaining(`does not reach`) })
  })

  it(`kept + dropped must be the dispatched queue`, async () => {
    const w = world()
    const one = w.branch(`one`, w.root, { "src/a.ts": `export const a = 2\n` })
    const two = w.branch(`two`, w.root, { "src/b.ts": `export const b = 2\n` })
    const c1 = w.squash(w.root, one, `PR 1 (#1)`)
    const r = await w.reader()
    const units = [unit(1, one), unit(2, two)]
    expect((await checkCompose(r, { baseSha: w.root, head: c1, units, outcome: [...composed(1), conflict(2)], policy: POLICY })).ok).toBe(true)
    const missing = await checkCompose(r, { baseSha: w.root, head: c1, units, outcome: composed(1), policy: POLICY })
    expect(missing).toMatchObject({ ok: false, reason: expect.stringContaining(`dispatched queue`) })
    const extra = await checkCompose(r, { baseSha: w.root, head: c1, units, outcome: [...composed(1), conflict(2), conflict(3)], policy: POLICY })
    expect(extra.ok).toBe(false)
  })

  it(`a step that changes anything else, or carries another message, is refused`, async () => {
    const w = world()
    const one = w.branch(`one`, w.root, { "src/a.ts": `export const a = 2\n` })
    const sneaky = w.squash(w.root, one, `PR 1 (#1)`, { "src/b.ts": `export const b = 666\n` })
    const renamed = w.squash(w.root, one, `Something else (#1)`)
    const r = await w.reader()
    const input = { baseSha: w.root, units: [unit(1, one)], outcome: composed(1), policy: POLICY }
    expect(await checkCompose(r, { ...input, head: sneaky })).toMatchObject({
      ok: false,
      paths: [`src/b.ts`],
      wrong: [{ pr: 1, step: 1, path: `src/b.ts`, expected: { mode: `100644`, oid: expect.any(String) }, found: { mode: `100644`, oid: expect.any(String) } }],
    })
    expect((await checkCompose(r, { ...input, head: renamed })).ok).toBe(false)
  })

  it(`a step never reverts what an earlier step landed`, async () => {
    const w = world()
    const one = w.branch(`one`, w.root, { "src/a.ts": `export const a = 2\n` })
    const two = w.branch(`two`, w.root, { "src/b.ts": `export const b = 2\n` })
    const c1 = w.squash(w.root, one, `PR 1 (#1)`)
    const c2 = w.squash(c1, two, `PR 2 (#2)`, { "src/a.ts": `export const a = 1\n` })
    const r = await w.reader()
    const result = await checkCompose(r, { baseSha: w.root, head: c2, units: [unit(1, one), unit(2, two)], outcome: composed(1, 2), policy: POLICY })
    expect(result).toMatchObject({ ok: false, paths: [`src/a.ts`] })
  })

  it(`a generated path may differ (reported); without the base's policy it may not`, async () => {
    const w = world()
    const one = w.branch(`one`, w.root, { "CHANGELOG.md": `- two\n- one\n` })
    const two = w.branch(`two`, w.root, { "CHANGELOG.md": `- three\n- one\n` })
    const c1 = w.squash(w.root, one, `PR 1 (#1)`)
    // The device's prepend-union of the conflicted changelog.
    w.repo.git(`checkout`, `-q`, `--detach`, c1)
    try {
      w.repo.git(`merge`, `--squash`, `-q`, two)
    } catch {
      // conflicted: the union below resolves it
    }
    w.repo.write(`CHANGELOG.md`, `- three\n- two\n- one\n`)
    w.repo.git(`add`, `-A`)
    w.repo.git(`-c`, `user.name=t`, `-c`, `user.email=t@t`, `commit`, `-q`, `--no-verify`, `-m`, `PR 2 (#2)`)
    const c2 = w.repo.git(`rev-parse`, `HEAD`).trim()
    w.repo.git(`checkout`, `-q`, `-f`, `main`)
    w.keep(c2)
    const r = await w.reader()
    const input = { baseSha: w.root, head: c2, units: [unit(1, one), unit(2, two)], outcome: composed(1, 2) }
    expect(await checkCompose(r, { ...input, policy: POLICY })).toEqual({ ok: true, commits: 2, both: [], generated: [`CHANGELOG.md`] })
    expect(await checkCompose(r, { ...input, policy: null })).toEqual({ ok: true, commits: 2, both: [`CHANGELOG.md`], generated: [] })
  })

  it(`a renumbered migration keeps its SQL and the journal only appends`, async () => {
    const w = world()
    const base = w.branch(`landed`, w.root, { "db/0002_landed.sql": `CREATE TABLE landed (id int);\n`, "db/meta/_journal.json": journalOf([`0001_init`, `0002_landed`]) })
    const pr = w.branch(`pr`, w.root, { "db/0002_mine.sql": `CREATE TABLE mine (id int);\n`, "db/meta/_journal.json": journalOf([`0001_init`, `0002_mine`]) })
    const renumber = { "db/0002_mine.sql": null, "db/0003_mine.sql": `CREATE TABLE mine (id int);\n`, "db/meta/_journal.json": journalOf([`0001_init`, `0002_landed`, `0003_mine`]) }
    // `merge --squash` conflicts on the journal: resolve like the device (tip's side, then regenerate).
    const compose = (edit: Record<string, string | null>) => {
      w.repo.git(`checkout`, `-q`, `--detach`, base)
      try {
        w.repo.git(`merge`, `--squash`, `-q`, pr)
      } catch {
        // conflicted: the edit below resolves it
      }
      for (const [path, text] of Object.entries(edit)) {
        if (text === null) w.repo.git(`rm`, `-q`, `-f`, path)
        else w.repo.write(path, text)
      }
      w.repo.git(`add`, `-A`)
      w.repo.git(`-c`, `user.name=t`, `-c`, `user.email=t@t`, `commit`, `-q`, `--no-verify`, `-m`, `PR 5 (#5)`)
      const sha = w.repo.git(`rev-parse`, `HEAD`).trim()
      w.repo.git(`checkout`, `-q`, `-f`, `main`)
      w.keep(sha)
      return sha
    }
    const good = compose(renumber)
    const otherSql = compose({ ...renumber, "db/0003_mine.sql": `DROP TABLE landed;\n` })
    const rewritten = compose({ ...renumber, "db/meta/_journal.json": journalOf([`0001_init`, `0003_mine`]) })
    const garbled = compose({ ...renumber, "db/meta/_journal.json": `not a journal\n` })
    const twice = compose({ ...renumber, "db/meta/_journal.json": journalOf([`0001_init`, `0002_landed`, `0003_mine`, `0003_mine`]) })
    const r = await w.reader()
    const input = { baseSha: base, units: [unit(5, pr)], outcome: composed(5), policy: POLICY }
    const ok = await checkCompose(r, { ...input, head: good })
    expect(ok).toMatchObject({ ok: true, commits: 1 })
    expect(await checkCompose(r, { ...input, head: otherSql })).toMatchObject({ ok: false, reason: expect.stringContaining(`migrations rule added`) })
    expect(await checkCompose(r, { ...input, head: rewritten })).toMatchObject({ ok: false, reason: expect.stringContaining(`journal`) })
    expect(await checkCompose(r, { ...input, head: garbled })).toMatchObject({ ok: false, reason: expect.stringContaining(`no longer a journal`) })
    expect(await checkCompose(r, { ...input, head: twice })).toMatchObject({ ok: false, reason: expect.stringContaining(`journal`) })
  })

  it(`a PR already in the tip has no commit; one that is not cannot skip`, async () => {
    const w = world()
    const one = w.branch(`one`, w.root, { "src/a.ts": `export const a = 2\n` })
    const same = w.branch(`same`, w.root, { "src/a.ts": `export const a = 2\n` })
    const other = w.branch(`other`, w.root, { "src/b.ts": `export const b = 2\n` })
    const c1 = w.squash(w.root, one, `PR 1 (#1)`)
    const r = await w.reader()
    expect((await checkCompose(r, { baseSha: w.root, head: c1, units: [unit(1, one), unit(2, same)], outcome: composed(1, 2), policy: POLICY })).ok).toBe(true)
    const skipped = await checkCompose(r, { baseSha: w.root, head: c1, units: [unit(1, one), unit(3, other)], outcome: composed(1, 3), policy: POLICY })
    expect(skipped).toMatchObject({ ok: false, reason: expect.stringContaining(`#3 has no commit`) })
  })

  it(`globMatcher answers like globMatch, and many stars cost no time`, () => {
    // Every glob of up to 4 pieces on every path of up to 5 characters.
    const words = (pieces: string[], max: number) => {
      let last = [``]
      const all = [``]
      for (let n = 0; n < max; n++) all.push(...(last = last.flatMap((word) => pieces.map((piece) => word + piece))))
      return all
    }
    const paths = [...words([`a`, `b`, `/`], 5), `a\nb`, `\n/a`, `a/\n`]
    const wrong: string[] = []
    for (const glob of words([`a`, `/`, `*`, `?`], 5)) {
      const match = globMatcher(glob)
      for (const path of paths) if (match(path) !== globMatch(glob, path)) wrong.push(`${glob} on ${JSON.stringify(path)}`)
    }
    expect(wrong).toEqual([])
    const started = Date.now()
    expect(globMatcher(`${`*a`.repeat(30)}b`)(`a`.repeat(2_000))).toBe(false)
    expect(Date.now() - started).toBeLessThan(1_000)
  })

  it(`a policy with too many globs is a failed check, not a long one`, async () => {
    const w = world()
    const one = w.branch(`one`, w.root, { "src/a.ts": `export const a = 2\n` })
    const c1 = w.squash(w.root, one, `PR 1 (#1)`)
    const policy: ComposePolicy = { lockfiles: { paths: [`x`.repeat(GLOB_CHARS_MAX + 1)] } }
    expect(await checkCompose(await w.reader(), { baseSha: w.root, head: c1, units: [unit(1, one)], outcome: composed(1), policy })).toMatchObject({ ok: false, reason: expect.stringContaining(`too many globs`) })
  })

  it(`fileNumber reads the engine's numbered names`, () => {
    expect(fileNumber(`db/0042_x.sql`)).toBe(42)
    expect(fileNumber(`db/7-x.json`)).toBe(7)
    expect(fileNumber(`db/x.sql`)).toBeNull()
    expect(fileNumber(`db/0042.sql`)).toBeNull()
  })
})
