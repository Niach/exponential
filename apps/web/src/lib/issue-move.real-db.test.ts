// @vitest-environment node
// #EXP-2255 (fixtures/issue-move.json) against the REAL migrated Postgres
// with the custom triggers: issues.move across teams (renumber, status by
// builtin key, labels mapped or created, assignee/subscribers/relations,
// explicit team_id on every child row, board_moved with fromTeamId), the
// refusals (member of both teams, live session, open PR), movePreview, the
// retired identifier resolving and pr-sync's old-branch match on the OLD
// team's repo. The router writes through the global db, so the rows commit
// and the suite deletes its teams and users after.
import { afterAll, describe, expect, it, vi } from "vitest"
import { and, eq, inArray, sql } from "drizzle-orm"
import { ISSUE_MOVE_REFUSALS } from "@exp/domain-contract/issue-move"
import { db } from "@/db/connection"
import {
  attachments,
  boards,
  comments,
  issueEvents,
  issueLabels,
  issueRelations,
  issueStatuses,
  issueSubscribers,
  issues,
  labels,
  notifications,
  pullRequestIssues,
  pullRequests,
  repositories,
  sessionIssues,
  sessions,
  teamMembers,
  teams,
} from "@/db/schema"
import { probeRealDb } from "@/test/real-db"

vi.mock(`@/lib/issue-embeddings/recompute`, () => ({ scheduleIssueEmbedding: () => {} }))

const ready = await probeRealDb(`
  SELECT EXISTS (SELECT 1 FROM pg_trigger WHERE tgname = 'populate_issue_status_id') AS ok
`)
if (!ready.ok) console.info(`[issue-move.real-db] skipped: ${ready.reason}`)

const { issuesRouter } = await import(`@/lib/trpc/issues`)
const { resolveIssueLink, resolveIssueReference } = await import(`@/lib/issue-resolver`)
const { findIssueIdByIdentifier } = await import(`@/lib/integrations/pr-sync`)

const id8 = () => crypto.randomUUID().slice(0, 8)
const made = { teams: [] as string[], users: [] as string[] }

async function user(): Promise<string> {
  const id = `move-test-${id8()}`
  await db.execute(sql`
    INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
    VALUES (${id}, 'Tester', ${`${id}@move.test`}, true, false, now(), now())
  `)
  made.users.push(id)
  return id
}

async function team(members: string[], prefix: string) {
  const [row] = await db.insert(teams).values({ name: `Move`, slug: `move-${id8()}` }).returning({ id: teams.id })
  made.teams.push(row!.id)
  await db.insert(teamMembers).values(members.map((userId, i) => ({ teamId: row!.id, userId, role: i === 0 ? (`owner` as const) : (`member` as const) })))
  const [board] = await db
    .insert(boards)
    .values({ teamId: row!.id, name: prefix, slug: `${prefix.toLowerCase()}-${id8()}`, prefix })
    .returning({ id: boards.id })
  return { teamId: row!.id, boardId: board!.id }
}

const caller = (userId: string) =>
  issuesRouter.createCaller({ session: { user: { id: userId } }, db, request: new Request(`http://x.test`) } as never)

const statusRow = async (teamId: string, builtinKey: `in_review` | `in_progress`) =>
  (await db.select().from(issueStatuses).where(and(eq(issueStatuses.teamId, teamId), eq(issueStatuses.builtinKey, builtinKey))))[0]!

async function world() {
  const mover = await user()
  const mate = await user()
  const outsider = await user()
  const a = await team([mover, mate, outsider], `SRC`)
  const b = await team([mover, mate], `DST`)
  const issue = async (title: string, extra: Partial<typeof issues.$inferInsert> = {}) =>
    (await db.insert(issues).values({ boardId: a.boardId, teamId: a.teamId, title, creatorId: mover, ...extra }).returning())[0]!
  return { mover, mate, outsider, a, b, issue }
}

afterAll(async () => {
  if (!ready.ok) return
  if (made.teams.length) await db.delete(teams).where(inArray(teams.id, made.teams))
  if (made.users.length) await db.execute(sql`DELETE FROM users WHERE id IN ${sql.raw(`('${made.users.join(`','`)}')`)}`)
})

describe.skipIf(!ready.ok)(`issues.move across teams (#EXP-2255)`, () => {
  it(`moves with the fixture's plan and rewrites every child row's team`, async () => {
    const w = await world()
    const review = await statusRow(w.a.teamId, `in_review`)
    const subject = await w.issue(`Subject`, { status: `in_review`, statusId: review.id, assigneeId: w.outsider })
    const other = await w.issue(`Other`)
    const dupe = await w.issue(`Dupe`, { duplicateOfId: subject.id, status: `duplicate` })
    await db.update(issues).set({ duplicateOfId: other.id }).where(eq(issues.id, subject.id))

    // Labels: Bug exists in B as "bug", Design does not.
    const [bug] = await db.insert(labels).values({ teamId: w.a.teamId, name: `Bug`, color: `#ff0000` }).returning()
    const [design] = await db.insert(labels).values({ teamId: w.a.teamId, name: `Design`, color: `#00ff00` }).returning()
    const [bugB] = await db.insert(labels).values({ teamId: w.b.teamId, name: `bug` }).returning()
    await db.insert(issueLabels).values([bug!, design!].map((label) => ({ issueId: subject.id, labelId: label.id, teamId: w.a.teamId, boardId: w.a.boardId })))

    await db.insert(issueSubscribers).values([w.mover, w.outsider].map((userId) => ({ issueId: subject.id, userId, teamId: w.a.teamId, boardId: w.a.boardId, source: `creator` as const })))
    await db.insert(issueRelations).values([
      { issueId: subject.id, relatedIssueId: other.id, type: `blocks` as const, teamId: w.a.teamId, boardId: w.a.boardId },
      { issueId: other.id, relatedIssueId: subject.id, type: `related` as const, teamId: w.a.teamId, boardId: w.a.boardId },
    ])
    const [comment] = await db.insert(comments).values({ issueId: subject.id, teamId: w.a.teamId, boardId: w.a.boardId, authorId: w.mover, body: `hi` }).returning()
    await db.insert(attachments).values({ teamId: w.a.teamId, issueId: subject.id, boardId: w.a.boardId, uploaderId: w.mover, filename: `a.png`, contentType: `image/png`, sizeBytes: 1, storageKey: `k-${id8()}`, url: `/x` } as never)
    await db.insert(notifications).values([w.mover, w.outsider].map((userId) => ({ userId, issueId: subject.id, teamId: w.a.teamId, boardId: w.a.boardId, type: `issue_assigned` as const, title: `Assigned` })) as never)
    // An older same-team move without fromTeamId.
    await db.insert(issueEvents).values({ issueId: subject.id, teamId: w.a.teamId, boardId: w.a.boardId, type: `board_moved`, payload: { fromIdentifier: `OLD-1`, toIdentifier: subject.identifier } })
    // An ENDED session and a MERGED PR link it: neither blocks.
    const sid = crypto.randomUUID()
    await db.insert(sessions).values({ id: sid, rootId: sid, teamId: w.a.teamId, userId: w.mover, deviceId: `dev-move`, status: `ended` } as never)
    await db.insert(sessionIssues).values({ sessionId: sid, issueId: subject.id, teamId: w.a.teamId, boardId: w.a.boardId } as never)
    const fullName = `org/move-${id8()}`
    const [repo] = await db.insert(repositories).values({ teamId: w.a.teamId, fullName }).returning()
    const [pr] = await db.insert(pullRequests).values({ teamId: w.a.teamId, repositoryId: repo!.id, number: 1, url: `https://x/${id8()}`, head: `exp/${subject.identifier}`, base: `main`, state: `merged` }).returning()
    await db.insert(pullRequestIssues).values({ pullRequestId: pr!.id, issueId: subject.id, teamId: w.a.teamId, boardId: w.a.boardId } as never)

    const preview = await caller(w.mover).movePreview({ id: subject.identifier, boardId: w.b.boardId })
    expect(preview).toMatchObject({
      allowed: true,
      crossTeam: true,
      fromIdentifier: subject.identifier,
      identifier: `DST-1`,
      status: { mapped: `builtin`, from: { id: review.id }, to: { name: expect.any(String) } },
      labels: { kept: [{ fromId: bug!.id, toId: bugB!.id, name: `Bug` }], created: [{ name: `Design`, color: `#00ff00` }] },
      assignee: { userId: w.outsider, change: `cleared` },
      droppedSubscribers: [{ userId: w.outsider }],
      clearsDuplicateOf: { issueId: other.id },
      clearedDuplicates: [{ id: dupe.id }],
      blockers: { sessions: [], pullRequests: [] },
    })
    expect(preview.droppedRelations).toHaveLength(2)

    const result = await caller(w.mover).move({ id: subject.id, boardId: w.b.boardId })
    expect(result.issue).toMatchObject({ identifier: `DST-1`, teamId: w.b.teamId, boardId: w.b.boardId, assigneeId: null, duplicateOfId: null, status: `in_review` })
    expect(result.issue.statusId).toBe((await statusRow(w.b.teamId, `in_review`)).id)

    const teamOf = async (table: string) =>
      [
        ...new Set(
          ((await db.execute(sql`SELECT team_id, board_id FROM ${sql.identifier(table)} WHERE issue_id = ${subject.id}`)).rows as { team_id: string; board_id: string }[]).map(
            (row) => `${row.team_id}/${row.board_id}`
          )
        ),
      ]
    const want = [`${w.b.teamId}/${w.b.boardId}`]
    for (const table of [`comments`, `attachments`, `issue_events`, `issue_subscribers`, `session_issues`, `pull_request_issues`, `notifications`, `issue_labels`]) {
      expect(await teamOf(table), table).toEqual(want)
    }
    expect((await db.select().from(comments).where(eq(comments.id, comment!.id)))[0]!.updatedAt).toEqual(comment!.updatedAt)
    // Labels: mapped + created, all in B.
    const labelRows = await db.select({ name: labels.name, teamId: labels.teamId }).from(issueLabels).innerJoin(labels, eq(labels.id, issueLabels.labelId)).where(eq(issueLabels.issueId, subject.id))
    expect(labelRows.map((row) => row.name).sort()).toEqual([`Design`, `bug`])
    expect(new Set(labelRows.map((row) => row.teamId))).toEqual(new Set([w.b.teamId]))
    // Non-member subscriber + notification dropped, relations and duplicate marks gone.
    expect((await db.select().from(issueSubscribers).where(eq(issueSubscribers.issueId, subject.id))).map((row) => row.userId)).toEqual([w.mover])
    expect((await db.select().from(notifications).where(eq(notifications.issueId, subject.id))).map((row) => row.userId)).toEqual([w.mover])
    expect(await db.select().from(issueRelations).where(inArray(issueRelations.issueId, [subject.id, other.id]))).toEqual([])
    expect((await db.select().from(issues).where(eq(issues.id, dupe.id)))[0]!.duplicateOfId).toBeNull()

    // board_moved: fromTeamId on the new one AND stamped on the old one.
    const moves = await db.select({ payload: issueEvents.payload }).from(issueEvents).where(and(eq(issueEvents.issueId, subject.id), eq(issueEvents.type, `board_moved`)))
    expect(moves.map((row) => row.payload)).toEqual(
      expect.arrayContaining([
        expect.objectContaining({ fromIdentifier: `OLD-1`, fromTeamId: w.a.teamId }),
        expect.objectContaining({ fromIdentifier: subject.identifier, toIdentifier: `DST-1`, fromTeamId: w.a.teamId, toTeamId: w.b.teamId }),
      ])
    )

    // The retired identifier resolves for a member of the new team, not for
    // someone only in the old one; pr-sync matches it on the OLD team's repo.
    expect(await resolveIssueReference(w.mate, subject.identifier)).toBe(subject.id)
    await expect(resolveIssueReference(w.outsider, subject.identifier)).rejects.toThrow(/not found/i)
    expect(await findIssueIdByIdentifier([w.a.teamId], subject.identifier)).toBe(subject.id)
    expect(await findIssueIdByIdentifier([w.a.teamId], `OLD-1`)).toBe(subject.id)
  })

  it(`old links open the moved issue, its people keep their names`, async () => {
    const w = await world()
    const subject = await w.issue(`Subject`, { creatorId: w.outsider })
    const gone = await user()
    await db.execute(sql`UPDATE users SET name = 'Ona Vale' WHERE id = ${w.outsider}`)
    await db.execute(sql`UPDATE users SET name = '' WHERE id = ${gone}`)
    await db.insert(issueEvents).values([
      { issueId: subject.id, teamId: w.a.teamId, boardId: w.a.boardId, actorUserId: w.mover, type: `assignee_changed`, payload: { from: null, to: gone } },
      { issueId: subject.id, teamId: w.a.teamId, boardId: w.a.boardId, actorUserId: w.mover, type: `board_moved`, payload: { fromIdentifier: `OLDER-1`, toIdentifier: subject.identifier } },
    ])
    const slugOf = async (id: string) => (await db.select({ slug: teams.slug }).from(teams).where(eq(teams.id, id)))[0]!.slug
    const [aSlug, bSlug] = [await slugOf(w.a.teamId), await slugOf(w.b.teamId)]
    const [boardB] = await db.select({ slug: boards.slug }).from(boards).where(eq(boards.id, w.b.boardId))
    await caller(w.mover).move({ id: subject.id, boardId: w.b.boardId })

    const now = { issueId: subject.id, identifier: `DST-1`, teamSlug: bSlug, boardSlug: boardB!.slug }
    // The mover (both teams) and a mate of the new team alone; any case.
    expect(await caller(w.mover).resolveLink({ teamSlug: aSlug, identifier: subject.identifier })).toEqual(now)
    expect(await resolveIssueLink(w.mate, { teamSlug: aSlug, identifier: subject.identifier.toLowerCase() })).toEqual(now)
    expect(await resolveIssueLink(w.mate, { teamSlug: aSlug, identifier: `OLDER-1` })).toEqual(now)
    expect(await resolveIssueLink(w.mate, { teamSlug: bSlug, identifier: `DST-1` })).toEqual(now)
    // Not the new team's member, another team's slug, never retired.
    expect(await resolveIssueLink(w.outsider, { teamSlug: aSlug, identifier: subject.identifier })).toBeNull()
    expect(await resolveIssueLink(w.mate, { teamSlug: bSlug, identifier: subject.identifier })).toBeNull()
    expect(await resolveIssueLink(w.mate, { teamSlug: aSlug, identifier: `NOPE-9` })).toBeNull()

    const moves = await db.select({ payload: issueEvents.payload }).from(issueEvents).where(and(eq(issueEvents.issueId, subject.id), eq(issueEvents.type, `board_moved`)))
    const payloads = moves.map((row) => row.payload as Record<string, unknown>)
    expect(payloads.find((p) => p.fromIdentifier === subject.identifier)).toMatchObject({ fromTeamSlug: aSlug, people: { [w.outsider]: `Ona Vale` } })
    expect(payloads.find((p) => p.fromIdentifier === subject.identifier)!.people).not.toHaveProperty(gone)
    expect(payloads.find((p) => p.fromIdentifier === `OLDER-1`)).toMatchObject({ fromTeamSlug: aSlug })

    // A trashed issue answers nobody.
    await db.update(issues).set({ deletedAt: new Date() }).where(eq(issues.id, subject.id))
    expect(await resolveIssueLink(w.mate, { teamSlug: aSlug, identifier: subject.identifier })).toBeNull()
  })

  it(`same team keeps everything and renumbers`, async () => {
    const w = await world()
    const [second] = await db.insert(boards).values({ teamId: w.a.teamId, name: `Two`, slug: `two-${id8()}`, prefix: `TWO` }).returning()
    const subject = await w.issue(`Subject`, { assigneeId: w.outsider })
    const other = await w.issue(`Other`)
    await db.insert(issueRelations).values({ issueId: subject.id, relatedIssueId: other.id, type: `blocks`, teamId: w.a.teamId, boardId: w.a.boardId })
    const result = await caller(w.mover).move({ id: subject.id, boardId: second!.id })
    expect(result.issue).toMatchObject({ identifier: `TWO-1`, assigneeId: w.outsider, teamId: w.a.teamId, statusId: subject.statusId })
    expect(await db.select().from(issueRelations).where(eq(issueRelations.issueId, subject.id))).toHaveLength(1)
  })

  it(`refuses a non-member of the target, a live session and an open PR`, async () => {
    const w = await world()
    const subject = await w.issue(`Subject`)
    await expect(caller(w.outsider).move({ id: subject.id, boardId: w.b.boardId })).rejects.toThrow(ISSUE_MOVE_REFUSALS.notMember)

    const sid = crypto.randomUUID()
    await db.insert(sessions).values({ id: sid, rootId: sid, teamId: w.a.teamId, userId: w.mover, deviceId: `dev-move`, status: `idle` } as never)
    await db.insert(sessionIssues).values({ sessionId: sid, issueId: subject.id, teamId: w.a.teamId, boardId: w.a.boardId } as never)
    const preview = await caller(w.mover).movePreview({ id: subject.id, boardId: w.b.boardId })
    expect(preview).toMatchObject({ allowed: false, refusal: `liveSession`, message: ISSUE_MOVE_REFUSALS.liveSession, blockers: { sessions: [{ id: sid }] } })
    await expect(caller(w.mover).move({ id: subject.id, boardId: w.b.boardId })).rejects.toThrow(ISSUE_MOVE_REFUSALS.liveSession)

    await db.update(sessions).set({ status: `ended` }).where(eq(sessions.id, sid))
    const [repo] = await db.insert(repositories).values({ teamId: w.a.teamId, fullName: `org/move-${id8()}` }).returning()
    const [pr] = await db.insert(pullRequests).values({ teamId: w.a.teamId, repositoryId: repo!.id, number: 2, url: `https://x/${id8()}`, head: `exp/x`, base: `main` }).returning()
    await db.insert(pullRequestIssues).values({ pullRequestId: pr!.id, issueId: subject.id, teamId: w.a.teamId, boardId: w.a.boardId } as never)
    await expect(caller(w.mover).move({ id: subject.id, boardId: w.b.boardId })).rejects.toThrow(ISSUE_MOVE_REFUSALS.openPr)

    // A refusal burns no number: the issue is still where it was.
    const [row] = await db.select().from(issues).where(eq(issues.id, subject.id))
    expect(row).toMatchObject({ boardId: w.a.boardId, identifier: subject.identifier })
    const [counter] = (await db.execute(sql`SELECT counter FROM issue_number_counters WHERE board_id = ${w.b.boardId}`)).rows as { counter: number }[]
    expect(counter).toBeUndefined()
  })
})
