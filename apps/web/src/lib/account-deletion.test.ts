import { beforeAll, beforeEach, describe, expect, it, vi } from "vitest"

// guardAndCleanupTeamsForUserDeletion runs inside the caller's transaction, so
// a structural fake `tx` is enough: `select()` shifts pre-seeded row batches
// off a FIFO queue, `delete()`/`update()` record what they were handed.
const mocks = vi.hoisted(() => ({
  teamSubscriptions: [] as Array<{
    id: string
    creemSubscriptionId: string | null
  }>,
}))

vi.mock(`@/lib/billing/creem-subscriptions`, () => ({
  findActiveSubscriptionsForTeams: async () => mocks.teamSubscriptions,
}))

// #EXP-2335: the end lines (an insert the fake tx has no part in), recorded.
const endLines = vi.hoisted(() => [] as Array<{ ids: readonly string[]; line: string }>)
vi.mock(`@/lib/sessions/end-reasons`, async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/sessions/end-reasons")>()),
  postEndLinesInTx: async (_tx: unknown, ids: readonly string[], line: string) => {
    if (ids.length) endLines.push({ ids, line })
  },
}))

import {
  attachments,
  comments,
  conversations,
  messages,
  sessionIssues,
  sessions,
  emailBounces,
  emailDeliveries,
  issues,
  teams,
  teamInvites,
  verifications,
} from "@/db/schema"
import {
  classifyTeamsForUserDeletion,
  guardAndCleanupTeamsForUserDeletion as guardAndCleanupImpl,
  type MembershipRow,
} from "./account-deletion"

// #EXP-2887: a dying team's storage keys come through a dynamic import of
// `@/lib/ecode/git-store` (collectTeamStorageKeys), whose graph
// (protected-branch → auth/access, events, …) takes seconds to transform
// cold: on a loaded GitHub runner the first test that deletes a team ran past
// vitest's 5 s default. Load it once here, with its own budget.
beforeAll(async () => {
  await import(`@/lib/ecode/git-store`)
}, 60_000)

// A test that times out does not stop its call: it keeps shifting the shared
// queues after the next test seeded them (`expected [] to deeply equal
// ['ws-personal']`). Every call is tracked, and beforeEach waits for the last
// test's calls to settle before it resets, so each test starts from its own
// seed whatever its predecessor did.
const inFlight: Promise<unknown>[] = []
const guardAndCleanupTeamsForUserDeletion: typeof guardAndCleanupImpl = (...args) => {
  const call = guardAndCleanupImpl(...args)
  inFlight.push(call)
  return call
}

const selectQueue: unknown[][] = []
const deletes: unknown[] = []
const updates: {
  table: unknown
  values: Record<string, unknown>
  where: unknown
}[] = []

// LAZY on purpose: the helper builds a `myTeamIds` sub-select it never
// awaits, so a chain that shifted its rows at call time would eat a batch.
function selectChain(): Record<string, unknown> {
  const chain: Record<string, unknown> = {}
  for (const m of [`from`, `innerJoin`, `where`, `limit`, `orderBy`]) {
    chain[m] = () => chain
  }
  chain.then = (
    resolve: (rows: unknown[]) => unknown,
    reject: (err: unknown) => unknown
  ) => Promise.resolve(selectQueue.shift() ?? []).then(resolve, reject)
  return chain
}

const returningQueue: unknown[][] = []
// Rows the successive UPDATE ... RETURNING calls hand back (EXP-445 ends
// cross-account coding sessions in two updates before anything else writes).
const updateReturningQueue: unknown[][] = []

const fakeTx = {
  select: () => selectChain(),
  // The locks, and "is this placeholder still named anywhere".
  execute: async () => ({ rows: [] }),
  delete: (table: unknown) => ({
    where: () => {
      deletes.push(table)
      const p = Promise.resolve() as Promise<void> & {
        returning: () => Promise<unknown[]>
      }
      p.returning = () => Promise.resolve(returningQueue.shift() ?? [])
      return p
    },
  }),
  update: (table: unknown) => ({
    set: (values: Record<string, unknown>) => ({
      where: (where: unknown) => {
        updates.push({ table, values, where })
        const p = Promise.resolve() as Promise<void> & {
          returning: () => Promise<unknown[]>
        }
        p.returning = () => Promise.resolve(updateReturningQueue.shift() ?? [])
        return p
      },
    }),
  }),
} as never

/** The updates a given table received — the coding-session flips (EXP-445)
 * run before the mention scrub, so index-based assertions would be brittle. */
function updatesTo(table: unknown) {
  return updates.filter((u) => u.table === table)
}

// The orphan guard behind users.deleteAccount AND admin.deleteUser: deleting
// a user must never silently strand a multi-member team without an
// owner, and solo teams are deleted along with the account.

const USER = `user-1`

function m(
  teamId: string,
  userId: string,
  role: `owner` | `member`,
  placeholder = false
): MembershipRow {
  return { teamId, userId, role, placeholder }
}

describe(`classifyTeamsForUserDeletion`, () => {
  it(`flags a team as stranded when the user is the sole owner with other members`, () => {
    const rows = [m(`ws-a`, USER, `owner`), m(`ws-a`, `user-2`, `member`)]
    expect(classifyTeamsForUserDeletion(rows, USER)).toEqual({
      stranded: [`ws-a`],
      solo: [],
    })
  })

  it(`flags a team as solo when the user is the entire membership`, () => {
    const rows = [m(`ws-personal`, USER, `owner`)]
    expect(classifyTeamsForUserDeletion(rows, USER)).toEqual({
      stranded: [],
      solo: [`ws-personal`],
    })
  })

  it(`treats a solo membership as solo even when the role is member (defensive)`, () => {
    const rows = [m(`ws-x`, USER, `member`)]
    expect(classifyTeamsForUserDeletion(rows, USER)).toEqual({
      stranded: [],
      solo: [`ws-x`],
    })
  })

  it(`allows deletion when another owner exists`, () => {
    const rows = [
      m(`ws-a`, USER, `owner`),
      m(`ws-a`, `user-2`, `owner`),
      m(`ws-a`, `user-3`, `member`),
    ]
    expect(classifyTeamsForUserDeletion(rows, USER)).toEqual({
      stranded: [],
      solo: [],
    })
  })

  it(`allows deletion when the user is a plain member of someone else's team`, () => {
    // Even when that team has a sole owner — the OWNER is not the one
    // being deleted, so nothing is stranded.
    const rows = [m(`ws-a`, `user-2`, `owner`), m(`ws-a`, USER, `member`)]
    expect(classifyTeamsForUserDeletion(rows, USER)).toEqual({
      stranded: [],
      solo: [],
    })
  })

  it(`ignores teams the user is not a member of`, () => {
    const rows = [m(`ws-other`, `user-2`, `owner`)]
    expect(classifyTeamsForUserDeletion(rows, USER)).toEqual({
      stranded: [],
      solo: [],
    })
  })

  it(`classifies a mixed multi-team membership correctly`, () => {
    const rows = [
      // Personal team → solo.
      m(`ws-personal`, USER, `owner`),
      // Sole owner of a team with members → stranded.
      m(`ws-team`, USER, `owner`),
      m(`ws-team`, `user-2`, `member`),
      // Co-owned team → fine.
      m(`ws-coowned`, USER, `owner`),
      m(`ws-coowned`, `user-3`, `owner`),
      // Plain membership elsewhere → fine.
      m(`ws-guest`, `user-4`, `owner`),
      m(`ws-guest`, USER, `member`),
    ]
    expect(classifyTeamsForUserDeletion(rows, USER)).toEqual({
      stranded: [`ws-team`],
      solo: [`ws-personal`],
    })
  })

  it(`placeholders alone don't make a team shared, one real member does`, () => {
    const mine = [m(`ws-a`, USER, `owner`), m(`ws-a`, `ph-1`, `member`, true), m(`ws-a`, `ph-2`, `member`, true)]
    expect(classifyTeamsForUserDeletion(mine, USER)).toEqual({ stranded: [], solo: [`ws-a`] })
    expect(classifyTeamsForUserDeletion([...mine, m(`ws-a`, `user-2`, `member`)], USER)).toEqual({ stranded: [`ws-a`], solo: [] })
  })

  it(`leaves a team to the placeholder invited as its owner`, () => {
    const rows = [m(`ws-a`, USER, `owner`), m(`ws-a`, `ph-1`, `owner`, true)]
    expect(classifyTeamsForUserDeletion(rows, USER)).toEqual({ stranded: [], solo: [] })
  })

  it(`a placeholder being deleted takes no team with it`, () => {
    const rows = [m(`ws-a`, USER, `owner`, true), m(`ws-a`, `ph-1`, `member`, true)]
    expect(classifyTeamsForUserDeletion(rows, USER)).toEqual({ stranded: [`ws-a`], solo: [] })
  })

  it(`returns nothing for an empty membership list`, () => {
    expect(classifyTeamsForUserDeletion([], USER)).toEqual({
      stranded: [],
      solo: [],
    })
  })

})

// ── guardAndCleanupTeamsForUserDeletion ─────────────────────────────────────
// The select queue must be seeded in the order the helper queries:
//   1. memberships (AGAIN behind the locks when a team of theirs goes)
//   2. team names (ONLY when stranded)
//   2a. their root sessions on somebody else's machine
//   2b. the user's personal team (#EXP-1984)
//   3. the user's email     4. attachment keys (ONLY when a solo team dies)
//   5. the user's draft attachment keys (EXP-878, always)
//   6. issues with the address   7. comments with the address
const SOLO = `ws-solo`
const SHARED = `ws-shared`
const EMAIL = `ada@example.com`

function seedBaseline({
  memberships,
  email = EMAIL,
  personal = [],
}: {
  memberships: MembershipRow[]
  email?: string | null
  /** #EXP-1984: the user's hidden personal team (no membership row). */
  personal?: Array<{ id: string }>
}) {
  selectQueue.push(memberships)
  if (classifyTeamsForUserDeletion(memberships, USER).solo.length > 0) selectQueue.push(memberships)
  // No session of theirs on somebody else's machine.
  selectQueue.push([])
  selectQueue.push(personal)
  selectQueue.push(email === null ? [] : [{ email }])
}

beforeEach(async () => {
  await Promise.allSettled(inFlight.splice(0))
  selectQueue.length = 0
  deletes.length = 0
  updates.length = 0
  returningQueue.length = 0
  updateReturningQueue.length = 0
  mocks.teamSubscriptions = []
  endLines.length = 0
}, 30_000)

describe(`guardAndCleanupTeamsForUserDeletion — billing (REV2-55)`, () => {
  it(`only ever hands back subscriptions bound to the solo teams it deletes`, async () => {
    // The user co-owns SHARED (survives, and its plan survives with it) and
    // owns SOLO alone (dies, so its plan must be cancelled).
    mocks.teamSubscriptions = [{ id: `row-solo`, creemSubscriptionId: `sub_1` }]
    seedBaseline({
      memberships: [
        m(SOLO, USER, `owner`),
        m(SHARED, USER, `owner`),
        m(SHARED, `user-2`, `owner`),
      ],
    })
    selectQueue.push([{ storageKey: `attachments/a.png` }])
    selectQueue.push([])
    selectQueue.push([])
    selectQueue.push([])
    returningQueue.push([{ id: SOLO }])

    const result = await guardAndCleanupTeamsForUserDeletion(
      fakeTx,
      USER,
      `self`
    )

    expect(result.deletedTeamIds).toEqual([SOLO])
    expect(result.doomedTeamSubscriptions).toEqual([
      { id: `row-solo`, creemSubscriptionId: `sub_1` },
    ])
    expect(result.storageKeys).toEqual([`attachments/a.png`])
  })

  it(`#EXP-1984: the personal team (the Assistant's, no membership row) goes with the account`, async () => {
    seedBaseline({ memberships: [m(SHARED, USER, `owner`), m(SHARED, `user-2`, `owner`)], personal: [{ id: `ws-personal` }] })
    selectQueue.push([{ storageKey: `attachments/assistant.png` }])
    selectQueue.push([])
    selectQueue.push([])
    selectQueue.push([])
    returningQueue.push([{ id: `ws-personal` }])

    const result = await guardAndCleanupTeamsForUserDeletion(fakeTx, USER, `self`)

    expect(result.deletedTeamIds).toEqual([`ws-personal`])
    expect(result.storageKeys).toEqual([`attachments/assistant.png`])
  })

  it(`cancels nothing when the user has no solo team to destroy`, async () => {
    // The buyer-scoped capture is gone: a subscription this user purchased for
    // SHARED keeps running, because it belongs to SHARED.
    mocks.teamSubscriptions = [{ id: `row-x`, creemSubscriptionId: `sub_x` }]
    seedBaseline({
      memberships: [m(SHARED, USER, `owner`), m(SHARED, `user-2`, `owner`)],
    })
    selectQueue.push([])
    selectQueue.push([])
    selectQueue.push([])

    const result = await guardAndCleanupTeamsForUserDeletion(
      fakeTx,
      USER,
      `self`
    )

    expect(result.deletedTeamIds).toEqual([])
    expect(result.doomedTeamSubscriptions).toEqual([])
    expect(deletes).not.toContain(teams)
  })

  it(`fails closed on a stranded team without deleting anything`, async () => {
    selectQueue.push([m(SHARED, USER, `owner`), m(SHARED, `user-2`, `member`)])
    selectQueue.push([{ name: `Shared` }])

    await expect(
      guardAndCleanupTeamsForUserDeletion(fakeTx, USER, `self`)
    ).rejects.toThrow(/only owner/)
    expect(deletes).toHaveLength(0)
    expect(updates).toHaveLength(0)
  })
})

describe(`guardAndCleanupTeamsForUserDeletion — storage (REV2-36)`, () => {
  it(`reclaims only the dying teams' blobs, never the ones the user uploaded elsewhere`, async () => {
    seedBaseline({ memberships: [m(SOLO, USER, `owner`)] })
    // The team-scoped attachments query; there is no uploader-scoped arm
    // (uploader_id is `set null` now, so those rows and blobs survive with
    // the surviving issue that embeds them). The draft arm (EXP-878) is the
    // empty batch right after it.
    selectQueue.push([
      { storageKey: `a.png` },
      { storageKey: `a.png` },
      { storageKey: `b.png` },
    ])
    selectQueue.push([])
    selectQueue.push([])
    selectQueue.push([])
    returningQueue.push([{ id: SOLO }])

    const result = await guardAndCleanupTeamsForUserDeletion(
      fakeTx,
      USER,
      `self`
    )

    expect(result.storageKeys).toEqual([`a.png`, `b.png`])
  })

  it(`collects no storage keys at all when no team is deleted`, async () => {
    seedBaseline({
      memberships: [m(SHARED, USER, `owner`), m(SHARED, `user-2`, `owner`)],
    })
    selectQueue.push([])
    selectQueue.push([])
    selectQueue.push([])

    const result = await guardAndCleanupTeamsForUserDeletion(
      fakeTx,
      USER,
      `admin`
    )

    expect(result.storageKeys).toEqual([])
  })

  // EXP-878: `issue_drafts.user_id` cascades on the users-row delete and
  // `attachments.draft_id` cascades with the draft, so a draft's files vanish
  // from EVERY team the user belonged to, surviving ones included. The rows
  // are gone either way; the blobs must go with them.
  it(`reclaims the blobs of the user's drafts in surviving teams too (EXP-878)`, async () => {
    seedBaseline({
      memberships: [m(SHARED, USER, `owner`), m(SHARED, `user-2`, `owner`)],
    })
    // No solo team, so no team-keys batch: the draft batch comes first.
    selectQueue.push([
      { storageKey: `drafts/d-1/clip.mp4`, posterStorageKey: `drafts/d-1/clip.mp4.poster` },
      { storageKey: `drafts/d-1/shot.png`, posterStorageKey: null },
    ])
    selectQueue.push([])
    selectQueue.push([])

    const result = await guardAndCleanupTeamsForUserDeletion(
      fakeTx,
      USER,
      `self`
    )

    expect(result.deletedTeamIds).toEqual([])
    // EXP-824: a clip's poster frame is its own object and dies with it.
    expect(result.storageKeys).toEqual([
      `drafts/d-1/clip.mp4`,
      `drafts/d-1/clip.mp4.poster`,
      `drafts/d-1/shot.png`,
    ])
    expect(deletes).not.toContain(attachments)
  })

  it(`unions the draft keys with the dying teams' keys, deduped (EXP-878)`, async () => {
    seedBaseline({ memberships: [m(SOLO, USER, `owner`)] })
    // A draft in the dying solo team shows up in BOTH arms: the team query
    // by team_id and the draft query by user. One key, one S3 delete.
    selectQueue.push([{ storageKey: `a.png` }, { storageKey: `drafts/d-1/x.png` }])
    // #EXP-1616: the dying team's eCode repo objects (none).
    selectQueue.push([])
    selectQueue.push([
      { storageKey: `drafts/d-1/x.png`, posterStorageKey: null },
      { storageKey: `drafts/d-2/y.png`, posterStorageKey: null },
    ])
    selectQueue.push([])
    selectQueue.push([])
    returningQueue.push([{ id: SOLO }])

    const result = await guardAndCleanupTeamsForUserDeletion(
      fakeTx,
      USER,
      `admin`
    )

    expect(result.deletedTeamIds).toEqual([SOLO])
    expect(result.storageKeys).toEqual([
      `a.png`,
      `drafts/d-1/x.png`,
      `drafts/d-2/y.png`,
    ])
  })
})

describe(`guardAndCleanupTeamsForUserDeletion — mentions (REV2-37)`, () => {
  it(`rewrites the departing address to @former-member in issues and comments`, async () => {
    seedBaseline({
      memberships: [m(SHARED, USER, `owner`), m(SHARED, `user-2`, `owner`)],
    })
    selectQueue.push([])
    selectQueue.push([
      { id: `issue-1`, description: `cc @${EMAIL} please review` },
    ])
    selectQueue.push([{ id: `comment-1`, body: `thanks @Ada@Example.com!` }])

    await guardAndCleanupTeamsForUserDeletion(fakeTx, USER, `self`)

    expect(updatesTo(issues)).toHaveLength(1)
    expect(updatesTo(issues)[0]!.values.description).toBe(
      `cc @former-member please review`
    )
    // Tokens are matched case-insensitively — the same person.
    expect(updatesTo(comments)).toHaveLength(1)
    expect(updatesTo(comments)[0]!.values.body).toBe(`thanks @former-member!`)
  })

  it(`leaves other people's mentions (and plain emails) untouched`, async () => {
    seedBaseline({
      memberships: [m(SHARED, USER, `owner`), m(SHARED, `user-2`, `owner`)],
    })
    // An ILIKE prefilter can match a row whose only occurrence is a bare
    // address (no `@` prefix) or a longer address that merely ends with ours.
    selectQueue.push([])
    selectQueue.push([
      { id: `issue-1`, description: `mail ${EMAIL} directly` },
      { id: `issue-2`, description: `ping @other@example.com` },
      { id: `issue-3`, description: null },
    ])
    selectQueue.push([])

    await guardAndCleanupTeamsForUserDeletion(fakeTx, USER, `self`)

    expect(updatesTo(issues)).toHaveLength(0)
    expect(updatesTo(comments)).toHaveLength(0)
  })

  it(`skips the scrub entirely when the users row is already gone`, async () => {
    seedBaseline({
      memberships: [m(SHARED, USER, `owner`), m(SHARED, `user-2`, `owner`)],
      email: null,
    })

    await guardAndCleanupTeamsForUserDeletion(fakeTx, USER, `admin`)

    expect(updatesTo(issues)).toHaveLength(0)
    expect(updatesTo(comments)).toHaveLength(0)
    expect(deletes).toEqual([])
  })
})

describe(`guardAndCleanupTeamsForUserDeletion — email residue (REV2-75)`, () => {
  it(`deletes bounce, verification and invite rows carrying the address`, async () => {
    seedBaseline({
      memberships: [m(SHARED, USER, `owner`), m(SHARED, `user-2`, `owner`)],
    })
    selectQueue.push([])
    selectQueue.push([])
    selectQueue.push([])

    await guardAndCleanupTeamsForUserDeletion(fakeTx, USER, `self`)

    expect(deletes).toEqual([
          emailBounces,
      emailDeliveries,
      verifications,
      teamInvites,
    ])
    expect(updatesTo(teamInvites).map((u) => u.values)).toEqual([{ email: null }])
  })

  it(`runs the residue cleanup on the admin path too`, async () => {
    seedBaseline({ memberships: [m(SOLO, USER, `owner`)] })
    selectQueue.push([{ storageKey: `a.png` }])
    selectQueue.push([])
    selectQueue.push([])
    selectQueue.push([])
    returningQueue.push([{ id: SOLO }])

    await guardAndCleanupTeamsForUserDeletion(fakeTx, USER, `admin`)

    expect(deletes).toEqual([
          teams,
      emailBounces,
      emailDeliveries,
      verifications,
      teamInvites,
    ])
    expect(deletes).not.toContain(attachments)
  })
})

// ── Cross-account coding sessions (EXP-445/NEW-1) ───────────────────────────
// A shared-device run belongs to the requester (`user_id`) and executes on the
// host's machine (the host is derived from the devices rows, mocked below).
// Deleting either account must leave a durable `ended` row behind — the where
// clauses are asserted by SHAPE, since the fake tx cannot execute them.

function whereShape(cond: unknown, out: unknown[] = []): unknown[] {
  if (!cond || typeof cond !== `object`) return out
  if (Array.isArray(cond)) {
    for (const child of cond) whereShape(child, out)
    return out
  }
  const rec = cond as Record<string, unknown>
  if (Array.isArray(rec.queryChunks)) return whereShape(rec.queryChunks, out)
  if (`value` in rec && `encoder` in rec) {
    out.push(rec.value)
    return out
  }
  if (typeof rec.name === `string` && rec.table) {
    out.push(`col:${rec.name}`)
    return out
  }
  return out
}

describe(`guardAndCleanupTeamsForUserDeletion — sessions (EXP-445/1291)`, () => {
  const surviving = [m(SHARED, USER, `owner`), m(SHARED, `user-2`, `owner`)]
  const queueSelects = () => {
    for (let i = 0; i < 4; i += 1) selectQueue.push([])
  }

  it(`re-attributes the sessions the user started on a host to that host, ending the live ones`, async () => {
    seedBaseline({ memberships: surviving })
    queueSelects()
    updateReturningQueue.push([{ id: `sess-requested` }])
    updateReturningQueue.push([{ id: `sess-requested` }])

    const result = await guardAndCleanupTeamsForUserDeletion(fakeTx, USER, `self`)

    const [reassign, ended] = updatesTo(sessions)
    // user_id := the host (the sharing owner's devices row for the
    // session's machine), so the row outlives the users-row cascade.
    expect(whereShape(reassign!.values.userId)).toEqual([`col:device_id`, `col:team_id`])
    // Only a start on somebody ELSE's machine: no own devices row, a host.
    expect(whereShape(reassign!.where).slice(0, 2)).toEqual([`col:user_id`, USER])
    expect(whereShape(reassign!.where)).toContain(`col:device_id`)
    // The visibility mirrors follow, or the cascade would take them; then
    // the ended rows' open `ask` mirrors close (#EXP-1399 review).
    const [mirrors, asks] = updatesTo(messages)
    expect(updatesTo(messages)).toHaveLength(2)
    expect(mirrors!.values).not.toHaveProperty(`answeredAt`)
    expect(asks!.values).toHaveProperty(`answeredAt`)
    expect(updatesTo(sessionIssues)).toHaveLength(1)
    // The conversation row too (it cascades with its owner, its messages with it).
    expect(updatesTo(conversations)).toHaveLength(1)
    expect(ended!.values).toMatchObject({ status: `ended`, busy: false, needsInput: false })
    expect(result.endedSessionIds).toContain(`sess-requested`)
  })

  it(`ends the sessions the user HOSTS without reassigning them`, async () => {
    seedBaseline({ memberships: surviving })
    queueSelects()
    updateReturningQueue.push([])
    updateReturningQueue.push([{ id: `sess-hosted` }])

    const result = await guardAndCleanupTeamsForUserDeletion(fakeTx, USER, `admin`)

    const hosted = updatesTo(sessions)[1]
    expect(hosted!.values).toMatchObject({ status: `ended`, busy: false })
    expect(`userId` in hosted!.values).toBe(false)
    // Someone else's start, on a device this user owns, with no own row.
    expect(whereShape(hosted!.where).slice(0, 2)).toEqual([`col:user_id`, USER])
    expect(result.endedSessionIds).toEqual([`sess-hosted`])
  })

  // #EXP-2335: each ended run says why in its own chat, and its kill names the path.
  it(`each ended run gets its end line and kill reason`, async () => {
    seedBaseline({ memberships: surviving })
    queueSelects()
    updateReturningQueue.push([{ id: `sess-requested` }])
    updateReturningQueue.push([{ id: `sess-requested` }])
    updateReturningQueue.push([{ id: `sess-hosted` }])

    const result = await guardAndCleanupTeamsForUserDeletion(fakeTx, USER, `self`)

    expect(endLines).toEqual([
      { ids: [`sess-requested`], line: `Ended: the account that started this session was deleted.` },
      { ids: [`sess-hosted`], line: `Ended: the account of the machine this session ran on was deleted.` },
    ])
    expect(result.endedSessionIds).toEqual([`sess-requested`, `sess-hosted`])
    expect([...result.endedKillReasons]).toEqual([
      [`sess-requested`, `starter-account-deleted`],
      [`sess-hosted`, `host-account-deleted`],
    ])
  })

  it(`stays empty when nothing was hosted`, async () => {
    seedBaseline({ memberships: surviving })
    queueSelects()
    const none = await guardAndCleanupTeamsForUserDeletion(fakeTx, USER, `self`)
    expect(none.endedSessionIds).toEqual([])
    expect(none.endedKillReasons.size).toBe(0)
    expect(endLines).toEqual([])
    expect(updatesTo(messages)).toHaveLength(0)
  })
})

// The `users` cascade takes `cloud_devices` along without a word to the host:
// `deleteUserRowInTx` records what the host still has to delete. A placeholder
// (nobody signed in to it) has no device, and its delete checks that.
describe(`deleting a users row`, () => {
  it(`goes through deleteUserRowInTx`, async () => {
    const { readdirSync, readFileSync } = await import(`node:fs`)
    const deleting = readdirSync(`src`, { recursive: true, encoding: `utf8` })
      .filter((file) => /\.tsx?$/.test(file) && !/\.test\.tsx?$/.test(file))
      .filter((file) => /\.delete\(users\)|DELETE FROM "?users\b/i.test(readFileSync(`src/${file}`, `utf8`)))
    expect(deleting.sort()).toEqual([`lib/account-deletion.ts`, `lib/placeholder-members.ts`])
  })
})
