import { describe, expect, it, vi } from "vitest"
import type { EcodeHost, EcodeJob } from "@/lib/ecode/forge-ecode"

// #EXP-2802: a `mirror` push held the device's lane for 12 minutes, the
// train's own push got no answer in time and the composed batch was thrown
// away. The push is asked again; the train keeps its head.

const row = { teamId: `team-1`, sync: { mode: `mirror`, url: `https://github.com/Niach/app.git` }, syncTokenCiphertext: null }
vi.mock(`@/db/connection`, () => ({ db: { select: () => ({ from: () => ({ where: () => ({ limit: async () => [row] }) }) }) } }))
vi.mock(`@/lib/ecode/sync`, () => ({
  syncCredentials: async () => ({ username: `x`, token: `t` }),
  syncRefusal: async () => `refused`,
}))
const dispatchWorkflow = vi.fn(async (_repo: unknown, _args: unknown) => ({ runId: `7` }))
const forge = await import(`@/lib/ecode/forge`)
forge.setForgeForTests(() => forge.partialForgeForTests({ kind: `github`, dispatchWorkflow }))
const { startBridge } = await import(`@/lib/ci/train-bridge`)

const repo = { id: `repo-1`, fullName: `team/app`, provider: `ecode` as const }
const run = { trainId: `t1`, head: `h`.repeat(40), baseSha: `b`.repeat(40), dispatch: [`test.yml`] }

function host(failures: Error[]) {
  const jobs: EcodeJob[] = []
  const fake = {
    async job(_repo: unknown, job: EcodeJob) {
      jobs.push(job)
      const failure = failures.shift()
      if (failure) throw failure
      return { ok: true, result: { pushed: `exp-train/t1`, sha: run.head } }
    },
  } as unknown as EcodeHost
  return { fake, jobs }
}
const late = () => new forge.ForgeError(503, `The team device did not answer the push_train job in time`, `runner`)

describe(`the train's push to its GitHub mirror`, () => {
  it(`is asked again when the device did not answer in time, then the workflows start`, async () => {
    vi.spyOn(console, `warn`).mockImplementation(() => {})
    const { fake, jobs } = host([late(), late()])
    expect(await startBridge(fake, repo, run)).toEqual({ target: `Niach/app`, runIds: [`7`] })
    expect(jobs.map((j) => j.op)).toEqual([`push_train`, `push_train`, `push_train`])
    expect(dispatchWorkflow).toHaveBeenCalledTimes(1)
  })

  it(`gives up after three, and at once on a failure that is no timeout`, async () => {
    const slow = host([late(), late(), late()])
    await expect(startBridge(slow.fake, repo, run)).rejects.toThrow(`did not answer the push_train job in time`)
    expect(slow.jobs).toHaveLength(3)
    const broken = host([new forge.ForgeError(502, `The device's eCode job failed: denied`)])
    await expect(startBridge(broken.fake, repo, run)).rejects.toThrow(`denied`)
    expect(broken.jobs).toHaveLength(1)
  })
})
