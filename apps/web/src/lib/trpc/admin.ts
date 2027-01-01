import { keysCheckedAtEnd } from "@/db/foreign-keys"
import { endAccountSpacesInTx, endSpacesInTx, finishEndedSpaces, spacesOfTeam, type EndedSpace } from "@/lib/spaces/end"
import { z } from "zod"
import { TRPCError } from "@trpc/server"
import {
  and,
  desc,
  eq,
  getTableName,
  ilike,
  inArray,
  isNotNull,
  isNull,
  lt,
  ne,
  or,
  sql,
  type Column,
} from "drizzle-orm"
import { router, adminProcedure, credentialStands, generateTxId } from "@/lib/trpc"
import { users, accounts, sessions } from "@/db/auth-schema"
import {
  attachments,
  teams,
  teamMembers,
  boards,
  issues,
  issueEvents,
  emailBounces,
  emailDeliveries,
  creem_subscriptions,
  devices,
  userClientPlatforms,
  sessions as agentSessions,
  repositories,
  cloudDevices,
  cloudEntitlements,
} from "@/db/schema"
import { cloudTierValues } from "@exp/db-schema/domain"
import { suppressSesDestination } from "@/lib/email"
import { clearDeviceKey, dropDeviceShare } from "@/lib/trpc/devices"
import { escapeLikePattern } from "@/lib/like-pattern"
import {
  getTeamPlan,
  getTeamUsage,
  parseCompTier,
  type PlanTier,
} from "@/lib/billing"
import { MAX_STORAGE_BONUS_GB } from "@/lib/plan-limits"
import { deleteStorageObjects } from "@/lib/storage/issue-attachment-cleanup"
import { collectTeamStorageKeys } from "@/lib/storage/team-storage-keys"
import {
  collectPlaceholderMemberIds,
  deletePlaceholdersIfOrphaned,
} from "@/lib/placeholder-members"
import { invalidateMembershipCaches } from "@/lib/auth/membership-cache"
import { invalidateSessionCache } from "@/lib/auth/resolve-bearer"
import { isCloudInstance } from "@/lib/bootstrap-cloud"
import { deleteUserRowInTx, guardAndCleanupTeamsForUserDeletion } from "@/lib/account-deletion"
import { kickCloudScheduler } from "@/lib/cloud/scheduler"
import {
  relayKillDeletedBestEffort,
  relayKillSessionsBestEffort,
  teamKillTargets,
  type KillTarget,
} from "@/lib/sessions/lifecycle"
import { dropAccountKeysInTx } from "@/lib/sessions/tree-keys"
import { relayDisconnect } from "@/lib/steer"
import {
  captureOAuthTokens,
  revokeOAuthTokensBestEffort,
} from "@/lib/auth/oauth-revocation"
import {
  ACTIVE_SUBSCRIPTION_STATUSES,
  cancelCreemSubscriptionsBestEffort,
  getActiveTeamSubscription,
  type CancellableSubscription,
} from "@/lib/billing/creem-subscriptions"
import { assertTeamDeletableBilling } from "@/lib/billing/billing-handover"
import type { db as Database } from "@/db/connection"
import { platformsByUserSubquery } from "@/lib/client-platforms"

function bytesToMb(bytes: number): number {
  return Math.round((bytes / (1024 * 1024)) * 10) / 10
}

// The team's plan for admin read surfaces, mirroring getTeamPlan: free on
// the cloud unless an admin override (comp_tier `unlimited`) lifts it,
// unlimited self-hosted (#EXP-2251).
function effectivePlanForAdmin(
  cloud: boolean,
  rawCompTier: string | null
): { plan: PlanTier; compTier: PlanTier | null; compApplied: boolean } {
  const compTier = parseCompTier(rawCompTier)
  if (!cloud) return { plan: `unlimited`, compTier, compApplied: false }
  return { plan: compTier ?? `free`, compTier, compApplied: compTier !== null }
}

// email_deliveries.kind values (documented varchar — schema.ts). `notification`
// is the legacy pre-digest per-event kind, kept so old rows stay filterable.
export const EMAIL_DELIVERY_KINDS = [
  `digest`,
  `team_invite`,
  `reporter_reply`,
  `reporter_confirmation`,
  // Legacy kinds of the retired helpdesk (SLOP-4): old rows stay filterable.
  `support_reply`,
  `support_confirmation`,
  `widget_resolution`,
  `password_reset`,
  `password_changed`,
  `sign_in_code`,
  `email_verification`,
  `contact`,
  `notification`,
] as const

export const EMAIL_DELIVERY_STATUSES = [
  `queued`,
  `sent`,
  `failed`,
  `suppressed`,
  `bounced`,
  `complained`,
] as const

// EXP-835/SLOP-7: did the user connect GitHub? Their connection IS the
// Better Auth `github` account row (lib/integrations/github-user.ts).
// Always table-qualified: Drizzle renders bare `"id"` in single-table
// selects, which a correlated subquery would bind to its OWN table.
function qcol(column: Column) {
  return sql`${sql.identifier(getTableName(column.table))}.${sql.identifier(column.name)}`
}

function githubConnectedSql(userId: Column) {
  return sql<boolean>`exists (select 1 from ${accounts} where ${qcol(accounts.userId)} = ${qcol(userId)} and ${qcol(accounts.providerId)} = 'github')`
}

export const adminRouter = router({
  listUsers: adminProcedure.query(async ({ ctx }) => {
    // EXP-759: one grouped 1:0..1 subquery per user for the client-platform
    // ledger, so the existing join fan-out stays as it is.
    const ucp = platformsByUserSubquery(ctx.db)
    const rows = await ctx.db
      .select({
        id: users.id,
        name: users.name,
        email: users.email,
        image: users.image,
        isAdmin: users.isAdmin,
        createdAt: users.createdAt,
        teamCount: sql<number>`count(distinct ${teamMembers.teamId})::int`,
        providers: sql<string[]>`coalesce(array_agg(distinct ${accounts.providerId}) filter (where ${accounts.providerId} is not null), '{}')`,
        platforms: sql<string[]>`coalesce(${ucp.platforms}, '{}')`,
        // max() is duplicate-insensitive, so the join fan-out that forces the
        // count(distinct …) above is harmless here.
        lastLoginAt: sql<Date | null>`max(${sessions.createdAt})`,
        // Native-only users never refresh a web session cookie; the platform
        // ledger's last touch keeps them from reading "—" (sessions.updated_at
        // is timestamp WITHOUT tz — cast so greatest() compares one type).
        lastActiveAt: sql<
          Date | null
        >`greatest(max(${sessions.updatedAt})::timestamptz, ${ucp.lastSeenAt})`,
        // EXP-835: correlated per-user subqueries — no extra join fan-out.
        githubConnected: githubConnectedSql(users.id),
        sharedRepoCount: sql<number>`(select count(*) from ${repositories} where ${qcol(repositories.sharedByUserId)} = ${qcol(users.id)})::int`,
      })
      .from(users)
      .leftJoin(teamMembers, eq(teamMembers.userId, users.id))
      .leftJoin(accounts, eq(accounts.userId, users.id))
      .leftJoin(sessions, eq(sessions.userId, users.id))
      .leftJoin(ucp, eq(ucp.userId, users.id))
      .groupBy(users.id, ucp.platforms, ucp.lastSeenAt)
      .orderBy(desc(users.createdAt))

    return rows
  }),

  // EXP-759: who uses which client. Rows come from user_client_platforms
  // (touched on every authenticated API request); "first platform" is the
  // platform with the earliest first_seen_at per user — for accounts older
  // than the ledger that is the migration backfill's guess.
  platforms: adminProcedure.query(async ({ ctx }) => {
    const perUser = ctx.db
      .select({
        userId: userClientPlatforms.userId,
        n: sql<number>`count(*)::int`.as(`n`),
      })
      .from(userClientPlatforms)
      .groupBy(userClientPlatforms.userId)
      .as(`per_user`)
    const firstPlatform = ctx.db
      .selectDistinctOn([userClientPlatforms.userId], {
        userId: userClientPlatforms.userId,
        platform: userClientPlatforms.platform,
      })
      .from(userClientPlatforms)
      .orderBy(
        userClientPlatforms.userId,
        userClientPlatforms.firstSeenAt,
        userClientPlatforms.platform
      )
      .as(`first_platform`)
    const [byPlatform, [breadth], firstByPlatform, [userTotal]] =
      await Promise.all([
        ctx.db
          .select({
            platform: userClientPlatforms.platform,
            users: sql<number>`count(*)::int`,
            active7d: sql<number>`count(*) filter (where ${userClientPlatforms.lastSeenAt} >= now() - interval '7 days')::int`,
            active30d: sql<number>`count(*) filter (where ${userClientPlatforms.lastSeenAt} >= now() - interval '30 days')::int`,
          })
          .from(userClientPlatforms)
          .groupBy(userClientPlatforms.platform)
          .orderBy(sql`count(*) desc`),
        ctx.db
          .select({
            usersWithAny: sql<number>`count(*)::int`,
            multiPlatform: sql<number>`count(*) filter (where ${perUser.n} >= 2)::int`,
          })
          .from(perUser),
        ctx.db
          .select({
            platform: firstPlatform.platform,
            users: sql<number>`count(*)::int`,
          })
          .from(firstPlatform)
          .groupBy(firstPlatform.platform)
          .orderBy(sql`count(*) desc`),
        ctx.db.select({ count: sql<number>`count(*)::int` }).from(users),
      ])
    return {
      byPlatform,
      usersWithAny: breadth?.usersWithAny ?? 0,
      multiPlatform: breadth?.multiPlatform ?? 0,
      usersTotal: userTotal?.count ?? 0,
      firstPlatform: firstByPlatform,
    }
  }),

  setUserAdmin: adminProcedure
    .use(credentialStands)
    .input(
      z.object({
        userId: z.string(),
        isAdmin: z.boolean(),
      })
    )
    .mutation(async ({ ctx, input }) => {
      // Block demoting the last admin (including self).
      if (!input.isAdmin) {
        const [{ adminCount }] = await ctx.db
          .select({ adminCount: sql<number>`count(*)::int` })
          .from(users)
          .where(eq(users.isAdmin, true))
        if (
          adminCount <= 1 &&
          (await isTargetAdmin(ctx.db, input.userId))
        ) {
          throw new TRPCError({
            code: `BAD_REQUEST`,
            message: `Cannot demote the last admin`,
          })
        }
      }

      await ctx.db
        .update(users)
        .set({ isAdmin: input.isAdmin, updatedAt: new Date() })
        .where(eq(users.id, input.userId))

      return { ok: true }
    }),

  deleteUser: adminProcedure
    .input(z.object({ userId: z.string() }))
    .mutation(async ({ ctx, input }) => {
      if (input.userId === ctx.session.user.id) {
        throw new TRPCError({
          code: `BAD_REQUEST`,
          message: `Cannot delete yourself`,
        })
      }

      const [target] = await ctx.db
        .select({ isAdmin: users.isAdmin })
        .from(users)
        .where(eq(users.id, input.userId))
        .limit(1)
      if (!target) {
        throw new TRPCError({ code: `NOT_FOUND`, message: `User not found` })
      }

      // Block deleting the last admin.
      if (target.isAdmin) {
        const [{ adminCount }] = await ctx.db
          .select({ adminCount: sql<number>`count(*)::int` })
          .from(users)
          .where(eq(users.isAdmin, true))
        if (adminCount <= 1) {
          throw new TRPCError({
            code: `BAD_REQUEST`,
            message: `Cannot delete the last admin`,
          })
        }
      }

      // OAuth grants to revoke after the delete (Apple pairing, guideline
      // 5.1.1(v); Google/OIDC refresh tokens) — captured now because the
      // accounts rows cascade with the users row. Rows without tokens
      // (password logins, native-idToken pairings) are skipped.
      const oauthTokens = await captureOAuthTokens(ctx.db, input.userId)

      let storageKeys: string[] = []
      // Only the subscriptions funding SOLO teams this delete destroys are
      // cancelled — the plans of teams that survive the user belong to those
      // teams (REV2-55, lib/billing/billing-handover.ts).
      let doomedSubscriptions: CancellableSubscription[] = []
      // Cross-account coding sessions the cleanup ended in-tx (EXP-445).
      let endedSessionIds: string[] = []
      let endedKillReasons = new Map<string, string>()
      let endedSpaces: EndedSpace[] = []
      await ctx.db.transaction(async (tx) => {
        // Same orphan safety as users.deleteAccount (lib/account-deletion.ts):
        // fail closed when the user is the sole owner of a team that
        // still has other members — an admin delete must not silently strand
        // a team — delete teams where nobody else has joined, and scrub the
        // address out of mentions + email residue.
        // #EXP-2161: their member space, and the ones their machines host.
        endedSpaces = await endAccountSpacesInTx(tx, input.userId)
        const cleanup = await guardAndCleanupTeamsForUserDeletion(
          tx,
          input.userId,
          `admin`
        )
        storageKeys = cleanup.storageKeys
        doomedSubscriptions = cleanup.doomedTeamSubscriptions
        endedSessionIds = cleanup.endedSessionIds
        endedKillReasons = cleanup.endedKillReasons
        // #EXP-1951: the trees their installs read are due for rotation.
        await dropAccountKeysInTx(tx, input.userId)
        await deleteUserRowInTx(tx, input.userId)
      })
      // Post-commit: the users-row cascade dropped memberships (and possibly
      // whole solo teams), and the dead user's tokens must stop resolving.
      invalidateMembershipCaches()
      invalidateSessionCache()
      // The host of their cloud device hears of it now, or once it is back.
      kickCloudScheduler()

      // Best-effort AFTER commit: a Creem API failure logs loudly but never
      // leaves the user half-deleted.
      await cancelCreemSubscriptionsBestEffort(doomedSubscriptions)
      // Blobs stranded by the deletes above, collected by the shared helper:
      // every attachment of the SOLO teams it destroyed, plus this user's
      // ISSUE-DRAFT uploads in EVERY team (EXP-878; the draft rows cascade
      // with the user). Attachments this user merely uploaded into a
      // SURVIVING team's issues are not here (REV2-36): `uploader_id` is
      // `set null`, so those rows (and their blobs) outlive the account.
      await deleteStorageObjects(storageKeys)
      // Revoke the deleted user's provider grants (best-effort).
      await revokeOAuthTokensBestEffort(oauthTokens)
      // Tear the shared-device runs down immediately (EXP-445); the committed
      // `ended` rows above are the durable signal either way.
      await relayKillSessionsBestEffort(endedSessionIds, endedKillReasons)
      await finishEndedSpaces(endedSpaces)
      void relayDisconnect(input.userId)

      return { ok: true }
    }),

  listTeams: adminProcedure.query(async ({ ctx }) => {
    const wsRows = await ctx.db
      .select({
        id: teams.id,
        name: teams.name,
        slug: teams.slug,
        compTier: teams.compTier,
        createdAt: teams.createdAt,
      })
      .from(teams)
      .orderBy(desc(teams.createdAt))

    if (wsRows.length === 0) return []

    const ids = wsRows.map((w) => w.id)

    // Grouped queries only — one per aggregate, never per team (the old
    // implementation ran getTeamPlan once per row).
    const [memberRows, boardRows, issueRows, storageRows, ownerRows, subRows] =
      await Promise.all([
        ctx.db
          .select({
            teamId: teamMembers.teamId,
            count: sql<number>`count(*)::int`,
          })
          .from(teamMembers)
          .where(inArray(teamMembers.teamId, ids))
          .groupBy(teamMembers.teamId),
        ctx.db
          .select({
            teamId: boards.teamId,
            count: sql<number>`count(*)::int`,
          })
          .from(boards)
          .where(inArray(boards.teamId, ids))
          .groupBy(boards.teamId),
        ctx.db
          .select({
            teamId: boards.teamId,
            count: sql<number>`count(${issues.id})::int`,
          })
          .from(issues)
          .innerJoin(boards, eq(boards.id, issues.boardId))
          .where(inArray(boards.teamId, ids))
          .groupBy(boards.teamId),
        ctx.db
          .select({
            teamId: attachments.teamId,
            totalBytes: sql<string>`coalesce(sum(${attachments.sizeBytes}), 0)::bigint`,
          })
          .from(attachments)
          .where(inArray(attachments.teamId, ids))
          .groupBy(attachments.teamId),
        ctx.db
          .select({
            teamId: teamMembers.teamId,
            userId: users.id,
            name: users.name,
            email: users.email,
          })
          .from(teamMembers)
          .innerJoin(users, eq(users.id, teamMembers.userId))
          .where(
            and(
              inArray(teamMembers.teamId, ids),
              eq(teamMembers.role, `owner`)
            )
          ),
        ctx.db
          .select({
            teamId: creem_subscriptions.teamId,
            productId: creem_subscriptions.productId,
            seats: creem_subscriptions.seats,
            status: creem_subscriptions.status,
            periodEnd: creem_subscriptions.periodEnd,
          })
          .from(creem_subscriptions)
          .where(
            and(
              inArray(creem_subscriptions.teamId, ids),
              inArray(creem_subscriptions.status, ACTIVE_SUBSCRIPTION_STATUSES)
            )
          )
          .orderBy(desc(creem_subscriptions.seats)),
      ])

    const memberCounts = new Map(memberRows.map((r) => [r.teamId, r.count]))
    const boardCounts = new Map(boardRows.map((r) => [r.teamId, r.count]))
    const issueCounts = new Map(issueRows.map((r) => [r.teamId, r.count]))
    const storageMbByWs = new Map(
      storageRows.map((r) => [r.teamId, bytesToMb(Number(r.totalBytes))])
    )
    const ownersByWs = new Map<
      string,
      { id: string; name: string; email: string }[]
    >()
    for (const o of ownerRows) {
      const list = ownersByWs.get(o.teamId) ?? []
      list.push({ id: o.userId, name: o.name, email: o.email })
      ownersByWs.set(o.teamId, list)
    }
    // Rows arrive seats-desc, so the first row per team is the same
    // most-seats-wins subscription getTeamPlan resolves.
    const subByWs = new Map<string, (typeof subRows)[number]>()
    for (const s of subRows) {
      if (s.teamId && !subByWs.has(s.teamId)) {
        subByWs.set(s.teamId, s)
      }
    }

    const cloud = isCloudInstance()

    return wsRows.map((w) => {
      const sub = subByWs.get(w.id) ?? null
      const { plan, compTier, compApplied } = effectivePlanForAdmin(
        cloud,
        w.compTier
      )
      return {
        id: w.id,
        name: w.name,
        slug: w.slug,
        createdAt: w.createdAt,
        plan,
        compTier,
        compApplied,
        subscription: sub
          ? {
              seats: sub.seats,
              status: sub.status,
              periodEnd: sub.periodEnd,
            }
          : null,
        memberCount: memberCounts.get(w.id) ?? 0,
        boardCount: boardCounts.get(w.id) ?? 0,
        issueCount: issueCounts.get(w.id) ?? 0,
        storageMb: storageMbByWs.get(w.id) ?? 0,
        owners: ownersByWs.get(w.id) ?? [],
      }
    })
  }),

  getTeamDetail: adminProcedure
    .input(z.object({ teamId: z.string().uuid() }))
    .query(async ({ ctx, input }) => {
      const [ws] = await ctx.db
        .select({
          id: teams.id,
          name: teams.name,
          slug: teams.slug,
          iconUrl: teams.iconUrl,
          compTier: teams.compTier,
          storageBonusGb: teams.storageBonusGb,
          createdAt: teams.createdAt,
        })
        .from(teams)
        .where(eq(teams.id, input.teamId))
        .limit(1)
      if (!ws) {
        throw new TRPCError({ code: `NOT_FOUND`, message: `Team not found` })
      }

      const [
        planData,
        usage,
        subscription,
        [issueCountRow],
        memberRows,
        boardRows,
        eventRows,
      ] = await Promise.all([
        // Already comp-aware (the comp floor lives in getTeamPlan).
        getTeamPlan(input.teamId),
        getTeamUsage(input.teamId),
        getActiveTeamSubscription(input.teamId),
        ctx.db
          .select({ count: sql<number>`count(${issues.id})::int` })
          .from(issues)
          .innerJoin(boards, eq(boards.id, issues.boardId))
          .where(eq(boards.teamId, input.teamId)),
        ctx.db
          .select({
            userId: users.id,
            name: users.name,
            email: users.email,
            image: users.image,
            role: teamMembers.role,
            memberSince: teamMembers.createdAt,
            lastActiveAt: sql<Date | null>`max(${sessions.updatedAt})`,
          })
          .from(teamMembers)
          .innerJoin(users, eq(users.id, teamMembers.userId))
          .leftJoin(sessions, eq(sessions.userId, users.id))
          .where(eq(teamMembers.teamId, input.teamId))
          .groupBy(users.id, teamMembers.id)
          .orderBy(desc(teamMembers.createdAt)),
        ctx.db
          .select({
            id: boards.id,
            name: boards.name,
            slug: boards.slug,
            deletedAt: boards.deletedAt,
            createdAt: boards.createdAt,
            issueCount: sql<number>`count(${issues.id})::int`,
          })
          .from(boards)
          .leftJoin(issues, eq(issues.boardId, boards.id))
          .where(eq(boards.teamId, input.teamId))
          .groupBy(boards.id)
          .orderBy(desc(boards.createdAt)),
        ctx.db
          .select({
            id: issueEvents.id,
            type: issueEvents.type,
            payload: issueEvents.payload,
            createdAt: issueEvents.createdAt,
            issueIdentifier: issues.identifier,
            issueTitle: issues.title,
            actorName: users.name,
            actorEmail: users.email,
          })
          .from(issueEvents)
          .innerJoin(issues, eq(issues.id, issueEvents.issueId))
          .leftJoin(users, eq(users.id, issueEvents.actorUserId))
          .where(eq(issueEvents.teamId, input.teamId))
          .orderBy(desc(issueEvents.createdAt))
          .limit(50),
      ])

      // email_deliveries has no team column — scope via BOTH linkages it
      // does have: the recipient being a member (digest/notification mail) and
      // the issue living in this team (covers widget_resolution rows,
      // whose user_id is null because widget reporters have no users row).
      const memberIds = memberRows.map((m) => m.userId)
      const emailRows = await ctx.db
        .select({
          id: emailDeliveries.id,
          toEmail: emailDeliveries.toEmail,
          subject: emailDeliveries.subject,
          kind: emailDeliveries.kind,
          status: emailDeliveries.status,
          provider: emailDeliveries.provider,
          error: emailDeliveries.error,
          sentAt: emailDeliveries.sentAt,
          createdAt: emailDeliveries.createdAt,
          issueIdentifier: issues.identifier,
        })
        .from(emailDeliveries)
        .leftJoin(issues, eq(issues.id, emailDeliveries.issueId))
        .leftJoin(boards, eq(boards.id, issues.boardId))
        .where(
          or(
            memberIds.length
              ? inArray(emailDeliveries.userId, memberIds)
              : sql`false`,
            eq(boards.teamId, input.teamId)
          )
        )
        .orderBy(desc(emailDeliveries.createdAt))
        .limit(50)

      const compTier = parseCompTier(ws.compTier)

      return {
        team: {
          id: ws.id,
          name: ws.name,
          slug: ws.slug,
          iconUrl: ws.iconUrl,
          createdAt: ws.createdAt,
        },
        plan: planData.plan,
        limits: {
          seats: planData.limits.seats,
          storageMb: planData.limits.storageMb,
          widgetConfigs: planData.limits.widgetConfigs,
        },
        compTier,
        // True when the admin override determines the plan.
        compApplied: isCloudInstance() && compTier !== null,
        // #EXP-2251: the extra free GB on top of the free 500 MB (the slider).
        storageBonusGb: ws.storageBonusGb,
        subscription: subscription
          ? {
              id: subscription.id,
              productId: subscription.productId,
              seats: subscription.seats,
              status: subscription.status,
              periodStart: subscription.periodStart,
              periodEnd: subscription.periodEnd,
              cancelAtPeriodEnd: subscription.cancelAtPeriodEnd,
            }
          : null,
        usage,
        issueCount: issueCountRow?.count ?? 0,
        members: memberRows,
        boards: boardRows,
        events: eventRows,
        emailDeliveries: emailRows,
      }
    }),

  getUserDetail: adminProcedure
    .input(z.object({ userId: z.string() }))
    .query(async ({ ctx, input }) => {
      const [user] = await ctx.db
        .select({
          id: users.id,
          name: users.name,
          email: users.email,
          image: users.image,
          isAdmin: users.isAdmin,
          createdAt: users.createdAt,
        })
        .from(users)
        .where(eq(users.id, input.userId))
        .limit(1)
      if (!user) {
        throw new TRPCError({ code: `NOT_FOUND`, message: `User not found` })
      }

      const [
        providerRows,
        membershipRows,
        sessionRows,
        emailRows,
        [issueCountRow],
        platformRows,
        deviceRows,
        [githubAccountRow],
        sharedRepoRows,
        [codingSessionRow],
      ] =
        await Promise.all([
          ctx.db
            .select({ providerId: accounts.providerId })
            .from(accounts)
            .where(eq(accounts.userId, input.userId)),
          ctx.db
            .select({
              teamId: teamMembers.teamId,
              role: teamMembers.role,
              memberSince: teamMembers.createdAt,
              name: teams.name,
              slug: teams.slug,
              compTier: teams.compTier,
            })
            .from(teamMembers)
            .innerJoin(teams, eq(teams.id, teamMembers.teamId))
            .where(eq(teamMembers.userId, input.userId))
            .orderBy(desc(teamMembers.createdAt)),
          ctx.db
            .select({
              id: sessions.id,
              createdAt: sessions.createdAt,
              updatedAt: sessions.updatedAt,
              expiresAt: sessions.expiresAt,
              ipAddress: sessions.ipAddress,
              userAgent: sessions.userAgent,
            })
            .from(sessions)
            .where(eq(sessions.userId, input.userId))
            .orderBy(desc(sessions.updatedAt))
            .limit(20),
          ctx.db
            .select({
              id: emailDeliveries.id,
              toEmail: emailDeliveries.toEmail,
              subject: emailDeliveries.subject,
              kind: emailDeliveries.kind,
              status: emailDeliveries.status,
              provider: emailDeliveries.provider,
              error: emailDeliveries.error,
              sentAt: emailDeliveries.sentAt,
              createdAt: emailDeliveries.createdAt,
              issueIdentifier: issues.identifier,
            })
            .from(emailDeliveries)
            .leftJoin(issues, eq(issues.id, emailDeliveries.issueId))
            .where(eq(emailDeliveries.userId, input.userId))
            .orderBy(desc(emailDeliveries.createdAt))
            .limit(50),
          ctx.db
            .select({ count: sql<number>`count(*)::int` })
            .from(issues)
            .where(eq(issues.creatorId, input.userId)),
          // EXP-759: the client-platform ledger + registered machines.
          ctx.db
            .select({
              platform: userClientPlatforms.platform,
              firstSeenAt: userClientPlatforms.firstSeenAt,
              lastSeenAt: userClientPlatforms.lastSeenAt,
              lastVersion: userClientPlatforms.lastVersion,
            })
            .from(userClientPlatforms)
            .where(eq(userClientPlatforms.userId, input.userId))
            .orderBy(userClientPlatforms.firstSeenAt),
          ctx.db
            .select({
              id: devices.id,
              label: devices.label,
              kind: devices.kind,
              platform: devices.platform,
              version: devices.version,
              lastSeenAt: devices.lastSeenAt,
              createdAt: devices.createdAt,
              sharedTeamIds: devices.sharedTeamIds,
              agents: devices.agents,
            })
            .from(devices)
            .where(eq(devices.userId, input.userId))
            .orderBy(desc(devices.lastSeenAt)),
          // EXP-835/SLOP-7: the GitHub connection (the `github` account row).
          ctx.db
            .select({ createdAt: accounts.createdAt })
            .from(accounts)
            .where(
              and(
                eq(accounts.userId, input.userId),
                eq(accounts.providerId, `github`)
              )
            )
            .limit(1),
          ctx.db
            .select({
              id: repositories.id,
              fullName: repositories.fullName,
              createdAt: repositories.createdAt,
              inaccessibleAt: repositories.inaccessibleAt,
              archivedAt: repositories.archivedAt,
              teamId: teams.id,
              teamName: teams.name,
            })
            .from(repositories)
            .innerJoin(teams, eq(teams.id, repositories.teamId))
            .where(eq(repositories.sharedByUserId, input.userId))
            .orderBy(desc(repositories.createdAt)),
          ctx.db
            .select({ count: sql<number>`count(*)::int` })
            .from(agentSessions)
            .where(eq(agentSessions.userId, input.userId)),
        ])

      // One grouped subscription query for all of the user's teams —
      // same effective-plan resolution as listTeams, no per-row lookups.
      const wsIds = membershipRows.map((m) => m.teamId)
      const subRows = wsIds.length
        ? await ctx.db
            .select({
              teamId: creem_subscriptions.teamId,
              productId: creem_subscriptions.productId,
              seats: creem_subscriptions.seats,
            })
            .from(creem_subscriptions)
            .where(
              and(
                inArray(creem_subscriptions.teamId, wsIds),
                inArray(creem_subscriptions.status, ACTIVE_SUBSCRIPTION_STATUSES)
              )
            )
            .orderBy(desc(creem_subscriptions.seats))
        : []
      const subByWs = new Map<string, (typeof subRows)[number]>()
      for (const s of subRows) {
        if (s.teamId && !subByWs.has(s.teamId)) {
          subByWs.set(s.teamId, s)
        }
      }
      const cloud = isCloudInstance()

      return {
        user: {
          ...user,
          providers: providerRows.map((p) => p.providerId),
        },
        teams: membershipRows.map((m) => {
          const { plan, compApplied } = effectivePlanForAdmin(
            cloud,
            m.compTier
          )
          return {
            id: m.teamId,
            name: m.name,
            slug: m.slug,
            role: m.role,
            memberSince: m.memberSince,
            plan,
            compApplied,
          }
        }),
        sessions: sessionRows,
        emailDeliveries: emailRows,
        createdIssuesCount: issueCountRow?.count ?? 0,
        platforms: platformRows,
        devices: deviceRows,
        github: {
          connected: githubAccountRow !== undefined,
          connectedAt: githubAccountRow?.createdAt ?? null,
          sharedRepos: sharedRepoRows,
        },
        codingSessionCount: codingSessionRow?.count ?? 0,
      }
    }),

  setTeamCompTier: adminProcedure
    .input(
      z.object({
        teamId: z.string().uuid(),
        // The admin override (#EXP-2251): `unlimited` lifts every limit,
        // null clears it back to the free cloud plan.
        compTier: z.enum([`unlimited`]).nullable(),
      })
    )
    .mutation(async ({ ctx, input }) => {
      const updated = await ctx.db
        .update(teams)
        .set({ compTier: input.compTier, updatedAt: new Date() })
        .where(eq(teams.id, input.teamId))
        .returning({ id: teams.id })
      if (updated.length === 0) {
        throw new TRPCError({ code: `NOT_FOUND`, message: `Team not found` })
      }
      return { ok: true }
    }),

  // #EXP-2251: extra free storage an admin grants a team, in whole GB on
  // top of the cloud's free 500 MB (the admin team page's slider).
  setTeamStorageBonus: adminProcedure
    .input(
      z.object({
        teamId: z.string().uuid(),
        storageBonusGb: z.number().int().min(0).max(MAX_STORAGE_BONUS_GB),
      })
    )
    .mutation(async ({ ctx, input }) => {
      const updated = await ctx.db
        .update(teams)
        .set({ storageBonusGb: input.storageBonusGb, updatedAt: new Date() })
        .where(eq(teams.id, input.teamId))
        .returning({ id: teams.id })
      if (updated.length === 0) {
        throw new TRPCError({ code: `NOT_FOUND`, message: `Team not found` })
      }
      return { ok: true }
    }),

  overview: adminProcedure.query(async ({ ctx }) => {
    const signupDay = sql<string>`to_char(date_trunc('day', ${users.createdAt}), 'YYYY-MM-DD')`
    const wsDay = sql<string>`to_char(date_trunc('day', ${teams.createdAt}), 'YYYY-MM-DD')`

    const [
      [userCount],
      [teamCount],
      [boardCount],
      [issueCount],
      [storageSum],
      subRows,
      signupRows,
      wsCreatedRows,
      [activation],
    ] = await Promise.all([
      ctx.db.select({ count: sql<number>`count(*)::int` }).from(users),
      ctx.db.select({ count: sql<number>`count(*)::int` }).from(teams),
      ctx.db.select({ count: sql<number>`count(*)::int` }).from(boards),
      ctx.db.select({ count: sql<number>`count(*)::int` }).from(issues),
      ctx.db
        .select({
          totalBytes: sql<string>`coalesce(sum(${attachments.sizeBytes}), 0)::bigint`,
        })
        .from(attachments),
      ctx.db
        .select({
          productId: creem_subscriptions.productId,
          seats: creem_subscriptions.seats,
        })
        .from(creem_subscriptions)
        .where(
          and(
            inArray(creem_subscriptions.status, ACTIVE_SUBSCRIPTION_STATUSES),
            isNotNull(creem_subscriptions.teamId)
          )
        ),
      ctx.db
        .select({ day: signupDay, count: sql<number>`count(*)::int` })
        .from(users)
        .where(sql`${users.createdAt} >= now() - interval '30 days'`)
        .groupBy(signupDay)
        .orderBy(signupDay),
      ctx.db
        .select({ day: wsDay, count: sql<number>`count(*)::int` })
        .from(teams)
        .where(sql`${teams.createdAt} >= now() - interval '30 days'`)
        .groupBy(wsDay)
        .orderBy(wsDay),
      // EXP-835: how far users get towards a coding session. Each step counts
      // users who reached it on their own — not strictly nested (a teammate's
      // GitHub connect lets a member code without connecting themselves).
      ctx.db
        .select({
          users: sql<number>`count(*)::int`,
          inTeam: sql<number>`count(*) filter (where exists (select 1 from ${teamMembers} where ${qcol(teamMembers.userId)} = ${qcol(users.id)}))::int`,
          githubConnected: sql<number>`count(*) filter (where ${githubConnectedSql(users.id)})::int`,
          teamHasRepo: sql<number>`count(*) filter (where exists (select 1 from ${teamMembers} join ${repositories} on ${qcol(repositories.teamId)} = ${qcol(teamMembers.teamId)} where ${qcol(teamMembers.userId)} = ${qcol(users.id)}))::int`,
          hasDevice: sql<number>`count(*) filter (where exists (select 1 from ${devices} where ${qcol(devices.userId)} = ${qcol(users.id)}))::int`,
          startedSession: sql<number>`count(*) filter (where exists (select 1 from ${agentSessions} where ${qcol(agentSessions.userId)} = ${qcol(users.id)}))::int`,
        })
        .from(users),
    ])

    return {
      totals: {
        users: userCount.count,
        teams: teamCount.count,
        boards: boardCount.count,
        issues: issueCount.count,
        storageMb: bytesToMb(Number(storageSum.totalBytes)),
        // Paid-era subscriptions still live in Creem (#EXP-2251: zero once
        // every one is cancelled; Creem stays for future paid storage).
        activeSubscriptions: subRows.length,
      },
      signupsByDay: signupRows,
      teamsByDay: wsCreatedRows,
      activation,
    }
  }),

  // Global outbound-email ledger (EXP-461): every email_deliveries row,
  // newest first, cursor-paginated on (created_at, id) — the client passes
  // the LAST loaded row's cursor back verbatim and infers hasMore from a
  // full page. The cursor's createdAt is the µs-exact Postgres text
  // rendering of created_at (`cursorCreatedAt` on each row), NOT the row's
  // Date: Drizzle's date mode truncates timestamptz to JS-Date ms, so a
  // Date-based `lt`/`eq` skips rows sharing a millisecond across a page
  // boundary. Cast back with `::timestamptz` so precision survives, and
  // tie-break equal timestamps on id.
  listEmailDeliveries: adminProcedure
    .input(
      z.object({
        kind: z.enum(EMAIL_DELIVERY_KINDS).optional(),
        status: z.enum(EMAIL_DELIVERY_STATUSES).optional(),
        // Substring match on the recipient address.
        q: z.string().trim().min(1).max(320).optional(),
        limit: z.number().int().min(1).max(100).default(50),
        cursor: z
          .object({
            // Postgres timestamptz text (e.g. `2026-08-10 12:34:56.123456+00`)
            // — round-tripped opaquely from `cursorCreatedAt` below.
            createdAt: z.string().min(1).max(64),
            id: z.string().uuid(),
          })
          .optional(),
      })
    )
    .query(async ({ ctx, input }) => {
      return await ctx.db
        .select({
          id: emailDeliveries.id,
          toEmail: emailDeliveries.toEmail,
          subject: emailDeliveries.subject,
          kind: emailDeliveries.kind,
          status: emailDeliveries.status,
          provider: emailDeliveries.provider,
          error: emailDeliveries.error,
          sentAt: emailDeliveries.sentAt,
          createdAt: emailDeliveries.createdAt,
          // µs-exact created_at for the pagination cursor (see above).
          cursorCreatedAt: sql<string>`${emailDeliveries.createdAt}::text`,
          userId: emailDeliveries.userId,
          userName: users.name,
          issueIdentifier: issues.identifier,
        })
        .from(emailDeliveries)
        .leftJoin(issues, eq(issues.id, emailDeliveries.issueId))
        .leftJoin(users, eq(users.id, emailDeliveries.userId))
        .where(
          and(
            input.kind ? eq(emailDeliveries.kind, input.kind) : undefined,
            input.status ? eq(emailDeliveries.status, input.status) : undefined,
            input.q
              ? ilike(
                  emailDeliveries.toEmail,
                  `%${escapeLikePattern(input.q)}%`
                )
              : undefined,
            input.cursor
              ? or(
                  lt(
                    emailDeliveries.createdAt,
                    sql`${input.cursor.createdAt}::timestamptz`
                  ),
                  and(
                    eq(
                      emailDeliveries.createdAt,
                      sql`${input.cursor.createdAt}::timestamptz`
                    ),
                    lt(emailDeliveries.id, input.cursor.id)
                  )
                )
              : undefined
          )
        )
        .orderBy(desc(emailDeliveries.createdAt), desc(emailDeliveries.id))
        .limit(input.limit)
    }),

  // Bounce/complaint feedback per address (fed by /api/webhooks/ses) — the
  // worklist for suppressing bad addresses before they damage sender
  // reputation (EXP-227).
  listEmailBounces: adminProcedure.query(async ({ ctx }) => {
    return await ctx.db
      .select({
        id: emailBounces.id,
        email: emailBounces.email,
        kind: emailBounces.kind,
        bounceType: emailBounces.bounceType,
        bounceSubType: emailBounces.bounceSubType,
        diagnostic: emailBounces.diagnostic,
        eventCount: emailBounces.eventCount,
        lastEventAt: emailBounces.lastEventAt,
        suppressedAt: emailBounces.suppressedAt,
      })
      .from(emailBounces)
      .orderBy(desc(emailBounces.lastEventAt))
      .limit(200)
  }),

  // Put a bounced/complaining address on the SES account-level suppression
  // list. SES then blocks sends to it at the source — the reputation-safe
  // terminal state for a hard-bouncing address.
  suppressEmailBounce: adminProcedure
    .input(z.object({ bounceId: z.string().uuid() }))
    .mutation(async ({ ctx, input }) => {
      const [row] = await ctx.db
        .select({
          id: emailBounces.id,
          email: emailBounces.email,
          kind: emailBounces.kind,
          suppressedAt: emailBounces.suppressedAt,
        })
        .from(emailBounces)
        .where(eq(emailBounces.id, input.bounceId))
        .limit(1)
      if (!row) {
        throw new TRPCError({ code: `NOT_FOUND`, message: `Bounce not found` })
      }
      if (row.suppressedAt) return { ok: true }

      try {
        await suppressSesDestination(
          row.email,
          row.kind === `complaint` ? `COMPLAINT` : `BOUNCE`
        )
      } catch (err) {
        throw new TRPCError({
          code: `PRECONDITION_FAILED`,
          message: err instanceof Error ? err.message : `SES suppression failed`,
        })
      }

      await ctx.db
        .update(emailBounces)
        .set({ suppressedAt: new Date(), updatedAt: new Date() })
        .where(eq(emailBounces.id, row.id))
      return { ok: true }
    }),

  deleteTeam: adminProcedure
    .input(z.object({ teamId: z.string().uuid() }))
    .mutation(async ({ ctx, input }) => {
      // A paying team must have its subscription cancelled FIRST (REV2-55) —
      // same gate as teams.delete, because `creem_subscriptions.team_id` goes
      // `set null` on delete and the remote subscription would keep charging
      // with nothing left to find it by. An admin can cancel it from the
      // team's billing settings or the Creem dashboard.
      await assertTeamDeletableBilling(input.teamId)

      // Collected inside the tx BEFORE the cascade drops the attachment rows;
      // the cascade never touches S3, so without this the blobs orphan.
      let storageKeys: string[] = []
      // #EXP-2138: the team's sessions, read before the cascade drops them.
      let kills: KillTarget[] = []
      let endedSpaces: EndedSpace[] = []
      const result = await ctx.db.transaction(async (tx) => {
        const txId = await generateTxId(tx)
        storageKeys = await collectTeamStorageKeys(tx, [input.teamId])
        // EXP-1132: same orphaned-placeholder purge as teams.delete.
        const placeholderIds = await collectPlaceholderMemberIds(tx, [
          input.teamId,
        ])
        kills = await teamKillTargets(tx, input.teamId)
        // #EXP-2161: the member spaces picked through it end with it.
        const spaceIds = await spacesOfTeam(tx, input.teamId)
        await keysCheckedAtEnd(tx, () => tx.delete(teams).where(eq(teams.id, input.teamId)))
        endedSpaces = await endSpacesInTx(tx, spaceIds, `unshared`)
        await deletePlaceholdersIfOrphaned(tx, placeholderIds)
        return { ok: true, txId }
      })
      // Post-commit: the cascade dropped every member's teamMembers row.
      invalidateMembershipCaches()
      await relayKillDeletedBestEffort(kills)
      await finishEndedSpaces(endedSpaces)

      // No remote cancellation here: the gate above already proved the
      // subscription is cancelled (or scheduled to cancel, in which case the
      // customer keeps the period they paid for).
      await deleteStorageObjects(storageKeys)

      return result
    }),

  // FEED-155: the instance admin's drop of one row's share of a machine
  // from a team, for a team whose owner never answers (a pair
  // `check:device-shares` lists, or a squat). The row id comes from that
  // check's output. Same consequences as the owner's `devices.dropShare`:
  // the hosted runs end with the reason, first-sharer agents disarm, and
  // the device owner is notified.
  dropDeviceShare: adminProcedure
    .input(z.object({ id: z.string().uuid(), teamId: z.string().uuid() }))
    .mutation(async ({ ctx, input }) =>
      dropDeviceShare(ctx.db, { ...input, actorId: ctx.session.user.id })
    ),

  // FEED-154: clear a machine id's pinned key (a squat that pinned first,
  // or a box whose key file was lost). The next proven register of the id
  // pins again; until then nobody can add a share of it. FEED-159: under the
  // pin lock, every row's share of the id goes with it (their hosted runs
  // end, owners are told): `clearDeviceKey`. `pinTo` = the account whose
  // proof alone pins it next (it must have registered the id).
  clearDeviceKey: adminProcedure
    .input(z.object({ deviceId: z.string().min(1).max(128), pinTo: z.string().min(1).max(255).optional() }))
    .mutation(async ({ ctx, input }) =>
      clearDeviceKey(ctx.db, { ...input, actorId: ctx.session.user.id })
    ),

  // #EXP-2363: cloud device entitlements. A comp grant is an admin's free
  // plan for one member (source `comp`); trials and Creem rows (#EXP-2286)
  // come from billing. A revoke stamps `revoked_at`: the history stays.
  cloudOfUser: adminProcedure
    .input(z.object({ userId: z.string().min(1) }))
    .query(async ({ ctx, input }) => {
      const [entitlements, [device]] = await Promise.all([
        ctx.db
          .select({
            id: cloudEntitlements.id,
            tier: cloudEntitlements.tier,
            source: cloudEntitlements.source,
            startsAt: cloudEntitlements.startsAt,
            endsAt: cloudEntitlements.endsAt,
            revokedAt: cloudEntitlements.revokedAt,
            note: cloudEntitlements.note,
            createdAt: cloudEntitlements.createdAt,
          })
          .from(cloudEntitlements)
          .where(eq(cloudEntitlements.userId, input.userId))
          .orderBy(desc(cloudEntitlements.createdAt)),
        ctx.db
          .select({
            id: cloudDevices.id,
            tier: cloudDevices.tier,
            state: cloudDevices.state,
            queued: cloudDevices.queued,
            activeSeconds: cloudDevices.activeSeconds,
            createdAt: cloudDevices.createdAt,
          })
          .from(cloudDevices)
          .where(and(eq(cloudDevices.userId, input.userId), ne(cloudDevices.state, `deleted`)))
          .limit(1),
      ])
      return { entitlements, device: device ?? null }
    }),

  grantCloudEntitlement: adminProcedure
    .input(
      z.object({
        userId: z.string().min(1),
        tier: z.enum(cloudTierValues),
        // null = until revoked.
        endsAt: z.string().datetime().nullable().default(null),
        note: z.string().trim().max(500).optional(),
      })
    )
    .mutation(async ({ ctx, input }) => {
      const [user] = await ctx.db.select({ id: users.id }).from(users).where(eq(users.id, input.userId)).limit(1)
      if (!user) throw new TRPCError({ code: `NOT_FOUND`, message: `User not found` })
      const [row] = await ctx.db
        .insert(cloudEntitlements)
        .values({
          userId: input.userId,
          tier: input.tier,
          source: `comp`,
          // The clock the plan check reads (cloud/devices.ts): the column's
          // default is the database's, so a grant could start after "now"
          // and a create right after it was refused (#EXP-2732).
          startsAt: new Date(),
          endsAt: input.endsAt ? new Date(input.endsAt) : null,
          grantedBy: ctx.session.user.id,
          note: input.note || null,
        })
        .returning({ id: cloudEntitlements.id })
      return { id: row.id }
    }),

  revokeCloudEntitlement: adminProcedure
    .input(z.object({ id: z.string().uuid() }))
    .mutation(async ({ ctx, input }) => {
      const updated = await ctx.db
        .update(cloudEntitlements)
        .set({ revokedAt: new Date() })
        .where(and(eq(cloudEntitlements.id, input.id), isNull(cloudEntitlements.revokedAt)))
        .returning({ id: cloudEntitlements.id })
      if (updated.length === 0) {
        throw new TRPCError({ code: `NOT_FOUND`, message: `Entitlement not found` })
      }
      return { ok: true }
    }),
})

async function isTargetAdmin(
  db: typeof Database,
  userId: string
): Promise<boolean> {
  const [u] = await db
    .select({ isAdmin: users.isAdmin })
    .from(users)
    .where(eq(users.id, userId))
    .limit(1)
  return Boolean(u?.isAdmin)
}
