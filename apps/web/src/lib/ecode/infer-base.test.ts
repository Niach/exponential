import { describe, expect, it } from "vitest"
import { ForgeError } from "@/lib/ecode/forge"
import { createEcodeForge, type EcodeHost, type EcodeJob } from "@/lib/ecode/forge-ecode"

// #FEED-412: `pr open` asked a device about every open PR, one job each; with
// many open PRs that outlasted the caller and the jobs' own waits.

const repo = { id: `r`, fullName: `team/app`, provider: `ecode` as const }
const PRS = Array.from({ length: 30 }, (_, i) => ({ number: i + 1, branch: `pr-${i + 1}` }))
const branches = Object.fromEntries([[`main`, `m0`], [`head`, `tip`], ...PRS.map((p) => [p.branch, `sha-${p.number}`])])

function forge(answer: (job: EcodeJob) => unknown) {
  const jobs: EcodeJob[] = []
  const host = {
    branches: async () => branches,
    async job(_repo: unknown, job: EcodeJob) {
      jobs.push(job)
      return { ok: true, result: answer(job) }
    },
  } as unknown as EcodeHost
  return { forge: createEcodeForge(host), jobs }
}
const args = { head: `head`, defaultBranch: `main`, candidates: PRS, stopBranches: [`pr-30`] }

describe(`the base of a hosted pull request`, () => {
  it(`takes one device job however many pull requests are open`, async () => {
    const f = forge(() => ({ sha: `sha-7` }))
    expect(await f.forge.inferBase(repo, args)).toEqual({ base: `pr-7`, prNumber: 7 })
    expect(f.jobs).toEqual([{ op: `nearest_ancestor`, of: `tip`, candidates: PRS.slice(0, 29).map((p) => `sha-${p.number}`) }])
    expect(await forge(() => ({ sha: null })).forge.inferBase(repo, args)).toEqual({ base: `main`, prNumber: null })
  })

  it(`probes one by one on a device from before the job; any other failure stands`, async () => {
    const old = forge((job) => {
      if (job.op === `nearest_ancestor`) throw new ForgeError(502, `The device's eCode job failed: {"ok":false,"message":"unknown eCode job \`nearest_ancestor\`"}`)
      const { ancestor, of } = job as Extract<EcodeJob, { op: `is_ancestor` }>
      return { yes: (of === `tip` && [`sha-3`, `sha-7`].includes(ancestor)) || (ancestor === `sha-3` && of === `sha-7`) }
    })
    expect(await old.forge.inferBase(repo, args)).toEqual({ base: `pr-7`, prNumber: 7 })
    const late = forge(() => {
      throw new ForgeError(503, `The team device did not answer the nearest_ancestor job in time`)
    })
    await expect(late.forge.inferBase(repo, args)).rejects.toThrow(`in time`)
  })
})
