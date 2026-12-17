import { describe, expect, it } from "vitest"
import { FORMER_NAMES_MAX, formerNamesOf, gitBranchName, nextFormerNames, renamedRepoSlug, repositorySlugFor, repositorySlugPart } from "@/lib/ecode/repo-names"

// #EXP-2745: what a hosted repository's rename computes.

describe(`repositorySlugPart (the trigger's repository_slug_part)`, () => {
  it(`lowercases, folds runs outside [a-z0-9._-] to one dash, trims dashes`, () => {
    expect(repositorySlugPart(`Arc-OS`)).toBe(`arc-os`)
    expect(repositorySlugPart(`exponential/legacy-os`)).toBe(`exponential-legacy-os`)
    expect(repositorySlugPart(`--a  b--`)).toBe(`a-b`)
    expect(repositorySlugPart(`///`)).toBe(`repo`)
    expect(repositorySlugPart(`x`.repeat(150))).toHaveLength(100)
  })
})

describe(`repositorySlugFor`, () => {
  const id = `78c46eba-e403-4153-9963-d956f84fdc02`
  it(`takes the name's slug when free`, () => {
    expect(repositorySlugFor(`exponential/arc-os`, id, new Set([`exponential`]))).toBe(`arc-os`)
  })
  it(`falls back to the whole owner/name, then the id's first 8`, () => {
    expect(repositorySlugFor(`exponential/exponential`, id, new Set([`exponential`]))).toBe(`exponential-exponential`)
    expect(repositorySlugFor(`a/b`, id, new Set([`b`, `a-b`]))).toBe(`a-b-78c46eba`)
  })
})

describe(`gitBranchName`, () => {
  const ok = (name: string) => gitBranchName.safeParse(name).success
  it(`takes what git takes as a branch`, () => {
    for (const name of [`main`, `release/1.2`, `fix#12`, `a+b`, `dependabot/npm/@types/node`, `größe`]) expect(ok(name), name).toBe(true)
  })
  it(`refuses what it does not`, () => {
    for (const name of [``, `a..b`, `../x`, `/a`, `a/`, `a//b`, `a/.b`, `.a`, `a.`, `a.lock`, `a b`, `a?b`, `a:b`, `a~1`, `a^`, `a*`, `a[b`, `a\\b`, `@`, `a@{1}`, `-a`, `a\nb`, `x`.repeat(256)])
      expect(ok(name), JSON.stringify(name)).toBe(false)
  })
})

describe(`former names`, () => {
  it(`reads only well-formed entries`, () => {
    expect(formerNamesOf(null)).toEqual([])
    expect(formerNamesOf({ installationId: 1 })).toEqual([])
    expect(formerNamesOf({ formerNames: [{ name: `a`, slug: `a` }, { name: 1 }, null] })).toEqual([{ name: `a`, slug: `a` }])
  })
  it(`appends the old name once and drops the new one (a rename back)`, () => {
    const once = nextFormerNames([], { name: `legacy-os`, slug: `legacy-os` }, `arc-os`)
    expect(once).toEqual([{ name: `legacy-os`, slug: `legacy-os` }])
    const back = nextFormerNames(once, { name: `arc-os`, slug: `arc-os` }, `legacy-os`)
    expect(back).toEqual([{ name: `arc-os`, slug: `arc-os` }])
    const again = nextFormerNames([{ name: `x`, slug: `x` }, { name: `y`, slug: `y` }], { name: `x`, slug: `x2` }, `z`)
    expect(again).toEqual([{ name: `y`, slug: `y` }, { name: `x`, slug: `x2` }])
  })
  it(`keeps at most FORMER_NAMES_MAX, the oldest drop`, () => {
    let list = nextFormerNames([], { name: `n0`, slug: `n0` }, `n1`)
    for (let i = 1; i <= FORMER_NAMES_MAX + 5; i++) list = nextFormerNames(list, { name: `n${i}`, slug: `n${i}` }, `n${i + 1}`)
    expect(list).toHaveLength(FORMER_NAMES_MAX)
    expect(list.at(-1)!.name).toBe(`n${FORMER_NAMES_MAX + 5}`)
  })
})

describe(`renamedRepoSlug (the repo page's old links)`, () => {
  const repos = [
    { slug: `exponential`, formerSlugs: [] },
    { slug: `arc-os`, formerSlugs: [`legacy-os`] },
  ]
  it(`sends a former slug on to the repo's slug today`, () => {
    expect(renamedRepoSlug(repos, `legacy-os`)).toBe(`arc-os`)
  })
  it(`never when a repo holds the slug now, or nobody had it`, () => {
    expect(renamedRepoSlug([...repos, { slug: `legacy-os`, formerSlugs: [] }], `legacy-os`)).toBeNull()
    expect(renamedRepoSlug(repos, `nope`)).toBeNull()
  })
})
