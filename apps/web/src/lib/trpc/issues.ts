import { TRPCError } from "@trpc/server"
import { scheduleIssueEmbedding } from "@/lib/issue-embeddings/recompute"
import { z } from "zod"
import { router, authedProcedure, generateTxId, type Context } from "@/lib/trpc"
import {
  attachments,
  issueDrafts,
  issues,
  issueLabels,
  issueStatuses,
  labels,
  boards,
  teams,
} from "@/db/schema"
import { and, eq, inArray, isNull } from "drizzle-orm"
import {
  resolveTeamAccess,
  assertAssigneeInTeam,
  assertIssueAccess,
  assertTeamMember,
  getBoardTeamId,
  getIssueTeamContext,
  getSoleHumanMemberId,
} from "@/lib/team-membership"
import { boardVisible, issueVisible } from "@/lib/board-visibility"
import {
  listTrashedIssues,
  purgeIssueInTx,
  restoreIssueInTx,
  trashIssuesInTx,
} from "@/lib/issue-trash"
import { resolveIssueLink, resolveIssueReference } from "@/lib/issue-resolver"
import {
  ISSUE_MOVE_REFUSALS,
  allocateIssueNumber,
  applyCrossTeamMove,
  movedPeopleSnapshot,
  issueMovePreview,
  loadIssueMove,
  peekNextIssueNumber,
  repointIssueChildren,
} from "@/lib/issue-move"
import { issueWireColumns } from "@/lib/issue-columns"
import { recordConversionEvent } from "@/lib/conversion/events"
import { searchIssues } from "@/lib/issue-embeddings/search"
import { applyStatusDerivations } from "@/lib/status-derivations"
import {
  CATEGORY_ANCHOR,
  dateOnlySchema,
  getIssueDescriptionText,
  issueDescriptionSchema,
  issueEstimateSchema,
  issuePrioritySchema,
  type IssueStatus,
  issueStatusSchema,
  SESSIONS_SEND_MAX_ATTACHMENTS,
} from "@/lib/domain"
import {
  canonicalizeMarkdownImageUrls,
  extractAttachmentIdsFromDescription,
  hasMarkdownImages,
} from "@/lib/storage/issue-attachments"
import {
  deleteStorageObjects,
} from "@/lib/storage/issue-attachment-cleanup"
import {
  fireAndForgetAssignmentNotify,
  fireAndForgetIssueMentionNotify,
  fireAndForgetReporterResolution,
  fireAndForgetStatusChangeNotify,
} from "@/lib/integrations/notifications"
import { resolveMentions } from "@/lib/integrations/mentions"
import { ensureSubscribed } from "@/lib/integrations/subscriptions"
import { recordIssueEvent } from "@/lib/integrations/activity"
import { emitIssueUpdatedInTx } from "@/lib/events"
import { assertAgentInTeam, onIssueAssignedInTx } from "@/lib/agents/assignment"
import { loadSessionForUser } from "@/lib/sessions/access"
import { goneFileIds, withGoneFilesLine } from "@/lib/sessions/gone-files"
import { linkIssues } from "@/lib/sessions/issues"
import {
  eventOrigin,
  type IssueEventOrigin,
} from "@/lib/integrations/event-origin"
import {
  canonicalizeRelation,
  insertRelationInTx,
  loadIssueRelations,
  syncDuplicateMirror,
  syncReferenceRelations,
} from "@/lib/issue-relations"

type Tx = Parameters<
  // eslint-disable-next-line quotes
  Parameters<typeof import("@/db/connection").db.transaction>[0]
>[0]

// A status move (EXP-314): ids + display-name snapshots let clients render
// custom statuses without a lookup that may no longer resolve. The anchor
// enums feed the notification pipeline and enum-keyed subsystems in-process;
// since EXP-544 they are no longer duplicated into the event payload (old
// event ROWS still carry {from,to} and clients keep their read fallback).
interface StatusChange {
  from: string
  to: string
  fromStatusId: string | null
  toStatusId: string | null
  fromName: string | null
  toName: string | null
}

// EXP-314: resolve a client's {status?, statusId?} write into the dual-write
// form. statusId (new clients) loads the team's issue_statuses row and
// derives the builtin ANCHOR enum — builtins anchor to their own key (the
// in_review builtin is why category alone isn't enough), customs to
// CATEGORY_ANCHOR. A bare enum (old clients, MCP, pr-sync callers) passes
// through untouched: the populate_issue_status_id trigger re-anchors
// status_id for it, so this path and the trigger can never disagree.
// Duplicate-category rows are rejected — the duplicate flow stays on the
// enum + duplicateOfId lockstep (pairing invariant).
async function resolveStatusWrite(
  db: Context[`db`] | Tx,
  teamId: string,
  input: { status?: IssueStatus; statusId?: string }
): Promise<{ status?: IssueStatus; statusId?: string }> {
  if (input.statusId === undefined) {
    return input.status !== undefined ? { status: input.status } : {}
  }
  const [row] = await db
    .select({
      id: issueStatuses.id,
      teamId: issueStatuses.teamId,
      category: issueStatuses.category,
      builtinKey: issueStatuses.builtinKey,
    })
    .from(issueStatuses)
    .where(eq(issueStatuses.id, input.statusId))
    .limit(1)
  if (!row || row.teamId !== teamId) {
    throw new TRPCError({
      code: `BAD_REQUEST`,
      message: `Status must belong to the issue's team`,
    })
  }
  if (row.category === `duplicate`) {
    throw new TRPCError({
      code: `BAD_REQUEST`,
      message: `Duplicate requires a canonical issue`,
    })
  }
  return {
    status: row.builtinKey ?? CATEGORY_ANCHOR[row.category],
    statusId: row.id,
  }
}

// Status-derived column management moved to lib/status-derivations.ts
// (EXP-319): shared with statuses.delete AND pr-sync's automation writer,
// which cannot import this module (issues.ts already imports pr-sync).

// The per-issue write core shared by update and bulkUpdate: persists
// setValues, records status/assignee activity events (comparing the FINAL
// persisted values), and auto-subscribes a new assignee. Post-commit side
// effects (notification fan-out) are returned to the caller — never executed
// inside the transaction.
async function finalizeIssueUpdateInTx(
  tx: Tx,
  args: {
    issueId: string
    teamId: string
    actorUserId: string
    current: {
      status: string
      statusId: string | null
      boardId: string
      title: string
      priority: string
      assigneeId: string | null
      // #EXP-1383: an agent assignee (exclusive with assigneeId).
      assigneeAgentId: string | null
      // EXP-630: story points, for the estimate_changed event.
      estimate: number | null
      // EXP-736: the from-side of the issue_relations duplicate mirror. Both
      // callers already read it for applyStatusDerivations.
      duplicateOfId: string | null
      // #EXP-2677: the `issue.updated` diff covers the fields read here
      // (description only where the caller reads it).
      description?: string | null
      dueDate: string | Date | null
      sortOrder: number
    }
    setValues: Record<string, unknown>
    // FEED-87: stamped on every event this write records.
    origin: IssueEventOrigin
  }
): Promise<{
  issue: typeof issues.$inferSelect
  statusChange: StatusChange | null
  previousAssigneeId: string | null
} | null> {
  const { issueId, teamId, actorUserId, current, setValues, origin } = args

  const [issue] = await tx
    .update(issues)
    .set(setValues)
    .where(eq(issues.id, issueId))
    .returning()
  if (!issue) {
    // Hard-deleted between the caller's eligibility read and this UPDATE —
    // signal "row gone" instead of crashing the whole batch.
    return null
  }

  // EXP-736: the duplicate relation row is a dual-write of duplicate_of_id, so
  // it is reconciled from the PERSISTED value — a status move off 'duplicate'
  // clears the column through applyStatusDerivations without ever naming it.
  await syncDuplicateMirror(tx, {
    issueId,
    teamId,
    actorUserId,
    previousDuplicateOfId: current.duplicateOfId,
    nextDuplicateOfId: issue.duplicateOfId,
  })

  let statusChange: StatusChange | null = null
  // Compare the (anchor, statusId) PAIR — a move between two custom statuses
  // of the same category keeps the anchor enum stable and would otherwise
  // record no event and fire no notification (EXP-314). issue.statusId is the
  // post-trigger value, so enum-only writes compare their re-anchored row.
  if (current.status !== issue.status || current.statusId !== issue.statusId) {
    const nameIds = [current.statusId, issue.statusId].filter(
      (v): v is string => v != null
    )
    const nameRows = nameIds.length
      ? await tx
          .select({ id: issueStatuses.id, name: issueStatuses.name })
          .from(issueStatuses)
          .where(inArray(issueStatuses.id, nameIds))
      : []
    const nameById = new Map(nameRows.map((row) => [row.id, row.name]))
    statusChange = {
      from: current.status,
      to: issue.status,
      fromStatusId: current.statusId ?? null,
      toStatusId: issue.statusId ?? null,
      // Display-name snapshots for the timeline; a missing row (deleted
      // status, pre-backfill NULL) leaves null and renderers fall back to
      // munging the anchor enum — old event rows keep rendering unchanged.
      fromName: (current.statusId && nameById.get(current.statusId)) || null,
      toName: (issue.statusId && nameById.get(issue.statusId)) || null,
    }
    await recordIssueEvent(tx, {
      issueId,
      teamId,
      actorUserId,
      origin,
      deferUpdated: true,
      type: `status_changed`,
      payload: {
        fromStatusId: statusChange.fromStatusId,
        toStatusId: statusChange.toStatusId,
        fromName: statusChange.fromName,
        toName: statusChange.toName,
      },
    })
  }
  const fromAgentId = current.assigneeAgentId ?? null
  const toAgentId = issue.assigneeAgentId ?? null
  if (current.assigneeId !== issue.assigneeId || fromAgentId !== toAgentId) {
    // #EXP-1383: from/to stay the user ids; the agent side rides
    // fromAgentId/toAgentId (recordIssueEvent emits `issue.assigned` and
    // nudges an agent assignee).
    await recordIssueEvent(tx, {
      issueId,
      teamId,
      actorUserId,
      origin,
      deferUpdated: true,
      type: `assignee_changed`,
      payload: {
        from: current.assigneeId,
        to: issue.assigneeId,
        fromAgentId,
        toAgentId,
      },
    })
    if (issue.assigneeId) {
      await ensureSubscribed(tx, {
        issueId,
        userId: issue.assigneeId,
        teamId,
        source: `assignee`,
      })
    }
  }
  // EXP-530: the ONE priority-change detection point — update, bulkUpdate and
  // the MCP tools all funnel through here. Fires no notifications (deliberate,
  // like label events); exists for timelines + automation event triggers.
  if (current.priority !== issue.priority) {
    await recordIssueEvent(tx, {
      issueId,
      teamId,
      actorUserId,
      origin,
      deferUpdated: true,
      type: `priority_changed`,
      payload: { from: current.priority, to: issue.priority },
    })
  }
  // EXP-630: estimates follow the priority pattern — a timeline row, no
  // notification, no fold (the natives render it as a plain line).
  if (current.estimate !== issue.estimate) {
    await recordIssueEvent(tx, {
      issueId,
      teamId,
      actorUserId,
      origin,
      deferUpdated: true,
      type: `estimate_changed`,
      payload: { from: current.estimate, to: issue.estimate },
    })
  }
  // FEED-87: renames — a timeline row (folds like priority), no
  // notification; exponential_issues_activity reads it for field history.
  if (current.title !== issue.title) {
    await recordIssueEvent(tx, {
      issueId,
      teamId,
      actorUserId,
      origin,
      deferUpdated: true,
      type: `title_changed`,
      payload: { from: current.title, to: issue.title },
    })
  }

  // #EXP-2677: the write's ONE `issue.updated`, over the fields the caller
  // read before it (its locked `current`).
  const before: Record<string, unknown> = { ...current }
  const after = Object.fromEntries(
    Object.keys(before).map((key) => [key, (issue as Record<string, unknown>)[key]])
  )
  await emitIssueUpdatedInTx(tx, {
    issueId,
    teamId,
    before,
    after,
    emittedBy: origin.sessionId ? { sessionId: origin.sessionId } : { userId: actorUserId },
  })

  return {
    issue,
    statusChange,
    previousAssigneeId: current.assigneeId,
  }
}

// #EXP-2255: the columns a move reads off the issue (IssueMoveSource).
const moveSourceColumns = {
  id: issues.id,
  boardId: issues.boardId,
  teamId: issues.teamId,
  number: issues.number,
  identifier: issues.identifier,
  status: issues.status,
  statusId: issues.statusId,
  assigneeId: issues.assigneeId,
  assigneeAgentId: issues.assigneeAgentId,
  duplicateOfId: issues.duplicateOfId,
}

// #EXP-2255 (issue-move.json WHO): write on the issue's team, create_issue on
// the target's — a member of both teams. The target board 404s when trashed
// or archived (an issue never moves into the trash).
async function assertMoveAccess(
  userId: string,
  issueId: string,
  boardId: string,
  opts?: { allowSameBoard?: boolean }
) {
  const issueContext = await assertIssueAccess(userId, issueId, `write`)
  if (!opts?.allowSameBoard && issueContext.boardId === boardId) {
    throw new TRPCError({ code: `BAD_REQUEST`, message: ISSUE_MOVE_REFUSALS.sameBoard })
  }
  const targetBoard = await getBoardTeamId(boardId)
  const crossTeam = targetBoard.teamId !== issueContext.teamId
  if (crossTeam) {
    try {
      await resolveTeamAccess(userId, targetBoard.teamId, `create_issue`)
    } catch (error) {
      if (error instanceof TRPCError && error.code === `FORBIDDEN`) {
        throw new TRPCError({ code: `FORBIDDEN`, message: ISSUE_MOVE_REFUSALS.notMember })
      }
      throw error
    }
  }
  return { issueContext, targetBoard, crossTeam }
}

export const issuesRouter = router({
  create: authedProcedure
    .input(
      z
        .object({
          boardId: z.string().uuid(),
          title: z.string().min(1).max(500),
          status: issueStatusSchema.optional(),
          // EXP-314: a team status row id — the precise-status alternative to
          // the anchor enum (resolveStatusWrite derives the enum from it).
          statusId: z.string().uuid().optional(),
          priority: issuePrioritySchema.optional(),
          assigneeId: z.string().nullable().optional(),
          // #EXP-1383: a team agent as the assignee (exclusive with
          // assigneeId).
          assigneeAgentId: z.string().uuid().nullable().optional(),
          description: issueDescriptionSchema.optional(),
          dueDate: dateOnlySchema.nullable().optional(),
          // EXP-630: story points (null = not estimated).
          estimate: issueEstimateSchema.nullable().optional(),
          labelIds: z.array(z.string().uuid()).optional(),
          // EXP-760: file the issue as a sub-issue of `parentId` in the same
          // transaction (the inline sub-issue composer, MCP issues_create).
          parentId: z.string().uuid().optional(),
          // EXP-878: the issue DRAFT this create consumes. Its attachments
          // are reparented onto the new issue and the draft row is deleted,
          // all under this mutation's txId.
          draftId: z.string().uuid().optional(),
          // EXP-1291: file the issue straight into this session's chat
          // (its root: the chat page's "new issue", MCP issues_create),
          // linked in the create transaction. Must be the board's team's.
          sessionId: z.string().uuid().optional(),
          // #EXP-2696 (new-composer.json): the New composer's EARLY uploads
          // (owner-less rows of the board's team the caller uploaded, the
          // `sessions.send` kind) are claimed as the issue's Files in the
          // create transaction; any other id refuses the create.
          attachmentIds: z.array(z.string().uuid()).max(SESSIONS_SEND_MAX_ATTACHMENTS).optional(),
        })
        // A brand-new issue has nothing to dedupe, and create has no canonical
        // issue to pair with — status='duplicate' + duplicateOfId=null breaks
        // the pairing invariant every update path enforces (same refusal as
        // bulkUpdate). The statusId path rejects duplicate-category rows in
        // resolveStatusWrite.
        .refine((i) => i.status !== `duplicate`, {
          message: `Duplicate requires a canonical issue. Create the issue first, then mark it.`,
        })
        .refine((i) => i.status === undefined || i.statusId === undefined, {
          message: `Pass status or statusId, not both`,
        })
        .refine((i) => i.assigneeId == null || i.assigneeAgentId == null, {
          message: `Pass assigneeId or assigneeAgentId, not both`,
        })
    )
    .mutation(async ({ ctx, input }) => {
      const board = await getBoardTeamId(input.boardId)
      await resolveTeamAccess(ctx.session.user.id, board.teamId, `create_issue`)

      // The assignee is INPUT, not the actor — validate it against the
      // issue's team or any member could push-notify arbitrary users.
      if (input.assigneeId != null) {
        await assertAssigneeInTeam(input.assigneeId, board.teamId)
      }
      if (input.assigneeAgentId != null) {
        await assertAgentInTeam(ctx.db, input.assigneeAgentId, board.teamId, ctx.session.user.id)
      }
      const assigneeAgentId = input.assigneeAgentId ?? null
      // #EXP-1383: the acting agent (its session's root agent), resolved
      // once for the creator stamp and every event this create records.
      const origin = await eventOrigin(ctx)

      // EXP-50: in a solo team (exactly one human member) an unassigned
      // issue can only ever be theirs — default-assign that member. An
      // explicit assignee (validated above) always wins; multi-member
      // teams keep the unassigned default.
      const assigneeId = assigneeAgentId
        ? null
        : (input.assigneeId ?? (await getSoleHumanMemberId(board.teamId)))

      // EXP-878: creating FROM a draft relaxes the "no images before the
      // issue exists" rule — it only ever existed because there was no row
      // to hang an upload off. A draft IS that row: its uploads are eager, so
      // the description arrives carrying final `/api/attachments/{id}` URLs
      // and create merely adopts the attachment rows. Every image must still
      // be one of THIS draft's, or the adopted body would embed bytes it does
      // not own.
      let draftDescription: string | null = null
      // Does a row for that id actually exist, AND is it the caller's? The
      // client mints the draft id when it opens the dialog, so a plain create
      // that never triggered an eager upload legitimately carries an id with
      // no row behind it — that is "nothing to reparent, nothing to delete",
      // not an error. The same lookup is what keeps the reparent honest: it
      // is user-scoped, so a GUESSED id belonging to someone else reads as
      // absent here and can never have its attachments stolen below.
      let draftOwned = false
      // EXP-1291: the session (chat) a "New issue in this chat" draft
      // files into.
      let draftSessionId: string | null = null
      if (input.draftId) {
        const [draft] = await ctx.db
          .select({
            id: issueDrafts.id,
            teamId: issueDrafts.teamId,
            sessionId: issueDrafts.sessionId,
          })
          .from(issueDrafts)
          .where(
            and(
              eq(issueDrafts.id, input.draftId),
              eq(issueDrafts.userId, ctx.session.user.id)
            )
          )
          .limit(1)
        draftOwned = draft != null
        draftSessionId = draft?.sessionId ?? null
        // A draft is opened ON a board, so it carries that board's team. The
        // create must land in the same team: the reparent below would
        // otherwise carry its attachments (and their storage quota) across a
        // team boundary on the strength of a client-supplied boardId.
        if (draft && draft.teamId !== board.teamId) {
          throw new TRPCError({
            code: `BAD_REQUEST`,
            message: `The draft belongs to a different team`,
          })
        }

        const origin = ctx.request.url
        const { attachmentIds, invalidUrls } =
          extractAttachmentIdsFromDescription(input.description ?? ``, origin)
        let ownedCount = 0
        // Ownership is only provable through the caller's OWN draft row. With
        // no such row the named id is either unwritten (nothing was ever
        // uploaded, so no image can legitimately be embedded) or somebody
        // else's draft, and either way every attachment id is refused: the
        // probe below is keyed on draft_id alone, so it must not run
        // unowned.
        if (attachmentIds.length > 0 && draftOwned) {
          const owned = await ctx.db
            .select({ id: attachments.id })
            .from(attachments)
            .where(
              and(
                eq(attachments.draftId, input.draftId),
                inArray(attachments.id, attachmentIds)
              )
            )
          ownedCount = owned.length
        }
        if (invalidUrls.length > 0 || ownedCount !== attachmentIds.length) {
          throw new TRPCError({
            code: `BAD_REQUEST`,
            message: `Images can only be added after the issue is created`,
          })
        }
        draftDescription = canonicalizeMarkdownImageUrls(
          input.description ?? ``,
          origin
        )
      } else if (input.description && hasMarkdownImages(input.description)) {
        throw new TRPCError({
          code: `BAD_REQUEST`,
          message: `Images can only be added after the issue is created`,
        })
      }

      // The parent must be a visible issue of the SAME team — the gate
      // relations.create applies, checked before the transaction opens.
      if (input.parentId) {
        const [parent] = await ctx.db
          .select({ teamId: boards.teamId })
          .from(issues)
          .innerJoin(boards, eq(boards.id, issues.boardId))
          .where(and(eq(issues.id, input.parentId), boardVisible(), issueVisible()))
          .limit(1)
        if (!parent || parent.teamId !== board.teamId) {
          throw new TRPCError({
            code: `BAD_REQUEST`,
            message: `The parent issue must be in the same team`,
          })
        }
      }

      // EXP-1291: the chat (the session's root) must be the issue's team's
      // and visible to the caller — checked before the transaction opens
      // like the parent, so a refusal leaves no issue. An explicit
      // `sessionId` wins; else the consumed draft's own session, under the
      // same rule — but one that vanished since the draft was written is
      // simply no link: a stale draft never fails its create.
      // NEW-1: the named session HOLDS the new issue (a row on it).
      const chatRootOf = async (sessionId: string) => {
        try {
          const session = await loadSessionForUser(ctx.session.user.id, sessionId)
          return session.teamId === board.teamId ? session.id : null
        } catch {
          return null
        }
      }
      let linkRootId: string | null = null
      if (input.sessionId) {
        linkRootId = await chatRootOf(input.sessionId)
        if (!linkRootId) {
          throw new TRPCError({
            code: `BAD_REQUEST`,
            message: `The chat must be in the same team`,
          })
        }
      } else if (draftOwned && draftSessionId) {
        linkRootId = await chatRootOf(draftSessionId)
      }

      const statusWrite = await resolveStatusWrite(ctx.db, board.teamId, input)
      const status = statusWrite.status ?? `backlog`
      // Born-terminal issues get the same completedAt the update path stamps
      // on a transition into done/cancelled — the done group sorts on it.
      // Anchor-keyed, so a custom completed/cancelled statusId counts too.
      const completedAt =
        status === `done` || status === `cancelled` ? new Date() : null
      const description = draftDescription ?? input.description ?? null

      const result = await ctx.db.transaction(async (tx) => {
        const txId = await generateTxId(tx)
        // A composer left open past its files' time still files the issue.
        const goneUploads = await goneFileIds(tx, input.attachmentIds ?? [], ctx.session.user.id)
        const uploadIds = (input.attachmentIds ?? []).filter((id) => !goneUploads.has(id))
        const [issue] = await tx
          .insert(issues)
          .values({
            boardId: input.boardId,
            // populate_issue_board_context overwrites with board-derived
            // truth; passed to satisfy the NOT NULL insert contract.
            teamId: board.teamId,
            title: input.title,
            status,
            // Omitted for enum/default writes — populate_issue_status_id
            // derives the team's builtin row.
            statusId: statusWrite.statusId,
            priority: input.priority ?? `none`,
            assigneeId,
            assigneeAgentId,
            description: goneUploads.size > 0 ? withGoneFilesLine(description, goneUploads.size) : description,
            dueDate: input.dueDate ?? null,
            estimate: input.estimate ?? null,
            completedAt,
            // EXP-1231: the draft this create CONSUMES (its row goes below),
            // synced so a page still showing it elsewhere lands here.
            draftId: input.draftId && draftOwned ? input.draftId : null,
            // VAPP-229: an app's tool (the broker's server context) = "via <app>".
            viaAppId: ctx.viaAppId ?? null,
            creatorId: ctx.session.user.id,
            creatorAgentId: origin.agentId ?? null,
          })
          .returning()

        // EXP-878: adopt the draft. EVERY draft-owned row moves (inline
        // images and plain files alike) — writing board_id lets
        // populate_attachment_board_id derive the board mirrors exactly like
        // issues.move does. The draft row goes LAST: deleting it first would
        // cascade the attachments away before they were reparented.
        if (input.draftId && draftOwned) {
          await tx
            .update(attachments)
            .set({
              issueId: issue.id,
              boardId: issue.boardId,
              // The trigger derives it from the board too; written explicitly
              // so a reparent can never leave the draft's team_id behind.
              teamId: board.teamId,
              draftId: null,
            })
            .where(eq(attachments.draftId, input.draftId))
          await tx
            .delete(issueDrafts)
            .where(
              and(
                eq(issueDrafts.id, input.draftId),
                eq(issueDrafts.userId, ctx.session.user.id)
              )
            )
        }

        // #EXP-2696: the composer's early uploads become the issue's Files.
        if (uploadIds.length > 0) {
          await claimUploadsAsIssueFilesInTx(tx, {
            ids: uploadIds,
            issueId: issue.id,
            boardId: issue.boardId,
            teamId: board.teamId,
            uploaderId: ctx.session.user.id,
          })
        }

        if (input.labelIds && input.labelIds.length > 0) {
          const labelRows = await tx
            .select({ id: labels.id, teamId: labels.teamId })
            .from(labels)
            .where(inArray(labels.id, input.labelIds))

          const wrongTeam = labelRows.find(
            (label) => label.teamId !== board.teamId
          )
          if (wrongTeam || labelRows.length !== input.labelIds.length) {
            throw new TRPCError({
              code: `BAD_REQUEST`,
              message: `Labels must belong to the same team as the board`,
            })
          }

          await tx.insert(issueLabels).values(
            input.labelIds.map((labelId) => ({
              issueId: issue.id,
              labelId,
              teamId: board.teamId,
              boardId: input.boardId,
            }))
          )
        }

        // EXP-530: `created` event — timeline-suppressed on every client, it
        // exists so automation event triggers can watch inserts. Payload
        // carries priority/status/source so trigger filters never join.
        await recordIssueEvent(tx, {
          issueId: issue.id,
          teamId: board.teamId,
          actorUserId: ctx.session.user.id,
          origin,
          type: `created`,
          payload: {
            status: issue.status,
            statusId: issue.statusId,
            priority: issue.priority,
            source: issue.source,
          },
        })

        // Auto-subscribe the creator (and assignee, if any) so they get inbox
        // activity. Agents are skipped inside ensureSubscribed.
        await ensureSubscribed(tx, {
          issueId: issue.id,
          userId: ctx.session.user.id,
          teamId: board.teamId,
          source: `creator`,
        })
        if (issue.assigneeId) {
          await ensureSubscribed(tx, {
            issueId: issue.id,
            userId: issue.assigneeId,
            teamId: board.teamId,
            source: `assignee`,
          })
        }
        // #EXP-1383: an EXPLICIT assignee (never the solo-team default) is an
        // assignment: `issue.assigned`, and an agent assignee's nudge.
        if (input.assigneeId != null || assigneeAgentId) {
          await onIssueAssignedInTx(tx, {
            issueId: issue.id,
            teamId: board.teamId,
            actorUserId: ctx.session.user.id,
            origin,
            assigneeId: issue.assigneeId,
            assigneeAgentId: issue.assigneeAgentId,
          })
        }

        // Description @mentions get the same treatment as comment mentions:
        // auto-subscribe here, issue_mention fan-out after commit.
        const mentionedUserIds = issue.description
          ? await resolveMentions(
              tx,
              getIssueDescriptionText(issue.description),
              board.teamId
            )
          : []
        for (const userId of mentionedUserIds) {
          await ensureSubscribed(tx, {
            issueId: issue.id,
            userId,
            teamId: board.teamId,
            source: `mention`,
          })
        }

        // EXP-736: `#IDENT` tokens in the description become `related` rows
        // with source='reference'. A new issue has no previous text, so this
        // only ever inserts.
        await syncReferenceRelations(tx, {
          issueId: issue.id,
          teamId: board.teamId,
          actorUserId: ctx.session.user.id,
          previousText: ``,
          nextText: issue.description
            ? getIssueDescriptionText(issue.description)
            : ``,
        })

        // EXP-760: the sub-issue link rides the create transaction, so the
        // relation row lands under the same txId the client awaits.
        if (input.parentId) {
          await insertRelationInTx(tx, {
            ...canonicalizeRelation(input.parentId, issue.id, `parent`),
            source: `user`,
            teamId: board.teamId,
            actorUserId: ctx.session.user.id,
          })
        }

        // The chat link rides the create transaction too; an agent's
        // create (MCP, `ctx.viaMcp`) is stamped `agent`, filed by its run.
        if (linkRootId) {
          await linkIssues(tx, {
            sessionId: linkRootId,
            issueIds: [issue.id],
            source: ctx.viaMcp ? `agent` : `user`,
            addedBy: ctx.session.user.id,
            addedBySessionId: origin.sessionId,
            filed: true,
          })
        }

        return { issue, txId, mentionedUserIds }
      })

      // Activation signal (EXP-362), POST-COMMIT on the global handle — never
      // inside the transaction above: recordConversionEvent swallows errors,
      // so a non-conflict insert failure (deadlock, dropped connection) would
      // poison the tx and turn the following COMMIT into a silent ROLLBACK.
      // The once-per-user partial unique index turns every issue after the
      // first into a free conflict-skip, so this hot path never reads before
      // writing; a crash between commit and record just drops one row.
      await recordConversionEvent(ctx.db, {
        name: `first_issue_created`,
        userId: ctx.session.user.id,
        properties: { teamId: board.teamId },
      })

      fireAndForgetAssignmentNotify({
        issueId: result.issue.id,
        actorUserId: ctx.session.user.id,
        actorAgentId: origin.agentId ?? null,
        newAssigneeId: result.issue.assigneeId,
      })
      // The assignee already gets issue_assigned — don't double-ping them
      // for also being mentioned (same "mention wins once" stance as the
      // comment fan-out, with assignment as the stronger signal here).
      const mentionNotifyIds = result.mentionedUserIds.filter(
        (userId) => userId !== result.issue.assigneeId
      )
      if (mentionNotifyIds.length > 0) {
        fireAndForgetIssueMentionNotify({
          issueId: result.issue.id,
          actorUserId: ctx.session.user.id,
          actorAgentId: origin.agentId ?? null,
          mentionedUserIds: mentionNotifyIds,
        })
      }

      // #NEW-134: semantic search reads the new issue ~30 s from now.
      scheduleIssueEmbedding(result.issue.id)

      return result
    }),

  update: authedProcedure
    .input(
      z
        .object({
          // EXP-707: UUID or human identifier ("EXP-42"), like issues.get.
          id: z.string().trim().min(1).max(64),
          title: z.string().min(1).max(500).optional(),
          status: issueStatusSchema.optional(),
          // EXP-314: a team status row id — the precise-status alternative to
          // the anchor enum (resolveStatusWrite derives the enum from it).
          statusId: z.string().uuid().optional(),
          priority: issuePrioritySchema.optional(),
          assigneeId: z.string().nullable().optional(),
          // #EXP-1383: a team agent as the assignee; setting one clears the
          // other (null = unassign either).
          assigneeAgentId: z.string().uuid().nullable().optional(),
          description: issueDescriptionSchema.nullable().optional(),
          dueDate: dateOnlySchema.nullable().optional(),
          // EXP-630: story points; null clears.
          estimate: issueEstimateSchema.nullable().optional(),
          // Canonical issue this one duplicates. Kept in lockstep with the
          // 'duplicate' status inside the transaction below: marking forces
          // status='duplicate'; unmarking (null) restores backlog; moving to
          // any other status clears the link.
          duplicateOfId: z.string().uuid().nullable().optional(),
        })
        .refine((i) => i.status === undefined || i.statusId === undefined, {
          message: `Pass status or statusId, not both`,
        })
        // Marking a duplicate forces status='duplicate' — a simultaneous
        // precise statusId would write an inconsistent (status, statusId)
        // pair the trigger can't heal (both columns explicitly changed).
        // Unmarking (duplicateOfId: null) MAY combine with statusId.
        .refine((i) => i.statusId === undefined || i.duplicateOfId == null, {
          message: `Pass duplicateOfId or statusId, not both`,
        })
        .refine((i) => i.assigneeId == null || i.assigneeAgentId == null, {
          message: `Pass assigneeId or assigneeAgentId, not both`,
        })
    )
    .mutation(async ({ ctx, input }) => {
      const { id: idOrIdentifier, ...updates } = input
      const id = await resolveIssueReference(
        ctx.session.user.id,
        idOrIdentifier
      )

      const issueContext = await assertIssueAccess(
        ctx.session.user.id,
        id,
        `write`
      )

      // The assignee is INPUT, not the actor — validate it against the
      // issue's team or any member could push-notify arbitrary users.
      // null (unassign) and undefined (untouched) both skip the check.
      if (updates.assigneeId != null) {
        await assertAssigneeInTeam(updates.assigneeId, issueContext.teamId)
      }
      if (updates.assigneeAgentId != null) {
        await assertAgentInTeam(ctx.db, updates.assigneeAgentId, issueContext.teamId, ctx.session.user.id)
      }
      const origin = await eventOrigin(ctx)

      let previousAssigneeId: string | null = null
      let newlyMentionedUserIds: string[] = []
      const { issue, statusChange, txId } = await ctx.db.transaction(async (tx) => {
        const [currentIssue] = await tx
          .select({
            description: issues.description,
            status: issues.status,
            statusId: issues.statusId,
            boardId: issues.boardId,
            title: issues.title,
            priority: issues.priority,
            assigneeId: issues.assigneeId,
            assigneeAgentId: issues.assigneeAgentId,
            estimate: issues.estimate,
            duplicateOfId: issues.duplicateOfId,
            // #EXP-2677: the before side of the write's `issue.updated`.
            dueDate: issues.dueDate,
            sortOrder: issues.sortOrder,
          })
          .from(issues)
          .where(eq(issues.id, id))
          .limit(1)
          // FOR UPDATE serializes concurrent updates of the same issue so the
          // transition checks below (status events) never run against a stale
          // snapshot.
          .for(`update`)

        if (!currentIssue) {
          throw new TRPCError({
            code: `NOT_FOUND`,
            message: `Issue not found`,
          })
        }

        previousAssigneeId = currentIssue.assigneeId
        const setValues: Record<string, unknown> = { ...updates }
        // Replace the raw status inputs with the resolved dual-write pair —
        // a raw statusId must never reach drizzle unvalidated.
        delete setValues.status
        delete setValues.statusId
        // #EXP-1383: one assignee at a time (issues_single_assignee_check).
        // An explicit `assigneeId: null` WITHOUT `assigneeAgentId` is an old
        // client's Unassigned (it knows no agent assignees): it clears the
        // agent too.
        if (
          updates.assigneeId != null ||
          (updates.assigneeId === null && updates.assigneeAgentId === undefined)
        ) {
          setValues.assigneeAgentId = null
        }
        if (updates.assigneeAgentId != null) setValues.assigneeId = null
        const statusWrite = await resolveStatusWrite(
          tx,
          issueContext.teamId,
          updates
        )
        Object.assign(setValues, statusWrite)

        // A bare status='duplicate' write carries no canonical issue: allow it
        // only as a restatement for an already-linked row, never as a way to
        // mint an orphaned duplicate (clients render no canonical banner and
        // no unmark affordance without duplicateOfId).
        if (
          updates.status === `duplicate` &&
          updates.duplicateOfId === undefined &&
          currentIssue.duplicateOfId === null
        ) {
          throw new TRPCError({
            code: `BAD_REQUEST`,
            message: `Duplicate requires a canonical issue`,
          })
        }

        // Keep duplicateOfId and the 'duplicate' status in lockstep,
        // atomically in this one UPDATE (masterplan §5e).
        if (updates.duplicateOfId !== undefined) {
          if (updates.duplicateOfId !== null) {
            if (updates.duplicateOfId === id) {
              throw new TRPCError({
                code: `BAD_REQUEST`,
                message: `An issue cannot be a duplicate of itself`,
              })
            }
            // The canonical issue must live in the same team, on a board that
            // is neither trashed nor archived — pointing a live issue at a
            // hidden canonical would render as an unresolvable duplicate.
            const [canonical] = await tx
              .select({ teamId: boards.teamId })
              .from(issues)
              .innerJoin(boards, eq(boards.id, issues.boardId))
              .where(and(eq(issues.id, updates.duplicateOfId), boardVisible(), issueVisible()))
              .limit(1)
            if (!canonical || canonical.teamId !== issueContext.teamId) {
              throw new TRPCError({
                code: `BAD_REQUEST`,
                message: `Canonical issue must be in the same team`,
              })
            }
            // Enum-only write (the statusId refine above forbids combining) —
            // populate_issue_status_id re-anchors status_id to the team's
            // duplicate builtin.
            setValues.status = `duplicate`
          } else if (
            (statusWrite.status ?? currentIssue.status) === `duplicate`
          ) {
            // Unmarking: 'duplicate' no longer applies. The prior status isn't
            // stored, so restore the neutral default (unless this same write
            // already picked a new status/statusId).
            setValues.status = `backlog`
          }
        }

        applyStatusDerivations(setValues, currentIssue)

        if (updates.description !== undefined) {
          const rawNextText = getIssueDescriptionText(updates.description)
          const previousText = getIssueDescriptionText(currentIssue.description)
          const { attachmentIds, invalidUrls } =
            extractAttachmentIdsFromDescription(rawNextText, ctx.request.url)

          if (invalidUrls.length > 0) {
            throw new TRPCError({
              code: `BAD_REQUEST`,
              message: `Issue descriptions can only reference uploaded issue images`,
            })
          }

          if (attachmentIds.length > 0) {
            const referencedAttachments = await tx
              .select({
                id: attachments.id,
                issueId: attachments.issueId,
              })
              .from(attachments)
              .where(inArray(attachments.id, attachmentIds))

            const allAttachmentsBelongToIssue =
              referencedAttachments.length === attachmentIds.length &&
              referencedAttachments.every(
                (attachment) => attachment.issueId === id
              )

            if (!allAttachmentsBelongToIssue) {
              throw new TRPCError({
                code: `BAD_REQUEST`,
                message: `Issue descriptions can only reference images uploaded to this issue`,
              })
            }
          }

          // Canonicalize image URLs to the relative /api/attachments/{id} form
          // so stored markdown is client-agnostic, and persist the canonical
          // version (overriding the raw text the client submitted).
          const nextText =
            updates.description === null
              ? ``
              : canonicalizeMarkdownImageUrls(rawNextText, ctx.request.url)
          if (updates.description !== null) {
            setValues.description = nextText
          }

          // EXP-297: no attachment GC here. Removing an image from a
          // description only unlinks it from the markdown — the row (and the
          // blob) survive in the issue's Files list until someone deletes it
          // explicitly (attachments.delete / the team storage manager).

          // Description @mentions, delta-based: only members mentioned in the
          // NEW text but not the old one are subscribed + notified, so
          // re-saving a description never re-pings everyone already in it.
          const previouslyMentioned = new Set(
            await resolveMentions(tx, previousText, issueContext.teamId)
          )
          const nextMentioned = await resolveMentions(
            tx,
            nextText,
            issueContext.teamId
          )
          newlyMentionedUserIds = nextMentioned.filter(
            (userId) => !previouslyMentioned.has(userId)
          )
          for (const userId of newlyMentionedUserIds) {
            await ensureSubscribed(tx, {
              issueId: id,
              userId,
              teamId: issueContext.teamId,
              source: `mention`,
            })
          }

          // EXP-736: same delta shape for `#IDENT` references. No
          // excludeCommentId ⇒ the DESCRIPTION is the slot being replaced, so
          // the survivor scan reads nextText plus the comments rather than
          // the (still unwritten) stored description.
          //
          // `description: null` CLEARS the description (the column rides the
          // `{...updates}` spread; the guard above only keeps the canonical
          // rewrite from replacing that NULL with an empty string), so the
          // empty nextText is the truth and every reference the description
          // held is correctly orphaned.
          await syncReferenceRelations(tx, {
            issueId: id,
            teamId: issueContext.teamId,
            actorUserId: ctx.session.user.id,
            previousText,
            nextText,
          })
        }

        if (Object.keys(setValues).length === 0) {
          const [existing] = await tx
            .select()
            .from(issues)
            .where(eq(issues.id, id))
            .limit(1)
          return {
            issue: existing!,
            statusChange: null as StatusChange | null,
            // Nothing changed — no sync barrier to await (EXP-707 envelope
            // rule: txId only when a write happened).
            txId: undefined as number | undefined,
          }
        }

        const txId: number | undefined = await generateTxId(tx)
        const result = await finalizeIssueUpdateInTx(tx, {
          issueId: id,
          teamId: issueContext.teamId,
          actorUserId: ctx.session.user.id,
          current: currentIssue,
          setValues,
          origin,
        })
        if (!result) {
          throw new TRPCError({ code: `NOT_FOUND`, message: `Issue not found` })
        }

        return { issue: result.issue, statusChange: result.statusChange, txId }
      })

      fireAndForgetAssignmentNotify({
        issueId: issue.id,
        actorUserId: ctx.session.user.id,
        actorAgentId: origin.agentId ?? null,
        newAssigneeId: issue.assigneeId,
        previousAssigneeId: previousAssigneeId,
      })
      // A just-assigned user already gets issue_assigned — skip their
      // mention ping when both happen in the same update.
      const mentionNotifyIds =
        previousAssigneeId !== issue.assigneeId
          ? newlyMentionedUserIds.filter(
              (userId) => userId !== issue.assigneeId
            )
          : newlyMentionedUserIds
      if (mentionNotifyIds.length > 0) {
        fireAndForgetIssueMentionNotify({
          issueId: issue.id,
          actorUserId: ctx.session.user.id,
          actorAgentId: origin.agentId ?? null,
          mentionedUserIds: mentionNotifyIds,
        })
      }
      if (statusChange) {
        fireAndForgetStatusChangeNotify({
          issueId: issue.id,
          actorUserId: ctx.session.user.id,
          actorAgentId: origin.agentId ?? null,
          fromStatus: statusChange.from,
          toStatus: statusChange.to,
          fromStatusId: statusChange.fromStatusId,
          toStatusId: statusChange.toStatusId,
          toName: statusChange.toName,
        })
        // One-way helpdesk: closing a widget-reported issue emails the
        // external reporter once (idempotent via resolvedNotifiedAt).
        fireAndForgetReporterResolution({
          issueId: issue.id,
          toStatus: statusChange.to,
        })
      }

      // #NEW-134: only the words are embedded; a status, assignee or label
      // change costs nothing here.
      if (input.title !== undefined || input.description !== undefined) scheduleIssueEmbedding(issue.id)

      return { issue, txId }
    }),

  // Move an issue to another board (EXP-57), in its team or ACROSS TEAMS
  // (#EXP-2255, fixtures/issue-move.json: the plan is `issueMovePlan`). The
  // issue is renumbered in the target board (Linear-style: EXP-42 → ABC-17):
  // the generate_issue_number trigger is INSERT-only, so the next number is
  // allocated here the way the trigger does it. A same-team move keeps
  // everything; a cross-team one maps the status by builtin key, labels by
  // name (creating the missing ones), clears a non-member assignee, drops
  // non-member subscribers and every relation, and writes the target's
  // team_id on every child row explicitly (the populate triggers derive
  // team_id on INSERT only). Refused while a live session or PR links it.
  move: authedProcedure
    .input(
      z.object({
        id: z.string().uuid(),
        boardId: z.string().uuid(),
      })
    )
    .mutation(async ({ ctx, input }) => {
      const { issueContext, targetBoard, crossTeam } = await assertMoveAccess(
        ctx.session.user.id,
        input.id,
        input.boardId
      )

      return await ctx.db.transaction(async (tx) => {
        const txId = await generateTxId(tx)

        // FOR UPDATE serializes concurrent moves of the same issue AND pairs
        // with the FOR KEY SHARE read in populate_issue_child_board_id so a
        // child row inserted mid-move can never commit with the old
        // board_id (see 0001_triggers.sql §7).
        const [current] = await tx
          .select(moveSourceColumns)
          .from(issues)
          .where(eq(issues.id, input.id))
          .limit(1)
          .for(`update`)
        if (!current) {
          throw new TRPCError({ code: `NOT_FOUND`, message: `Issue not found` })
        }
        // Re-validate under the lock: a concurrent move that already landed
        // the issue here (or in another team) must not renumber it again.
        if (current.boardId === input.boardId) {
          throw new TRPCError({ code: `BAD_REQUEST`, message: ISSUE_MOVE_REFUSALS.sameBoard })
        }
        if (current.teamId !== issueContext.teamId) {
          throw new TRPCError({ code: `CONFLICT`, message: `Issue moved meanwhile` })
        }

        // FOR SHARE + deleted_at/archived_at recheck under the lock (REV-49):
        // the pre-tx getBoardTeamId visibility check races a concurrent
        // boards.delete or boards.archive — their fan-outs cannot see this
        // still-uncommitted move, so without the lock the issue could land on
        // a hidden board with stale NULL mirrors. FOR SHARE conflicts with
        // those UPDATEs' FOR NO KEY UPDATE row lock (KEY SHARE would not).
        const [target] = await tx
          .select({
            prefix: boards.prefix,
            slug: boards.slug,
            teamId: boards.teamId,
            deletedAt: boards.deletedAt,
            archivedAt: boards.archivedAt,
          })
          .from(boards)
          .where(eq(boards.id, input.boardId))
          .limit(1)
          .for(`share`)
        if (!target || target.deletedAt || target.archivedAt || target.teamId !== targetBoard.teamId) {
          throw new TRPCError({ code: `NOT_FOUND`, message: `Board not found` })
        }
        const moveTarget = { boardId: input.boardId, teamId: target.teamId, prefix: target.prefix }

        // The plan first (a refusal must not burn a number), then the number.
        const loaded = await loadIssueMove(tx, current, moveTarget, 0)
        if (loaded.plan.refusal) {
          throw new TRPCError({
            code: loaded.plan.refusal === `sameBoard` ? `BAD_REQUEST` : `CONFLICT`,
            message: ISSUE_MOVE_REFUSALS[loaded.plan.refusal],
          })
        }
        const nextNumber = await allocateIssueNumber(tx, input.boardId)
        const nextIdentifier = `${target.prefix}-${nextNumber}`
        const { plan } = loaded

        const [moved] = await tx
          .update(issues)
          .set({
            boardId: input.boardId,
            teamId: target.teamId,
            number: nextNumber,
            identifier: nextIdentifier,
            ...(crossTeam
              ? {
                  statusId: plan.statusId,
                  ...(plan.assignee === `cleared` ? { assigneeId: null } : {}),
                  ...(plan.agent === `cleared` ? { assigneeAgentId: null } : {}),
                  ...(plan.clearsDuplicateOf ? { duplicateOfId: null } : {}),
                }
              : {}),
          })
          .where(eq(issues.id, input.id))
          .returning()
        if (!moved) {
          throw new TRPCError({ code: `NOT_FOUND`, message: `Issue not found` })
        }

        const [sourceTeam] = await tx
          .select({ slug: teams.slug })
          .from(teams)
          .where(eq(teams.id, current.teamId))
          .limit(1)
        // #EXP-2270: the timeline's people the target team doesn't sync.
        const people = crossTeam
          ? await movedPeopleSnapshot(tx, input.id, loaded.rows.targetMemberIds)
          : null
        if (crossTeam) await applyCrossTeamMove(tx, current, moveTarget, loaded)
        await repointIssueChildren(tx, input.id, moveTarget, crossTeam)

        await recordIssueEvent(tx, {
          issueId: input.id,
          teamId: target.teamId,
          actorUserId: ctx.session.user.id,
          origin: await eventOrigin(ctx),
          type: `board_moved`,
          payload: {
            fromBoardId: current.boardId,
            toBoardId: input.boardId,
            fromIdentifier: current.identifier,
            toIdentifier: nextIdentifier,
            fromTeamId: current.teamId,
            // #EXP-2270: an old link of a team its reader is not in.
            ...(sourceTeam ? { fromTeamSlug: sourceTeam.slug } : {}),
            toTeamId: target.teamId,
            ...(people ? { people } : {}),
          },
        })

        return { txId, issue: moved, boardSlug: target.slug, teamId: target.teamId }
      })
    }),

  // #EXP-2270: where an issue link leads today (issue-move.json OLD LINKS);
  // null = nothing the caller may see.
  resolveLink: authedProcedure
    .input(z.object({ teamSlug: z.string().min(1), identifier: z.string().min(1) }))
    .query(({ ctx, input }) => resolveIssueLink(ctx.session.user.id, input)),

  // #EXP-2255: what a move would change (fixtures/issue-move.json), for the
  // move dialog: the new identifier, the status mapping, labels kept or
  // created, assignee kept or cleared, subscribers and relations dropped,
  // and the live sessions / open PRs that block a cross-team move. Read-only
  // (the number shown is the board's next; a racing create may take it).
  movePreview: authedProcedure
    .input(
      z.object({
        id: z.string().min(1),
        boardId: z.string().uuid(),
      })
    )
    .query(async ({ ctx, input }) => {
      const id = await resolveIssueReference(ctx.session.user.id, input.id)
      await assertMoveAccess(ctx.session.user.id, id, input.boardId, { allowSameBoard: true })
      const [current] = await ctx.db
        .select(moveSourceColumns)
        .from(issues)
        .where(eq(issues.id, id))
        .limit(1)
      const [target] = await ctx.db
        .select({ prefix: boards.prefix, teamId: boards.teamId })
        .from(boards)
        .where(eq(boards.id, input.boardId))
        .limit(1)
      if (!current || !target) {
        throw new TRPCError({ code: `NOT_FOUND`, message: `Issue not found` })
      }
      const moveTarget = { boardId: input.boardId, teamId: target.teamId, prefix: target.prefix }
      const nextNumber =
        current.boardId === input.boardId
          ? current.number
          : await peekNextIssueNumber(ctx.db, input.boardId)
      const loaded = await loadIssueMove(ctx.db, current, moveTarget, nextNumber)
      return { issueId: id, ...issueMovePreview(current, loaded) }
    }),

  // Bulk property write for the multi-select action bar (status / priority /
  // assignee). One team per batch, one transaction, one txId — Electric
  // awaitTxId covers every row version. Stale ids and issues in trashed
  // boards are silently skipped (addIssues precedent); an empty survivor
  // set is a hard error.
  bulkUpdate: authedProcedure
    .input(
      z
        .object({
          issueIds: z.array(z.string().uuid()).min(1).max(200),
          status: issueStatusSchema.optional(),
          // EXP-314: a team status row id — the precise-status alternative to
          // the anchor enum (resolveStatusWrite derives the enum from it).
          statusId: z.string().uuid().optional(),
          priority: issuePrioritySchema.optional(),
          assigneeId: z.string().nullable().optional(),
          // #EXP-1383: a team agent as the assignee (exclusive).
          assigneeAgentId: z.string().uuid().nullable().optional(),
        })
        .refine(
          (i) =>
            i.status !== undefined ||
            i.statusId !== undefined ||
            i.priority !== undefined ||
            i.assigneeId !== undefined ||
            i.assigneeAgentId !== undefined,
          { message: `Nothing to update` }
        )
        .refine((i) => i.assigneeId == null || i.assigneeAgentId == null, {
          message: `Pass assigneeId or assigneeAgentId, not both`,
        })
        .refine((i) => i.status === undefined || i.statusId === undefined, {
          message: `Pass status or statusId, not both`,
        })
        // Bulk duplicate-marking has no canonical-issue picker, and
        // status='duplicate' with duplicateOfId=null breaks the pairing
        // invariant every single-issue path intercepts. The statusId path
        // rejects duplicate-category rows in resolveStatusWrite.
        .refine((i) => i.status !== `duplicate`, {
          message: `Duplicate requires a canonical issue. Mark issues individually.`,
        })
    )
    .mutation(async ({ ctx, input }) => {
      const { issueIds } = input
      // Eligibility + team resolution only — every value the per-row writes
      // derive from is re-read under FOR UPDATE inside the transaction below.
      const eligible = await ctx.db
        .select({
          id: issues.id,
          teamId: boards.teamId,
        })
        .from(issues)
        .innerJoin(boards, eq(issues.boardId, boards.id))
        .where(and(inArray(issues.id, issueIds), boardVisible(), issueVisible()))

      if (eligible.length === 0) {
        throw new TRPCError({
          code: `BAD_REQUEST`,
          message: `No updatable issues`,
        })
      }
      const teamIds = new Set(eligible.map((row) => row.teamId))
      if (teamIds.size > 1) {
        throw new TRPCError({
          code: `BAD_REQUEST`,
          message: `Issues must belong to one team`,
        })
      }
      const teamId = eligible[0].teamId
      await assertTeamMember(ctx.session.user.id, teamId)

      // The assignee is INPUT, not the actor — validate it against the
      // batch's team or any member could push-notify arbitrary users.
      if (input.assigneeId != null) {
        await assertAssigneeInTeam(input.assigneeId, teamId)
      }
      if (input.assigneeAgentId != null) {
        await assertAgentInTeam(ctx.db, input.assigneeAgentId, teamId, ctx.session.user.id)
      }
      const origin = await eventOrigin(ctx)

      const patch: Record<string, unknown> = {
        ...(await resolveStatusWrite(ctx.db, teamId, input)),
        ...(input.priority !== undefined ? { priority: input.priority } : {}),
        ...(input.assigneeId !== undefined
          ? { assigneeId: input.assigneeId }
          : {}),
        ...(input.assigneeAgentId !== undefined
          ? { assigneeAgentId: input.assigneeAgentId }
          : {}),
        // #EXP-1383: one assignee at a time; an explicit `assigneeId: null`
        // without `assigneeAgentId` (an old client's Unassigned) clears the
        // agent too.
        ...(input.assigneeId != null ||
        (input.assigneeId === null && input.assigneeAgentId === undefined)
          ? { assigneeAgentId: null }
          : {}),
        ...(input.assigneeAgentId != null ? { assigneeId: null } : {}),
      }

      const eligibleIds = eligible.map((row) => row.id)

      const { txId, results } = await ctx.db.transaction(async (tx) => {
        const txId = await generateTxId(tx)
        // Re-read the batch under FOR UPDATE — the eligibility select above is
        // unlocked, so its status/assignee/duplicate values can already be
        // stale (the single-issue path takes the same lock for exactly this
        // reason). Deriving from the locked rows keeps completedAt from
        // clobbering a concurrent completion and keeps the recorded
        // status/assignee event from-values truthful. ORDER BY id gives
        // overlapping batches one lock order; rows missing from the re-read
        // were deleted in the window and are silently skipped, like the
        // eligibility filter promises.
        const locked = await tx
          .select({
            id: issues.id,
            status: issues.status,
            statusId: issues.statusId,
            boardId: issues.boardId,
            title: issues.title,
            priority: issues.priority,
            assigneeId: issues.assigneeId,
            assigneeAgentId: issues.assigneeAgentId,
            estimate: issues.estimate,
            duplicateOfId: issues.duplicateOfId,
            // #EXP-2677: the before side of the write's `issue.updated`.
            dueDate: issues.dueDate,
            sortOrder: issues.sortOrder,
          })
          .from(issues)
          .where(inArray(issues.id, eligibleIds))
          .orderBy(issues.id)
          .for(`update`)

        const results: NonNullable<
          Awaited<ReturnType<typeof finalizeIssueUpdateInTx>>
        >[] = []
        for (const row of locked) {
          const setValues: Record<string, unknown> = { ...patch }
          applyStatusDerivations(setValues, row)
          const result = await finalizeIssueUpdateInTx(tx, {
            issueId: row.id,
            teamId,
            actorUserId: ctx.session.user.id,
            current: row,
            setValues,
            origin,
          })
          // Row gone despite the lock — skip, keep the batch (the eligibility
          // filter promises silent-skip semantics).
          if (result) results.push(result)
        }
        return { txId, results }
      })

      // Fan-out cap: a 200-issue sweep must not fire hundreds of member
      // pushes — skip the per-issue member notifications past 25 UPDATED
      // issues. The widget reporter's resolution email is deliberately NOT
      // capped: it is the external reporter's only close signal, fires at
      // most once per issue ever (atomic resolvedNotifiedAt claim) and has no
      // retry, so a capped bulk close would drop it permanently.
      const notifyMembers = results.length <= 25
      for (const result of results) {
        if (
          notifyMembers &&
          result.previousAssigneeId !== result.issue.assigneeId
        ) {
          fireAndForgetAssignmentNotify({
            issueId: result.issue.id,
            actorUserId: ctx.session.user.id,
            actorAgentId: origin.agentId ?? null,
            newAssigneeId: result.issue.assigneeId,
            previousAssigneeId: result.previousAssigneeId,
          })
        }
        if (result.statusChange) {
          if (notifyMembers) {
            fireAndForgetStatusChangeNotify({
              issueId: result.issue.id,
              actorUserId: ctx.session.user.id,
              actorAgentId: origin.agentId ?? null,
              fromStatus: result.statusChange.from,
              toStatus: result.statusChange.to,
              fromStatusId: result.statusChange.fromStatusId,
              toStatusId: result.statusChange.toStatusId,
              toName: result.statusChange.toName,
            })
          }
          fireAndForgetReporterResolution({
            issueId: result.issue.id,
            toStatus: result.statusChange.to,
          })
        }
      }

      return { txId, updated: results.length }
    }),

  // Bulk delete for the multi-select action bar. Same gates as bulkUpdate
  // (write == delete == membership). #EXP-1797: a SOFT delete into the
  // issue trash (issue-lifecycle.json `trash`), one `issue.deleted` each.
  bulkDelete: authedProcedure
    .input(
      z.object({
        issueIds: z.array(z.string().uuid()).min(1).max(200),
      })
    )
    .mutation(async ({ ctx, input }) => {
      const { issueIds } = input
      const eligible = await ctx.db
        .select({ id: issues.id, teamId: boards.teamId })
        .from(issues)
        .innerJoin(boards, eq(issues.boardId, boards.id))
        .where(and(inArray(issues.id, issueIds), boardVisible(), issueVisible()))

      if (eligible.length === 0) {
        throw new TRPCError({
          code: `BAD_REQUEST`,
          message: `No deletable issues`,
        })
      }
      const teamIds = new Set(eligible.map((row) => row.teamId))
      if (teamIds.size > 1) {
        throw new TRPCError({
          code: `BAD_REQUEST`,
          message: `Issues must belong to one team`,
        })
      }
      await assertTeamMember(ctx.session.user.id, eligible[0].teamId)

      const actor = { userId: ctx.session.user.id, origin: await eventOrigin(ctx) }
      return ctx.db.transaction(async (tx) => {
        const txId = await generateTxId(tx)
        const trashed = await trashIssuesInTx(
          tx,
          eligible.map((row) => row.id),
          actor
        )
        return { txId, deleted: trashed.length }
      })
    }),

  // Point read of ONE issue by row UUID or human identifier ("EXP-42").
  // EXP-264: the Electric issues shape is the normal delivery path, but a
  // client can be asked to show an issue it has not synced yet — a push tap on
  // a brand-new issue lands on a blank screen until the shape catches up. This
  // is the fallback that fills that row in. Comments are deliberately absent:
  // they arrive through the comments shape.
  get: authedProcedure
    .input(z.object({ id: z.string().trim().min(1).max(64) }))
    .query(async ({ ctx, input }) => {
      const issueId = await resolveIssueReference(
        ctx.session.user.id,
        input.id
      )

      // Membership is the gate (like every read since EXP-180): a foreign-team
      // UUID probe gets FORBIDDEN, a missing or trashed-board issue NOT_FOUND.
      const { teamId } = await assertIssueAccess(
        ctx.session.user.id,
        issueId,
        `read`
      )

      // EXACTLY the issues shape's server-pinned column allowlist, via the
      // shared camelCase mirror (lib/issue-columns.ts, parity-gated) so a
      // client can merge this row into its synced store verbatim. The REV2-5
      // scoping columns (team_id, board_deleted_at) are excluded — teamId
      // rides top-level below instead.
      const [issue] = await ctx.db
        .select(issueWireColumns)
        .from(issues)
        .where(eq(issues.id, issueId))
        .limit(1)

      if (!issue) {
        throw new TRPCError({ code: `NOT_FOUND`, message: `Issue not found` })
      }

      const labelRows = await ctx.db
        .select({ labelId: issueLabels.labelId })
        .from(issueLabels)
        .where(eq(issueLabels.issueId, issueId))

      return {
        issue,
        labelIds: labelRows.map((row) => row.labelId),
        // EXP-736: BOTH sides of the relation graph in one read, already
        // folded to this issue's point of view — `direction` says which label
        // half to render, `otherIssueId`/`otherIdentifier` name the far side.
        // The issue_relations shape delivers the same rows continuously; this
        // is the same catch-up fallback the labels above are.
        relations: await loadIssueRelations(ctx.db, issueId),
        // Top-level, NOT a field of `issue`: clients need it to write the
        // denormalized team_id their local issue_labels rows carry, and it is
        // not part of the synced issue row.
        teamId,
      }
    }),

  // Full-text issue search (EXP-3): Postgres FTS over issue title +
  // description AND comment bodies, team-scoped, relevance-ordered, with a
  // tokenized title/identifier ILIKE fallback (EXP-42). EXP-892: the
  // predicate lives in lib/issue-search-sql.ts, shared with MCP
  // `exponential_issues_list({search})`; the notes on why each branch is
  // index-friendly (REV-14) and how team scoping avoids the boards join
  // (REV2-5, EXP-500) live there too. The query cap (REV-17) bounds the FTS
  // parse and LIKE pattern cost per call.
  search: authedProcedure
    .input(
      z
        .object({
          teamId: z.string().uuid().optional(),
          // #EXP-2027: the md+ search reads every member team at once.
          teamIds: z.array(z.string().uuid()).min(1).max(50).optional(),
          query: z.string().trim().min(1).max(256),
          limit: z.number().int().min(1).max(50).default(20),
        })
        .refine((input) => (input.teamId === undefined) !== (input.teamIds === undefined), {
          message: `Exactly one of teamId and teamIds`,
        })
    )
    .query(async ({ ctx, input }) => {
      const teamIds = [...new Set(input.teamIds ?? [input.teamId as string])]
      for (const teamId of teamIds) await assertTeamMember(ctx.session.user.id, teamId)

      // #NEW-135: the lexical hits, then the semantic ones behind them;
      // `similar:<ID>` lists that issue's neighbours (lib/issue-embeddings/search.ts).
      return searchIssues(
        input.query,
        teamIds.length === 1 ? { teamId: teamIds[0]! } : { teamIds },
        input.limit
      )
    }),

  // #EXP-1797: a SOFT delete into the issue trash (issue-lifecycle.json
  // `trash`): nothing cascades, `issue.deleted` goes to the team stream.
  // MCP issues_write {op: delete} and the apps' exponential.issues.delete
  // land here too.
  delete: authedProcedure
    // EXP-707: UUID or human identifier ("EXP-42"), like issues.get.
    .input(z.object({ id: z.string().trim().min(1).max(64) }))
    .mutation(async ({ ctx, input }) => {
      const issueId = await resolveIssueReference(
        ctx.session.user.id,
        input.id
      )
      await assertIssueAccess(ctx.session.user.id, issueId, `delete`)
      const actor = { userId: ctx.session.user.id, origin: await eventOrigin(ctx) }

      return ctx.db.transaction(async (tx) => {
        const txId = await generateTxId(tx)
        const [trashed] = await trashIssuesInTx(tx, [issueId], actor)
        if (!trashed) {
          throw new TRPCError({
            code: `NOT_FOUND`,
            message: `Issue not found`,
          })
        }
        return { txId, id: trashed.id }
      })
    }),

  // #EXP-1797: the team's issue trash (the Boards settings page's `Deleted
  // issues` band ×4, MCP issues {op: trash}). Any member: members delete,
  // so members restore.
  listDeleted: authedProcedure
    .input(z.object({ teamId: z.string().uuid() }))
    .query(async ({ ctx, input }) => {
      await assertTeamMember(ctx.session.user.id, input.teamId)
      return listTrashedIssues(input.teamId)
    }),

  // #EXP-1797: back out of the trash with its identifier, comments,
  // relations and links (they never left). Any member.
  restore: authedProcedure
    .input(z.object({ id: z.string().trim().min(1).max(64) }))
    .mutation(async ({ ctx, input }) => {
      const issueId = await resolveIssueReference(ctx.session.user.id, input.id, {
        includeTrashed: true,
      })
      const { teamId } = await getIssueTeamContext(issueId, { includeTrashed: true })
      await assertTeamMember(ctx.session.user.id, teamId)
      const actor = { userId: ctx.session.user.id, origin: await eventOrigin(ctx) }
      return ctx.db.transaction(async (tx) => {
        const txId = await generateTxId(tx)
        const restored = await restoreIssueInTx(tx, issueId, actor)
        if (!restored) {
          throw new TRPCError({
            code: `NOT_FOUND`,
            message: `Issue is not in the trash`,
          })
        }
        return { txId, id: restored.id, identifier: restored.identifier }
      })
    }),

  // #EXP-1797: Delete forever, owners only, from the trash only (a live
  // issue goes through delete first). The cascade the old delete had, then
  // its files are reclaimed.
  purge: authedProcedure
    .input(z.object({ id: z.string().trim().min(1).max(64) }))
    .mutation(async ({ ctx, input }) => {
      const issueId = await resolveIssueReference(ctx.session.user.id, input.id, {
        includeTrashed: true,
      })
      const { teamId } = await getIssueTeamContext(issueId, { includeTrashed: true })
      await resolveTeamAccess(ctx.session.user.id, teamId, `mutate_resources`, {
        roles: [`owner`],
      })
      const actor = { userId: ctx.session.user.id, origin: await eventOrigin(ctx) }
      const result = await ctx.db.transaction(async (tx) => {
        const txId = await generateTxId(tx)
        const { purged, storageKeys } = await purgeIssueInTx(tx, issueId, { actor })
        if (!purged) {
          throw new TRPCError({
            code: `NOT_FOUND`,
            message: `Issue is not in the trash`,
          })
        }
        return { txId, id: purged.id, storageKeys }
      })
      await deleteStorageObjects(result.storageKeys)
      return { txId: result.txId, id: result.id }
    }),
})

export const UPLOADS_NOT_CLAIMABLE = `Attach files you uploaded to this team and have not sent yet`

/** #EXP-2696: claims the caller's owner-less uploads of the issue's team
 *  (no issue, draft, message or app yet) as the issue's Files (`as_file`:
 *  listed in Files, never swept as an unreferenced image). Every id must
 *  claim, else the create rolls back. */
export async function claimUploadsAsIssueFilesInTx(
  tx: Pick<Tx, `update`>,
  args: { ids: readonly string[]; issueId: string; boardId: string; teamId: string; uploaderId: string }
): Promise<string[]> {
  const ids = [...new Set(args.ids)]
  if (ids.length === 0) return []
  const claimed = await tx
    .update(attachments)
    .set({ issueId: args.issueId, boardId: args.boardId, teamId: args.teamId, asFile: true })
    .where(
      and(
        inArray(attachments.id, ids),
        eq(attachments.teamId, args.teamId),
        eq(attachments.uploaderId, args.uploaderId),
        eq(attachments.sealed, false),
        isNull(attachments.removingAt),
        isNull(attachments.issueId),
        isNull(attachments.draftId),
        isNull(attachments.messageId),
        isNull(attachments.appId)
      )
    )
    .returning({ id: attachments.id })
  if (claimed.length !== ids.length) {
    throw new TRPCError({ code: `BAD_REQUEST`, message: UPLOADS_NOT_CLAIMABLE })
  }
  return claimed.map((row) => row.id)
}
