import { describe, expect, test } from "vitest"
import { planPipeline, validatePipeline } from "@exp/ecode"
import { starterPipelineFor } from "@exp/domain-contract/session-brief"
import { holdsPipeline } from "@/lib/ci/pipeline-paths"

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
