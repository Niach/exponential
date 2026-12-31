import { TRPCError } from "@trpc/server"
import { boardVisible } from "@/lib/board-visibility"
import { and, eq, inArray, isNull, or, sql, type SQL, type SQLWrapper } from "drizzle-orm"
import {
  agents,
  attachments,
  issueDrafts,
  issues,
  boards,
  messages,
  teamMembers,
  teams,
} from "@/db/schema"
import type { TeamMember } from "@/db/schema"
import type { TeamRole } from "@/lib/domain"
import {
  memberTeamIdsCache,
  readableUserIdsCache,
  userTeamIdsCache,
} from "@/lib/auth/membership-cache"
import { currentSpace, narrowTeamIds, spaceOf } from "@/lib/spaces/context"

export type TeamMemberRecord = Pick<
  TeamMember,
  `role` | `userId` | `teamId`
>

async function getDb() {
  const { db } = await import(`@/db/connection`)
  return db
}

export function assertTeamAccess(
  member: TeamMemberRecord | undefined,
  requiredRoles?: TeamRole[]
): asserts member is TeamMemberRecord {
  if (!member) {
    throw new TRPCError({
      code: `FORBIDDEN`,
      message: `Not a member of this team`,
    })
  }

  if (requiredRoles && !requiredRoles.includes(member.role)) {
    throw new TRPCError({
      code: `FORBIDDEN`,
      message: `Insufficient role. Required: ${requiredRoles.join(`, `)}`,
    })
  }
}

// Resolves the set of team ids readable by a caller — used by shape
// proxies. Authed users see only teams they have joined; anonymous
// callers see nothing (EXP-180 removed the public feedback boards — every
// shape is member-only, and buildWhereClause([]) yields the impossible-match
// sentinel).
export async function getReadableTeamIds(
  userId: string | null
): Promise<string[]> {
  if (userId) return getUserTeamIds(userId)
  return []
}

// Resolves the user ids whose full `users` rows the caller may read via
// users.listByTeamIds. The users table carries EMAILS and NAMES, so this is
// deliberately tighter than team readability: a caller sees co-members of
// teams they have joined, plus themself. Every membership is an explicit
// invite (the self-service public join is gone), so no per-team exclusion is
// needed. Anonymous callers get nothing. The users SHAPE no longer uses this
// list (REV-37): its where clause scopes via the trigger-maintained
// users.team_ids mirror, because an inlined co-member id list grew with
// instance size until the shape URL tripped Electric's request-line limit.
export async function getReadableUserIdsInTeams(
  userId: string | null
): Promise<string[]> {
  if (!userId) return []
  // REV2-7: cached ~10s (see membership-cache.ts).
  if (spaceOf(userId)) return queryReadableUserIdsInTeams(userId)
  return readableUserIdsCache.get(userId, () =>
    queryReadableUserIdsInTeams(userId)
  )
}

async function queryReadableUserIdsInTeams(userId: string): Promise<string[]> {
  const db = await getDb()
  const membershipRows = await db
    .select({ teamId: teamMembers.teamId })
    .from(teamMembers)
    .where(eq(teamMembers.userId, userId))
  const joinedTeamIds = narrowTeamIds(userId, membershipRows.map((row) => row.teamId))
  if (joinedTeamIds.length === 0) return [userId]
  const rows = await db
    .select({ userId: teamMembers.userId })
    .from(teamMembers)
    .where(inArray(teamMembers.teamId, joinedTeamIds))
  return [...new Set([userId, ...rows.map((row) => row.userId)])]
}

export async function getUserTeamIds(userId: string): Promise<string[]> {
  // REV2-7: cached ~10s (see membership-cache.ts) — 12 of the 14 shape
  // long-poll renewals per client per cycle resolve this same list.
  // #EXP-2161: a request through a member space sees the space's teams only.
  return narrowTeamIds(userId, await userTeamIdsCache.get(userId, () => queryUserTeamIds(userId)))
}

// #EXP-1720: the joined teams + the personal team, in ONE query (every
// shape renewal resolves this list).
async function queryUserTeamIds(userId: string): Promise<string[]> {
  const db = await getDb()
  const rows = await db
    .select({ teamId: teams.id })
    .from(teams)
    .leftJoin(teamMembers, and(eq(teamMembers.teamId, teams.id), eq(teamMembers.userId, userId)))
    .where(
      or(
        eq(teamMembers.userId, userId),
        and(eq(teams.ownerId, userId), eq(teams.kind, `personal`))
      )
    )

  return rows.map((row) => row.teamId)
}

/** #EXP-1720: the teams the user JOINED (team_members), never their hidden
 *  personal team: what a person sees as "their teams" (the teams shape, the
 *  Assistant's scope). `getUserTeamIds` = these + the personal team (every
 *  other shape: its Assistant, conversation and messages sync). */
export async function getMemberTeamIds(userId: string): Promise<string[]> {
  return narrowTeamIds(userId, await memberTeamIdsCache.get(userId, () => queryMemberTeamIds(userId)))
}

async function queryMemberTeamIds(userId: string): Promise<string[]> {
  const db = await getDb()
  const rows = await db
    .select({ teamId: teamMembers.teamId })
    .from(teamMembers)
    .where(eq(teamMembers.userId, userId))

  return rows.map((row) => row.teamId)
}

/** #EXP-1720: the user's hidden personal team (`teams.kind = personal`,
 *  their global Assistant's), if it exists. */
export async function getPersonalTeamId(userId: string): Promise<string | null> {
  const db = await getDb()
  const [row] = await db
    .select({ id: teams.id })
    .from(teams)
    .where(and(eq(teams.ownerId, userId), eq(teams.kind, `personal`)))
    .limit(1)
  return row?.id ?? null
}

/** #EXP-1984: the (team, member) pairs of `teamIds` (optionally only
 *  `userIds`), counting a personal team's owner as its one member (it has no
 *  team_members row). Every recipient / reader list that reads team_members
 *  directly goes through this, so the Assistant's personal team is never
 *  memberless. `database` = the pool or a transaction. */
export async function teamMemberPairs(
  database: Pick<Awaited<ReturnType<typeof getDb>>, `select`>,
  teamIds: readonly string[],
  userIds?: readonly string[]
): Promise<Array<{ teamId: string; userId: string; role: TeamRole }>> {
  if (teamIds.length === 0 || (userIds && userIds.length === 0)) return []
  const joined = await database
    .select({ teamId: teamMembers.teamId, userId: teamMembers.userId, role: teamMembers.role })
    .from(teamMembers)
    .where(
      and(
        inArray(teamMembers.teamId, [...teamIds]),
        ...(userIds ? [inArray(teamMembers.userId, [...userIds])] : [])
      )
    )
  const personal = await database
    .select({ teamId: teams.id, userId: teams.ownerId })
    .from(teams)
    .where(and(inArray(teams.id, [...teamIds]), eq(teams.kind, `personal`)))
  return [
    ...joined,
    ...personal
      .filter((row): row is { teamId: string; userId: string } => row.userId !== null)
      .filter((row) => !userIds || userIds.includes(row.userId))
      .map((row) => ({ ...row, role: `member` as TeamRole })),
  ]
}

/** #EXP-1984: SQL "user is a member of team" (team_members, or the owner of
 *  a personal team), for raw-SQL membership checks. */
export function isTeamMemberSql(userId: SQLWrapper, teamId: SQLWrapper): SQL {
  return sql`(exists (select 1 from ${teamMembers} where ${teamMembers.userId} = ${userId} and ${teamMembers.teamId} = ${teamId}) or exists (select 1 from ${teams} where ${teams.id} = ${teamId} and ${teams.ownerId} = ${userId} and ${teams.kind} = 'personal'))`
}

/** Is `userId` in the team right now, read in this transaction (no cache). */
export async function isMemberInTx(tx: Pick<Awaited<ReturnType<typeof getDb>>, `select`>, userId: string, teamId: string): Promise<boolean> {
  const [row] = await tx.select({ ok: isTeamMemberSql(sql`${userId}`, sql`${teamId}::uuid`) }).from(sql`(select 1) as one`)
  return row?.ok === true
}

export async function getTeamMember(userId: string, teamId: string) {
  const space = spaceOf(userId)
  if (space && !space.reach.includes(teamId)) return undefined
  const db = await getDb()
  const [member] = await db
    .select({
      userId: teamMembers.userId,
      teamId: teamMembers.teamId,
      role: teamMembers.role,
    })
    .from(teamMembers)
    .where(
      and(
        eq(teamMembers.teamId, teamId),
        eq(teamMembers.userId, userId)
      )
    )
    .limit(1)
  if (member) return member
  // #EXP-1720: a personal team has no team_members row; its owner is its one
  // member, never its owner role (no settings, invites or billing there).
  const [personal] = await db
    .select({ id: teams.id })
    .from(teams)
    .where(and(eq(teams.id, teamId), eq(teams.ownerId, userId), eq(teams.kind, `personal`)))
    .limit(1)
  return personal ? { userId, teamId, role: `member` as TeamRole } : undefined
}

export async function assertTeamMember(
  userId: string,
  teamId: string,
  requiredRoles?: TeamRole[]
) {
  const member = await getTeamMember(userId, teamId)
  assertTeamAccess(member, requiredRoles)
  return member
}

export async function assertTeamOwner(
  userId: string,
  teamId: string
) {
  return assertTeamMember(userId, teamId, [`owner`])
}

// Subject-side membership validation for issue assignment. Unlike
// assertTeamMember (ACTOR authorization -> FORBIDDEN), an invalid
// assignee is bad INPUT -> BAD_REQUEST. Without this check any member could
// push-notify and auto-subscribe arbitrary users of the instance by assigning
// them issues in teams they don't belong to (cross-tenant notification
// injection). The message is identical for "user does not exist" and "user is
// not a member" so the endpoint cannot be used to enumerate account ids.
export async function assertAssigneeInTeam(
  assigneeId: string,
  teamId: string
): Promise<void> {
  const member = await getTeamMember(assigneeId, teamId)
  if (!member) {
    throw new TRPCError({
      code: `BAD_REQUEST`,
      message: `Assignee must be a member of this team`,
    })
  }
}

// EXP-50: solo-team default assignment. Returns the user id of the
// team's only human (non-agent) member, or null when the team has
// zero or two-plus members.
export async function getSoleHumanMemberId(
  teamId: string
): Promise<string | null> {
  const db = await getDb()
  const rows = await db
    .select({ userId: teamMembers.userId })
    .from(teamMembers)
    .where(eq(teamMembers.teamId, teamId))
    .limit(2)
  return rows.length === 1 ? rows[0].userId : null
}

export async function getBoardTeamId(boardId: string) {
  const db = await getDb()
  const [board] = await db
    .select({
      id: boards.id,
      teamId: boards.teamId,
    })
    .from(boards)
    // Trashed and archived boards 404 for every member mutation
    // (issues.create, boards.update/setRepository via assertBoardMember,
    // widgets retarget, MCP boards_get). The restore/unarchive paths use a
    // direct select, not this helper.
    .where(and(eq(boards.id, boardId), boardVisible()))
    .limit(1)

  if (!board) {
    throw new TRPCError({
      code: `NOT_FOUND`,
      message: `Board not found`,
    })
  }

  return board
}

export async function assertBoardMember(
  userId: string,
  boardId: string,
  requiredRoles?: TeamRole[]
) {
  const board = await getBoardTeamId(boardId)
  await assertTeamMember(userId, board.teamId, requiredRoles)
  return board
}

// #EXP-1797: a trashed issue (its own deleted_at) 404s like a trashed
// board's; only the trash's own procedures (restore, purge) pass
// `includeTrashed`.
export async function getIssueTeamContext(
  issueId: string,
  opts?: { includeTrashed?: boolean }
) {
  const db = await getDb()
  const [issueContext] = await db
    .select({
      issueId: issues.id,
      boardId: issues.boardId,
      teamId: boards.teamId,
    })
    .from(issues)
    .innerJoin(boards, eq(issues.boardId, boards.id))
    // Trashed or archived board ⇒ its issues 404 for all
    // issue/comment/label/subscribe reads + mutations (restored automatically
    // on restore/unarchive).
    .where(
      and(
        eq(issues.id, issueId),
        boardVisible(),
        opts?.includeTrashed ? undefined : isNull(issues.deletedAt)
      )
    )
    .limit(1)

  if (!issueContext) {
    throw new TRPCError({
      code: `NOT_FOUND`,
      message: `Issue not found`,
    })
  }

  return issueContext
}

export async function getAttachmentTeamContext(attachmentId: string) {
  const db = await getDb()
  const [attachmentContext] = await db
    .select({
      attachmentId: attachments.id,
      issueId: attachments.issueId,
      commentId: attachments.commentId,
      storageKey: attachments.storageKey,
      posterStorageKey: attachments.posterStorageKey,
      durationMs: attachments.durationMs,
      teamId: boards.teamId,
      boardId: issues.boardId,
      contentType: attachments.contentType,
      filename: attachments.filename,
      sizeBytes: attachments.sizeBytes,
      sweptAt: attachments.sweptAt,
    })
    .from(attachments)
    .innerJoin(issues, eq(attachments.issueId, issues.id))
    .innerJoin(boards, eq(issues.boardId, boards.id))
    // Trashed or archived board ⇒ block attachment byte reads for as long as
    // it stays hidden (restored automatically on restore/unarchive).
    .where(and(eq(attachments.id, attachmentId), boardVisible(), isNull(issues.deletedAt)))
    .limit(1)

  if (!attachmentContext) {
    throw new TRPCError({
      code: `NOT_FOUND`,
      message: `Attachment not found`,
    })
  }

  return attachmentContext
}

// EXP-878: an attachment owned by an issue DRAFT (`attachments.draft_id`).
// Served by the same /api/attachments/{id} read route — the eager draft
// upload writes final URLs straight into the composing description, so the
// bytes have to be readable before the issue exists. No board, so no
// trash/archive predicate; team membership is the whole gate (the same
// decision the issue rows get once the draft is created).
export async function getDraftAttachmentTeamContext(attachmentId: string) {
  const db = await getDb()
  const [attachmentContext] = await db
    .select({
      attachmentId: attachments.id,
      draftId: attachments.draftId,
      storageKey: attachments.storageKey,
      posterStorageKey: attachments.posterStorageKey,
      durationMs: attachments.durationMs,
      teamId: issueDrafts.teamId,
      contentType: attachments.contentType,
      filename: attachments.filename,
      sizeBytes: attachments.sizeBytes,
    })
    .from(attachments)
    .innerJoin(issueDrafts, eq(attachments.draftId, issueDrafts.id))
    .where(eq(attachments.id, attachmentId))
    .limit(1)

  if (!attachmentContext) {
    throw new TRPCError({
      code: `NOT_FOUND`,
      message: `Attachment not found`,
    })
  }

  return attachmentContext
}

// EXP-1291: a conversation file or Guide picture — a team-scoped
// `attachments` row owned by no issue and no draft (a sent message's file
// carries `message_id`; a Guide picture and an unsent upload carry nothing).
// Served by the same /api/attachments/{id} read route as issue attachments.
// No board, so no trash/archive predicate; the read route gates on team
// membership plus, for a message's file, the message's session visibility
// (`messageShared` / `messageOwnerId`: a private session's files are its
// starter's alone).
export async function getSessionAttachmentTeamContext(attachmentId: string) {
  const db = await getDb()
  const [attachmentContext] = await db
    .select({
      attachmentId: attachments.id,
      storageKey: attachments.storageKey,
      posterStorageKey: attachments.posterStorageKey,
      durationMs: attachments.durationMs,
      teamId: attachments.teamId,
      contentType: attachments.contentType,
      filename: attachments.filename,
      sizeBytes: attachments.sizeBytes,
      messageId: attachments.messageId,
      messageShared: messages.shared,
      messageOwnerId: messages.ownerId,
      // VAPP-221: an app's record file (its app's access applies).
      appId: attachments.appId,
      // #EXP-2969: a file its sender encrypted; unsent, it is the uploader's alone.
      sealed: attachments.sealed,
      uploaderId: attachments.uploaderId,
      // #EDE-69: an Assistant's voice clip: its owner.
      voiceOwnerId: agents.ownerId,
    })
    .from(attachments)
    .leftJoin(messages, eq(messages.id, attachments.messageId))
    .leftJoin(
      agents,
      and(
        isNull(attachments.messageId),
        eq(agents.teamId, attachments.teamId),
        eq(agents.role, `assistant`),
        sql`${agents.voice}->>'clipId' = ${attachments.id}::text`
      )
    )
    .where(
      and(
        eq(attachments.id, attachmentId),
        isNull(attachments.issueId),
        isNull(attachments.draftId),
        isNull(attachments.removingAt)
      )
    )
    .limit(1)

  // #EXP-2161: through a member space, a message's file of its own trees only.
  const space = currentSpace()
  const outside = space && attachmentContext && !(await import(`@/lib/spaces/shapes`).then((m) => m.attachmentInSpace(db, space, attachmentContext)))
  if (!attachmentContext || outside) {
    throw new TRPCError({
      code: `NOT_FOUND`,
      message: `Attachment not found`,
    })
  }

  return attachmentContext
}

/** A conversation's or app's file for this member of its team: a private
 *  session's is its starter's alone, an unsent encrypted one its uploader's
 *  (#EXP-2969), an Assistant's voice clip its owner's (#EDE-69), an app's
 *  follows the member's access to the app (VAPP-221). NOT_FOUND otherwise,
 *  no existence oracle. */
export async function assertSessionAttachmentReadable(
  attachment: Awaited<ReturnType<typeof getSessionAttachmentTeamContext>>,
  userId: string
): Promise<void> {
  const access = async (appId: string) => (await import(`@/lib/apps/records-service`)).appAccessLevel(await getDb(), appId, userId)
  const hidden =
    (attachment.messageId && !attachment.messageShared && attachment.messageOwnerId !== userId) ||
    (attachment.sealed && !attachment.messageId && attachment.uploaderId !== userId) ||
    (attachment.voiceOwnerId && attachment.voiceOwnerId !== userId) ||
    (attachment.appId && (await access(attachment.appId)) === `none`)
  if (hidden) throw new TRPCError({ code: `NOT_FOUND`, message: `Attachment not found` })
}

export async function getTeamById(teamId: string) {
  const db = await getDb()
  const [team] = await db
    .select({
      id: teams.id,
    })
    .from(teams)
    .where(eq(teams.id, teamId))
    .limit(1)
  return team
}

export function assertMatchingTeamIds(
  issueTeamId: string | undefined,
  labelTeamId: string | undefined
) {
  if (!issueTeamId || !labelTeamId) {
    throw new TRPCError({
      code: `NOT_FOUND`,
      message: `Missing issue or label team`,
    })
  }

  if (issueTeamId !== labelTeamId) {
    throw new TRPCError({
      code: `FORBIDDEN`,
      message: `Issue and label must belong to the same team`,
    })
  }
}
