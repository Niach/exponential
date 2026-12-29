import { beforeEach, describe, expect, it, vi } from "vitest"
import { partialForgeForTests, type Forge, type ForgeRepo } from "@/lib/ecode/forge"

// #FEED-418: the picture guard judges the PR's own lines. #580 (a release
// bump) was held for the lines #561 had just landed on master.
vi.mock(`@/lib/pr-pictures`, () => ({ loadPrPictures: async () => [] }))
const { missingPrPictures } = await import(`@/lib/merge-train/pictures`)

const PATH = `apps/ios/Project.swift`
const project = (version: string, extra = ``) => [`let appMarketingVersion = "${version}"`, `let targets = [`, extra, `]`].join(`\n`)

let run = 0
/** base: `split` → `landed` (someone's UI lines); head: `split` → `tip`. */
function guard(kind: Forge[`kind`], texts: Record<string, string | null>, over: Partial<Forge> = {}) {
  const asked: string[] = []
  const forge = partialForgeForTests({
    kind,
    files: async () => [{ path: PATH, previousPath: null, change: `modified`, additions: 1, deletions: 1, patch: null }],
    readBranch: async (_repo, branch) => ({ master: `landed`, "exp/bump": `tip` })[branch] ?? null,
    mergeBase: async (_repo, a, b) => {
      asked.push(`${a}...${b}`)
      return `split`
    },
    readFile: async (_repo, path, ref) => {
      asked.push(`${ref}:${path}`)
      return texts[ref] ?? null
    },
    ...over,
  })
  const repositoryId = `r${run++}`
  const at: ForgeRepo = { id: repositoryId, fullName: `acme/app`, provider: kind }
  const pr = { id: `p1`, number: 580, rootSessionId: `s1`, sessionId: `s1`, repositoryId, base: `master`, head: `exp/bump` }
  return { check: () => missingPrPictures(forge, at, pr as never), asked }
}

describe.each([`github`, `ecode`] as const)(`missingPrPictures on %s: a PR behind its base`, (kind) => {
  beforeEach(() => vi.spyOn(console, `warn`).mockImplementation(() => {}))
  const landed = project(`1.0`, `  .target(name: "Widget"),`)

  it(`UI lines that landed on the base after the branch point do not hold it`, async () => {
    const { check, asked } = guard(kind, { split: project(`1.0`), landed, tip: project(`1.1`) })
    expect(await check()).toEqual([])
    expect(asked).not.toContain(`landed:${PATH}`)
    // The next pass asks nothing again.
    const reads = asked.length
    expect(await check()).toEqual([])
    expect(asked).toHaveLength(reads)
  })

  it(`its own UI change stays held, also when the base landed the same lines`, async () => {
    expect(await guard(kind, { split: project(`1.0`), landed, tip: project(`1.1`, `  .target(name: "Clock"),`) }).check()).toEqual([`ios`])
    expect(await guard(kind, { split: project(`1.0`), landed, tip: landed }).check()).toEqual([`ios`])
  })

  it(`without a shared history every line is its own; an unreadable merge base keeps it held`, async () => {
    const texts = { split: project(`1.0`), landed, tip: project(`1.1`) }
    expect(await guard(kind, texts, { mergeBase: async () => null }).check()).toEqual([`ios`])
    let down = true
    const flaky = guard(kind, texts, {
      mergeBase: async () => {
        if (down) throw new Error(`unreachable`)
        return `split`
      },
    })
    expect(await flaky.check()).toEqual([`ios`])
    down = false
    expect(await flaky.check()).toEqual([])
  })
})
