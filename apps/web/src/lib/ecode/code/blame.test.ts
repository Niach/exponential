// @vitest-environment node
import { afterAll, describe, expect, it } from "vitest"
import { computeBlame, type BlameRanges } from "@/lib/ecode/code/blame"
import { lineMatches } from "@/lib/ecode/code/line-diff"
import { packReader } from "@/lib/ecode/code/object-reader"
import { buildIndex, bufferSource } from "@/lib/ecode/code/pack"
import { bigLines, emptyRepo, makeRepo, packOf, type TestRepo } from "@/lib/ecode/code/test-repo"

// #EXP-2226: the server's blame (a walk over the path's history with a line
// diff per step) answers what `git blame` answers, on real git histories.

function lcs(a: string[], b: string[]): number {
  const dp = Array.from({ length: a.length + 1 }, () => new Array(b.length + 1).fill(0))
  for (let i = 1; i <= a.length; i++)
    for (let j = 1; j <= b.length; j++) dp[i]![j] = a[i - 1] === b[j - 1] ? dp[i - 1]![j - 1]! + 1 : Math.max(dp[i - 1]![j]!, dp[i]![j - 1]!)
  return dp[a.length]![b.length]!
}

describe(`lineMatches`, () => {
  it(`finds a longest common subsequence, matched lines equal and in order`, () => {
    let seed = 7
    const rand = () => ((seed = (seed * 1103515245 + 12345) % 2 ** 31) / 2 ** 31)
    for (let round = 0; round < 300; round++) {
      const a = Array.from({ length: Math.floor(rand() * 30) }, () => `x${Math.floor(rand() * 5)}`)
      const b = Array.from({ length: Math.floor(rand() * 30) }, () => `x${Math.floor(rand() * 5)}`)
      const m = lineMatches(a, b)
      let last = -1
      let count = 0
      m.forEach((i, j) => {
        if (i < 0) return
        expect(a[i]).toBe(b[j])
        expect(i).toBeGreaterThan(last)
        last = i
        count++
      })
      expect(count).toBe(lcs(a, b))
    }
  })

  it(`gives up past maxEdits (a rewrite: nothing matches)`, () => {
    const a = bigLines(100, `a`)
    const b = bigLines(100, `b`)
    expect([...lineMatches(a, b, 10)].every((i) => i === -1)).toBe(true)
  })
})

function gitBlame(repo: TestRepo, path: string): BlameRanges {
  const out = repo.git(`blame`, `--porcelain`, `HEAD`, `--`, path)
  const owners: string[] = []
  for (const line of out.split(`\n`)) {
    const m = /^([0-9a-f]{40}) \d+ (\d+)/.exec(line)
    if (m) owners[Number(m[2]) - 1] = m[1]!
  }
  const ranges: BlameRanges = []
  owners.forEach((sha, i) => {
    const last = ranges[ranges.length - 1]
    if (last && last[2] === sha && last[1] === i) last[1] = i + 1
    else ranges.push([i + 1, i + 1, sha])
  })
  return ranges
}

async function serverBlame(repo: TestRepo, path: string): Promise<BlameRanges> {
  const pack = packOf(repo.dir, [`--all`], true)
  const index = await buildIndex(bufferSource(pack))
  const reader = packReader([{ id: crypto.randomUUID(), source: bufferSource(pack), index: async () => index }])
  const history = (at: string, max?: number) =>
    repo
      .git(`log`, ...(max ? [`-${max}`] : []), `--format=%H %P`, at, `--`, path)
      .trim()
      .split(`\n`)
      .filter(Boolean)
      .map((line) => {
        const [sha, ...parents] = line.split(` `)
        return { sha: sha!, parents }
      })
  return computeBlame(reader, path, { initial: history(`HEAD`), lastAt: async (at) => history(at, 1)[0] ?? null })
}

describe(`computeBlame`, () => {
  const repos: TestRepo[] = []
  afterAll(() => repos.forEach((r) => r.cleanup()))

  it(`matches git blame on a merged branch and a 2,000-line file`, async () => {
    const repo = makeRepo()
    repos.push(repo)
    for (const path of [`big.txt`, `src/lib/a.ts`, `README.md`]) expect(await serverBlame(repo, path)).toEqual(gitBlame(repo, path))
  })

  it(`matches git blame across many edits, inserts and deletes`, async () => {
    const repo = emptyRepo()
    repos.push(repo)
    let lines = bigLines(400)
    repo.write(`f.txt`, lines.join(`\n`) + `\n`)
    repo.commit(`c0`, 1_700_000_000)
    let seed = 3
    const rand = (n: number) => (seed = (seed * 48271) % 2147483647) % n
    for (let c = 1; c <= 25; c++) {
      for (let e = 0; e < 6; e++) {
        const at = rand(lines.length)
        const op = rand(3)
        if (op === 0) lines.splice(at, 1)
        else if (op === 1) lines.splice(at, 0, `inserted ${c}.${e}`)
        else lines[at] = `changed ${c}.${e}`
      }
      repo.write(`f.txt`, lines.join(`\n`) + `\n`)
      if (c % 5 === 0) repo.write(`other.txt`, `${c}\n`)
      repo.commit(`c${c}`, 1_700_000_000 + c * 60)
      if (c % 7 === 0) {
        // A commit not touching the file (skipped by the history).
        repo.write(`other.txt`, `only ${c}\n`)
        repo.commit(`other ${c}`, 1_700_000_000 + c * 60 + 30)
      }
    }
    lines = []
    expect(await serverBlame(repo, `f.txt`)).toEqual(gitBlame(repo, `f.txt`))
  })
})
