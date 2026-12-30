import { beforeEach, describe, expect, it, vi } from "vitest"
import { TRPCError } from "@trpc/server"

// teamMembers.remove is the single membership-end path (kick AND
// self-leave). REV-8: removal must also delete the ex-member's
// issue_subscribers rows in that team inside the same transaction, so
// notification fan-out and the team-scoped issue-subscribers shape stop
// referencing them. REV2-28: it must clear their assignments in the same
// transaction too. REV-23: the last-owner guard must run INSIDE the write
// transaction, after the per-team advisory lock — outside it, two
// concurrent removes/demotes of the last two owners both passed the count
// and left the team ownerless. The router runs against ctx.db, so a fake
// db object is enough — `select()` shifts pre-seeded rows off a FIFO
// queue, `delete()` / `update()` record the drizzle table object they were
// called with, `execute()` records raw SQL (the advisory lock), and
// `transaction()` hands the callback the same fake db while flagging
// `inTx` so ops can assert where they ran.
const selectQueue: unknown[][] = []
// Whether each select() (in call order) ran inside the transaction.
const selectInTx: boolean[] = []

let inTx = false

function selectChain(): Promise<unknown[]> & Record<string, () => unknown> {
  selectInTx.push(inTx)
  const p = Promise.resolve(
    selectQueue.shift() ?? []
  ) as Promise<unknown[]> & Record<string, () => unknown>
  for (const m of [`from`, `where`, `innerJoin`, `limit`]) {
    p[m] = () => p
  }
  return p
}

// Deletes record the drizzle table object plus tx placement.
const deletes: { table: unknown; inTx: boolean }[] = []
const updates: { table: unknown; values: Record<string, unknown> }[] = []
// Raw-SQL calls (the REV-23 advisory lock), with tx placement.
const executes: { query: unknown; inTx: boolean }[] = []
// EXP-481: rows handed back by update(...).returning() — FIFO like
// selectQueue (empty = no rows, the common case).
const updateReturningQueue: unknown[][] = []

type ThenableChain = Promise<unknown[]> & Record<string, () => unknown>

type UpdateChain = {
  set: (values: Record<string, unknown>) => { where: () => ThenableChain }
}

type FakeDb = {
  select: () => ReturnType<typeof selectChain>
  selectDistinct: () => ReturnType<typeof selectChain>
  delete: (table: unknown) => { where: () => Promise<void> }
  update: (table: unknown) => UpdateChain
  execute: (query: unknown) => Promise<{ rows: { txid: string }[] }>
  transaction: (fn: (tx: FakeDb) => Promise<unknown>) => Promise<unknown>
}

const fakeDb: FakeDb = {
  select: () => selectChain(),
  selectDistinct: () => selectChain(),
  delete: (table: unknown) => ({
    where: () => {
      deletes.push({ table, inTx })
      return Promise.resolve()
    },
  }),
  update: (table: unknown) => ({
    set: (values: Record<string, unknown>) => ({
      where: () => {
        updates.push({ table, values })
        const p = Promise.resolve([] as unknown[]) as ThenableChain
        p.returning = () => Promise.resolve(updateReturningQueue.shift() ?? [])
        return p
      },
    }),
  }),
  execute: (query: unknown) => {
    executes.push({ query, inTx })
    // FEED-108: generateTxId reads rows[0].txid off the same handle.
    return Promise.resolve({ rows: [{ txid: `42` }] })
  },
  transaction: async (fn) => {
    inTx = true
    try {
      return await fn(fakeDb)
    } finally {
      inTx = false
    }
  },
}

// `@/lib/trpc` (imported by the router) pulls in the real connection module;
// keep Postgres out of the test.
// Where a protecting team changes: protected-branch.real-db.test.ts.
vi.mock(`@/lib/ecode/protected-branch`, () => ({ assertWebForProtectingTeam: async () => {} }))
vi.mock(`@/db/connection`, () => ({ db: {} }))

// #VAPP-184: the MCP grant/policy cascade (its SQL is real-DB tested in
// lib/emcp/revoke.real-db.test.ts); here only that it runs, in the removal tx.
vi.mock(`@/lib/emcp/revoke`, () => ({ revokeMemberMcpInTx: vi.fn(async () => {}) }))

vi.mock(`@/lib/admin`, () => ({
  isUserAdmin: vi.fn(async () => false),
  assertAdmin: vi.fn(async () => {}),
}))

const assertTeamMember = vi.fn(
  async (..._args: unknown[]) => ({ role: `owner` })
)
vi.mock(`@/lib/team-membership`, () => ({
  assertTeamMember: (...args: unknown[]) => assertTeamMember(...args),
}))

// REV2-7: remove must clear the shape-scope membership caches post-commit.
vi.mock(`@/lib/auth/membership-cache`, () => ({
  invalidateMembershipCaches: vi.fn(),
}))

// EXP-481: membership end clears device shares; a cleared share ends the
// foreign-hosted sessions it was the consent for. FEED-149: read in the
// transaction under each machine's share lock, ended after commit.
vi.mock(`@/lib/sessions/lifecycle`, () => ({
  foreignHostedSessionIds: vi.fn(async (..._args: unknown[]) => [] as string[]),
  endHostedSessions: vi.fn(async (..._args: unknown[]) => [] as string[]),
}))
// #EXP-1935: the removed member's voice mirror is re-derived after commit.
// #EXP-2161: its own real-DB suite (lib/spaces).
vi.mock(`@/lib/spaces/end`, () => ({ endLeaverSpacesInTx: vi.fn(async () => []), finishEndedSpaces: vi.fn(async () => {}) }))
// Its own real-DB suite (lib/agents/leaver.real-db.test.ts).
vi.mock(`@/lib/agents/leaver`, () => ({
  lockTeamAgentsInTx: vi.fn(async () => {}),
  endLeaverSessionsInTx: vi.fn(async () => ({ ids: [], rootIds: [] })),
  finishLeaverSessions: vi.fn(async () => {}),
  pauseOwnerlessAgentsInTx: vi.fn(async () => []),
  tellOwnersOfPaused: vi.fn(async () => {}),
}))
vi.mock(`@/lib/agents/assistant`, () => ({ syncVoiceMirror: vi.fn(async () => {}) }))
vi.mock(`@/lib/sessions/host`, () => ({
  lockDeviceShares: vi.fn(async () => {}),
}))

// FEED-108: the roster resolver is a unit of its own (placeholder-members.test.ts);
// here it is driven by outcome so the router mapping is what is under test.
vi.mock(`@/lib/placeholder-members`, async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/placeholder-members")>()),
  addPlaceholderToRoster: vi.fn(),
}))

import {
  ADD_PLACEHOLDER_COPY,
  teamMembersRouter,
} from "@/lib/trpc/team-members"
import { addPlaceholderToRoster } from "@/lib/placeholder-members"
import { invalidateMembershipCaches } from "@/lib/auth/membership-cache"
import { endHostedSessions, foreignHostedSessionIds } from "@/lib/sessions/lifecycle"
import { syncVoiceMirror } from "@/lib/agents/assistant"
import { lockDeviceShares } from "@/lib/sessions/host"
import {
  devices,
  issues,
  issueSubscribers,
  mcpCredentials,
  mcpOauthFlows,
  teamInvites,
  teamMembers,
} from "@/db/schema"

// The callers here have no sign-in row.
vi.mock(`@/lib/auth/sign-in-row`, async (original) => ({ ...(await original<object>()), assertCredentialStands: async () => {} }))

const MEMBER_ID = `22222222-2222-4222-8222-222222222222`
const WS = `11111111-1111-4111-8111-111111111111`

function callerFor(userId: string) {
  return teamMembersRouter.createCaller({
    session: { user: { id: userId } },
    db: fakeDb,
  } as never)
}

// The advisory lock rides sql`` — its key string sits in the query chunks.
function lockKeyOf(query: unknown): string {
  return JSON.stringify(query)
}

beforeEach(() => {
  selectQueue.length = 0
  selectInTx.length = 0
  deletes.length = 0
  updates.length = 0
  executes.length = 0
  updateReturningQueue.length = 0
  inTx = false
  assertTeamMember.mockClear()
  vi.mocked(invalidateMembershipCaches).mockClear()
  vi.mocked(endHostedSessions).mockClear()
  vi.mocked(syncVoiceMirror).mockClear()
  vi.mocked(foreignHostedSessionIds).mockClear()
  vi.mocked(lockDeviceShares).mockClear()
})

const targetRow = (role: `owner` | `member`) => ({
  id: MEMBER_ID,
  userId: `user-b`,
  teamId: WS,
  role,
})

describe(`teamMembers.remove — offboarding cleanup (REV-8)`, () => {
  it(`kick: deletes the membership row AND the ex-member's issue_subscribers rows`, async () => {
    // Pre-lock target read, then the in-tx re-read under the lock.
    selectQueue.push([targetRow(`member`)], [targetRow(`member`)])

    const result = await callerFor(`user-a`).remove({ memberId: MEMBER_ID })

    expect(result).toEqual({ ok: true })
    expect(deletes).toHaveLength(4)
    expect(deletes[0]!.table).toBe(teamMembers)
    expect(deletes[1]!.table).toBe(issueSubscribers)
    // EXP-792 retention: and their server-held MCP credentials + pending
    // sign-ins for this team.
    expect(deletes[2]!.table).toBe(mcpCredentials)
    expect(deletes[3]!.table).toBe(mcpOauthFlows)
    // REV2-28: their assignments in that team are cleared too.
    // EXP-481: and their device shares with this team — the synced devices
    // shape scopes on shared_team_ids single-table and cannot re-check
    // membership the way a server-side team_members join does.
    expect(updates).toEqual([
      // Their open invite links end with them.
      { table: teamMembers, values: { role: `member` } },
      { table: teamInvites, values: { expiresAt: expect.any(Date) } },
      { table: issues, values: { assigneeId: null } },
      {
        table: devices,
        // FEED-33: `array_remove(shared_team_ids, team)` — an SQL chunk.
        values: { sharedTeamIds: expect.anything(), updatedAt: expect.any(Date) },
      },
      // #EXP-2305: and off their runners' CI teams.
      {
        table: devices,
        values: { runnerTeamIds: expect.anything(), runner: expect.anything(), updatedAt: expect.any(Date) },
      },
      // #EXP-2942: nor does a switched-off runner of theirs keep its runs waiting.
      { table: devices, values: { runnerPausedTeamIds: expect.anything() } },
    ])
    // No machine shared into the team: nothing locked, nothing to end.
    expect(lockDeviceShares).not.toHaveBeenCalled()
    expect(endHostedSessions).toHaveBeenCalledWith([], expect.objectContaining({ cause: `left` }))
    expect(syncVoiceMirror).toHaveBeenCalledWith(expect.anything(), `user-b`)
    // REV2-7: membership caches cleared post-commit.
    expect(invalidateMembershipCaches).toHaveBeenCalledTimes(1)
  })

  it(`ends the ex-member's foreign-hosted sessions when a share was cleared (EXP-481)`, async () => {
    // Pre-lock target read, the in-tx re-read, then the machines the
    // ex-member shares into the team.
    selectQueue.push([targetRow(`member`)], [targetRow(`member`)], [{ deviceId: `box-2` }, { deviceId: `box-1` }])
    vi.mocked(foreignHostedSessionIds).mockImplementationOnce(async () => {
      // FEED-149: read before the share write, under every machine's lock.
      expect(updates.some((u) => u.table === devices)).toBe(false)
      expect(inTx).toBe(true)
      return [`s-1`]
    })

    await callerFor(`user-a`).remove({ memberId: MEMBER_ID })

    // FEED-149: each machine locked, in sorted order (no deadlock between
    // two leaves); FEED-148: scoped to the machines shared into the team.
    expect(vi.mocked(lockDeviceShares).mock.calls.map((call) => call[1])).toEqual([`box-1`, `box-2`])
    expect(foreignHostedSessionIds).toHaveBeenCalledWith(expect.anything(), `user-b`, WS, [`box-1`, `box-2`])
    expect(endHostedSessions).toHaveBeenCalledWith([`s-1`], expect.objectContaining({ cause: `left` }))
  })

  it(`self-leave: same cleanup, without requiring owner rights`, async () => {
    selectQueue.push([targetRow(`member`)], [targetRow(`member`)])

    await callerFor(`user-b`).remove({ memberId: MEMBER_ID })

    expect(assertTeamMember).not.toHaveBeenCalled()
    expect(deletes).toHaveLength(4)
    expect(deletes[0]!.table).toBe(teamMembers)
    expect(deletes[1]!.table).toBe(issueSubscribers)
    expect(deletes[2]!.table).toBe(mcpCredentials)
    expect(deletes[3]!.table).toBe(mcpOauthFlows)
    expect(updates).toEqual([
      // Their open invite links end with them.
      { table: teamMembers, values: { role: `member` } },
      { table: teamInvites, values: { expiresAt: expect.any(Date) } },
      { table: issues, values: { assigneeId: null } },
      {
        table: devices,
        values: { sharedTeamIds: expect.anything(), updatedAt: expect.any(Date) },
      },
      // #EXP-2305: and off their runners' CI teams.
      {
        table: devices,
        values: { runnerTeamIds: expect.anything(), runner: expect.anything(), updatedAt: expect.any(Date) },
      },
      // #EXP-2942: nor does a switched-off runner of theirs keep its runs waiting.
      { table: devices, values: { runnerPausedTeamIds: expect.anything() } },
    ])
  })

  // EXP-792 retention: the server holds each member's MCP tokens/secrets per
  // team; a membership end must not leave them (or a pending sign-in that
  // would still land one) behind. Same transaction as the membership delete.
  it(`leaving the team forgets the member's MCP credentials`, async () => {
    selectQueue.push([targetRow(`member`)], [targetRow(`member`)])

    await callerFor(`user-b`).remove({ memberId: MEMBER_ID })

    const credentialDeletes = deletes.filter(
      (d) => d.table === mcpCredentials || d.table === mcpOauthFlows
    )
    expect(credentialDeletes.map((d) => d.table)).toEqual([
      mcpCredentials,
      mcpOauthFlows,
    ])
    // Inside the write transaction, after the membership row went.
    expect(credentialDeletes.every((d) => d.inTx)).toBe(true)
    expect(deletes.findIndex((d) => d.table === mcpCredentials)).toBeGreaterThan(
      deletes.findIndex((d) => d.table === teamMembers)
    )
    const { revokeMemberMcpInTx } = await import(`@/lib/emcp/revoke`)
    expect(vi.mocked(revokeMemberMcpInTx)).toHaveBeenCalledWith(expect.anything(), WS, `user-b`)
  })

  it(`still refuses to remove the last owner (guard survives the transaction refactor)`, async () => {
    // Pre-lock target read, in-tx re-read, then the team's other owners: none.
    selectQueue.push(
      [targetRow(`owner`)],
      [targetRow(`owner`)],
      []
    )

    await expect(
      callerFor(`user-a`).remove({ memberId: MEMBER_ID })
    ).rejects.toThrow(TRPCError)
    expect(deletes).toHaveLength(0)
    // REV2-28: the rejected removal leaves their assignments alone.
    expect(updates).toHaveLength(0)
    // REV2-7: no membership change → no cache invalidation.
    expect(invalidateMembershipCaches).not.toHaveBeenCalled()
  })

  it(`REV-23: takes the per-team advisory lock and runs the guard inside the transaction`, async () => {
    selectQueue.push(
      [targetRow(`owner`)],
      [targetRow(`owner`)],
      [{ id: `other` }]
    )

    await callerFor(`user-a`).remove({ memberId: MEMBER_ID })

    // The advisory lock is the first statement of the write transaction; the
    // second raw statement is the EXP-630 orphaned-placeholder check.
    expect(executes).toHaveLength(2)
    expect(executes[0]!.inTx).toBe(true)
    expect(lockKeyOf(executes[0]!.query)).toContain(`pg_advisory_xact_lock`)
    expect(lockKeyOf(executes[0]!.query)).toContain(`team_members:${WS}`)
    // Target re-read + owner count both ran under the lock (in-tx), not on
    // the pre-lock snapshot; only the initial target fetch runs outside.
    // The fourth is the FEED-149 read of the machines shared into the team.
    // The fifth is #EXP-1951's read of the ex-member's installs (their tree keys).
    expect(selectInTx).toEqual([false, true, true, true, true])
    expect(deletes[0]!.table).toBe(teamMembers)
  })

  it(`REV-23: a concurrent removal observed under the lock fails the guard, not the count`, async () => {
    // Outer read still saw the row; under the lock it is gone (the racing
    // remove committed first) — abort instead of deleting blind.
    selectQueue.push([targetRow(`member`)], [])

    await expect(
      callerFor(`user-a`).remove({ memberId: MEMBER_ID })
    ).rejects.toMatchObject({ code: `NOT_FOUND` })
    expect(deletes).toHaveLength(0)
  })
})

describe(`teamMembers.updateRole — last-owner demote guard (REV-23)`, () => {
  it(`refuses to demote the last owner, counting inside the locked transaction`, async () => {
    selectQueue.push(
      [targetRow(`owner`)],
      [targetRow(`owner`)],
      []
    )

    await expect(
      callerFor(`user-a`).updateRole({ memberId: MEMBER_ID, role: `member` })
    ).rejects.toMatchObject({ code: `BAD_REQUEST` })
    expect(updates).toHaveLength(0)
    expect(executes).toHaveLength(1)
    expect(executes[0]!.inTx).toBe(true)
    expect(lockKeyOf(executes[0]!.query)).toContain(`team_members:${WS}`)
    expect(selectInTx).toEqual([false, true, true])
  })

  it(`demotes when another owner remains — and trusts the in-tx role, not the stale snapshot`, async () => {
    // Outer read raced a promotion and still says member; the in-tx re-read
    // sees the real owner role, so the guard DOES count owners.
    selectQueue.push(
      [targetRow(`member`)],
      [targetRow(`owner`)],
      [{ id: `other` }]
    )
    updateReturningQueue.push([{ ...targetRow(`member`) }])

    const result = await callerFor(`user-a`).updateRole({
      memberId: MEMBER_ID,
      role: `member`,
    })

    expect(result.member).toMatchObject({ id: MEMBER_ID, role: `member` })
    expect(updates).toEqual([
      { table: teamMembers, values: { role: `member` } },
      { table: teamMembers, values: { role: `member` } },
      { table: teamInvites, values: { expiresAt: expect.any(Date) } },
    ])
  })

  it(`promotions skip the owner count but still serialize on the team lock`, async () => {
    selectQueue.push([targetRow(`member`)], [targetRow(`member`)])
    updateReturningQueue.push([{ ...targetRow(`owner`) }])

    await callerFor(`user-a`).updateRole({ memberId: MEMBER_ID, role: `owner` })

    expect(executes).toHaveLength(1)
    expect(executes[0]!.inTx).toBe(true)
    // Two selects only: no owner count on a promotion.
    expect(selectInTx).toEqual([false, true])
  })
})

// EXP-557: instance admins get NO bypass — member management is owner-only
// and the router no longer consults users.is_admin at all.
describe(`instance-admin bypass removal (EXP-557)`, () => {
  it(`updateRole refuses a non-owner even when the caller is an instance admin`, async () => {
    const { isUserAdmin } = await import(`@/lib/admin`)
    vi.mocked(isUserAdmin).mockResolvedValue(true)
    selectQueue.push([
      { id: MEMBER_ID, teamId: WS, userId: `user-x`, role: `member` },
    ])
    assertTeamMember.mockImplementationOnce(async () => {
      throw new TRPCError({
        code: `FORBIDDEN`,
        message: `You do not have permission to perform this action`,
      })
    })
    await expect(
      callerFor(`instance-admin`).updateRole({
        memberId: MEMBER_ID,
        role: `owner`,
      })
    ).rejects.toMatchObject({ code: `FORBIDDEN` })
    // The old owner-OR-admin helper consulted this first; nothing does now.
    expect(isUserAdmin).not.toHaveBeenCalled()
    vi.mocked(isUserAdmin).mockResolvedValue(false)
  })
})

// FEED-108: "Add without inviting" — the by-hand placeholder member. The
// resolver's outcome maps to ONE of two refusals or the seated row + txId;
// the membership caches clear post-commit; nothing is seat-gated.
describe(`teamMembers.addPlaceholder (FEED-108)`, () => {
  const resolver = vi.mocked(addPlaceholderToRoster)
  const input = { teamId: WS, email: ` Hannes@Example.com `, name: `Hannes` }
  const seatedRow = {
    memberId: MEMBER_ID,
    name: `Hannes`,
    email: `hannes@example.com`,
    role: `member` as const,
  }

  beforeEach(() => {
    resolver.mockReset()
  })

  it(`seats the address and returns the member row with the sync barrier`, async () => {
    resolver.mockResolvedValueOnce({ kind: `created`, userId: `u-ph` })
    selectQueue.push([seatedRow])

    const result = await callerFor(`owner-a`).addPlaceholder(input)

    expect(result).toEqual({
      member: {
        id: `u-ph`,
        memberId: MEMBER_ID,
        name: `Hannes`,
        email: `hannes@example.com`,
        role: `member`,
        placeholder: true,
      },
      txId: 42,
    })
    // Owner-only, like every member write.
    expect(assertTeamMember).toHaveBeenCalledWith(`owner-a`, WS, [`owner`])
    // The address reaches the resolver normalized; the caller is the inviter
    // of record on the unsent invite row.
    expect(resolver).toHaveBeenCalledWith(
      fakeDb,
      expect.objectContaining({
        teamId: WS,
        email: `hannes@example.com`,
        name: `Hannes`,
        invitedById: `owner-a`,
      })
    )
    // The resolver and the row re-read ran inside the transaction.
    expect(selectInTx).toEqual([true])
    expect(invalidateMembershipCaches).toHaveBeenCalledTimes(1)
  })

  it(`a re-seated placeholder (EXP-1141) is a success too`, async () => {
    resolver.mockResolvedValueOnce({ kind: `rebound`, userId: `u-removed` })
    selectQueue.push([{ ...seatedRow, name: `Removed Earlier` }])

    const result = await callerFor(`owner-a`).addPlaceholder(input)

    expect(result.member).toMatchObject({ id: `u-removed`, name: `Removed Earlier` })
    expect(invalidateMembershipCaches).toHaveBeenCalledTimes(1)
  })

  it(`an address already on the roster is refused as a member, caches untouched`, async () => {
    resolver.mockResolvedValueOnce({ kind: `member`, userId: `u-1` })

    await expect(callerFor(`owner-a`).addPlaceholder(input)).rejects.toMatchObject({
      code: `BAD_REQUEST`,
      message: ADD_PLACEHOLDER_COPY.alreadyMember(`hannes@example.com`),
    })
    expect(invalidateMembershipCaches).not.toHaveBeenCalled()
  })

  it(`an account elsewhere gets the ONE neutral refusal (never which addresses have accounts)`, async () => {
    resolver.mockResolvedValueOnce({ kind: `outside` })

    await expect(callerFor(`owner-a`).addPlaceholder(input)).rejects.toMatchObject({
      code: `BAD_REQUEST`,
      message: ADD_PLACEHOLDER_COPY.needsInvite(`hannes@example.com`),
    })
    expect(ADD_PLACEHOLDER_COPY.needsInvite(`x@example.com`)).toBe(
      `x@example.com can't be added without an invite. Use Send invite instead.`
    )
  })

  it(`a concurrent duplicate (unique violation) reads as already a member`, async () => {
    resolver.mockRejectedValueOnce(
      Object.assign(new Error(`duplicate key`), { code: `23505` })
    )

    await expect(callerFor(`owner-a`).addPlaceholder(input)).rejects.toMatchObject({
      code: `BAD_REQUEST`,
      message: ADD_PLACEHOLDER_COPY.alreadyMember(`hannes@example.com`),
    })
  })

  it(`refuses a non-owner before touching the roster`, async () => {
    assertTeamMember.mockRejectedValueOnce(
      new TRPCError({ code: `FORBIDDEN`, message: `Owner only` })
    )

    await expect(callerFor(`member-b`).addPlaceholder(input)).rejects.toMatchObject({
      code: `FORBIDDEN`,
    })
    expect(resolver).not.toHaveBeenCalled()
  })
})
