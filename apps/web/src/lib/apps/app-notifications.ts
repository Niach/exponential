// #VAPP-356 (docs/spec/apps.md §7.5, inbox-route.json): an app's OWN
// notification: `exponential.notifications.push` from an action (a schedule,
// an event, a record change or a press), no agent and no session. The app is
// the request's (`viaAppOf`), never an argument; the published version's
// screens are what a tap may open. Behind the app's grants like every
// `exponential` call: a trigger's run sends only once an owner allowed it.
import { and, eq, gte, isNull, sql } from "drizzle-orm"
import { navigateTarget } from "@exponential_app/eui/host"
import { db } from "@/db/connection"
import { apps, notifications } from "@/db/schema"
import { headReader, publishedReader } from "@/lib/apps/app-reader"
import { notifyApp } from "@/lib/integrations/notifications"

export const APP_NOTIFICATION_LIMITS = {
  title: 120,
  body: 500,
  /** Recipients of one call. */
  to: 50,
  /** Rows one app may write one member in a rolling hour. */
  perHour: 12,
} as const

export interface AppNotificationInput {
  title: string
  body?: string | null
  screen?: string | null
  params?: Record<string, unknown> | null
  /** Member ids; absent = the member the run acts as. */
  to?: string[] | null
}

export interface AppNotificationResult {
  sent: string[]
  /** Not sent, by reason. */
  skipped: { userId: string; reason: `notMember` | `declined` | `rateLimited` | `duplicate` }[]
}

/** Every param as the string a screen reads (a number or boolean as text). */
export function screenParams(params: Record<string, unknown> | null | undefined): Record<string, string> {
  const out: Record<string, string> = {}
  for (const [name, value] of Object.entries(params ?? {})) {
    if (value === null || value === undefined) continue
    if (typeof value === `object`) throw new Error(`params.${name} is a text, a number or a boolean`)
    out[name] = String(value)
  }
  return out
}

/** The members `appId` already sent `perHour` rows to in the last hour. */
async function overRate(appId: string): Promise<Set<string>> {
  const rows = await db
    .select({ userId: notifications.userId, n: sql<number>`count(*)::int` })
    .from(notifications)
    .where(and(eq(notifications.appId, appId), gte(notifications.createdAt, new Date(Date.now() - 3_600_000))))
    .groupBy(notifications.userId)
  return new Set(rows.filter((r) => r.n >= APP_NOTIFICATION_LIMITS.perHour).map((r) => r.userId))
}

export async function sendAppNotification(appId: string, senderUserId: string, input: AppNotificationInput): Promise<AppNotificationResult> {
  const [app] = await db.select().from(apps).where(and(eq(apps.id, appId), isNull(apps.deletedAt))).limit(1)
  if (!app) throw new Error(`App not found`)
  const params = screenParams(input.params)
  if (input.screen) {
    // The published screens, else the editor's draft's (its preview).
    const target = { screen: input.screen, params }
    const readers = [publishedReader(app), headReader(app)]
    if (!readers.some((reader) => reader && !(`error` in navigateTarget(reader.pkg, target)))) throw new Error(`${input.screen} is not a screen of ${app.name}`)
  } else if (Object.keys(params).length) throw new Error(`params need a screen`)
  const requested = [...new Set(input.to?.length ? input.to : [senderUserId])]
  const limited = await overRate(app.id)
  const outcome = await notifyApp({
    app: { id: app.id, name: app.name, teamId: app.teamId },
    senderUserId,
    recipientIds: requested.filter((id) => !limited.has(id)),
    title: input.title,
    body: input.body || null,
    screen: input.screen || null,
    params,
  })
  return {
    sent: outcome.delivered,
    skipped: [
      ...requested.filter((id) => limited.has(id)).map((userId) => ({ userId, reason: `rateLimited` as const })),
      ...outcome.notMembers.map((userId) => ({ userId, reason: `notMember` as const })),
      ...outcome.declined.map((userId) => ({ userId, reason: `declined` as const })),
      ...outcome.deduped.map((userId) => ({ userId, reason: `duplicate` as const })),
    ],
  }
}
