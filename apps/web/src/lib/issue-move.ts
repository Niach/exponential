// #EXP-2255 (fixtures/issue-move.json): the server half of moving an issue to
// another board, within its team or across teams. `loadIssueMove` reads what
// the pure plan (`issueMovePlan`, the TS reference) needs plus the names the
// preview shows; `applyIssueMove` writes a plan inside issues.move's
// transaction (the issue row locked FOR UPDATE, the target board FOR SHARE).

import { and, asc, eq, inArray, isNotNull, ne, notInArray, or, sql } from "drizzle-orm"
import {
  ISSUE_MOVE_REFUSALS,
  issueMovePlan,
  type IssueMoveInput,
  type IssueMovePlan,
} from "@exp/domain-contract/issue-move"
import {
  agents,
  attachments,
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
  sessionIssues,
  sessions,
  teamMembers,
  users,
} from "@/db/schema"
import { LIVE_PR_STATES } from "@/lib/pr-merge-guard"
import type { Db, Tx } from "@/lib/sessions/tx"

export { ISSUE_MOVE_REFUSALS }

export interface IssueMoveTarget {
  boardId: string
  teamId: string
  prefix: string
}

export interface IssueMoveSource {
  id: string
  boardId: string
  teamId: string
  identifier: string
  status: string
  statusId: string | null
  assigneeId: string | null
  assigneeAgentId: string | null
  duplicateOfId: string | null
}

/** The next number a board would hand out, read-only (the preview). */
export async function peekNextIssueNumber(db: Db, boardId: string): Promise<number> {
  const result = await db.execute(sql`
    SELECT GREATEST(
      COALESCE((SELECT MAX(number) FROM issues WHERE board_id = ${boardId}), 0),
      COALESCE((SELECT counter FROM issue_number_counters WHERE board_id = ${boardId}), 0)
    ) + 1 AS next`)
  return Number((result.rows[0] as { next: number | string }).next)
}

/** Allocate the board's next number exactly like generate_issue_number
 *  (0001_triggers.sql): the ON CONFLICT row lock serializes concurrent
 *  allocations, the GREATEST clamp heals a stale or missing counter row. */
export async function allocateIssueNumber(tx: Tx, boardId: string): Promise<number> {
  const maxResult = await tx.execute(
    sql`SELECT COALESCE(MAX(number), 0) AS current_max FROM issues WHERE board_id = ${boardId}`
  )
  const currentMax = Number((maxResult.rows[0] as { current_max: number | string }).current_max)
  const counterResult = await tx.execute(sql`
    INSERT INTO issue_number_counters AS c (board_id, counter)
    VALUES (${boardId}, ${currentMax} + 1)
    ON CONFLICT (board_id) DO UPDATE
      SET counter = GREATEST(c.counter, ${currentMax}) + 1
    RETURNING counter
  `)
  return Number((counterResult.rows[0] as { counter: number | string }).counter)
}

/** What the plan reads, plus the rows behind the ids for the preview. */
export async function loadIssueMove(
  db: Db,
  source: IssueMoveSource,
  target: IssueMoveTarget,
  nextNumber: number
) {
  const crossTeam = source.teamId !== target.teamId
  const [statusRow] = source.statusId
    ? await db
        .select({ id: issueStatuses.id, name: issueStatuses.name, builtinKey: issueStatuses.builtinKey })
        .from(issueStatuses)
        .where(eq(issueStatuses.id, source.statusId))
        .limit(1)
    : []
  const issueLabelRows = await db
    .select({ id: labels.id, name: labels.name, color: labels.color })
    .from(issueLabels)
    .innerJoin(labels, eq(labels.id, issueLabels.labelId))
    .where(eq(issueLabels.issueId, source.id))
    .orderBy(asc(labels.sortOrder), asc(labels.name))
  const subscriberRows = await db
    .select({ userId: issueSubscribers.userId, name: users.name })
    .from(issueSubscribers)
    .innerJoin(users, eq(users.id, issueSubscribers.userId))
    .where(eq(issueSubscribers.issueId, source.id))
    .orderBy(asc(issueSubscribers.createdAt))
  const relationRows = await db
    .select({
      id: issueRelations.id,
      type: issueRelations.type,
      issueId: issueRelations.issueId,
      relatedIssueId: issueRelations.relatedIssueId,
    })
    .from(issueRelations)
    .where(or(eq(issueRelations.issueId, source.id), eq(issueRelations.relatedIssueId, source.id)))
    .orderBy(asc(issueRelations.createdAt))
  const duplicateRows = await db
    .select({ id: issues.id, identifier: issues.identifier })
    .from(issues)
    .where(eq(issues.duplicateOfId, source.id))
  const liveSessionRows = await db
    .selectDistinct({ id: sessions.id, title: sessions.title, status: sessions.status })
    .from(sessionIssues)
    .innerJoin(sessions, eq(sessions.id, sessionIssues.sessionId))
    .where(and(eq(sessionIssues.issueId, source.id), ne(sessions.status, `ended`)))
  const openPrRows = await db
    .selectDistinct({
      id: pullRequests.id,
      number: pullRequests.number,
      title: pullRequests.title,
      url: pullRequests.url,
      state: pullRequests.state,
    })
    .from(pullRequestIssues)
    .innerJoin(pullRequests, eq(pullRequests.id, pullRequestIssues.pullRequestId))
    .where(
      and(eq(pullRequestIssues.issueId, source.id), inArray(pullRequests.state, [...LIVE_PR_STATES]))
    )

  const targetStatuses = crossTeam
    ? await db
        .select({ id: issueStatuses.id, name: issueStatuses.name, builtinKey: issueStatuses.builtinKey })
        .from(issueStatuses)
        .where(eq(issueStatuses.teamId, target.teamId))
    : []
  const targetLabels = crossTeam
    ? await db
        .select({ id: labels.id, name: labels.name })
        .from(labels)
        .where(eq(labels.teamId, target.teamId))
    : []
  const targetMemberIds = crossTeam
    ? (
        await db
          .select({ userId: teamMembers.userId })
          .from(teamMembers)
          .where(eq(teamMembers.teamId, target.teamId))
      ).map((row) => row.userId)
    : []
  const targetAgentIds = crossTeam
    ? (await db.select({ id: agents.id }).from(agents).where(eq(agents.teamId, target.teamId))).map(
        (row) => row.id
      )
    : []

  // The other side of every relation, for the preview's names.
  const otherIds = [
    ...new Set([
      ...relationRows.map((row) => (row.issueId === source.id ? row.relatedIssueId : row.issueId)),
      ...(source.duplicateOfId ? [source.duplicateOfId] : []),
    ]),
  ]
  const others = otherIds.length
    ? await db
        .select({ id: issues.id, identifier: issues.identifier, title: issues.title })
        .from(issues)
        .where(inArray(issues.id, otherIds))
    : []

  const input: IssueMoveInput = {
    issue: {
      boardId: source.boardId,
      teamId: source.teamId,
      status: source.status,
      statusId: source.statusId,
      statusBuiltin: Boolean(statusRow?.builtinKey),
      assigneeId: source.assigneeId,
      assigneeAgentId: source.assigneeAgentId,
      duplicateOfId: source.duplicateOfId,
      labels: issueLabelRows,
      subscriberIds: subscriberRows.flatMap((row) => (row.userId ? [row.userId] : [])),
      relationIds: relationRows.map((row) => row.id),
      duplicateIds: duplicateRows.map((row) => row.id),
      liveSessions: liveSessionRows.length,
      openPrs: openPrRows.length,
    },
    target: {
      boardId: target.boardId,
      teamId: target.teamId,
      prefix: target.prefix,
      nextNumber,
      statuses: targetStatuses,
      labels: targetLabels,
      memberIds: targetMemberIds,
      agentIds: targetAgentIds,
    },
  }
  const plan = issueMovePlan(input)
  return {
    input,
    plan,
    rows: {
      status: statusRow ?? null,
      targetStatus: targetStatuses.find((row) => row.id === plan.statusId) ?? null,
      labels: issueLabelRows,
      targetLabels,
      subscribers: subscriberRows,
      relations: relationRows,
      duplicates: duplicateRows,
      others,
      liveSessions: liveSessionRows,
      openPrs: openPrRows,
      targetMemberIds,
    },
  }
}

export type LoadedIssueMove = Awaited<ReturnType<typeof loadIssueMove>>

/** `issues.movePreview`'s answer: the plan in names, for the move dialog. */
export function issueMovePreview(source: IssueMoveSource, loaded: LoadedIssueMove) {
  const { plan, rows } = loaded
  const other = (id: string) => rows.others.find((row) => row.id === id)
  const labelName = (id: string) => rows.labels.find((row) => row.id === id)?.name ?? ``
  return {
    allowed: plan.refusal === null,
    refusal: plan.refusal,
    message: plan.refusal ? ISSUE_MOVE_REFUSALS[plan.refusal] : null,
    crossTeam: plan.crossTeam,
    fromIdentifier: source.identifier,
    identifier: plan.identifier,
    status: {
      mapped: plan.statusMapped,
      from: rows.status ? { id: rows.status.id, name: rows.status.name } : null,
      to: plan.crossTeam
        ? rows.targetStatus
          ? { id: rows.targetStatus.id, name: rows.targetStatus.name }
          : null
        : rows.status
          ? { id: rows.status.id, name: rows.status.name }
          : null,
      anchor: source.status,
    },
    labels: {
      kept: plan.labelsKept.map((entry) => ({ ...entry, name: labelName(entry.fromId) })),
      created: plan.labelsCreated,
    },
    assignee: { userId: source.assigneeId, change: plan.assignee },
    agent: { agentId: source.assigneeAgentId, change: plan.agent },
    droppedSubscribers: plan.droppedSubscriberIds.map((userId) => ({
      userId,
      name: rows.subscribers.find((row) => row.userId === userId)?.name ?? ``,
    })),
    droppedRelations: rows.relations
      .filter((row) => plan.droppedRelationIds.includes(row.id))
      .map((row) => {
        const otherId = row.issueId === source.id ? row.relatedIssueId : row.issueId
        return {
          id: row.id,
          type: row.type,
          // The issue's own side: `outgoing` = this issue is the row's source.
          direction: row.issueId === source.id ? (`outgoing` as const) : (`incoming` as const),
          issueId: otherId,
          identifier: other(otherId)?.identifier ?? null,
          title: other(otherId)?.title ?? null,
        }
      }),
    clearsDuplicateOf:
      plan.clearsDuplicateOf && source.duplicateOfId
        ? {
            issueId: source.duplicateOfId,
            identifier: other(source.duplicateOfId)?.identifier ?? null,
          }
        : null,
    clearedDuplicates: rows.duplicates.filter((row) => plan.clearedDuplicateIds.includes(row.id)),
    blockers: plan.crossTeam
      ? { sessions: rows.liveSessions, pullRequests: rows.openPrs }
      : { sessions: [], pullRequests: [] },
  }
}

/** Write a CROSS-TEAM plan's team-side changes (the issue row itself, its
 *  board_id re-points and the board_moved event stay with the caller). */
export async function applyCrossTeamMove(
  tx: Tx,
  source: IssueMoveSource,
  target: IssueMoveTarget,
  loaded: LoadedIssueMove
): Promise<void> {
  const { plan } = loaded
  const issueId = source.id

  // Labels: map by name, create the missing ones in the target team (a
  // concurrent create of the same name is absorbed by the unique index).
  const labelIds = plan.labelsKept.map((entry) => entry.toId)
  if (plan.labelsCreated.length > 0) {
    await tx
      .insert(labels)
      .values(plan.labelsCreated.map((label) => ({ teamId: target.teamId, name: label.name, color: label.color })))
      .onConflictDoNothing()
    const created = await tx
      .select({ id: labels.id })
      .from(labels)
      .where(
        and(
          eq(labels.teamId, target.teamId),
          inArray(
            sql`lower(${labels.name})`,
            plan.labelsCreated.map((label) => label.name.toLowerCase())
          )
        )
      )
    labelIds.push(...created.map((row) => row.id))
  }
  await tx.delete(issueLabels).where(eq(issueLabels.issueId, issueId))
  if (labelIds.length > 0) {
    // populate_issue_label_team_id derives team_id from the label.
    await tx
      .insert(issueLabels)
      .values(
        [...new Set(labelIds)].map((labelId) => ({
          issueId,
          labelId,
          teamId: target.teamId,
          boardId: target.boardId,
        }))
      )
      .onConflictDoNothing()
  }

  // Relations on either side and the duplicate marks, both directions.
  if (plan.droppedRelationIds.length > 0) {
    await tx.delete(issueRelations).where(inArray(issueRelations.id, plan.droppedRelationIds))
  }
  if (plan.clearedDuplicateIds.length > 0) {
    await tx
      .update(issues)
      .set({ duplicateOfId: null })
      .where(inArray(issues.id, plan.clearedDuplicateIds))
  }

  // People outside the target team lose their subscription and their
  // notifications about it.
  if (plan.droppedSubscriberIds.length > 0) {
    await tx
      .delete(issueSubscribers)
      .where(
        and(
          eq(issueSubscribers.issueId, issueId),
          inArray(issueSubscribers.userId, plan.droppedSubscriberIds)
        )
      )
  }
  const members = loaded.rows.targetMemberIds
  await tx
    .delete(notifications)
    .where(
      and(
        eq(notifications.issueId, issueId),
        members.length > 0 ? notInArray(notifications.userId, members) : isNotNull(notifications.userId)
      )
    )

  // Older moves' events name no fromTeamId: stamp the team they happened in
  // before team_id is rewritten, so pr-sync still matches their retired
  // identifiers on the old team's repositories.
  await tx
    .update(issueEvents)
    .set({
      payload: sql`coalesce(${issueEvents.payload}, '{}'::jsonb) || jsonb_build_object('fromTeamId', ${issueEvents.teamId}::text, 'fromTeamSlug', (select slug from teams where id = ${issueEvents.teamId}))`,
    })
    .where(
      and(
        eq(issueEvents.issueId, issueId),
        eq(issueEvents.type, `board_moved`),
        sql`NOT (coalesce(${issueEvents.payload}, '{}'::jsonb) ? 'fromTeamId')`
      )
    )
}

/** #EXP-2270 (issue-move.json PEOPLE): {userId: name} of everyone the issue's
 *  timeline names who is not a member of the target; null = nobody. Read it
 *  before the move writes anything (the creator and the events stay put). */
export async function movedPeopleSnapshot(
  tx: Tx,
  issueId: string,
  targetMemberIds: string[]
): Promise<Record<string, string> | null> {
  const rows = await tx
    .select({ id: users.id, name: users.name })
    .from(users)
    .where(
      and(
        sql`${users.id} IN (
          SELECT creator_id FROM issues WHERE id = ${issueId}
          UNION SELECT actor_user_id FROM issue_events WHERE issue_id = ${issueId}
          UNION SELECT payload ->> 'to' FROM issue_events WHERE issue_id = ${issueId} AND type = 'assignee_changed'
          UNION SELECT payload ->> 'from' FROM issue_events WHERE issue_id = ${issueId} AND type = 'assignee_changed'
          UNION SELECT author_id FROM comments WHERE issue_id = ${issueId}
        )`,
        sql`btrim(${users.name}) <> ''`,
        targetMemberIds.length > 0 ? notInArray(users.id, targetMemberIds) : undefined
      )
    )
  return rows.length > 0 ? Object.fromEntries(rows.map((row) => [row.id, row.name])) : null
}

/** Re-point every remaining issue-child row at the target board — and, on a
 *  cross-team move, at the target team (the populate triggers derive
 *  team_id on INSERT only). The board_id populate triggers fire on these
 *  UPDATE OF board_id statements and overwrite with issue-derived truth;
 *  the update_updated_at board_id guards keep them from restamping rows. */
export async function repointIssueChildren(
  tx: Tx,
  issueId: string,
  target: IssueMoveTarget,
  crossTeam: boolean
): Promise<void> {
  const set = crossTeam
    ? { boardId: target.boardId, teamId: target.teamId }
    : { boardId: target.boardId }
  await tx.update(comments).set(set).where(eq(comments.issueId, issueId))
  await tx.update(attachments).set(set).where(eq(attachments.issueId, issueId))
  await tx.update(issueEvents).set(set).where(eq(issueEvents.issueId, issueId))
  await tx.update(issueSubscribers).set(set).where(eq(issueSubscribers.issueId, issueId))
  await tx.update(issueLabels).set({ boardId: target.boardId }).where(eq(issueLabels.issueId, issueId))
  // EXP-736: relation rows are scoped by their SOURCE issue's board, so only
  // the rows this issue owns move with it (a cross-team move dropped them).
  await tx
    .update(issueRelations)
    .set({ boardId: target.boardId })
    .where(eq(issueRelations.issueId, issueId))
  await tx.update(notifications).set(set).where(eq(notifications.issueId, issueId))
  // EXP-1291: the issue's chat links and PR links carry its board.
  await tx.update(sessionIssues).set(set).where(eq(sessionIssues.issueId, issueId))
  await tx.update(pullRequestIssues).set(set).where(eq(pullRequestIssues.issueId, issueId))
}

export type { IssueMovePlan }
