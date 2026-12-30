import { endLeaverSpacesInTx, finishEndedSpaces, type EndedSpace } from "@/lib/spaces/end"
import { revokeMemberMcpInTx } from "@/lib/emcp/revoke"
import { z } from "zod"
import { router, authedProcedure, generateTxId, standingProcedure } from "@/lib/trpc"
import {
  devices,
  issues,
  issueSubscribers,
  mcpCredentials,
  mcpOauthFlows,
  teamInvites,
  teamMembers,
  users,
} from "@/db/schema"
import { and, arrayContains, eq, gt, isNull, ne, sql } from "drizzle-orm"
import { TRPCError } from "@trpc/server"
import { assertTeamMember } from "@/lib/team-membership"
import { invalidateMembershipCaches } from "@/lib/auth/membership-cache"
import { relayDisconnect } from "@/lib/steer"
import { endHostedSessions, foreignHostedSessionIds } from "@/lib/sessions/lifecycle"
import { dropReaderKeysInTx } from "@/lib/sessions/tree-keys"
import { lockDeviceShares } from "@/lib/sessions/host"
import {
  endLeaverSessionsInTx,
  lockTeamAgentsInTx,
  finishLeaverSessions,
  pauseOwnerlessAgentsInTx,
  tellOwnersOfPaused,
  type EndedOfLeaver,
  type PausedAgent,
} from "@/lib/agents/leaver"
import { syncVoiceMirror } from "@/lib/agents/assistant"
import {
  addPlaceholderToRoster,
  deletePlaceholderIfOrphaned,
  normalizeInviteEmail,
  seatInvitedAsMembers,
} from "@/lib/placeholder-members"
import { assertWebForProtectingTeam } from "@/lib/ecode/protected-branch"
import { isUniqueViolation } from "@/lib/trpc/db-errors"

// FEED-108: the refusals of `addPlaceholder`, exported for the tests and the
// MCP tool. ONE neutral sentence covers a real account and a placeholder that
// belongs to another team alike — the error must not tell an owner which
// addresses have Exponential accounts.
export const ADD_PLACEHOLDER_COPY = {
  alreadyMember: (email: string) =>
    `${email} is already a member of this team.`,
  needsInvite: (email: string) =>
    `${email} can't be added without an invite. Use Send invite instead.`,
} as const

// v7: the self-service `join` procedure is gone with public teams —
// membership is invite-only everywhere; the only anonymous write path is
// the embedded widget (non-members have no read access at all).

/**
 * Member management is owner-only. Instance admins get NO bypass (EXP-557):
 * they differ from normal users only by admin-console access.
 */
async function assertCanManageMembers(userId: string, teamId: string) {
  await assertTeamMember(userId, teamId, [`owner`])
}

type Tx = Parameters<
  // eslint-disable-next-line quotes
  Parameters<typeof import("@/db/connection").db.transaction>[0]
>[0]

// REV-23: serialize ALL owner-affecting membership writes for a team on one
// advisory lock, taken as the FIRST statement of the write transaction.
// Nothing in the DB enforces "a team has ≥1 owner", so the last-owner guard
// below is the only line of defense — and as a bare check-then-act it raced:
// two concurrent demotes/removes of the last two owners each counted 2 owner
// rows, both passed, and the team ended ownerless (recoverable only by a
// global admin). One team-scoped lock (statuses.ts pattern) beats FOR UPDATE
// row locks here: demote and remove would otherwise lock target-row-then-
// owner-rows in opposite member order and deadlock. xact-scoped — released
// at commit.
export async function lockTeamMembers(tx: Tx, teamId: string): Promise<void> {
  await tx.execute(
    sql`SELECT pg_advisory_xact_lock(hashtext(${`team_members:${teamId}`}))`
  )
}

/** An invite link stands as long as its maker owns the team; whom they invited
 *  as an owner and who has not joined yet stays in the list as a member. */
async function endInvitesBy(tx: Tx, teamId: string, userId: string): Promise<void> {
  const now = new Date()
  await seatInvitedAsMembers(tx, teamId, userId)
  await tx
    .update(teamInvites)
    .set({ expiresAt: now })
    .where(
      and(
        eq(teamInvites.teamId, teamId),
        eq(teamInvites.invitedById, userId),
        isNull(teamInvites.acceptedAt),
        gt(teamInvites.expiresAt, now)
      )
    )
}

/**
 * Under the team lock: re-read the target row (the pre-lock snapshot may be
 * stale by the time the lock is granted) and, when the write would end an
 * ownership, verify another owner who has joined remains. Returns the fresh target row.
 */
async function assertNotLastOwner(
  tx: Tx,
  memberId: string,
  endsOwnership: (freshRole: string) => boolean,
  message: string
) {
  const [fresh] = await tx
    .select()
    .from(teamMembers)
    .where(eq(teamMembers.id, memberId))
    .limit(1)
  if (!fresh) {
    throw new TRPCError({ code: `NOT_FOUND`, message: `Member not found` })
  }
  if (endsOwnership(fresh.role)) {
    const others = await tx
      .select({ id: teamMembers.id })
      .from(teamMembers)
      .where(
        and(
          eq(teamMembers.teamId, fresh.teamId),
          eq(teamMembers.role, `owner`),
          ne(teamMembers.id, memberId),
          sql`EXISTS (SELECT 1 FROM users u WHERE u.id = ${teamMembers.userId} AND u.placeholder_at IS NULL)`
        )
      )
    if (others.length === 0) {
      throw new TRPCError({ code: `BAD_REQUEST`, message })
    }
  }
  return fresh
}

export const teamMembersRouter = router({
  // FEED-108: "Add without inviting" — a PLACEHOLDER member by hand (name +
  // email), the way the Linear import seats the people it finds (EXP-1076):
  // on the roster at once, assignable and mentionable everywhere, badged "Not
  // invited" on every client, costing no seat and getting no mail. Send invite
  // on the row later mints the link (seat-gated there); signing in through the
  // mailbox or accepting that link claims the row (lib/placeholder-members.ts).
  // Owner-only like every member write. No team lock: it never ends an
  // ownership (the last-owner rule is what `lockTeamMembers` guards); the
  // per-address lock inside the resolver serializes the real race.
  addPlaceholder: authedProcedure
    .input(
      z.object({
        teamId: z.string().uuid(),
        email: z.string().trim().email().max(255),
        // Empty = the mailbox local part (resolvePlaceholderIdentity).
        name: z.string().trim().max(180).optional(),
      })
    )
    .mutation(async ({ ctx, input }) => {
      await assertCanManageMembers(ctx.session.user.id, input.teamId)
      const email = normalizeInviteEmail(input.email)
      let result: {
        member: {
          id: string
          memberId: string
          name: string
          email: string
          role: `owner` | `member`
          placeholder: true
        }
        txId: number
      }
      try {
        result = await ctx.db.transaction(async (tx) => {
          const outcome = await addPlaceholderToRoster(tx, {
            teamId: input.teamId,
            email,
            name: input.name,
            invitedById: ctx.session.user.id,
          })
          if (outcome.kind === `member`) {
            throw new TRPCError({
              code: `BAD_REQUEST`,
              message: ADD_PLACEHOLDER_COPY.alreadyMember(email),
            })
          }
          if (outcome.kind === `outside`) {
            throw new TRPCError({
              code: `BAD_REQUEST`,
              message: ADD_PLACEHOLDER_COPY.needsInvite(email),
            })
          }
          const [row] = await tx
            .select({
              memberId: teamMembers.id,
              name: users.name,
              email: users.email,
              role: teamMembers.role,
            })
            .from(teamMembers)
            .innerJoin(users, eq(users.id, teamMembers.userId))
            .where(
              and(
                eq(teamMembers.teamId, input.teamId),
                eq(teamMembers.userId, outcome.userId)
              )
            )
            .limit(1)
          if (!row) {
            throw new TRPCError({ code: `NOT_FOUND`, message: `Member not found` })
          }
          const txId = await generateTxId(tx)
          return {
            member: {
              id: outcome.userId,
              memberId: row.memberId,
              name: row.name,
              email: row.email,
              role: row.role,
              placeholder: true as const,
            },
            txId,
          }
        })
      } catch (err) {
        // Two owners adding one address at once: the loser's (team_id,
        // user_id) or email unique index fires — the row IS there now.
        if (isUniqueViolation(err)) {
          throw new TRPCError({
            code: `BAD_REQUEST`,
            message: ADD_PLACEHOLDER_COPY.alreadyMember(email),
          })
        }
        throw err
      }
      // Post-commit (never inside the tx — a concurrent shape renewal would
      // repopulate the cache with pre-commit membership).
      invalidateMembershipCaches()
      return result
    }),

  updateRole: standingProcedure
    .input(
      z.object({
        memberId: z.string().uuid(),
        role: z.enum([`owner`, `member`]),
      })
    )
    .mutation(async ({ ctx, input }) => {
      const [target] = await ctx.db
        .select()
        .from(teamMembers)
        .where(eq(teamMembers.id, input.memberId))
        .limit(1)

      if (!target) {
        throw new TRPCError({ code: `NOT_FOUND`, message: `Member not found` })
      }

      await assertCanManageMembers(ctx.session.user.id, target.teamId)
      if (input.role === `owner` && target.role !== `owner`) await assertWebForProtectingTeam(ctx, target.teamId)

      // A team must always keep at least one owner — block demoting the
      // last one (mirrors the guard in `remove`). Guard + write share one
      // team-locked transaction (REV-23): checked outside it, two
      // concurrent demotes of the last two owners both passed.
      const updated = await ctx.db.transaction(async (tx) => {
        await lockTeamMembers(tx, target.teamId)
        await assertNotLastOwner(
          tx,
          input.memberId,
          (freshRole) => freshRole === `owner` && input.role === `member`,
          `Cannot demote the last owner of a team`
        )
        const [row] = await tx
          .update(teamMembers)
          .set({ role: input.role })
          .where(eq(teamMembers.id, input.memberId))
          .returning()
        if (row && row.role !== `owner`) await endInvitesBy(tx, target.teamId, target.userId)
        return row
      })

      return { member: updated }
    }),

  remove: authedProcedure
    .input(
      z.object({
        memberId: z.string().uuid(),
      })
    )
    .mutation(async ({ ctx, input }) => {
      const [target] = await ctx.db
        .select()
        .from(teamMembers)
        .where(eq(teamMembers.id, input.memberId))
        .limit(1)

      if (!target) {
        throw new TRPCError({ code: `NOT_FOUND`, message: `Member not found` })
      }

      // Members may always leave a team themselves; removing someone
      // else requires owner/admin rights.
      const isSelfRemove = target.userId === ctx.session.user.id
      if (!isSelfRemove) {
        await assertCanManageMembers(ctx.session.user.id, target.teamId)
      }

      // Membership end = subscription end: also drop the user's
      // issue_subscribers rows in this team so notification fan-out and
      // the team-scoped issue-subscribers shape stop referencing an
      // ex-member. Manual-unsubscribe tombstones go too — a re-invited user
      // starts with a clean slate. (deliver() additionally re-checks live
      // membership, so rows left behind by pre-fix removals are already inert
      // for delivery.)
      // Membership end = assignment end too (REV2-28): an ex-member's `users`
      // row stops syncing to the remaining members, so a left-behind
      // assignee_id renders as the unassigned placeholder on every client —
      // an invisible ghost assignee no one can see or clear. It is also a
      // state the write side refuses to create (assertAssigneeInTeam). No
      // assignee_changed events: this is bulk offboarding hygiene, not an
      // editorial change by the remover.
      let ending: string[] = []
      let own: EndedOfLeaver = { ids: [], rootIds: [] }
      let paused: PausedAgent[] = []
      let endedSpaces: EndedSpace[] = []
      await ctx.db.transaction(async (tx) => {
        await lockTeamMembers(tx, target.teamId)
        await lockTeamAgentsInTx(tx, target.teamId)
        // Prevent removing the last owner — inside the team-locked
        // transaction (REV-23), so a concurrent remove/demote of the other
        // owner serializes and the loser fails this count.
        await assertNotLastOwner(
          tx,
          input.memberId,
          (freshRole) => freshRole === `owner`,
          `Cannot remove the last owner of a team`
        )
        await tx.delete(teamMembers).where(eq(teamMembers.id, input.memberId))
        await endInvitesBy(tx, target.teamId, target.userId)
        await tx
          .delete(issueSubscribers)
          .where(
            and(
              eq(issueSubscribers.teamId, target.teamId),
              eq(issueSubscribers.userId, target.userId)
            )
          )
        // Membership end = credential end (EXP-792 retention). The server
        // holds each member's MCP credentials per team (`mcp_credentials`);
        // an ex-member's tokens and secrets for this team's servers have no
        // launcher left to serve and must not outlive the membership, nor
        // may a pending sign-in of theirs still land one. Both go in the
        // same transaction; a re-invited member connects afresh.
        await tx
          .delete(mcpCredentials)
          .where(
            and(
              eq(mcpCredentials.teamId, target.teamId),
              eq(mcpCredentials.userId, target.userId)
            )
          )
        // #VAPP-184: and grant end: their apps grants for this team, their
        // access policy rows, and the tokens of a client left without a grant.
        await revokeMemberMcpInTx(tx, target.teamId, target.userId)
        await tx
          .delete(mcpOauthFlows)
          .where(
            and(
              eq(mcpOauthFlows.teamId, target.teamId),
              eq(mcpOauthFlows.userId, target.userId),
              eq(mcpOauthFlows.status, `pending`)
            )
          )
        await tx
          .update(issues)
          .set({ assigneeId: null })
          .where(
            and(
              eq(issues.teamId, target.teamId),
              eq(issues.assigneeId, target.userId)
            )
          )
        // Membership end = share end (EXP-481). The devices/device_worktrees
        // shapes scope on shared_team_ids single-table — an Electric where
        // clause cannot re-check membership the way a server-side team_members
        // join does, so an ex-member's shared box would keep streaming to the
        // team. Stripping the team here (FEED-33: the share is a set, the
        // other teams keep theirs; trigger #13 heals the worktree mirrors)
        // makes the membership boundary hold; resolveTargetDevice and the MCP
        // device list keep their joins as belt-and-braces for pre-existing
        // rows. FEED-149: under each machine's share lock (sorted, so two
        // leaves never deadlock), with the runs the share hosted read
        // before the write and ended after commit (EXP-445, the same order
        // as devices.setShared).
        const sharing = await tx
          .selectDistinct({ deviceId: devices.deviceId })
          .from(devices)
          .where(
            and(
              eq(devices.userId, target.userId),
              arrayContains(devices.sharedTeamIds, [target.teamId])
            )
          )
        const deviceIds = sharing.map((row) => row.deviceId).sort()
        for (const deviceId of deviceIds) await lockDeviceShares(tx, deviceId)
        // What runs in their name ends, their agents pause (lib/agents/leaver.ts).
        own = await endLeaverSessionsInTx(tx, target.userId, target.teamId, isSelfRemove)
        paused = await pauseOwnerlessAgentsInTx(tx, { ownerIds: [target.userId], teamId: target.teamId, left: isSelfRemove })
        ending = await foreignHostedSessionIds(tx, target.userId, target.teamId, deviceIds)
        await tx
          .update(devices)
          .set({
            sharedTeamIds: sql`array_remove(${devices.sharedTeamIds}, ${target.teamId}::uuid)`,
            updatedAt: new Date(),
          })
          .where(
            and(
              eq(devices.userId, target.userId),
              arrayContains(devices.sharedTeamIds, [target.teamId])
            )
          )
        // #EXP-2305 (device-sharing.json): and off the leaver's runners' CI
        // teams (`runner.enabled` follows the set).
        await tx
          .update(devices)
          .set({
            runnerTeamIds: sql`array_remove(${devices.runnerTeamIds}, ${target.teamId}::uuid)`,
            runner: sql`CASE WHEN ${devices.runner} IS NULL THEN NULL ELSE jsonb_set(${devices.runner}, '{enabled}', to_jsonb(cardinality(array_remove(${devices.runnerTeamIds}, ${target.teamId}::uuid)) > 0)) END`,
            updatedAt: new Date(),
          })
          .where(and(eq(devices.userId, target.userId), arrayContains(devices.runnerTeamIds, [target.teamId])))
        // #EXP-2942: nor do its runs wait for a switched-off runner of theirs.
        await tx
          .update(devices)
          .set({ runnerPausedTeamIds: sql`array_remove(${devices.runnerPausedTeamIds}, ${target.teamId}::uuid)` })
          .where(and(eq(devices.userId, target.userId), arrayContains(devices.runnerPausedTeamIds, [target.teamId])))
        // Membership end = reading end (#EXP-1951, sealed-content.json
        // `rotation`): the ex-member's installs (their devices' too) lose
        // their wraps of this team's trees, which are due for rotation.
        await dropReaderKeysInTx(tx, { userId: target.userId }, [target.teamId])
        // #EXP-2161: their member space of this team, and their machines'.
        endedSpaces = await endLeaverSpacesInTx(tx, target.userId)
        // EXP-630: an unclaimed placeholder nothing references any more has
        // no reason to exist once it is off its last roster (its invites
        // cascade with it). A referenced one stays, like any former member.
        await deletePlaceholderIfOrphaned(tx, target.userId)
      })
      // Post-commit (never inside the tx — a concurrent shape renewal would
      // repopulate the cache with pre-commit membership).
      invalidateMembershipCaches()
      // The share was the consent that let teammates run sessions on the
      // ex-member's box — end the still-live foreign-hosted runs read above.
      // #EXP-2335: each run says why it ended (its host left the team).
      await finishLeaverSessions(own)
      await tellOwnersOfPaused(paused)
      await endHostedSessions(ending, { actorId: target.userId, deviceLabel: ``, cause: `left` })
      await finishEndedSpaces(endedSpaces)
      void relayDisconnect(target.userId, target.teamId)
      // #EXP-1935: their Assistant in this team is no longer theirs to talk
      // to: voice moves to one of a team they are still in, or clears.
      await syncVoiceMirror(ctx.db, target.userId).catch((error: unknown) =>
        console.error(`[team-members] voice mirror after a removal failed`, error)
      )

      return { ok: true }
    }),
})
