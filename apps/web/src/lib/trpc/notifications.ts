import { z } from "zod"
import { and, eq, isNull, or, sql } from "drizzle-orm"
import { router, authedProcedure, generateTxId } from "@/lib/trpc"
import { issues, notifications, teamMembers } from "@/db/schema"
import { runNotificationAction } from "@/lib/apps/member-action"
import { assertTeamMember } from "@/lib/auth/membership"
import { notificationTypeValues } from "@/lib/domain"
import { emailEnabled } from "@/lib/email-enabled"
import { digestValues } from "@/lib/notification-email-policy"
import {
  getOrCreateEmailPrefs,
  updateEmailPrefs,
} from "@/lib/notification-prefs"
import {
  dismissReturning,
  fireAndForgetDismiss,
} from "@/lib/notification-dismiss"

// Per-type email opt-outs: keys are notification_type values, value false =
// opted out (absent/true = on). partialRecord: zod v4 records with enum keys
// are exhaustive by default.
const typePrefsSchema = z.partialRecord(
  z.enum(notificationTypeValues),
  z.boolean()
)

// #EXP-1815 (notification-delivery.json): the session-source switches, the
// WHOLE object (the client sends it after `toggleSourcePref`).
const sourcePrefsSchema = z.object({
  assistant: z.boolean().optional(),
  temporary: z.boolean().optional(),
  agents: z.record(z.string().uuid(), z.boolean()).optional(),
})

// Inbox mark-read. Ownership-guarded on user_id so a caller can only touch their
// own rows. read_at updates re-stream over the per-user notifications shape.
export const notificationsRouter = router({
  markRead: authedProcedure
    .input(z.object({ id: z.string().uuid() }))
    .mutation(async ({ ctx, input }) => {
      const userId = ctx.session.user.id
      const result = await ctx.db.transaction(async (tx) => {
        const txId = await generateTxId(tx)
        // #EXP-1815: only a row that TURNS read is dismissed elsewhere.
        const rows = await tx
          .update(notifications)
          .set({ readAt: new Date() })
          .where(
            and(
              eq(notifications.id, input.id),
              eq(notifications.userId, userId),
              isNull(notifications.readAt)
            )
          )
          .returning(dismissReturning)
        return { txId, rows }
      })
      fireAndForgetDismiss({ userId, rows: result.rows })
      return { txId: result.txId }
    }),

  // #VAPP-357 (notification-actions.json APP ACTIONS): one action of an app's
  // own notification, run as the caller without a session; then the row is
  // read, which pulls the notification off their other devices.
  runAction: authedProcedure
    .input(z.object({ id: z.string().uuid(), action: z.number().int().min(0).max(9), value: z.string().max(2_000).optional() }))
    .mutation(async ({ ctx, input }) => {
      const userId = ctx.session.user.id
      await runNotificationAction(userId, input)
      const result = await ctx.db.transaction(async (tx) => {
        const txId = await generateTxId(tx)
        const rows = await tx
          .update(notifications)
          .set({ readAt: new Date() })
          .where(and(eq(notifications.id, input.id), eq(notifications.userId, userId), isNull(notifications.readAt)))
          .returning(dismissReturning)
        return { txId, rows }
      })
      fireAndForgetDismiss({ userId, rows: result.rows })
      return { txId: result.txId }
    }),

  // Opening an issue clears its inbox entries (EXP-92): push taps and email
  // deep links land on the issue detail without passing through the inbox, so
  // the detail views on every client fire this on open. Server-side by design —
  // it also clears rows the client hasn't synced yet, and a row read here
  // escapes the hourly unread-email digest.
  markReadByIssue: authedProcedure
    .input(z.object({ issueId: z.string().uuid() }))
    .mutation(async ({ ctx, input }) => {
      const userId = ctx.session.user.id
      const result = await ctx.db.transaction(async (tx) => {
        const txId = await generateTxId(tx)
        const rows = await tx
          .update(notifications)
          .set({ readAt: new Date() })
          .where(
            and(
              eq(notifications.issueId, input.issueId),
              eq(notifications.userId, userId),
              isNull(notifications.readAt)
            )
          )
          .returning(dismissReturning)
        return { txId, rows }
      })
      fireAndForgetDismiss({ userId, rows: result.rows })
      return { txId: result.txId }
    }),

  // Chats (phones show ONE active team): `teamId` = only that team's rows
  // (an issue-less row carries `team_id`, an issue row's team is its
  // issue's); omitted = every row of the caller (the desktop's input-less
  // call).
  markAllRead: authedProcedure
    .input(z.object({ teamId: z.string().uuid().optional() }).optional())
    .mutation(async ({ ctx, input }) => {
      const teamId = input?.teamId
      const userId = ctx.session.user.id
      if (teamId) await assertTeamMember(userId, teamId)
      const result = await ctx.db.transaction(async (tx) => {
        const txId = await generateTxId(tx)
        const rows = await tx
          .update(notifications)
          .set({ readAt: new Date() })
          .where(
            and(
              eq(notifications.userId, ctx.session.user.id),
              isNull(notifications.readAt),
              teamId
                ? or(
                    eq(notifications.teamId, teamId),
                    sql`EXISTS (SELECT 1 FROM ${issues} WHERE ${issues.id} = ${notifications.issueId} AND ${issues.teamId} = ${teamId})`,
                    // #EXP-1987 (inbox-route.json `listCases`): the rows every
                    // team's inbox lists: a device's signed-out login, and a
                    // session row of a team the viewer is no member of (the
                    // Assistant's chat in their personal team).
                    sql`(${notifications.issueId} IS NULL AND (${notifications.type} = 'agent_signed_out' OR (${notifications.type} IN ('agent_message', 'session_blocked') AND (${notifications.teamId} IS NULL OR NOT EXISTS (SELECT 1 FROM ${teamMembers} WHERE ${teamMembers.teamId} = ${notifications.teamId} AND ${teamMembers.userId} = ${userId})))))`
                  )
                : undefined
            )
          )
          .returning(dismissReturning)
        return { txId, rows }
      })
      fireAndForgetDismiss({ userId, rows: result.rows, all: true, teamId: teamId ?? null })
      return { txId: result.txId }
    }),

  // Email-notification prefs (user_notification_prefs is server-only — read
  // via tRPC, never synced). The row is auto-created with a random
  // unsubscribeToken on first read/write; a user who never touched the panel
  // simply has the defaults (email on, all types on, daily digest).
  // `transportConfigured` lets the web panel hide/disable email affordances on
  // self-hosted instances without AWS_SES_REGION/SMTP_HOST (§6.6).
  emailPrefs: authedProcedure.query(async ({ ctx }) => {
    const prefs = await getOrCreateEmailPrefs(ctx.session.user.id)
    return {
      emailEnabled: prefs.emailEnabled,
      typePrefs: prefs.typePrefs,
      digest: prefs.digest,
      digestHour: prefs.digestHour,
      allowAgentMessages: prefs.allowAgentMessages,
      sourcePrefs: prefs.sourcePrefs,
      transportConfigured: emailEnabled,
    }
  }),

  updateEmailPrefs: authedProcedure
    .input(
      z.object({
        emailEnabled: z.boolean().optional(),
        typePrefs: typePrefsSchema.optional(),
        digest: z.enum(digestValues).optional(),
        // Local hour the daily digest goes out at — FULL HOURS only, so the
        // 10-minute sweep can resolve every user's send point.
        digestHour: z.number().int().min(0).max(23).optional(),
        // EXP-801: false BLOCKS other members' agents from messaging this
        // user over MCP (no inbox row, no push) — not a delivery mute.
        allowAgentMessages: z.boolean().optional(),
        sourcePrefs: sourcePrefsSchema.optional(),
      })
    )
    .mutation(async ({ ctx, input }) => {
      const prefs = await updateEmailPrefs(ctx.session.user.id, input)
      return {
        emailEnabled: prefs.emailEnabled,
        typePrefs: prefs.typePrefs,
        digest: prefs.digest,
        digestHour: prefs.digestHour,
        allowAgentMessages: prefs.allowAgentMessages,
        sourcePrefs: prefs.sourcePrefs,
        transportConfigured: emailEnabled,
      }
    }),
})
