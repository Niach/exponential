import { describe, expect, test } from "vitest"
import { planPipeline, validatePipeline } from "@exp/ecode"
import { starterPipelineFor } from "@exp/domain-contract/session-brief"
import { holdsPipeline } from "@/lib/ci/pipeline-paths"
import { commitHoldsPipeline, starterCiFor } from "@/lib/ci/starter"

// #EXP-2175: the starter pipeline a chat proposes on a hosted repository
// without CI plans cleanly through our planner for every trigger it names.
describe(`starter pipeline (session-brief.json starterPipeline)`, () => {
  const pipeline = starterPipelineFor(`develop`)
  const base = { base: null, tag: null, changedFiles: null, fork: false }

  test(`validates`, () => {
    expect(validatePipeline(pipeline as never)).toEqual([])
  })

  test(`a push to the default branch plans the test job`, () => {
    const plan = planPipeline(pipeline as never, { ...base, kind: `push`, branch: `develop` })
    expect(plan?.jobs.map((job) => job.check)).toEqual([`test`])
  })

  test(`a push to another branch plans nothing`, () => {
    expect(planPipeline(pipeline as never, { ...base, kind: `push`, branch: `exp/session-1` })).toBeNull()
  })

  test(`a pull request and the merge train plan it`, () => {
    for (const kind of [`pull_request`, `merge_train`] as const) {
      const plan = planPipeline(pipeline as never, { ...base, kind, branch: null, base: `develop` })
      expect(plan?.jobs.map((job) => job.check)).toEqual([`test`])
    }
  })

  test(`its runner label is the OS label every Linux runner carries`, () => {
    expect(pipeline.jobs.test.runsOn).toEqual([`linux`])
  })
})

describe(`holdsPipeline`, () => {
  test(`ci.json or a workflow is a pipeline, other files are not`, () => {
    expect(holdsPipeline([`README.md`, `src/main.ts`])).toBe(false)
    expect(holdsPipeline([`.exponential/ci.json`])).toBe(true)
    expect(holdsPipeline([`.github/workflows/test.yml`])).toBe(true)
    expect(holdsPipeline([`.github/workflows/nested/x.yml`])).toBe(false)
    expect(holdsPipeline([`.github/workflows/README.md`])).toBe(false)
  })
})

// #FEED-369: the brief reads only the pipeline folders, never the whole tree.
describe(`commitHoldsPipeline`, () => {
  const repo = { id: `r`, fullName: `team/repo`, provider: `ecode`, installationId: null } as const
  const forgeWith = (folders: Record<string, string[]>) => {
    const asked: string[] = []
    const forge = {
      async tree(_repo: unknown, { path }: { commit: string; path: string }) {
        asked.push(path)
        const names = folders[path]
        if (!names) return null
        return {
          commit: `c`,
          path,
          sha: `t`,
          entries: names.map((name) => ({ name, path: `${path}/${name}`, kind: name.endsWith(`/`) ? `dir` : `file`, sha: `s`, size: 1, mode: `100644` })),
        }
      },
      listPaths() {
        throw new Error(`the whole tree is never walked`)
      },
    }
    return { forge: forge as never, asked }
  }

  test(`ci.json holds a pipeline`, async () => {
    const { forge, asked } = forgeWith({ ".exponential": [`ci.json`] })
    expect(await commitHoldsPipeline(forge, repo as never, `c`)).toBe(true)
    expect(asked.sort()).toEqual([`.exponential`, `.github/workflows`])
  })

  test(`a workflow holds a pipeline, a nested folder does not`, async () => {
    expect(await commitHoldsPipeline(forgeWith({ ".github/workflows": [`test.yml`] }).forge, repo as never, `c`)).toBe(true)
    expect(await commitHoldsPipeline(forgeWith({ ".github/workflows": [`nested/`, `README.md`] }).forge, repo as never, `c`)).toBe(false)
  })

  test(`no pipeline folders = no pipeline`, async () => {
    expect(await commitHoldsPipeline(forgeWith({}).forge, repo as never, `c`)).toBe(false)
  })
})

describe(`starterCiFor`, () => {
  test(`no repository proposes nothing`, async () => {
    expect(await starterCiFor(null)).toBeNull()
  })
})
