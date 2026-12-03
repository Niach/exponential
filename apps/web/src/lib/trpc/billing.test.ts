import { beforeEach, describe, expect, it, vi } from "vitest"

// #EXP-2251: nothing is sold; billing.teamPlan is the team's limits + usage,
// kept in its old shape for older desktop and native builds.
const mocks = vi.hoisted(() => ({
  cloud: { value: true },
  access: vi.fn(async () => ({ role: `member` })),
}))

vi.mock(`@/lib/bootstrap-cloud`, () => ({
  isCloudInstance: () => mocks.cloud.value,
}))

vi.mock(`@/lib/team-membership`, () => ({
  resolveTeamAccess: (...args: unknown[]) => mocks.access(...(args as [])),
}))

vi.mock(`@/lib/billing`, async () => {
  const { PLAN_LIMITS } = await import(`@/lib/plan-limits`)
  return {
    countTeamWidgetSubmissionsLastHour: vi.fn(async () => 2),
    getTeamPlan: vi.fn(async () => ({ plan: `free`, limits: PLAN_LIMITS.free })),
    getTeamUsage: vi.fn(async () => ({ members: 7, storageMb: 312, widgetConfigs: 3 })),
  }
})

import { billingRouter } from "@/lib/trpc/billing"

const WS = `11111111-1111-4111-8111-111111111111`

function caller() {
  return billingRouter.createCaller({
    session: { user: { id: `user-a`, email: `a@example.com` } },
    db: {},
  } as never)
}

beforeEach(() => {
  mocks.cloud.value = true
  mocks.access.mockClear()
})

describe(`billing.teamPlan — limits and usage`, () => {
  it(`a cloud team reads free with 500 MB and its usage; no subscription`, async () => {
    const result = await caller().teamPlan({ teamId: WS })
    expect(result).toEqual({
      plan: `free`,
      limits: {
        seats: Infinity,
        storageMb: 500,
        widgetConfigs: Infinity,
        widgetSubmissionsPerHour: 60,
        appRecords: 25000,
      },
      usage: { members: 7, storageMb: 312, widgetConfigs: 3, widgetSubmissionsLastHour: 2 },
      subscription: null,
    })
    expect(mocks.access).toHaveBeenCalledOnce()
  })

  it(`self-hosted reads unlimited without touching the team`, async () => {
    mocks.cloud.value = false
    const result = await caller().teamPlan({ teamId: WS })
    expect(result.plan).toBe(`unlimited`)
    expect(result.limits.storageMb).toBe(Infinity)
    expect(mocks.access).not.toHaveBeenCalled()
  })

  it(`sells nothing: only the reads teamPlan and weeklyUsage are left`, () => {
    // #EXP-2370: weeklyUsage reads the weekly-limit feed (a stub until the
    // gateway, #EXP-2287); nothing here sells or writes.
    expect(Object.keys(billingRouter._def.procedures)).toEqual([`teamPlan`, `weeklyUsage`])
  })
})
