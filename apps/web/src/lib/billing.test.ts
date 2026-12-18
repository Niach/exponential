import { beforeAll, beforeEach, describe, expect, it, vi } from "vitest"
import { TRPCError } from "@trpc/server"

// #EXP-2251: one free cloud plan (500 MB + an admin's extra GB, 25,000 records, unlimited members
// and widgets), `unlimited` self-hosted or by admin override. The db-backed
// helpers query drizzle chains and read isCloudInstance(); both are
// mocked so the resolution/gating logic can be exercised without Postgres.
// `db.select()` shifts the next pre-seeded result array off a FIFO queue —
// within any single billing helper the select order is deterministic, so the
// queue order matches call order.
const { selectResults, cloud, whereClauses } = vi.hoisted(() => ({
  selectResults: [] as unknown[][],
  cloud: { value: true },
  // Every `.where(...)` argument, in call order (countTeamMembers' clause is
  // asserted below).
  whereClauses: [] as unknown[],
}))

function chain(): Promise<unknown[]> & Record<string, (arg?: unknown) => unknown> {
  const p = Promise.resolve(
    selectResults.shift() ?? []
  ) as Promise<unknown[]> & Record<string, (arg?: unknown) => unknown>
  for (const m of [
    `from`,
    `where`,
    `innerJoin`,
    `leftJoin`,
    `orderBy`,
    `groupBy`,
    `limit`,
  ]) {
    p[m] = () => p
  }
  p.where = (arg?: unknown) => {
    whereClauses.push(arg)
    return p
  }
  return p
}

function flattenSqlChunks(node: unknown): unknown[] {
  const chunks = (node as { queryChunks?: unknown[] }).queryChunks
  if (!Array.isArray(chunks)) return [node]
  return chunks.flatMap(flattenSqlChunks)
}

vi.mock(`@/db/connection`, () => ({
  db: { select: () => chain() },
}))

vi.mock(`@/lib/bootstrap-cloud`, () => ({
  isCloudInstance: () => cloud.value,
}))

import {
  countOwnedTeams,
  countTeamWidgetSubmissionsLastHour,
  FREE_OWNED_TEAMS_CAP,
  getPlanLimits,
  parseCompTier,
  getTeamPlan,
  getTeamUsage as getTeamUsageImpl,
  assertAppRecordCreatable,
  assertCanCreateTeam,
  countTeamMembers,
  getInviteCapacity,
  assertWithinStorageLimit as assertWithinStorageLimitImpl,
  storageLimitMessage,
  type PlanTier,
} from "./billing"
import { PLAN_LIMIT_MESSAGE_PREFIX } from "./plan-limit-error"
import { teamInvites, users } from "@/db/schema"

const WS = `11111111-1111-1111-1111-111111111111`
const USER = `user-1`

// #EXP-2886: getTeamUsage reaches the repo sums through a dynamic import of
// `@/lib/ecode/git-store`, whose graph (protected-branch → auth/access,
// events, …) takes seconds to transform cold: on a loaded GitHub runner the
// first getTeamUsage test ran past vitest's 5 s default. Load it once here,
// with its own budget, so no test pays for it.
beforeAll(async () => {
  await import(`@/lib/ecode/git-store`)
}, 60_000)

// A test that times out does not stop its call: it keeps shifting the shared
// queue after the next test seeded it (`expected 4 to be 10`). Every call
// that can outlive its test is tracked, and beforeEach waits for the last
// test's calls to settle before it resets, so each test starts from its own
// seed whatever its predecessor did.
const inFlight: Promise<unknown>[] = []
function tracked<A extends unknown[], R>(fn: (...args: A) => Promise<R>) {
  return (...args: A): Promise<R> => {
    const call = fn(...args)
    inFlight.push(call)
    return call
  }
}
const getTeamUsage = tracked(getTeamUsageImpl)
const assertWithinStorageLimit = tracked(assertWithinStorageLimitImpl)

beforeEach(async () => {
  await Promise.allSettled(inFlight.splice(0))
  selectResults.length = 0
  whereClauses.length = 0
  cloud.value = true
}, 30_000)

describe(`getPlanLimits — the limit table (#EXP-2251)`, () => {
  it(`free = 500 MB, 25,000 records, 60 submissions per hour, unlimited members and widgets`, () => {
    expect(getPlanLimits(`free`)).toEqual({
      seats: Infinity,
      storageMb: 500,
      widgetConfigs: Infinity,
      widgetSubmissionsPerHour: 60,
      appRecords: 25000,
    })
  })
  it(`unlimited = everything Infinity`, () => {
    expect(getPlanLimits(`unlimited`)).toEqual({
      seats: Infinity,
      storageMb: Infinity,
      widgetConfigs: Infinity,
      widgetSubmissionsPerHour: Infinity,
      appRecords: Infinity,
    })
  })
})

describe(`parseCompTier — the admin override`, () => {
  it(`only unlimited overrides`, () => {
    expect(parseCompTier(`unlimited`)).toBe(`unlimited`)
  })
  it(`the paid-era team value, free, null and garbage read as no override`, () => {
    expect(parseCompTier(`team`)).toBeNull()
    expect(parseCompTier(`free`)).toBeNull()
    expect(parseCompTier(null)).toBeNull()
    expect(parseCompTier(undefined)).toBeNull()
    expect(parseCompTier(`pro`)).toBeNull()
    expect(parseCompTier(``)).toBeNull()
  })
})

describe(`getTeamPlan — free unless overridden`, () => {
  it(`a cloud team is free`, async () => {
    selectResults.push([{ compTier: null }])
    expect(await getTeamPlan(WS)).toEqual({ plan: `free`, limits: getPlanLimits(`free`) })
  })
  it(`a stale paid-era comp of team is free too`, async () => {
    selectResults.push([{ compTier: `team` }])
    expect((await getTeamPlan(WS)).plan).toBe(`free`)
  })
  it(`an admin's extra GB add to the free 500 MB`, async () => {
    selectResults.push([{ compTier: null, storageBonusGb: 10 }])
    expect(await getTeamPlan(WS)).toEqual({ plan: `free`, limits: { ...getPlanLimits(`free`), storageMb: 500 + 10 * 1024 } })
  })
  it(`the admin override lifts every limit`, async () => {
    selectResults.push([{ compTier: `unlimited` }])
    expect(await getTeamPlan(WS)).toEqual({ plan: `unlimited`, limits: getPlanLimits(`unlimited`) })
  })
  it(`self-hosted is unlimited without a query`, async () => {
    cloud.value = false
    expect((await getTeamPlan(WS)).plan).toBe(`unlimited`)
  })
})

describe(`assertCanCreateTeam — the owned-teams abuse guard`, () => {
  it(`allows below the cap`, async () => {
    selectResults.push([{ count: FREE_OWNED_TEAMS_CAP - 1 }])
    await expect(assertCanCreateTeam(USER)).resolves.toBeUndefined()
  })
  it(`refuses at the cap without upgrade copy`, async () => {
    selectResults.push([{ count: FREE_OWNED_TEAMS_CAP }])
    const error = await assertCanCreateTeam(USER).catch((caught) => caught)
    expect(error).toBeInstanceOf(TRPCError)
    expect(error.message).toBe(`${PLAN_LIMIT_MESSAGE_PREFIX} up to 10 owned teams.`)
  })
  it(`self-hosted is uncapped`, async () => {
    cloud.value = false
    await expect(assertCanCreateTeam(USER)).resolves.toBeUndefined()
  })
  it(`counts owned teams`, async () => {
    selectResults.push([{ count: 3 }])
    await expect(countOwnedTeams(USER)).resolves.toBe(3)
  })
})

describe(`getInviteCapacity — members are unlimited`, () => {
  it(`is always null`, async () => {
    await expect(getInviteCapacity(WS)).resolves.toEqual({ remaining: null })
  })
})

describe(`getTeamUsage`, () => {
  it(`counts members, storage MB, and widget configs`, async () => {
    // Order matches getTeamUsage's Promise.all: members, attachment storage
    // (issue, draft and, since EXP-1291, session files in one sum), widgets.
    selectResults.push([{ count: 1 }]) // members
    selectResults.push([{ totalBytes: `${5 * 1024 * 1024}` }]) // 5 MB
    selectResults.push([{ count: 2 }]) // widget configs
    const usage = await getTeamUsage(WS)
    expect(usage).toEqual({
      members: 1,
      storageMb: 5,
      widgetConfigs: 2,
      storage: { attachmentsBytes: 5 * 1024 * 1024, ciLogsBytes: 0, repos: [] },
    })
  })

  // #EXP-2785: the parts by kind, repos with their bundles apart.
  it(`breaks the use down: attachments, CI logs, each repo's packs and bundles`, async () => {
    const MB = 1024 * 1024
    selectResults.push([{ count: 1 }]) // members
    selectResults.push([{ totalBytes: `${3 * MB}` }]) // attachments
    selectResults.push([{ count: 0 }]) // widget configs
    selectResults.push([{ totalBytes: `${MB}` }]) // CI logs
    selectResults.push([
      { repositoryId: `r2`, fullName: `t/small`, packBytes: `${MB}`, bundleBytes: `0`, bundles: 0 },
      { repositoryId: `r1`, fullName: `t/big`, packBytes: `${MB}`, bundleBytes: `${4 * MB}`, bundles: 2 },
    ]) // repo packs by repository
    const usage = await getTeamUsage(WS)
    expect(usage.storageMb).toBe(10)
    expect(usage.storage).toEqual({
      attachmentsBytes: 3 * MB,
      ciLogsBytes: MB,
      repos: [
        { repositoryId: `r1`, fullName: `t/big`, packBytes: MB, bundleBytes: 4 * MB, bundles: 2 },
        { repositoryId: `r2`, fullName: `t/small`, packBytes: MB, bundleBytes: 0, bundles: 0 },
      ],
    })
  })
})

describe(`countTeamWidgetSubmissionsLastHour`, () => {
  it(`returns the joined trailing-hour count`, async () => {
    selectResults.push([{ count: 4 }])
    await expect(countTeamWidgetSubmissionsLastHour(WS)).resolves.toBe(4)
  })

  it(`empty result → 0`, async () => {
    selectResults.push([])
    await expect(countTeamWidgetSubmissionsLastHour(WS)).resolves.toBe(0)
  })
})

describe(`assertAppRecordCreatable — the records quota (VAPP-122)`, () => {
  it(`refuses at 25,000 on the cloud`, () => {
    const free = getPlanLimits(`free`)
    expect(() => assertAppRecordCreatable(free, 24_999)).not.toThrow()
    expect(() => assertAppRecordCreatable(free, 25_000)).toThrow(/up to 25,000 app records in this team\.$/)
    expect(() => assertAppRecordCreatable(getPlanLimits(`unlimited`), 10_000_000)).not.toThrow()
  })
  it(`an import's records count all at once (VAPP-121)`, () => {
    const free = getPlanLimits(`free`)
    expect(() => assertAppRecordCreatable(free, 24_990, 10)).not.toThrow()
    expect(() => assertAppRecordCreatable(free, 24_990, 11)).toThrow(/up to 25,000 app records/)
  })
})

describe(`countTeamMembers — an uninvited placeholder holds no seat (EXP-1076)`, () => {
  it(`charges a real account, or a placeholder with a live SENT invite`, async () => {
    selectResults.push([{ count: 2 }])
    await expect(countTeamMembers(WS)).resolves.toBe(2)
    const where = flattenSqlChunks(whereClauses.at(-1))
    // The seat test: not a placeholder, OR invited (unaccepted, sent, live).
    expect(where).toContain(users.placeholderAt)
    expect(where).toContain(teamInvites.sentAt)
    expect(where).toContain(teamInvites.acceptedAt)
    expect(where).toContain(teamInvites.expiresAt)
    expect(where).toContain(teamInvites.placeholderUserId)
  })
})

describe(`assertWithinStorageLimit — 500 MB per team plus an admin's extra GB`, () => {
  function seed(usedMb: number, compTier: string | null = null, storageBonusGb = 0) {
    selectResults.push([{ compTier, storageBonusGb }]) // getTeamPlan comp-tier lookup
    selectResults.push([{ count: 1 }]) // usage members
    selectResults.push([{ totalBytes: `${usedMb * 1024 * 1024}` }]) // attachments
    selectResults.push([{ count: 0 }]) // widgets
  }

  it(`a team is blocked once an upload would exceed 500 MB`, async () => {
    seed(500)
    await expect(assertWithinStorageLimit(WS, 1)).rejects.toThrow(TRPCError)
  })

  // #FEED-279: a session at the wall reports it instead of a failed upload.
  it(`the refusal names the limit, the team's use, the upload and where an owner sees it`, async () => {
    seed(499.5)
    const error = await assertWithinStorageLimit(WS, 2 * 1024 * 1024).catch((caught) => caught)
    expect(error).toBeInstanceOf(TRPCError)
    expect(error.message).toBe(
      `${PLAN_LIMIT_MESSAGE_PREFIX} up to 500 MB of storage (attachments, session results, repositories and CI logs). The team uses 499.5 MB and this upload adds 2 MB. Biggest parts: attachments 499.5 MB. An owner sees the use and deletes files in Settings → Storage.`
    )
    expect(error.message).not.toMatch(/upgrade/i)
  })

  // #EXP-2785: the wall names the biggest parts (a git push's 412 included).
  it(`the refusal names the biggest parts, repos split into bundles and packs`, () => {
    const MB = 1024 * 1024
    const message = storageLimitMessage(500, 500, MB, {
      attachmentsBytes: 100 * MB,
      ciLogsBytes: 50 * MB,
      repos: [{ repositoryId: `r`, fullName: `t/app`, packBytes: 50 * MB, bundleBytes: 300 * MB, bundles: 5 }],
    })
    expect(message).toContain(
      `The team uses 500 MB and this upload adds 1 MB. Biggest parts: repositories 350 MB (backup bundles 300 MB, packs 50 MB; biggest t/app 350 MB), attachments 100 MB, CI logs 50 MB. An owner sees`
    )
  })

  it(`a small upload and a zero-byte probe read honestly`, () => {
    expect(storageLimitMessage(1024, 1024, 1)).toContain(`The team uses 1 GB and this upload adds 0.1 MB.`)
    expect(storageLimitMessage(1024, 1300.3, 0)).toContain(`The team uses 1.3 GB. An owner`)
  })

  it(`an admin's extra GB lift the budget`, async () => {
    seed(2700, null, 10)
    await expect(assertWithinStorageLimit(WS, 1024)).resolves.toBeUndefined()
  })

  it(`the admin override lifts the budget`, async () => {
    seed(5000, `unlimited`)
    await expect(assertWithinStorageLimit(WS, 1024)).resolves.toBeUndefined()
  })

  it(`an upload that fits passes`, async () => {
    seed(10)
    await expect(assertWithinStorageLimit(WS, 1024)).resolves.toBeUndefined()
  })

  it(`self-hosted never blocks`, async () => {
    cloud.value = false
    await expect(assertWithinStorageLimit(WS, 999 * 1024 * 1024)).resolves.toBeUndefined()
  })
})

describe(`PlanTier type export is usable`, () => {
  it(`has the two tiers`, () => {
    const tiers: PlanTier[] = [`free`, `unlimited`]
    expect(tiers).toHaveLength(2)
  })
})
