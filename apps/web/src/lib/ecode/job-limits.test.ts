// #EXP-2304: an `ecode_job` carries its runner's limits like a `ci_job`.
import { describe, expect, it, vi } from "vitest"

vi.mock(`@/db/connection`, () => ({ db: {} }))

describe(`jobLimits`, () => {
  it(`passes the runner's limits and fills an older row with the defaults`, async () => {
    const { jobLimits } = await import(`@/lib/ecode/jobs`)
    const { RUNNER_DEFAULTS } = await import(`@exp/domain-contract/ci-run`)
    expect(jobLimits({ memoryMaxMb: 4096, pauseWhenBusy: true })).toEqual({ memoryMaxMb: 4096, pauseWhenBusy: true })
    expect(jobLimits(null)).toEqual({ memoryMaxMb: RUNNER_DEFAULTS.memoryMaxMb, pauseWhenBusy: RUNNER_DEFAULTS.pauseWhenBusy })
    expect(jobLimits({ memoryMaxMb: 2048 })).toEqual({ memoryMaxMb: 2048, pauseWhenBusy: RUNNER_DEFAULTS.pauseWhenBusy })
  })
})
