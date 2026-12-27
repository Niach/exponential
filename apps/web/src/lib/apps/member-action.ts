// #VAPP-357 (docs/spec/apps.md §7.5, notification-actions.json APP ACTIONS):
// THE path by which a member runs an app's action from OUTSIDE the app: a
// notification's button (and its typed value), later a home-screen widget.
// The published version's action on the server's engine as the member (origin
// `gesture`), its writes one batch "via <app>" under the member's own access:
// no agent, no session, no tokens. An `exponential` call nobody granted the
// app refuses the whole run (there is no consent card off screen).
import { createHash } from "node:crypto"
import { TRPCError } from "@trpc/server"
import { and, eq, isNull } from "drizzle-orm"
import { db } from "@/db/connection"
import { apps, notifications, teams, users, type AppNotificationAction } from "@/db/schema"
import { publishedReader } from "@/lib/apps/app-reader"
import { assertTeamMember } from "@/lib/auth/membership"
import { appBaseUrl } from "@/lib/notification-email-policy"

const MAX_TEXT = 2_000

/** What the member typed, as the action's param takes it. A number reads both
 *  decimal marks ("72,5"); null = nothing usable typed. */
export function typedValue(kind: `number` | `text`, raw: string): string | number | null {
  const text = raw.trim()
  if (!text) return null
  if (kind === `text`) return text.slice(0, MAX_TEXT)
  if (!/^[+-]?(?:\d+(?:[.,]\d*)?|[.,]\d+)$/.test(text)) return null
  const value = Number(text.replace(`,`, `.`))
  return Number.isFinite(value) ? value : null
}

/** `action`'s args: the fixed ones plus the typed value. */
export function memberActionArgs(action: AppNotificationAction, value: string | undefined): Record<string, unknown> {
  const args = { ...(action.args ?? {}) }
  if (!action.input) return args
  const typed = typedValue(action.input.kind, value ?? ``)
  if (typed === null) throw new TRPCError({ code: `BAD_REQUEST`, message: action.input.kind === `number` ? `Enter a number` : `Enter a text` })
  return { ...args, [action.input.param]: typed }
}

/** `writeId` = the run's idempotency key: a retry after its writes landed never
 *  writes twice (`commitRecordBatch`). */
export async function runMemberAction(userId: string, appId: string, action: string, args: Record<string, unknown>, writeId?: string): Promise<void> {
  const [app] = await db.select().from(apps).where(and(eq(apps.id, appId), isNull(apps.deletedAt))).limit(1)
  if (!app) throw new TRPCError({ code: `NOT_FOUND`, message: `App not found` })
  await assertTeamMember(userId, app.teamId)
  const express = publishedReader(app)?.express
  if (!express?.actions.includes(action)) throw new TRPCError({ code: `PRECONDITION_FAILED`, message: `${app.name} has no action ${action} anymore` })
  const [team] = await db.select({ slug: teams.slug }).from(teams).where(eq(teams.id, app.teamId)).limit(1)
  const [user] = await db.select().from(users).where(eq(users.id, userId)).limit(1)
  if (!team || !user) throw new TRPCError({ code: `NOT_FOUND`, message: `Team not found` })
  // Lazy: the broker imports every tool, and those import the routers.
  const { runServerAction } = await import(`@/lib/emcp/apps-broker`)
  const ctx = { user, request: new Request(`${appBaseUrl()}/api/mcp/apps`), teamId: app.teamId, teamSlug: team.slug }
  const out = await runServerAction({ app, express, userId, action, args, origin: `gesture`, ctx, writeId })
  if (`ok` in out) return
  if (out.message === `notGranted`) throw new TRPCError({ code: `FORBIDDEN`, message: `${app.name} may not do this yet: a team owner allows it on the app's settings page` })
  throw new TRPCError({ code: `BAD_REQUEST`, message: (out.message ?? out.error).slice(0, 500) })
}

/** The write id of one notification's action (a uuid, always the same). */
export function actionWriteId(notificationId: string, action: number): string {
  const hex = createHash(`sha256`).update(`notification:${notificationId}:${action}`).digest(`hex`)
  return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-4${hex.slice(13, 16)}-8${hex.slice(17, 20)}-${hex.slice(20, 32)}`
}

/** One action of the caller's own notification, once: `app_acted_at` is
 *  claimed first (a second tap, on any device, answers CONFLICT) and given
 *  back when the action failed, so a retry works. */
export async function runNotificationAction(userId: string, input: { id: string; action: number; value?: string }): Promise<void> {
  const mine = and(eq(notifications.id, input.id), eq(notifications.userId, userId))
  const [row] = await db.select({ appId: notifications.appId, actions: notifications.appActions }).from(notifications).where(mine).limit(1)
  const action = row?.actions?.[input.action]
  if (!row?.appId || !action) throw new TRPCError({ code: `NOT_FOUND`, message: `Notification action not found` })
  // Checked before the claim: a wrong value costs nothing.
  const args = memberActionArgs(action, input.value)
  const claimed = await db.update(notifications).set({ appActedAt: new Date() }).where(and(mine, isNull(notifications.appActedAt))).returning({ id: notifications.id })
  if (claimed.length === 0) throw new TRPCError({ code: `CONFLICT`, message: `Already done` })
  try {
    await runMemberAction(userId, row.appId, action.action, args, actionWriteId(input.id, input.action))
  } catch (error) {
    await db.update(notifications).set({ appActedAt: null }).where(mine)
    throw error
  }
}
