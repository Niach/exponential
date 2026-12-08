// #EXP-2407: Issues: list, show, get, create, update, move, delete, restore,
// trash. Moved verbatim out of tools.ts's registerExponentialTools, which
// composes the groups in registration order.
import { listTrashedIssues } from "@/lib/issue-trash"
import { linksIssues } from "@exp/domain-contract/session-kind"
import { z } from "zod"
import { MAX_ISSUE_DESCRIPTION } from "@exp/db-schema/domain"
import { and, asc, desc, eq, gte, inArray, isNull, lte, notInArray, or, sql, type SQL } from "drizzle-orm"
import { db } from "@/db/connection"
import { boards, comments, issueLabels, issues, issueStatuses, teams } from "@/db/schema"
import { issueStatusCategoryValues } from "@/lib/domain"
import { getBoardTeamId, getIssueTeamContext, getUserTeamIds, resolveTeamAccess } from "@/lib/team-membership"
import { boardVisible, issueVisible } from "@/lib/board-visibility"
import { loadIssueRelations } from "@/lib/issue-relations"
import { issueWireColumns, withTruncatedDescriptions } from "@/lib/issue-columns"
import { loadIssueOrigins } from "@/lib/issue-origin"
import { appBaseUrl } from "@/lib/notification-email-policy"
import { noteAgentIssueActivity } from "@/lib/integrations/pr-actor-claims"
import { ISSUE_SEARCH_SCAN_CAP } from "@/lib/issue-search-sql"
import { issueSearchIdsSql } from "@/lib/issue-embeddings/search"
import { similarOpenIssues } from "@/lib/issue-embeddings/duplicates"
import { duplicateCommentBody, duplicateRefusal, duplicateVerdict } from "@exp/emcp/duplicates"
import { loadWidgetSubmissions, widgetSubmissionSummary, widgetSubmissionWire } from "@/lib/widget/submission"
import { assertCanSteer, loadSessionForUser } from "@/lib/sessions/access"
import { AGENT_CONVERSATION_LINK_MESSAGE, linkIssues } from "@/lib/sessions/issues"
import { err, ok } from "../helpers"
import { countIssueAttachments } from "../handlers/attachments-list"
import { reporterIssueView } from "../handlers/reporter-view"
import { ALWAYS_LOAD_META } from "../always-load"
import { loadIssuePullRequests, loadIssueSessions } from "@/lib/emcp/issue-pull-requests"
import { assertBoardGranted, assertTeamFullyGranted, assertTeamVisible, filterVisibleTeamIds, isBoardGranted } from "../scope"
import { caller, CLOSED_STATUS_ANCHORS, CLOSED_STATUS_CATEGORIES, dateOnly, issueEstimate, issuePriorityEnumSchema, issuePriorityRank, issuesListInput, issueStatusEnumSchema, noSessionMessage, READ_ONLY, resolveIssueId, strictInput, uuidString } from "./shared"
import type { ToolScope } from "./scope"

export function registerIssueTools(scope: ToolScope) {
  const { server, user, request, access, appMeta, loadCallerSession, resolveIssueTarget } = scope

  // -----------------------------------------------------------------------
  // Issues
  // -----------------------------------------------------------------------

  const listIssues = async ({
    boardId,
    boardIds,
    teamId,
    status,
    statusId,
    statusCategory,
    excludeStatus,
    excludeStatusId,
    excludeStatusCategory,
    includeClosed,
    priority,
    assigneeId,
    source,
    labelIds,
    labelMatch,
    unlabeled,
    hasComments,
    commentedBy,
    notCommentedBy,
    createdAfter,
    createdBefore,
    updatedAfter,
    updatedBefore,
    dueAfter,
    dueBefore,
    search,
    sort,
    limit,
    offset,
  }: z.output<typeof issuesListInput>) => {
    try {
      let allowedBoardIds: Array<string>

      // EXP-684: boardIds is the multi-board form of boardId — every named
      // board is access-checked exactly like the single one.
      const requestedBoardIds = boardId
        ? [boardId]
        : boardIds && boardIds.length > 0
          ? [...new Set(boardIds)]
          : null

      if (requestedBoardIds) {
        for (const id of requestedBoardIds) {
          const board = await getBoardTeamId(id)
          assertBoardGranted(access, board.id, board.teamId)
          await resolveTeamAccess(user.id, board.teamId)
        }
        allowedBoardIds = requestedBoardIds
      } else {
        let teamIds: Array<string>
        if (teamId) {
          assertTeamVisible(access, teamId)
          await resolveTeamAccess(user.id, teamId)
          teamIds = [teamId]
        } else {
          teamIds = filterVisibleTeamIds(
            access,
            await getUserTeamIds(user.id)
          )
        }
        if (teamIds.length === 0) return ok([])
        const boardRows = await db
          .select({ id: boards.id, teamId: boards.teamId })
          .from(boards)
          .where(
            and(inArray(boards.teamId, teamIds), boardVisible())
          )
        allowedBoardIds = boardRows
          .filter((r) => isBoardGranted(access, r.id, r.teamId))
          .map((r) => r.id)
      }

      if (allowedBoardIds.length === 0) return ok([])

      const conditions: Array<SQL> = [
        inArray(issues.boardId, allowedBoardIds),
        issueVisible(),
      ]

      // Status: the builtin anchor enum, the precise per-team row, or the
      // row's category (a custom "Ideas" has no builtin key, so only the
      // latter two can name it). status_id is trigger-populated for every
      // writer (populate_issue_status_id), so the row filters key on it
      // alone; an exclude keeps the (theoretical) NULL row rather than
      // dropping it into nowhere.
      const statusIdsInCategories = (
        categories: Array<(typeof issueStatusCategoryValues)[number]>
      ) =>
        sql`(select ${issueStatuses.id} from ${issueStatuses} where ${inArray(issueStatuses.category, categories)})`
      if (status && status.length > 0) {
        conditions.push(inArray(issues.status, status))
      }
      if (statusId && statusId.length > 0) {
        conditions.push(inArray(issues.statusId, statusId))
      }
      if (statusCategory && statusCategory.length > 0) {
        conditions.push(
          sql`${issues.statusId} in ${statusIdsInCategories(statusCategory)}`
        )
      }
      if (excludeStatus && excludeStatus.length > 0) {
        conditions.push(notInArray(issues.status, excludeStatus))
      }
      if (excludeStatusId && excludeStatusId.length > 0) {
        conditions.push(
          or(
            isNull(issues.statusId),
            notInArray(issues.statusId, excludeStatusId)
          )!
        )
      }
      if (excludeStatusCategory && excludeStatusCategory.length > 0) {
        conditions.push(
          or(
            isNull(issues.statusId),
            sql`${issues.statusId} not in ${statusIdsInCategories(excludeStatusCategory)}`
          )!
        )
      }
      // EXP-847: a listing is about OPEN work. With no status filter of any
      // kind the closed categories drop out — `includeClosed: true` (or any
      // explicit status/statusId/statusCategory) asks for them back. The
      // predicate keys on the status ROW's category (customs included) and
      // falls back to the dual-written anchor for a (theoretical) NULL
      // status_id, so nothing is silently hidden or silently kept.
      const statusFiltered =
        (status && status.length > 0) ||
        (statusId && statusId.length > 0) ||
        (statusCategory && statusCategory.length > 0)
      if (!includeClosed && !statusFiltered) {
        conditions.push(
          or(
            sql`${issues.statusId} not in ${statusIdsInCategories([
              ...CLOSED_STATUS_CATEGORIES,
            ])}`,
            and(
              isNull(issues.statusId),
              notInArray(issues.status, [...CLOSED_STATUS_ANCHORS])
            )
          )!
        )
      }

      if (priority && priority.length > 0) {
        conditions.push(inArray(issues.priority, priority))
      }
      if (assigneeId === null) {
        conditions.push(isNull(issues.assigneeId))
      } else if (assigneeId !== undefined) {
        conditions.push(eq(issues.assigneeId, assigneeId))
      }
      // SLOP-4: widget-filed reports vs member-created issues.
      if (source) {
        conditions.push(eq(issues.source, source))
      }

      // Labels: any-of / all-of over issue_labels, plus the explicit
      // "no labels at all" the triage sweeps key on.
      const labelLink = sql`select 1 from ${issueLabels} where ${issueLabels.issueId} = ${issues.id}`
      if (unlabeled === true) {
        conditions.push(sql`not exists (${labelLink})`)
      } else if (unlabeled === false) {
        conditions.push(sql`exists (${labelLink})`)
      }
      if (labelIds && labelIds.length > 0) {
        const wanted = [...new Set(labelIds)]
        if (labelMatch === `all`) {
          conditions.push(
            sql`(select count(distinct ${issueLabels.labelId}) from ${issueLabels} where ${issueLabels.issueId} = ${issues.id} and ${inArray(issueLabels.labelId, wanted)}) = ${wanted.length}`
          )
        } else {
          conditions.push(
            sql`exists (${labelLink} and ${inArray(issueLabels.labelId, wanted)})`
          )
        }
      }

      // Comments: presence, and "has/hasn't this user already replied"
      // so a recurring run does not comment on the same issue twice.
      const commentLink = sql`select 1 from ${comments} where ${comments.issueId} = ${issues.id}`
      if (hasComments === true) {
        conditions.push(sql`exists (${commentLink})`)
      } else if (hasComments === false) {
        conditions.push(sql`not exists (${commentLink})`)
      }
      if (commentedBy) {
        conditions.push(
          sql`exists (${commentLink} and ${eq(comments.authorId, commentedBy)})`
        )
      }
      if (notCommentedBy) {
        conditions.push(
          sql`not exists (${commentLink} and ${eq(comments.authorId, notCommentedBy)})`
        )
      }

      if (createdAfter) {
        conditions.push(gte(issues.createdAt, new Date(createdAfter)))
      }
      if (createdBefore) {
        conditions.push(lte(issues.createdAt, new Date(createdBefore)))
      }
      if (updatedAfter) {
        conditions.push(gte(issues.updatedAt, new Date(updatedAfter)))
      }
      if (updatedBefore) {
        conditions.push(lte(issues.updatedAt, new Date(updatedBefore)))
      }
      if (dueAfter) conditions.push(gte(issues.dueDate, dueAfter))
      if (dueBefore) conditions.push(lte(issues.dueDate, dueBefore))
      // EXP-892: the same full-text + identifier predicate every client's
      // search box runs (lib/issue-search-sql.ts), over the boards this
      // call may see. Capped: unlike the team-scoped search box this spans
      // EVERY granted board, and a limit-1000 list must not scan them all.
      if (search) {
        conditions.push(
          // #NEW-135: plus the semantic hits behind them, and `similar:<ID>`.
          sql`${issues.id} in (${await issueSearchIdsSql(
            search,
            { boardIds: allowedBoardIds },
            { limit: ISSUE_SEARCH_SCAN_CAP }
          )})`
        )
      }

      const dir = sort.startsWith(`-`) ? desc : asc
      const sortField = sort.replace(/^-/, ``)
      const sortExpr =
        sortField === `updatedAt`
          ? issues.updatedAt
          : sortField === `priority`
            ? issuePriorityRank
            : issues.createdAt

      const rows = await db
        .select(issueWireColumns)
        .from(issues)
        .where(and(...conditions))
        // createdAt then id break ties so pages never overlap.
        .orderBy(dir(sortExpr), dir(issues.createdAt), dir(issues.id))
        .limit(limit)
        .offset(offset)

      // NEW-19 (FEED-116): widget/agent-filed rows carry who reported them
      // and their custom data, ONE query for the page (issues_get has the
      // whole submission).
      const submissions = await loadWidgetSubmissions(rows.map((r) => r.id))
      const byIssue = new Map(submissions.map((s) => [s.issueId, s]))
      // #EXP-2583: who created each row (createdVia, createdBySessionId).
      const origins = await loadIssueOrigins(rows.map((r) => r.id))
      // EXP-847: list rows carry a description HEAD, never whole bodies.
      return ok(
        withTruncatedDescriptions(rows).map((row) => {
          const submission = byIssue.get(row.id)
          const withOrigin = { ...row, ...origins.get(row.id) }
          return submission
            ? { ...withOrigin, widget: widgetSubmissionSummary(submission) }
            : withOrigin
        })
      )
    } catch (e) {
      return err(e)
    }
  }

  server.registerTool(
    `exponential_issues_list`,
    {
      annotations: READ_ONLY,
      // EXP-684: every filter a scheduled sweep needs server-side. The schema
      // is budget-trimmed (context-budget.test.ts): EXP-847 took the last two
      // inline value lists out too, so status/statusCategory, their exclude*
      // twins and priority all validate at runtime (the refusal names the
      // values; issues_create spells the status enum out).
      description: `List issues, OPEN only: completed/cancelled/duplicate need includeClosed or a status* filter. Descriptions cut at 200. statusId: exponential_statuses {op: "list"}; exclude* invert. created*/updated*: ISO. sort: [-]createdAt|updatedAt|priority. search: text + identifier; assigneeId null = unassigned; source: user|widget.`,
      inputSchema: issuesListInput,
    },
    listIssues
  )

  // EXP-1183: the issue list as an MCP Apps view (lib/emcp/apps.ts) — its
  // own small tool because exponential_issues_list has no per-tool budget
  // left for the `_meta.ui` binding. Same query, same rows.
  server.registerTool(
    `exponential_issues_show`,
    {
      // The app's name in an MCP Apps host's catalog (OpenClaw's Apps page).
      title: `Exponential issues`,
      annotations: READ_ONLY,
      description: `Show issues as an interactive list where the client renders MCP Apps (OpenClaw, Claude, ChatGPT); elsewhere the same JSON as exponential_issues_list. OPEN only unless includeClosed.`,
      _meta: appMeta(`issues`),
      inputSchema: strictInput({
        boardId: uuidString.optional(),
        teamId: uuidString.optional(),
        assigneeId: z.string().nullable().optional(),
        search: z
          .string()
          .refine((v) => v.length >= 1 && v.length <= 256, `1-256 chars`)
          .optional(),
        includeClosed: z.boolean().default(false),
        limit: z.number().int().min(1).max(200).default(50),
        offset: z.number().int().min(0).default(0),
      }),
    },
    (args) => listIssues(issuesListInput.parse({ ...args, sort: `-updatedAt` }))
  )

  server.registerTool(
    `exponential_issues_get`,
    {
      annotations: READ_ONLY,
      description: `Get a single issue by UUID or identifier (e.g. "MET-12"), including its label ids, pull requests (pullRequests[].status = where each stands), live sessions and latest comments (newest first, capped at 50; commentsLimit overrides).`,
      // EXP-1183: no MCP Apps view here — the always-loaded set has no room
      // for the `_meta.ui` binding (context-budget.test.ts); the issues view
      // opens an issue itself through the host's tools/call.
      _meta: ALWAYS_LOAD_META,
      inputSchema: strictInput({
        id: z.string().min(1),
        commentsLimit: z.number().int().min(0).max(200).optional(),
      }),
    },
    async ({ id: idInput, commentsLimit }) => {
      try {
        const target = await resolveIssueTarget(idInput)
        if (target.kind === `reporter`) {
          return ok(
            await reporterIssueView(target.reporter, commentsLimit ?? 50)
          )
        }
        const { issueId: id, ctxIssue } = target
        const [issue] = await db
          .select(issueWireColumns)
          .from(issues)
          .where(eq(issues.id, id))
          .limit(1)
        const labelRows = await db
          .select({ labelId: issueLabels.labelId })
          .from(issueLabels)
          .where(eq(issueLabels.issueId, id))
        const recentComments = await db
          .select({
            id: comments.id,
            authorId: comments.authorId,
            parentId: comments.parentId,
            source: comments.source,
            body: comments.body,
            createdAt: comments.createdAt,
            editedAt: comments.editedAt,
          })
          .from(comments)
          .where(eq(comments.issueId, id))
          .orderBy(desc(comments.createdAt))
          .limit(commentsLimit ?? 50)
        // EXP-736: both sides of the relation graph, folded to this issue's
        // point of view (direction + otherIdentifier). loadIssueRelations
        // already drops rows whose far board is trashed or archived; a
        // grant-confined token additionally sees only the boards its consent
        // named, so the far side is filtered here rather than leaking an
        // identifier from a board this connection was never granted.
        const relations = (await loadIssueRelations(db, id)).filter(
          (relation) =>
            isBoardGranted(access, relation.otherBoardId, relation.otherTeamId)
        )
        // EXP-1183: the issue's page in the app (the MCP Apps view's "Open").
        const [slugs] = await db
          .select({ teamSlug: teams.slug, boardSlug: boards.slug })
          .from(boards)
          .innerJoin(teams, eq(teams.id, boards.teamId))
          .where(eq(boards.id, ctxIssue.boardId))
          .limit(1)
        const origin = process.env.BETTER_AUTH_URL
          ? appBaseUrl()
          : new URL(request.url).origin
        const [submission] = await loadWidgetSubmissions([id])
        const createdBy = (await loadIssueOrigins([id])).get(id)
        return ok({
          ...issue,
          ...createdBy,
          url: slugs
            ? `${origin}/t/${encodeURIComponent(slugs.teamSlug)}/boards/${encodeURIComponent(slugs.boardSlug)}/issues/${encodeURIComponent(issue.identifier)}`
            : null,
          labelIds: labelRows.map((r) => r.labelId),
          relations,
          recentComments,
          // EXP-988/EXP-979: how many files the issue carries, so an agent
          // knows whether exponential_attachments_list is worth a call.
          attachmentCount: await countIssueAttachments(id),
          // #NEW-23: its pull requests with the header pill's words.
          pullRequests: await loadIssuePullRequests(id),
          sessions: await loadIssueSessions(id, user.id),
          // NEW-19 (FEED-116): the "Reported via widget" card's data, on
          // widget- and agent-filed issues only.
          ...(submission ? { widget: widgetSubmissionWire(submission) } : {}),
        })
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_issues_create`,
    {
      description: `Create a new issue in a board the MCP user has access to. Description must be plain text (no embedded images on creation). For a custom status pass statusId (not status); see exponential_statuses {op: "list"}. parentId files it as a sub-issue of that issue. Unlinked unless sessionId (that session holds it) or link: true (your own session; link: false with sessionId is refused); filing never moves its status, a later link or start does. The result's sessionId = the session it linked to, null = none. similar = the nearest open issues; a likely duplicate is refused (nothing filed) unless force: true or duplicateOf (an issue id: the text becomes a comment there, nothing filed or linked).`,
      inputSchema: strictInput({
        boardId: uuidString,
        title: z.string().min(1).max(500),
        parentId: uuidString.optional(),
        sessionId: uuidString.optional(),
        link: z.boolean().optional(),
        status: issueStatusEnumSchema.optional(),
        statusId: uuidString.optional(),
        priority: issuePriorityEnumSchema.optional(),
        assigneeId: z.string().nullable().optional(),
        assigneeAgentId: uuidString.nullable().optional(),
        description: z
          .string()
          .max(MAX_ISSUE_DESCRIPTION)
          .nullable()
          .optional()
          .describe(`Plain GFM text; no embedded images on creation`),
        dueDate: dateOnly.nullable().optional(),
        estimate: issueEstimate.nullable().optional(),
        labelIds: z.array(uuidString).optional(),
        force: z.boolean().optional(),
        duplicateOf: z.string().min(1).optional(),
      }),
    },
    async ({ description, sessionId: sessionIdArg, link, force, duplicateOf, ...rest }) => {
      try {
        const board = await getBoardTeamId(rest.boardId)
        if (!access.full) {
          assertBoardGranted(access, board.id, board.teamId)
          if (rest.parentId) {
            const parent = await getIssueTeamContext(rest.parentId)
            assertBoardGranted(access, parent.boardId, parent.teamId)
          }
        }
        // EXP-1291: the root session the issue is filed into, checked BEFORE the
        // issue exists (so a bad id never leaves an issue filed nowhere the
        // agent meant). EXP-1377: linking is explicit: a named session, or
        // `link: true` = the caller's own root session (of the board's team, never
        // an agent channel); neither = an unlinked issue, so a follow-up
        // never rides the filer's PR into done.
        const own = await loadCallerSession()
        let rootId: string | null = null
        if (sessionIdArg && link === false) {
          throw new Error(`link: false contradicts sessionId; omit sessionId for an unlinked issue`)
        }
        if (sessionIdArg) {
          const target = await loadSessionForUser(user.id, sessionIdArg)
          if (!access.full) assertTeamFullyGranted(access, target.teamId)
          await assertCanSteer(user.id, target)
          if (target.teamId !== board.teamId) {
            throw new Error(`Session not found in this board's team`)
          }
          if (!linksIssues(target)) throw new Error(AGENT_CONVERSATION_LINK_MESSAGE)
          rootId = target.id
        } else if (link) {
          if (!own) throw new Error(noSessionMessage(`exponential_issues_create`, `sessionId`))
          if (own.teamId !== board.teamId || own.rootAgentId !== null) {
            throw new Error(`link: true needs a session of this board's team; pass sessionId`)
          }
          // NEW-1: the filer holds the issue (a row on the caller's session).
          rootId = own.id
        }
        // #EXP-2578 (emcp duplicates.json): the nearest open issues, and a
        // likely duplicate refused before anything is written.
        const verdict = duplicateVerdict({
          neighbours: duplicateOf
            ? null
            : await similarOpenIssues({
                scope: access.full ? { teamId: board.teamId } : { boardIds: [board.id] },
                title: rest.title,
                description,
                exclude: rest.parentId ? [rest.parentId] : [],
              }),
          force: force === true,
          duplicateOf: duplicateOf ?? null,
        })
        if (verdict.action === `refuse`) throw new Error(duplicateRefusal(verdict.similar ?? []))
        if (verdict.action === `comment`) {
          const canonicalId = await resolveIssueId(duplicateOf!, user.id, access)
          const canonical = await getIssueTeamContext(canonicalId)
          if (!access.full) assertBoardGranted(access, canonical.boardId, canonical.teamId)
          if (canonical.teamId !== board.teamId) throw new Error(`duplicateOf must be an issue of this board's team`)
          const commented = await caller(user, request).comments.create({
            issueId: canonicalId,
            body: duplicateCommentBody(rest.title, description),
          })
          noteAgentIssueActivity(canonicalId, user.id)
          // Nothing filed, nothing linked: linking the canonical issue would
          // TAKE it (issue-lifecycle.json); sessions link does that on purpose.
          return ok({ duplicateOf: canonicalId, commentId: commented.comment.id, sessionId: null })
        }
        const similar = verdict.similar
          ? { similar: verdict.similar.map(({ identifier, title, distance }) => ({ identifier, title, distance: Number(distance.toFixed(3)) })) }
          : {}
        const result = await caller(user, request).issues.create({
          ...rest,
          description: description ? description : undefined,
        })
        // EXP-617: exclusion-only (see noteAgentIssueActivity).
        noteAgentIssueActivity(result.issue.id, user.id)
        if (!rootId) return ok({ ...result.issue, sessionId: null, ...similar })
        // The issue exists either way; a failed link says so instead of
        // failing the call.
        try {
          await db.transaction((tx) =>
            linkIssues(tx, {
              sessionId: rootId!,
              issueIds: [result.issue.id],
              source: `agent`,
              addedBy: user.id,
              addedBySessionId: own?.id ?? null,
              filed: true,
            })
          )
          return ok({ ...result.issue, sessionId: rootId, ...similar })
        } catch (e) {
          return ok({
            ...result.issue,
            sessionId: null,
            ...similar,
            warning: `Created, but not linked to session ${rootId} (${e instanceof Error ? e.message : String(e)}). Retry with exponential_sessions_link.`,
          })
        }
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_issues_update`,
    {
      description: `Update an issue's fields (by UUID or identifier, e.g. "MET-12"). Pass only the fields you want to change. For a custom status pass statusId (not status); see exponential_statuses {op: "list"}.`,
      inputSchema: strictInput({
        id: z.string().min(1),
        title: z.string().min(1).max(500).optional(),
        status: issueStatusEnumSchema.optional(),
        statusId: uuidString.optional(),
        priority: issuePriorityEnumSchema.optional(),
        assigneeId: z.string().nullable().optional(),
        assigneeAgentId: uuidString.nullable().optional(),
        description: z
          .string()
          .max(MAX_ISSUE_DESCRIPTION)
          .nullable()
          .optional()
          .describe(`Plain GFM text; null clears`),
        dueDate: dateOnly.nullable().optional(),
        estimate: issueEstimate.nullable().optional(),
      }),
    },
    async ({ id: idOrIdentifier, ...rest }) => {
      try {
        const id = await resolveIssueId(idOrIdentifier, user.id, access)
        if (!access.full) {
          const ctxIssue = await getIssueTeamContext(id)
          assertBoardGranted(access, ctxIssue.boardId, ctxIssue.teamId)
        }
        const result = await caller(user, request).issues.update({
          id,
          ...rest,
        })
        noteAgentIssueActivity(id, user.id)
        return ok(result.issue)
      } catch (e) {
        return err(e)
      }
    }
  )

  // #FEED-326 / #EXP-2255 (issue-move.json): the UI's board move
  // (issues.move), within the team or across teams; the token needs grants
  // on both boards, the person membership of both teams.
  server.registerTool(
    `exponential_issues_move`,
    {
      description: `Move an issue (UUID or identifier) to another board, of its team or another (you must be in both): it gets a new identifier there, the old one keeps resolving. Across teams: status by builtin key, labels by name (missing ones created), a non-member assignee or subscriber dropped, all relations dropped; refused while a live session or open PR links it.`,
      inputSchema: strictInput({ id: z.string().min(1), boardId: uuidString }),
    },
    async ({ id: idOrIdentifier, boardId }) => {
      try {
        const id = await resolveIssueId(idOrIdentifier, user.id, access)
        const ctxIssue = await getIssueTeamContext(id)
        if (!access.full) {
          assertBoardGranted(access, ctxIssue.boardId, ctxIssue.teamId)
          const target = await getBoardTeamId(boardId)
          assertBoardGranted(access, boardId, target.teamId)
        }
        const [before] = await db
          .select({ identifier: issues.identifier })
          .from(issues)
          .where(eq(issues.id, id))
          .limit(1)
        const result = await caller(user, request).issues.move({ id, boardId })
        noteAgentIssueActivity(id, user.id)
        return ok({
          ...result.issue,
          previousIdentifier: before?.identifier ?? null,
          boardSlug: result.boardSlug,
        })
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_issues_delete`,
    {
      description: `Move an issue (UUID or identifier) to the team's trash: hidden everywhere, restorable for 30 days with its comments and links (op restore), then purged.`,
      inputSchema: strictInput({ id: z.string().min(1) }),
    },
    async (rawInput) => {
      try {
        const input = {
          id: await resolveIssueId(rawInput.id, user.id, access),
        }
        if (!access.full) {
          const ctxIssue = await getIssueTeamContext(input.id)
          assertBoardGranted(access, ctxIssue.boardId, ctxIssue.teamId)
        }
        await caller(user, request).issues.delete(input)
        return ok({ ok: true, id: input.id })
      } catch (e) {
        return err(e)
      }
    }
  )

  // #EXP-1797 (issue-lifecycle.json `trash`): the trash's MCP half.
  server.registerTool(
    `exponential_issues_restore`,
    {
      description: `Bring an issue (UUID or identifier) back from the team's trash with its identifier, comments, relations and links.`,
      inputSchema: strictInput({ id: z.string().min(1) }),
    },
    async (rawInput) => {
      try {
        const id = await resolveIssueId(rawInput.id, user.id, access, { includeTrashed: true })
        if (!access.full) {
          const ctxIssue = await getIssueTeamContext(id, { includeTrashed: true })
          assertBoardGranted(access, ctxIssue.boardId, ctxIssue.teamId)
        }
        const restored = await caller(user, request).issues.restore({ id })
        return ok({ ok: true, id: restored.id, identifier: restored.identifier })
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_issues_trash`,
    {
      annotations: READ_ONLY,
      description: `The team's deleted issues, newest first: {id, identifier, title, boardId, deletedAt, deletedBy, deletedByAgentId, purgeAt}. Restore one with issues_write {op: restore}.`,
      inputSchema: strictInput({ teamId: uuidString }),
    },
    async ({ teamId }) => {
      try {
        assertTeamVisible(access, teamId)
        await resolveTeamAccess(user.id, teamId)
        const rows = await listTrashedIssues(teamId)
        return ok(
          access.full
            ? rows
            : rows.filter((row) => isBoardGranted(access, row.boardId, teamId))
        )
      } catch (e) {
        return err(e)
      }
    }
  )
}
