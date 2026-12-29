// #EXP-2304: an `ecode_job` carries its runner's limits like a `ci_job`.
import { describe, expect, it, vi } from "vitest"

vi.mock(`@/db/connection`, () => ({ db: {} }))

// #EXP-2951: a static import (vi.mock is hoisted above it), so loading the
// module's graph never counts towards the test's 5 s.
import { RUNNER_DEFAULTS } from "@exp/domain-contract/ci-run"
import { jobLimits } from "@/lib/ecode/jobs"

describe(`jobLimits`, () => {
  it(`passes the runner's limits and fills an older row with the defaults`, () => {
    expect(jobLimits({ memoryMaxMb: 4096, pauseWhenBusy: true })).toEqual({ memoryMaxMb: 4096, pauseWhenBusy: true })
    expect(jobLimits(null)).toEqual({ memoryMaxMb: RUNNER_DEFAULTS.memoryMaxMb, pauseWhenBusy: RUNNER_DEFAULTS.pauseWhenBusy })
    expect(jobLimits({ memoryMaxMb: 2048 })).toEqual({ memoryMaxMb: 2048, pauseWhenBusy: RUNNER_DEFAULTS.pauseWhenBusy })
  })
})
