import { beforeEach, describe, expect, it, vi } from "vitest"
import { TRPCError } from "@trpc/server"
import { is, Param, SQL } from "drizzle-orm"

// Bulk action bar server half: issues.bulkUpdate / issues.bulkDelete. The
// batch must resolve to exactly ONE team (join through boards, trashed
// boards excluded — stale ids silently skipped, empty survivor set is a
// hard BAD_REQUEST), membership + assignee validation run ONCE, and the whole
// batch commits in ONE transaction under ONE txId. Per-issue side effects go
// through the same applyStatusDerivations/finalizeIssueUpdateInTx core as the
// single update (completedAt stamping, duplicate-link clearing), derived from
// an in-transaction FOR UPDATE re-read (REV2-72) rather than the unlocked
// eligibility snapshot, and the post-commit MEMBER fan-out is skipped past 25
// updated issues while the widget reporter's resolution email always fires
// (REV2-25). Fake-db harness: FIFO select queue, recording update/delete
// chains, transaction() handing back the same fake.

const h = vi.hoisted(() => ({
  assertTeamMember: vi.fn(
    async (..._args: unknown[]) => ({ role: `member` }) as unknown
  ),
  assertAssigneeInTeam: vi.fn(async (..._args: unknown[]) => undefined),
  ensureSubscribed: vi.fn(),
  recordIssueEvent: vi.fn(),
  collectIssueAttachmentStorageKeysInTx: vi.fn(
    async (..._args: unknown[]) => [] as string[]
  ),
  deleteStorageObjects: vi.fn(),
  trashIssuesInTx: vi.fn(async (_tx: unknown, ids: string[], _actor: unknown) =>
    ids.map((id) => ({ id }))
  ),
  fireAndForgetAssignmentNotify: vi.fn(),
  fireAndForgetStatusChangeNotify: vi.fn(),
  fireAndForgetReporterResolution: vi.fn(),
}))

// lib/trpc.ts + lib/admin.ts import db/auth at module scope; runtime here only
// needs the exports to exist.
vi.mock(`@/db/connection`, () => ({ db: {} }))
vi.mock(`@/lib/auth`, () => ({ auth: {} }))

vi.mock(`@/lib/team-membership`, () => ({
  resolveTeamAccess: vi.fn(),
  assertAssigneeInTeam: h.assertAssigneeInTeam,
  assertIssueAccess: vi.fn(),
  assertTeamMember: h.assertTeamMember,
  getIssueTeamContext: vi.fn(),
  getBoardTeamId: vi.fn(),
  getSoleHumanMemberId: vi.fn(),
}))

// Side-effect-free stubs for issues.ts's remaining module-scope imports.
vi.mock(`@/lib/integrations/github-pr`, () => ({
  fetchPullFiles: vi.fn(),
  mergePullRequest: vi.fn(),
  resolveRepoToken: vi.fn(),
  GitHubMergeError: class extends Error {},
}))
vi.mock(`@/lib/integrations/github-app`, () => ({
  githubAppConfigured: () => false,
  resolveRepoInstallationToken: vi.fn(),
}))
vi.mock(`@/lib/storage/issue-attachments`, () => ({
  canonicalizeMarkdownImageUrls: vi.fn(),
  extractAttachmentIdsFromDescription: vi.fn(),
  hasMarkdownImages: () => false,
}))
vi.mock(`@/lib/storage/issue-attachment-cleanup`, () => ({
  collectIssueAttachmentStorageKeysInTx: h.collectIssueAttachmentStorageKeysInTx,
  deleteStorageObjects: h.deleteStorageObjects,
}))
// #EXP-1797: bulkDelete is a soft delete into the issue trash.
vi.mock(`@/lib/issue-trash`, () => ({
  trashIssuesInTx: h.trashIssuesInTx,
  listTrashedIssues: vi.fn(),
  purgeIssueInTx: vi.fn(),
  restoreIssueInTx: vi.fn(),
}))
vi.mock(`@/lib/integrations/notifications`, () => ({
  fireAndForgetAssignmentNotify: h.fireAndForgetAssignmentNotify,
  fireAndForgetIssueMentionNotify: vi.fn(),
  fireAndForgetStatusChangeNotify: h.fireAndForgetStatusChangeNotify,
  fireAndForgetReporterResolution: h.fireAndForgetReporterResolution,
}))
vi.mock(`@/lib/integrations/subscriptions`, () => ({
  ensureSubscribed: h.ensureSubscribed,
}))
// EXP-736: relation writes ride the same transaction (the duplicate mirror
// reconciles on every update). Stubbed so the select/delete bookkeeping this
// file asserts stays the BULK path's own.
vi.mock(`@/lib/issue-relations`, () => ({
  syncDuplicateMirror: vi.fn(async () => undefined),
  syncReferenceRelations: vi.fn(async () => undefined),
  loadIssueRelations: vi.fn(async () => []),
}))
// #EXP-2677: the write's issue.updated (events.real-db.test.ts covers emits).
vi.mock(`@/lib/events`, () => ({ emitIssueUpdatedInTx: vi.fn(async () => null) }))
vi.mock(`@/lib/integrations/activity`, () => ({
  recordIssueEvent: h.recordIssueEvent,
}))

import { issuesRouter } from "@/lib/trpc/issues"

const WS = `11111111-1111-4111-8111-111111111111`
const WS_OTHER = `99999999-9999-4999-8999-999999999999`

function uuid(n: number): string {
  return `00000000-0000-4000-8000-${String(n).padStart(12, `0`)}`
}
const ID_A = uuid(1)
const ID_B = uuid(2)

// FIFO select queue: each ctx.db.select() call resolves the next seeded rows.
const selectQueue: unknown[][] = []
// Records whether each select() ended in a `.for('update')` row lock.
const selectLocks: boolean[] = []

function selectChain(): Promise<unknown[]> & Record<string, () => unknown> {
  const index = selectLocks.push(false) - 1
  const p = Promise.resolve(
    selectQueue.shift() ?? []
  ) as Promise<unknown[]> & Record<string, () => unknown>
  for (const m of [`from`, `where`, `innerJoin`, `limit`, `orderBy`]) {
    p[m] = () => p
  }
  p.for = () => {
    selectLocks[index] = true
    return p
  }
  return p
}

// Digs the bound values out of a drizzle where-clause (eq/inArray produce SQL
// nodes whose Params carry the ids; inArray embeds its params as a nested
// array chunk).
function collectParams(node: unknown, out: unknown[] = []): unknown[] {
  if (is(node, Param)) {
    out.push(node.value)
  } else if (is(node, SQL)) {
    for (const chunk of node.queryChunks) collectParams(chunk, out)
  } else if (Array.isArray(node)) {
    for (const item of node) collectParams(item, out)
  }
  return out
}

const updates: { set: Record<string, unknown>; where: unknown }[] = []
const deletes: { where: unknown }[] = []
// Backs the update chain's .returning(): merges set into the seeded row so
// finalizeIssueUpdateInTx compares realistic persisted values.
const rowsById = new Map<string, Record<string, unknown>>()

const select = vi.fn(() => selectChain())

const fakeDb = {
  select,
  update: (_table: unknown) => ({
    set: (values: Record<string, unknown>) => ({
      where: (whereArg: unknown) => ({
        returning: async () => {
          updates.push({ set: values, where: whereArg })
          const id = collectParams(whereArg)[0] as string
          const existing = rowsById.get(id)
          // No stored row = hard-deleted between eligibility select and
          // UPDATE — returning() yields nothing, like real Postgres.
          if (!existing) return []
          const merged = { ...existing, ...values, id }
          rowsById.set(id, merged)
          return [merged]
        },
      }),
    }),
  }),
  delete: (_table: unknown) => ({
    where: (whereArg: unknown) => ({
      returning: async () => {
        deletes.push({ where: whereArg })
        return collectParams(whereArg).map((id) => ({ id }))
      },
    }),
  }),
  // generateTxId's `SELECT pg_current_xact_id()` probe.
  execute: vi.fn(async () => ({ rows: [{ txid: `77` }] })),
  transaction: vi.fn(
    async (fn: (tx: typeof fakeDb) => Promise<unknown>): Promise<unknown> =>
      fn(fakeDb)
  ),
}

const caller = issuesRouter.createCaller({
  session: { user: { id: `actor` } },
  db: fakeDb,
  request: new Request(`http://localhost/`),
} as never)

function issueRow(
  id: string,
  overrides: Record<string, unknown> = {}
): Record<string, unknown> {
  return {
    id,
    status: `backlog`,
    boardId: `proj-1`,
    title: `Issue`,
    priority: `none`,
    assigneeId: null,
    duplicateOfId: null,
    teamId: WS,
    ...overrides,
  }
}

// Seeds the pre-transaction eligibility select, the in-transaction FOR UPDATE
// re-read (`locked`, defaulting to the same rows) AND the update chain's
// persisted-row store. Passing a different `locked` set models the window
// between the two reads: changed values, or a row deleted meanwhile.
function seedEligible(
  rows: Record<string, unknown>[],
  locked: Record<string, unknown>[] = rows
) {
  selectQueue.push(rows)
  selectQueue.push(locked)
  for (const row of locked) rowsById.set(row.id as string, { ...row })
}

async function rejectionOf(promise: Promise<unknown>): Promise<unknown> {
  return promise.then(
    () => undefined,
    (e: unknown) => e
  )
}

beforeEach(() => {
  selectQueue.length = 0
  selectLocks.length = 0
  updates.length = 0
  deletes.length = 0
  rowsById.clear()
  select.mockClear()
  fakeDb.execute.mockClear()
  fakeDb.transaction.mockClear()
  h.assertTeamMember.mockClear()
  h.assertTeamMember.mockResolvedValue({ role: `member` })
  h.assertAssigneeInTeam.mockClear()
  h.assertAssigneeInTeam.mockResolvedValue(undefined)
  h.ensureSubscribed.mockClear()
  h.recordIssueEvent.mockClear()
  h.collectIssueAttachmentStorageKeysInTx.mockClear()
  h.collectIssueAttachmentStorageKeysInTx.mockResolvedValue([])
  h.deleteStorageObjects.mockClear()
  h.fireAndForgetAssignmentNotify.mockClear()
  h.fireAndForgetStatusChangeNotify.mockClear()
  h.fireAndForgetReporterResolution.mockClear()
})

function eventsOfType(type: string) {
  return h.recordIssueEvent.mock.calls
    .map((call) => call[1] as Record<string, unknown>)
    .filter((args) => args.type === type)
}

describe(`issues.bulkUpdate`, () => {
  it(`rejects a batch spanning two teams before any write`, async () => {
    seedEligible([
      issueRow(ID_A),
      issueRow(ID_B, { teamId: WS_OTHER }),
    ])

    const error = await rejectionOf(
      caller.bulkUpdate({ issueIds: [ID_A, ID_B], status: `done` })
    )
    expect(error).toBeInstanceOf(TRPCError)
    expect((error as TRPCError).code).toBe(`BAD_REQUEST`)
    expect((error as TRPCError).message).toBe(
      `Issues must belong to one team`
    )
    expect(h.assertTeamMember).not.toHaveBeenCalled()
    expect(fakeDb.transaction).not.toHaveBeenCalled()
    expect(updates).toHaveLength(0)
  })

  it(`rejects when no id survives the eligibility join`, async () => {
    selectQueue.push([]) // all ids stale or in trashed boards

    const error = await rejectionOf(
      caller.bulkUpdate({ issueIds: [ID_A], status: `done` })
    )
    expect(error).toBeInstanceOf(TRPCError)
    expect((error as TRPCError).code).toBe(`BAD_REQUEST`)
    expect((error as TRPCError).message).toBe(`No updatable issues`)
    expect(fakeDb.transaction).not.toHaveBeenCalled()
  })

  it(`rejects an empty patch via the input refine`, async () => {
    const error = await rejectionOf(caller.bulkUpdate({ issueIds: [ID_A] }))
    expect(error).toBeInstanceOf(TRPCError)
    expect((error as TRPCError).code).toBe(`BAD_REQUEST`)
    expect(select).not.toHaveBeenCalled()
  })

  it(`bulk done stamps completedAt, records per-issue events, and returns ONE txId`, async () => {
    seedEligible([issueRow(ID_A), issueRow(ID_B)])

    const result = await caller.bulkUpdate({ issueIds: [ID_A, ID_B], status: `done` })

    expect(h.assertTeamMember).toHaveBeenCalledTimes(1)
    expect(h.assertTeamMember).toHaveBeenCalledWith(`actor`, WS)
    expect(result).toEqual({ txId: 77, updated: 2 })
    // ONE transaction, ONE generateTxId probe for the whole batch.
    expect(fakeDb.transaction).toHaveBeenCalledTimes(1)
    expect(fakeDb.execute).toHaveBeenCalledTimes(1)
    // Unlocked eligibility select, then ONE in-transaction FOR UPDATE re-read
    // of the whole batch (REV2-72).
    expect(selectLocks).toEqual([false, true])

    expect(updates).toHaveLength(2)
    for (const update of updates) {
      expect(update.set.status).toBe(`done`)
      expect(update.set.completedAt).toBeInstanceOf(Date)
    }
    const statusEvents = eventsOfType(`status_changed`)
    // EXP-314/EXP-544: the payload carries the precise status-row pair +
    // name snapshots (all null here — the fake rows never carried a
    // status_id); the legacy {from,to} anchors are no longer duplicated in.
    const statusIdFields = {
      fromStatusId: null,
      toStatusId: null,
      fromName: null,
      toName: null,
    }
    expect(statusEvents.map((e) => [e.issueId, e.payload])).toEqual([
      [ID_A, statusIdFields],
      [ID_B, statusIdFields],
    ])
    // ≤25 ids → per-issue status notifications fire post-commit.
    expect(h.fireAndForgetStatusChangeNotify).toHaveBeenCalledTimes(2)
    expect(h.fireAndForgetReporterResolution).toHaveBeenCalledTimes(2)
  })

  it(`moving off 'duplicate' via bulk status clears the duplicate link`, async () => {
    seedEligible([
      issueRow(ID_A, { status: `duplicate`, duplicateOfId: uuid(9) }),
    ])

    await caller.bulkUpdate({ issueIds: [ID_A], status: `backlog` })

    expect(updates).toHaveLength(1)
    expect(updates[0]!.set.duplicateOfId).toBeNull()
    expect(updates[0]!.set.completedAt).toBeNull()
  })

  // EXP-685 retired `todo`; since EXP-730 no shipped client sends it, so the
  // input schema rejects it outright instead of normalizing (nothing ever
  // reaches a row).
  it(`rejects the retired 'todo' status token`, async () => {
    seedEligible([issueRow(ID_A, { status: `in_progress` })])

    const error = await rejectionOf(
      caller.bulkUpdate({ issueIds: [ID_A], status: `todo` as never })
    )
    expect(error).toBeInstanceOf(TRPCError)
    expect((error as TRPCError).code).toBe(`BAD_REQUEST`)
    expect(updates).toHaveLength(0)
  })

  // EXP-707's `ids` alias went with the 0.14.24/0.14.31 floors (EXP-730):
  // only `issueIds` is accepted now.
  it(`rejects the retired ids key`, async () => {
    const error = await rejectionOf(
      caller.bulkUpdate({ ids: [ID_A], status: `done` } as never)
    )
    expect(error).toBeInstanceOf(TRPCError)
    expect((error as TRPCError).code).toBe(`BAD_REQUEST`)
    expect(select).not.toHaveBeenCalled()
  })

  it(`bulk assign validates the assignee once and only notifies actual changes`, async () => {
    const ID_C = uuid(3)
    seedEligible([
      issueRow(ID_A), // null → victim: changes
      issueRow(ID_B, { assigneeId: `other` }), // other → victim: changes
      issueRow(ID_C, { assigneeId: `victim` }), // already victim: no-op
    ])

    await caller.bulkUpdate({
      issueIds: [ID_A, ID_B, ID_C],
      assigneeId: `victim`,
    })

    expect(h.assertAssigneeInTeam).toHaveBeenCalledTimes(1)
    expect(h.assertAssigneeInTeam).toHaveBeenCalledWith(`victim`, WS)

    const assigneeEvents = eventsOfType(`assignee_changed`)
    expect(assigneeEvents.map((e) => [e.issueId, e.payload])).toEqual([
      [ID_A, { from: null, to: `victim`, fromAgentId: null, toAgentId: null }],
      [ID_B, { from: `other`, to: `victim`, fromAgentId: null, toAgentId: null }],
    ])
    // The new assignee is auto-subscribed per changed issue.
    expect(
      h.ensureSubscribed.mock.calls.filter(
        (call) =>
          (call[1] as Record<string, unknown>).source === `assignee` &&
          (call[1] as Record<string, unknown>).userId === `victim`
      )
    ).toHaveLength(2)
    expect(h.fireAndForgetAssignmentNotify).toHaveBeenCalledTimes(2)
    expect(h.fireAndForgetStatusChangeNotify).not.toHaveBeenCalled()
  })

  it(`assigneeId null (bulk unassign) skips the assignee guard`, async () => {
    seedEligible([issueRow(ID_A, { assigneeId: `other` })])

    await caller.bulkUpdate({ issueIds: [ID_A], assigneeId: null })

    expect(h.assertAssigneeInTeam).not.toHaveBeenCalled()
    expect(updates[0]!.set.assigneeId).toBeNull()
    // #EXP-1383: an old client's Unassigned (no assigneeAgentId key) clears
    // an agent assignee too.
    expect(updates[0]!.set.assigneeAgentId).toBeNull()
  })

  it(`assigneeAgentId alone leaves the person untouched unless it assigns`, async () => {
    seedEligible([issueRow(ID_A, { assigneeAgentId: `agent-1` })])

    await caller.bulkUpdate({ issueIds: [ID_A], assigneeAgentId: null })

    expect(updates[0]!.set.assigneeAgentId).toBeNull()
    expect(updates[0]!.set).not.toHaveProperty(`assigneeId`)
  })

  it(`caps the member fan-out past 25 updated issues but still resolves every widget reporter`, async () => {
    const ids = Array.from({ length: 26 }, (_, i) => uuid(i + 1))
    seedEligible(ids.map((id) => issueRow(id, { assigneeId: `other` })))

    const result = await caller.bulkUpdate({
      issueIds: ids,
      status: `done`,
      assigneeId: `victim`,
    })

    expect(result.updated).toBe(26)
    // Events still record — only the member push fan-out is capped.
    expect(eventsOfType(`status_changed`)).toHaveLength(26)
    expect(h.fireAndForgetStatusChangeNotify).not.toHaveBeenCalled()
    expect(h.fireAndForgetAssignmentNotify).not.toHaveBeenCalled()
    // REV2-25: the reporter resolution email is the external reporter's only
    // close signal, one send per issue ever, with no retry — never capped.
    expect(h.fireAndForgetReporterResolution).toHaveBeenCalledTimes(26)
  })

  it(`caps on the SURVIVOR count, not the requested id count`, async () => {
    // 26 requested ids, 2 survivors — the member fan-out must still fire.
    const ids = Array.from({ length: 26 }, (_, i) => uuid(i + 1))
    seedEligible([issueRow(ID_A), issueRow(ID_B)])

    const result = await caller.bulkUpdate({ issueIds: ids, status: `done` })

    expect(result.updated).toBe(2)
    expect(h.fireAndForgetStatusChangeNotify).toHaveBeenCalledTimes(2)
    expect(h.fireAndForgetReporterResolution).toHaveBeenCalledTimes(2)
  })

  it(`silently skips stale ids while updating the survivors`, async () => {
    seedEligible([issueRow(ID_A)]) // ID_B fell out of the join

    const result = await caller.bulkUpdate({
      issueIds: [ID_A, ID_B],
      priority: `high`,
    })

    expect(result.updated).toBe(1)
    expect(updates).toHaveLength(1)
    expect(collectParams(updates[0]!.where)).toEqual([ID_A])
    expect(updates[0]!.set).toEqual({ priority: `high` })
  })

  it(`rejects status 'duplicate' — bulk marking has no canonical-issue picker`, async () => {
    const error = await rejectionOf(
      caller.bulkUpdate({ issueIds: [ID_A], status: `duplicate` })
    )
    expect(error).toBeInstanceOf(TRPCError)
    expect((error as TRPCError).code).toBe(`BAD_REQUEST`)
    expect(select).not.toHaveBeenCalled()
  })

  it(`skips a row hard-deleted between the eligibility select and the locked re-read`, async () => {
    // ID_B vanished in the window — it never comes back from FOR UPDATE.
    seedEligible([issueRow(ID_A), issueRow(ID_B)], [issueRow(ID_A)])

    const result = await caller.bulkUpdate({ issueIds: [ID_A, ID_B], status: `done` })

    // The survivor commits, the vanished row is silently skipped — the batch
    // must not roll back with a 500.
    expect(result.updated).toBe(1)
    expect(eventsOfType(`status_changed`).map((e) => e.issueId)).toEqual([
      ID_A,
    ])
    expect(h.fireAndForgetStatusChangeNotify).toHaveBeenCalledTimes(1)
  })

  it(`derives transitions from the locked re-read, not the stale eligibility snapshot`, async () => {
    const completedAt = new Date(`2026-01-01T00:00:00.000Z`)
    seedEligible(
      // Pre-transaction snapshot: still backlog, unassigned.
      [issueRow(ID_A, { status: `backlog`, assigneeId: null })],
      // A concurrent single update already completed + assigned it.
      [issueRow(ID_A, { status: `done`, assigneeId: `other`, completedAt })]
    )

    const result = await caller.bulkUpdate({ issueIds: [ID_A], status: `done` })

    expect(result.updated).toBe(1)
    // Redundant terminal write: completedAt must not be re-stamped over the
    // concurrent completion, and no second status_changed event is recorded.
    expect(updates[0]!.set).toEqual({ status: `done` })
    expect(eventsOfType(`status_changed`)).toHaveLength(0)
    expect(eventsOfType(`assignee_changed`)).toHaveLength(0)
    expect(h.fireAndForgetStatusChangeNotify).not.toHaveBeenCalled()
    expect(h.fireAndForgetReporterResolution).not.toHaveBeenCalled()
  })
})

describe(`issues.bulkDelete`, () => {
  it(`rejects a batch spanning two teams`, async () => {
    selectQueue.push([
      { id: ID_A, teamId: WS },
      { id: ID_B, teamId: WS_OTHER },
    ])

    const error = await rejectionOf(caller.bulkDelete({ issueIds: [ID_A, ID_B] }))
    expect(error).toBeInstanceOf(TRPCError)
    expect((error as TRPCError).code).toBe(`BAD_REQUEST`)
    expect((error as TRPCError).message).toBe(
      `Issues must belong to one team`
    )
    expect(fakeDb.transaction).not.toHaveBeenCalled()
    expect(deletes).toHaveLength(0)
  })

  it(`rejects when nothing is eligible`, async () => {
    selectQueue.push([])

    const error = await rejectionOf(caller.bulkDelete({ issueIds: [ID_A] }))
    expect(error).toBeInstanceOf(TRPCError)
    expect((error as TRPCError).code).toBe(`BAD_REQUEST`)
    expect((error as TRPCError).message).toBe(`No deletable issues`)
  })

  // #EXP-1797: a SOFT delete: one trash write for the whole batch, nothing
  // hard-deleted, no blobs reclaimed (the purge does that later).
  it(`moves the batch to the trash in one transaction`, async () => {
    selectQueue.push([
      { id: ID_A, teamId: WS },
      { id: ID_B, teamId: WS },
    ])

    const result = await caller.bulkDelete({ issueIds: [ID_A, ID_B] })

    expect(h.assertTeamMember).toHaveBeenCalledWith(`actor`, WS)
    expect(result).toEqual({ txId: 77, deleted: 2 })
    expect(fakeDb.transaction).toHaveBeenCalledTimes(1)
    expect(h.trashIssuesInTx).toHaveBeenCalledTimes(1)
    expect(h.trashIssuesInTx.mock.calls[0]![1]).toEqual([ID_A, ID_B])
    expect(h.trashIssuesInTx.mock.calls[0]![2]).toMatchObject({
      userId: `actor`,
      origin: { viaMcp: false },
    })
    expect(deletes).toHaveLength(0)
    expect(h.deleteStorageObjects).not.toHaveBeenCalled()
  })

  // EXP-707's `ids` alias went with the desktop 0.14.31 floor (EXP-730):
  // only `issueIds` is accepted now.
  it(`rejects the retired ids key`, async () => {
    const legacy = await rejectionOf(
      caller.bulkDelete({ ids: [ID_A] } as never)
    )
    expect(legacy).toBeInstanceOf(TRPCError)
    expect((legacy as TRPCError).code).toBe(`BAD_REQUEST`)

    const neither = await rejectionOf(caller.bulkDelete({} as never))
    expect(neither).toBeInstanceOf(TRPCError)
    expect((neither as TRPCError).code).toBe(`BAD_REQUEST`)

    // Neither shape ever reached the eligibility select.
    expect(select).not.toHaveBeenCalled()
  })
})
