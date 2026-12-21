// #EXP-2407: Comment edits, issue subscriptions, notifications. Moved
// verbatim out of tools.ts's registerExponentialTools, which composes the
// groups in registration order.
import { z } from "zod"
import { and, desc, eq, isNull } from "drizzle-orm"
import { db } from "@/db/connection"
import { boards, issues, notifications } from "@/db/schema"
import { getIssueTeamContext } from "@/lib/team-membership"
import { APP_NOTIFICATION_LIMITS, sendAppNotification } from "@/lib/apps/app-notifications"
import { err, ok } from "../helpers"
import { assertBoardGranted, assertFullAccess, GRANT_MATCHES_NOTHING, grantScopeFilter } from "../scope"
import { caller, getCommentIssueContext, notificationWireColumns, READ_ONLY, resolveIssueId, strictInput, uuidString } from "./shared"
import type { ToolScope } from "./scope"
import { viaAppOf } from "../via-app"

export function registerFollowTools(scope: ToolScope) {
  const { server, user, request, access, appMeta } = scope

  // -----------------------------------------------------------------------
  // Comments (edit / delete)
  // -----------------------------------------------------------------------

  server.registerTool(
    `exponential_comments_update`,
    {
      description: `Edit the body of an existing comment (by its UUID). Only the comment's author can edit it. Body is plain text; the edit stamps editedAt.`,
      inputSchema: strictInput({
        id: uuidString,
        body: z.string().trim().min(1).max(10_000).describe(`Plain GFM text`),
        attachmentIds: z.array(uuidString).max(10).optional(),
      }),
    },
    async ({ id, body, attachmentIds }) => {
      try {
        if (!access.full) {
          const ctxIssue = await getCommentIssueContext(id)
          assertBoardGranted(access, ctxIssue.boardId, ctxIssue.teamId)
        }
        const result = await caller(user, request).comments.update({
          id,
          body,
          ...(attachmentIds ? { attachmentIds } : {}),
        })
        return ok(result.comment)
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_comments_delete`,
    {
      description: `Permanently delete a comment (by its UUID). Only the comment's author can delete it.`,
      inputSchema: strictInput({ id: uuidString }),
    },
    async ({ id }) => {
      try {
        if (!access.full) {
          const ctxIssue = await getCommentIssueContext(id)
          assertBoardGranted(access, ctxIssue.boardId, ctxIssue.teamId)
        }
        await caller(user, request).comments.delete({ id })
        return ok({ ok: true, id })
      } catch (e) {
        return err(e)
      }
    }
  )

  // -----------------------------------------------------------------------
  // Subscriptions (follow / unfollow an issue)
  // -----------------------------------------------------------------------

  server.registerTool(
    `exponential_issues_subscribe`,
    {
      description: `Subscribe the MCP user to an issue (by UUID or human identifier, e.g. "MET-12") so they receive its notifications. Idempotent.`,
      inputSchema: strictInput({ issueId: z.string().min(1) }),
    },
    async ({ issueId: issueIdInput }) => {
      try {
        const issueId = await resolveIssueId(issueIdInput, user.id, access)
        if (!access.full) {
          const ctxIssue = await getIssueTeamContext(issueId)
          assertBoardGranted(access, ctxIssue.boardId, ctxIssue.teamId)
        }
        await caller(user, request).subscriptions.subscribe({ issueId })
        return ok({ ok: true, issueId, subscribed: true })
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_issues_unsubscribe`,
    {
      description: `Unsubscribe the MCP user from an issue (UUID or identifier). Suppresses auto-resubscribe until they act on the issue again.`,
      inputSchema: strictInput({ issueId: z.string().min(1) }),
    },
    async ({ issueId: issueIdInput }) => {
      try {
        const issueId = await resolveIssueId(issueIdInput, user.id, access)
        if (!access.full) {
          const ctxIssue = await getIssueTeamContext(issueId)
          assertBoardGranted(access, ctxIssue.boardId, ctxIssue.teamId)
        }
        await caller(user, request).subscriptions.unsubscribe({ issueId })
        return ok({ ok: true, issueId, subscribed: false })
      } catch (e) {
        return err(e)
      }
    }
  )

  // -----------------------------------------------------------------------
  // Notifications (inbox)
  // -----------------------------------------------------------------------

  server.registerTool(
    `exponential_notifications_list`,
    {
      annotations: READ_ONLY,
      description: `List the MCP user's own notifications, newest first. Set unreadOnly to show only those not yet read.`,
      // EXP-1183: the MCP Apps inbox (lib/emcp/apps.ts).
      _meta: appMeta(`inbox`),
      inputSchema: strictInput({
        unreadOnly: z.boolean().default(false),
        limit: z.number().int().min(1).max(200).default(50),
        offset: z.number().int().min(0).default(0),
      }),
    },
    async ({ unreadOnly, limit, offset }) => {
      try {
        // Mirror the synced notifications shape: rows from trashed or
        // archived boards are hidden via the trigger-maintained mirrors
        // (issue-less rows keep NULL mirrors and always pass).
        const conditions = [
          eq(notifications.userId, user.id),
          isNull(notifications.boardDeletedAt),
          isNull(notifications.boardArchivedAt),
        ]
        if (unreadOnly) conditions.push(isNull(notifications.readAt))
        if (access.full) {
          const rows = await db
            .select(notificationWireColumns)
            .from(notifications)
            .where(and(...conditions))
            .orderBy(desc(notifications.createdAt))
            .limit(limit)
            .offset(offset)
          return ok(rows)
        }
        // Scoped connection: the inbox spans every team, so join through
        // the notification's issue and keep only granted boards (rows
        // without an issue stay private). The grant filter runs in SQL,
        // BEFORE limit/offset — a post-limit JS filter under-fills pages and
        // makes offset pagination skip in-scope notifications.
        // No owner columns: the inner join already drops issue-less rows,
        // so there is no board-less arm to admit here.
        const grantFilter = grantScopeFilter(access, {
          boardCol: issues.boardId,
          teamCol: boards.teamId,
        })
        if (grantFilter === GRANT_MATCHES_NOTHING) return ok([])
        if (grantFilter) conditions.push(grantFilter)
        const rows = await db
          .select({ notification: notificationWireColumns })
          .from(notifications)
          .innerJoin(issues, eq(notifications.issueId, issues.id))
          .innerJoin(boards, eq(issues.boardId, boards.id))
          .where(and(...conditions))
          .orderBy(desc(notifications.createdAt))
          .limit(limit)
          .offset(offset)
        return ok(rows.map((r) => r.notification))
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_notifications_push`,
    {
      description: `An APP's own notification: only an app's action sends one (its exponential port, notifications.push), never an agent. Inbox row + push to the member the run acts as, or \`to\` (member ids of the app's team); a tap opens the app's \`screen\` with \`params\`. \`actions\` run right on the notification: each names an action of the app with fixed \`args\`; \`input\` types one param. At most ${APP_NOTIFICATION_LIMITS.perHour} an hour per member. Answers {sent, skipped}.`,
      inputSchema: strictInput({
        title: z.string().trim().min(1).max(APP_NOTIFICATION_LIMITS.title),
        body: z.string().max(APP_NOTIFICATION_LIMITS.body).optional(),
        screen: z.string().max(64).optional(),
        params: z.record(z.string().max(64), z.unknown()).optional(),
        actions: z
          .array(
            strictInput({
              title: z.string().trim().min(1).max(APP_NOTIFICATION_LIMITS.actionTitle),
              action: z.string().min(1).max(64),
              args: z.record(z.string().max(64), z.unknown()).optional(),
              input: strictInput({ param: z.string().min(1).max(64), kind: z.enum([`number`, `text`]), placeholder: z.string().max(40).optional() }).optional(),
            })
          )
          .max(APP_NOTIFICATION_LIMITS.actions)
          .optional(),
        to: z.array(z.string().min(1)).max(APP_NOTIFICATION_LIMITS.to).optional(),
      }),
    },
    async (input) => {
      try {
        const appId = viaAppOf(request)
        if (!appId) throw new Error(`Only an app's action sends a notification (its exponential port, notifications.push).`)
        return ok(await sendAppNotification(appId, user.id, input))
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_notifications_mark_read`,
    {
      description: `Mark one notification read by id, or all unread ones with all=true. Only the MCP user's own notifications are affected.`,
      inputSchema: strictInput({
        id: uuidString.optional(),
        all: z.boolean().default(false),
      }),
    },
    async ({ id, all }) => {
      try {
        if (all) {
          // Marking the whole inbox read touches every team.
          assertFullAccess(access)
          await caller(user, request).notifications.markAllRead()
          return ok({ ok: true, marked: `all` })
        }
        if (!id) {
          throw new Error(`Pass a notification id, or all=true.`)
        }
        if (!access.full) {
          const [row] = await db
            .select({ issueId: notifications.issueId })
            .from(notifications)
            .where(
              and(eq(notifications.id, id), eq(notifications.userId, user.id))
            )
            .limit(1)
          if (!row?.issueId) throw new Error(`Notification not found`)
          const ctxIssue = await getIssueTeamContext(row.issueId)
          assertBoardGranted(access, ctxIssue.boardId, ctxIssue.teamId)
        }
        await caller(user, request).notifications.markRead({ id })
        return ok({ ok: true, id })
      } catch (e) {
        return err(e)
      }
    }
  )
}
