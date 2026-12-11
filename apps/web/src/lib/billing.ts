import { TRPCError } from "@trpc/server"
import { allOn } from "@/db/all-on"
import { and, eq, gt, gte, isNotNull, isNull, or, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import {
  teamMembers,
  teams,
  appRecords,
  attachments,
  ciJobs,
  teamInvites,
  users,
  widgetConfigs,
  widgetSubmissions,
} from "@/db/schema"
import { isCloudInstance } from "@/lib/bootstrap-cloud"
import { PLAN_LIMIT_MESSAGE_PREFIX } from "@/lib/plan-limit-error"
import {
  PLAN_LIMITS,
  storageBudgetMb,
  type PlanLimits,
  type PlanTier,
} from "@/lib/plan-limits"

export type { PlanTier }

// Invisible abuse guard: a user may own at most this many teams on the cloud.
// Not shown in any pricing UI; it only exists to stop storage farming (N
// teams × the per-team storage budget).
export const FREE_OWNED_TEAMS_CAP = 10

// Every limit throw below uses PRECONDITION_FAILED + a message starting with
// PLAN_LIMIT_MESSAGE_PREFIX so clients can detect it (see
// lib/plan-limit-error.ts); older native builds match that prefix.
export function planLimitError(message: string): TRPCError {
  return new TRPCError({
    code: `PRECONDITION_FAILED`,
    message: `${PLAN_LIMIT_MESSAGE_PREFIX} ${message}`,
  })
}

export function getPlanLimits(plan: PlanTier): PlanLimits {
  return PLAN_LIMITS[plan]
}

// Defensive parse of the raw teams.comp_tier column value: the admin
// override. Only `unlimited` means anything since #EXP-2251 (a stale `team`
// value from the paid era reads as no override); the column is plain text.
export function parseCompTier(
  value: string | null | undefined
): PlanTier | null {
  return value === `unlimited` ? `unlimited` : null
}

// #EXP-2251: one free plan on the cloud, `unlimited` self-hosted or under an
// admin override. The single place a team's limits are resolved: future paid
// add-ons extend it here.
export async function getTeamPlan(
  teamId: string,
  // Inside a transaction, pass it: a second pool connection taken while this
  // one holds a lock deadlocks the pool (the dogfood wedge, spec §20).
  executor: Pick<typeof db, `select`> = db
): Promise<{ plan: PlanTier; limits: PlanLimits }> {
  if (!isCloudInstance()) {
    return { plan: `unlimited`, limits: PLAN_LIMITS.unlimited }
  }
  const [row] = await executor
    .select({ compTier: teams.compTier, storageBonusGb: teams.storageBonusGb })
    .from(teams)
    .where(eq(teams.id, teamId))
    .limit(1)
  const plan: PlanTier = parseCompTier(row?.compTier) ?? `free`
  if (plan === `unlimited`) return { plan, limits: PLAN_LIMITS.unlimited }
  // The free 500 MB plus the extra GB an admin granted (the admin slider).
  return {
    plan,
    limits: { ...PLAN_LIMITS.free, storageMb: storageBudgetMb(row?.storageBonusGb ?? 0) },
  }
}

// Number of teams the user OWNS.
export async function countOwnedTeams(userId: string): Promise<number> {
  const [row] = await db
    .select({ count: sql<number>`count(*)::int` })
    .from(teamMembers)
    .where(
      sql`${teamMembers.userId} = ${userId} AND ${teamMembers.role} = 'owner'`
    )
  return row?.count ?? 0
}

export type TeamUsage = {
  members: number
  storageMb: number
  widgetConfigs: number
}

export async function getTeamUsage(
  teamId: string
): Promise<TeamUsage> {
  // EXP-1291: conversation files and Guide pictures are `attachments` rows
  // too, so the one sum covers them.
  const [memberCount, [storageSum], [widgetCount], [ciLogSum]] =
    await Promise.all([
      countTeamMembers(teamId),
      // A media row's poster frame is a second blob on the same row
      // (EXP-824), so its bytes count toward the budget the upload path
      // checked them against.
      db
        .select({
          totalBytes: sql<string>`(coalesce(sum(${attachments.sizeBytes}), 0) + coalesce(sum(coalesce(${attachments.posterSizeBytes}, 0)), 0))::bigint`,
        })
        .from(attachments)
        .where(eq(attachments.teamId, teamId)),
      db
        .select({ count: sql<number>`count(*)::int` })
        .from(widgetConfigs)
        .where(eq(widgetConfigs.teamId, teamId)),
      // #EXP-1617: CI logs are chunk objects in the bucket too.
      db
        .select({ totalBytes: sql<string>`coalesce(sum(${ciJobs.logBytes}), 0)::bigint` })
        .from(ciJobs)
        .where(eq(ciJobs.teamId, teamId)),
    ])

  // #EXP-1616: an eCode repo's packs and kept backups live in the team
  // bucket too: they count toward the same budget. #EXP-1617: so do CI logs.
  const { teamRepoBytes } = await import(`@/lib/ecode/git-store`)
  const totalBytes =
    Number(storageSum.totalBytes) + (await teamRepoBytes(teamId)) + Number(ciLogSum?.totalBytes ?? 0)

  return {
    members: memberCount,
    storageMb: Math.round((totalBytes / (1024 * 1024)) * 10) / 10,
    widgetConfigs: widgetCount.count,
  }
}

// Widget submissions filed for the team's widgets in the trailing hour —
// display-only fuel for the settings usage bar (enforcement is the in-process
// token bucket in lib/widget/submit-limit.ts, which the two deliberately
// approximate: the bucket also counts honeypot-dropped attempts the DB never
// sees). NOT part of getTeamUsage — that runs on hot enforcement paths
// (invites, widget create, attachment upload) that don't need this join.
export async function countTeamWidgetSubmissionsLastHour(
  teamId: string
): Promise<number> {
  const [row] = await db
    .select({ count: sql<number>`count(*)::int` })
    .from(widgetSubmissions)
    .innerJoin(
      widgetConfigs,
      eq(widgetConfigs.id, widgetSubmissions.widgetConfigId)
    )
    .where(
      and(
        eq(widgetConfigs.teamId, teamId),
        gte(widgetSubmissions.createdAt, sql`now() - interval '1 hour'`)
      )
    )
  return row?.count ?? 0
}

// Team-create gate (teams.create): the invisible abuse guard. A user may
// own at most FREE_OWNED_TEAMS_CAP teams on the cloud; self-hosted is
// uncapped.
export async function assertCanCreateTeam(userId: string): Promise<void> {
  if (!isCloudInstance()) return

  const owned = await countOwnedTeams(userId)
  if (owned >= FREE_OWNED_TEAMS_CAP) {
    throw planLimitError(`up to ${FREE_OWNED_TEAMS_CAP} owned teams.`)
  }
}

// EXP-725: invite CAPACITY. Members are unlimited since #EXP-2251, so it is
// always `null` (= unlimited); kept for native builds that still ask.
export type InviteCapacity = { remaining: number | null }

export async function getInviteCapacity(
  _teamId: string
): Promise<InviteCapacity> {
  return { remaining: null }
}

// Lean member count: this runs on every members/invites shape change on the
// natives, so it must not drag getTeamUsage's storage sums along.
//
// EXP-1076: a member counts as a real account, or as a placeholder the
// team actually ASKED to join — an invite of its own that is unaccepted, was
// sent, and has not lapsed. The Linear import adds everyone it found so
// attributions land from day one; nobody invited those people, so they count
// only once an owner sends the first link. Uninvited placeholder → 0, live sent invite → 1,
// expired → 0, claimed account → 1. The join adds no selected column, so
// every caller's row shape is unchanged.
export async function countTeamMembers(teamId: string): Promise<number> {
  const [row] = await db
    .select({ count: sql<number>`count(*)::int` })
    .from(teamMembers)
    .innerJoin(users, eq(users.id, teamMembers.userId))
    .where(
      and(
        eq(teamMembers.teamId, teamId),
        or(
          isNull(users.placeholderAt),
          sql`exists (select 1 from ${teamInvites} where ${and(
            eq(teamInvites.placeholderUserId, teamMembers.userId),
            eq(teamInvites.teamId, teamMembers.teamId),
            isNull(teamInvites.acceptedAt),
            isNotNull(teamInvites.sentAt),
            gt(teamInvites.expiresAt, sql`now()`)
          )})`
        )
      )
    )
  return row?.count ?? 0
}

// VAPP-122: app records per team (plan-limits `appRecords`; every record
// syncs to every member's clients). Pure gate, exported for unit tests.
export function assertAppRecordCreatable(limits: PlanLimits, currentCount: number, adding = 1): void {
  // VAPP-121: an import adds many at once; the quota holds for all of them.
  if (currentCount + adding > limits.appRecords) {
    throw planLimitError(`up to ${limits.appRecords.toLocaleString(`en-US`)} app records in this team.`)
  }
}

/** Live (not trashed) records across the team's apps (`tx` = count inside
 *  the write transaction). */
export async function countTeamAppRecords(teamId: string, tx: Pick<typeof db, `select`> = db): Promise<number> {
  const [row] = await tx
    .select({ count: sql<number>`count(*)::int` })
    .from(appRecords)
    .where(and(eq(appRecords.teamId, teamId), isNull(appRecords.deletedAt)))
  return row?.count ?? 0
}

// Record-create gate (apps.records.upsert without an id). Self-hosted is
// unlimited. Called INSIDE the insert's transaction behind the team's
// advisory lock (`apps.ts`), so two creates at the limit cannot both pass.
export async function assertCanCreateAppRecord(teamId: string, tx: Pick<typeof db, `select`> = db, adding = 1): Promise<void> {
  if (!isCloudInstance()) return
  const [{ limits }, count] = await allOn(tx, [() => getTeamPlan(teamId, tx), () => countTeamAppRecords(teamId, tx)])
  assertAppRecordCreatable(limits, count, adding)
}

// #FEED-279: the refusal is a WALL an agent reports, so it names the limit,
// what the team uses, what the upload would add and where an owner sees it
// (a bare "250 MB" read as a failing upload, and `pr open` then failed on
// the missing picture). Everything `getTeamUsage` sums is named.
function formatStorageMb(mb: number): string {
  return mb >= 1024 ? `${Math.round((mb / 1024) * 10) / 10} GB` : `${Math.round(mb * 10) / 10} MB`
}

export function storageLimitMessage(limitMb: number, usedMb: number, additionalBytes: number): string {
  const adds =
    additionalBytes > 0 ? ` and this upload adds ${formatStorageMb(Math.max(additionalBytes / (1024 * 1024), 0.1))}` : ``
  return `up to ${formatStorageMb(limitMb)} of storage (attachments, session results, repositories and CI logs). The team uses ${formatStorageMb(usedMb)}${adds}. An owner sees the use and deletes files in Settings → Storage.`
}

export async function assertWithinStorageLimit(
  teamId: string,
  additionalBytes: number
): Promise<void> {
  if (!isCloudInstance()) return

  const [{ limits }, usage] = await Promise.all([
    getTeamPlan(teamId),
    getTeamUsage(teamId),
  ])

  if (limits.storageMb === Infinity) return

  const limitBytes = limits.storageMb * 1024 * 1024
  const currentBytes = usage.storageMb * 1024 * 1024
  if (currentBytes + additionalBytes > limitBytes) {
    throw planLimitError(storageLimitMessage(limits.storageMb, usage.storageMb, additionalBytes))
  }
}
