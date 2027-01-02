import { keysCheckedAtEnd } from "@/db/foreign-keys"
import { assertWebForProtectingTeam } from "@/lib/ecode/protected-branch"
import { endSpacesInTx, finishEndedSpaces, spacesOfTeam, type EndedSpace } from "@/lib/spaces/end"
import { z } from "zod"
import { contract } from "@exp/domain-contract"
import { issueEstimationSchema } from "@/lib/domain"
import { teamMergeModeValues, timeZoneSchema } from "@exp/db-schema/domain"
import { TRPCError } from "@trpc/server"
import {
  router,
  authedProcedure,
  publicProcedure,
  generateTxId, standingProcedure } from "@/lib/trpc"
import { agents, repositories, teamInvites, teams, teamMembers, users } from "@/db/schema"
import { and, arrayContains, asc, eq, gt, inArray, isNull, ne, or, sql } from "drizzle-orm"
import { RENAMES_COPY, validSlug } from "@exp/domain-contract/renames"
import { rankSetupPeople, type SetupPerson } from "@/lib/team-setup-people"
import { connectRepositoryInTx } from "@/lib/trpc/repositories"
import { teamColumns } from "@/lib/team-columns"
import { normalizeRotationAccounts, ROTATION_ACCOUNTS } from "@exp/domain-contract/agent-settings"
import { deleteStorageObjects } from "@/lib/storage/issue-attachment-cleanup"
import { collectTeamStorageKeys } from "@/lib/storage/team-storage-keys"
import {
  collectPlaceholderMemberIds,
  deletePlaceholdersIfOrphaned,
} from "@/lib/placeholder-members"
import { relayKillDeletedBestEffort, teamKillTargets, type KillTarget } from "@/lib/sessions/lifecycle"
import { invalidateMembershipCaches } from "@/lib/auth/membership-cache"
import { recordConversionEvent } from "@/lib/conversion/events"
import { randomBytes } from "crypto"
import {
  assertTeamMember,
  assertTeamOwner,
  getTeamMember,
} from "@/lib/team-membership"
import { assertCanCreateTeam, getInviteCapacity } from "@/lib/billing"
import { seedBuiltinSkills } from "@/lib/skills/builtin"

/** EXP-1025: the team prompt's cap, in UTF-8 BYTES (what the agent's
 *  context pays for), from the contract so the editors' counters, the Rust
 *  launcher's guard and this gate can never disagree. */
export const TEAM_AGENT_PROMPT_MAX_BYTES = contract.team.agentPromptMaxBytes

const agentPromptSchema = z.string().refine(
  (text) => new TextEncoder().encode(text).byteLength <= TEAM_AGENT_PROMPT_MAX_BYTES,
  {
    message: `The team prompt must be at most ${TEAM_AGENT_PROMPT_MAX_BYTES} bytes.`,
  }
)

function slugify(input: string): string {
  return input
    .toLowerCase()
    .normalize(`NFKD`)
    .replace(/[̀-ͯ]/g, ``)
    .replace(/[^a-z0-9]+/g, `-`)
    .replace(/^-+|-+$/g, ``)
    .slice(0, 48)
}

type DbOrTx = {
  // eslint-disable-next-line quotes -- esbuild rejects template literals inside typeof import()
  select: typeof import("@/db/connection").db.select
}

// Oldest membership — the user's "default" team.
async function findOldestMembership(db: DbOrTx, userId: string) {
  const [membership] = await db
    .select({ teamId: teamMembers.teamId })
    .from(teamMembers)
    .where(eq(teamMembers.userId, userId))
    .orderBy(asc(teamMembers.createdAt))
    .limit(1)
  return membership
}

// #EXP-2516: a slug is taken while a team holds it, now or as a previous
// slug that still redirects there.
function slugTaken(slug: string) {
  return or(eq(teams.slug, slug), arrayContains(teams.previousSlugs, [slug]))
}

// #EXP-1713: `imports.create` reserves a slug the same way.
export async function uniqueSlug(tx: DbOrTx, base: string): Promise<string> {
  const root = slugify(base) || `team`
  let candidate = root
  let suffix = 0
  while (suffix < 5) {
    const [existing] = await tx
      .select({ id: teams.id })
      .from(teams)
      .where(slugTaken(candidate))
      .limit(1)
    if (!existing) return candidate
    suffix += 1
    candidate = `${root}-${suffix}`
  }
  return `${root}-${randomBytes(3).toString(`hex`)}`
}

type Tx = Parameters<Parameters<typeof import("@/db/connection").db.transaction>[0]>[0]

/** #EXP-2767 (renames.json): the write that moves a team to `slug`, `{}`
 *  when it holds it already. Another team holding it now or before =
 *  CONFLICT; the team's own previous slug may be taken back (the trigger
 *  drops it from the list and appends the old one). The hosted repos named
 *  `<old>/<name>` become `<slug>/<name>` in the same transaction; their old
 *  remotes keep answering (`repositoryByRemote`). */
export async function renameTeamSlugInTx(tx: Tx, teamId: string, slug: string): Promise<{ slug?: string }> {
  const [current] = await tx.select({ slug: teams.slug }).from(teams).where(eq(teams.id, teamId)).limit(1)
  if (!current) throw new TRPCError({ code: `NOT_FOUND`, message: `Team not found` })
  if (current.slug === slug) return {}
  const [other] = await tx
    .select({ id: teams.id })
    .from(teams)
    .where(and(ne(teams.id, teamId), slugTaken(slug)))
    .limit(1)
  if (other) throw new TRPCError({ code: `CONFLICT`, message: RENAMES_COPY.slugTaken })
  await tx
    .update(repositories)
    .set({
      fullName: sql`${slug} || '/' || split_part(${repositories.fullName}, '/', 2)`,
      remoteUrl: sql`CASE WHEN ${repositories.remoteUrl} LIKE 'exp://%' THEN 'exp://' || ${slug} || '/' || split_part(${repositories.fullName}, '/', 2) ELSE ${repositories.remoteUrl} END`,
    })
    .where(
      and(
        eq(repositories.provider, `ecode`),
        sql`split_part(${repositories.fullName}, '/', 1) = ${current.slug}`
      )
    )
  return { slug }
}

export const teamsRouter = router({
  // The user's default landing team (EXP-188): oldest membership, or null
  // when the user has none — signup no longer auto-creates a team, so
  // clients route null to the onboarding create-or-join choice. Never
  // creates anything.
  getDefault: authedProcedure.query(async ({ ctx }) => {
    const membership = await findOldestMembership(
      ctx.db,
      ctx.session.user.id
    )
    if (!membership) return { team: null }

    const [team] = await ctx.db
      .select(teamColumns)
      .from(teams)
      .where(eq(teams.id, membership.teamId))
      .limit(1)
    return { team: team ?? null }
  }),

  // Open to every user (EXP-188) — the creator becomes owner. The only gate
  // is the invisible owned-team abuse cap (lib/billing.ts).
  create: standingProcedure
    .input(
      z.object({
        name: z.string().min(1).max(255),
        iconUrl: z.string().url().max(2048).optional(),
        // #EXP-2277 (team-setup.json): a New team started from another team
        // links that team's GitHub repositories the caller's connection
        // reaches. Hosted repositories stay where they are; devices are
        // shared by the setup flow's devices step.
        copyFromTeamId: z.string().uuid().optional(),
      })
    )
    .mutation(async ({ ctx, input }) => {
      const userId = ctx.session.user.id
      await assertCanCreateTeam(userId)
      if (input.copyFromTeamId) await assertTeamMember(userId, input.copyFromTeamId)

      const result = await ctx.db.transaction(async (tx) => {
        const slug = await uniqueSlug(tx, input.name)

        const txId = await generateTxId(tx)
        const [team] = await tx
          .insert(teams)
          .values({
            name: input.name,
            slug,
            iconUrl: input.iconUrl,
          })
          .returning(teamColumns)

        await tx.insert(teamMembers).values({
          teamId: team.id,
          userId,
          role: `owner`,
        })
        // #VAPP-213: a new team starts with the built-in skills.
        await seedBuiltinSkills(tx, [team.id])

        return { team, txId }
      })
      // Post-commit (never inside the tx — a concurrent shape renewal would
      // repopulate the cache with pre-commit membership).
      invalidateMembershipCaches()
      // Funnel event (EXP-362), also post-commit on the global handle:
      // recordConversionEvent swallows errors, so a non-conflict insert
      // failure inside the tx would poison it and turn the COMMIT into a
      // silent ROLLBACK. Idempotent via ON CONFLICT DO NOTHING.
      await recordConversionEvent(ctx.db, {
        name: `team_created`,
        userId,
        properties: { teamId: result.team.id },
      })
      const linkedRepositories = input.copyFromTeamId
        ? await linkRepositoriesFrom(ctx.db, userId, input.copyFromTeamId, result.team.id)
        : 0
      return { ...result, linkedRepositories }
    }),

  // #EXP-2277 (team-setup.json PEOPLE): members of the caller's other teams
  // who are neither members of nor invited to `teamId`, most shared teams
  // first, then by name. Unclaimed placeholders never count.
  setupPeople: authedProcedure
    .input(z.object({ teamId: z.string().uuid() }))
    .query(async ({ ctx, input }) => {
      const userId = ctx.session.user.id
      await assertTeamMember(userId, input.teamId)
      return { people: await setupPeopleFor(ctx.db, userId, input.teamId) }
    }),

  // EXP-725: how many more invites the team can mint. Always `null`
  // (unlimited) since #EXP-2251; kept for native builds that still ask.
  inviteCapacity: authedProcedure
    .input(z.object({ teamId: z.string().uuid() }))
    .query(async ({ ctx, input }) => {
      await assertTeamMember(ctx.session.user.id, input.teamId)
      return await getInviteCapacity(input.teamId)
    }),

  // Teams are always private — there are no visibility flags here. Every
  // field on this procedure is owner-only.
  update: authedProcedure
    .input(
      z.object({
        teamId: z.string().uuid(),
        name: z.string().min(1).max(255).optional(),
        // #EXP-2767 (renames.json): the URL slug; the old one stays an alias
        // (`previous_slugs`) and the team's hosted repos' owner follows.
        slug: z.string().refine(validSlug, RENAMES_COPY.slugInvalid).optional(),
        iconUrl: z.string().url().max(2048).nullable().optional(),
        // EXP-1709 (merge-train.json MODE): auto | approval.
        mergeMode: z.enum(teamMergeModeValues).optional(),
        // EXP-630: the estimate scale; `none` switches estimates off (values
        // already set stay on the rows, hidden until a scale is picked again).
        estimationType: issueEstimationSchema.optional(),
        // VAPP-201: the team time zone app hosts read dates in (null = each
        // device's own).
        timeZone: timeZoneSchema.nullable().optional(),
        // EXP-1025: the team prompt (raw markdown, UTF-8 bytes capped by the
        // contract, never trimmed server-side beyond the trailing whitespace
        // the launcher would drop anyway). Empty string = no team prompt.
        agentPrompt: agentPromptSchema.optional(),
        // #EXP-1730: the team's LEAD Assistant, the one every member's
        // Assistant reports to: a member's Assistant (null = none).
        leadAssistantId: z.string().uuid().nullable().optional(),
        // #EXP-2593: the logins (by name) the device's account rotation may
        // move this team's runs onto; [] = any. Stored normalized (trimmed,
        // case-deduped, capped: agent-settings.json `rotationAccounts`).
        rotationAccounts: z.array(z.string().max(ROTATION_ACCOUNTS.maxLength)).max(100).optional(),
      })
    )
    .mutation(async ({ ctx, input }) => {
      const { teamId: id, agentPrompt, rotationAccounts, slug, ...rest } = input
      const updates = {
        ...rest,
        ...(rotationAccounts !== undefined ? { rotationAccounts: normalizeRotationAccounts(rotationAccounts) } : {}),
      }
      await assertTeamOwner(ctx.session.user.id, id)
      if (updates.mergeMode) await assertWebForProtectingTeam(ctx, id)
      if (updates.leadAssistantId) {
        const [lead] = await ctx.db
          .select({ ownerId: agents.ownerId })
          .from(agents)
          .where(and(eq(agents.id, updates.leadAssistantId), eq(agents.role, `assistant`)))
          .limit(1)
        if (!lead || !(await getTeamMember(lead.ownerId, id))) {
          throw new TRPCError({ code: `BAD_REQUEST`, message: `The lead Assistant must be a team member's Assistant` })
        }
      }
      return await ctx.db.transaction(async (tx) => {
        const txId = await generateTxId(tx)
        // The prompt rides beside the synced columns but is stamped with its
        // own clock: `updated_at` bumps the shape (every client re-renders
        // the team), `agent_prompt_updated_at` only ever tells the editors
        // when — so it moves ONLY when the normalized text differs from the
        // stored one (a blur that re-saves the same bytes leaves the "edited
        // …" caption alone). Owner-only on a tiny table: reading the current
        // row here is cheap.
        let promptWrite: {
          agentPrompt?: string
          agentPromptUpdatedAt?: Date
        } = {}
        if (agentPrompt !== undefined) {
          const next = agentPrompt.trimEnd()
          const [current] = await tx
            .select({ agentPrompt: teams.agentPrompt })
            .from(teams)
            .where(eq(teams.id, id))
            .limit(1)
          if ((current?.agentPrompt ?? ``) !== next) {
            promptWrite = { agentPrompt: next, agentPromptUpdatedAt: new Date() }
          }
        }
        const slugWrite = slug !== undefined ? await renameTeamSlugInTx(tx, id, slug) : {}
        const [team] = await tx
          .update(teams)
          .set({ ...updates, ...promptWrite, ...slugWrite, updatedAt: new Date() })
          .where(eq(teams.id, id))
          .returning(teamColumns)
        return { team, txId }
      })
    }),

  // EXP-1025: the team prompt, member-readable (every member's runs carry
  // it, so every member may see what their agent is told), owner-written
  // through `update`. Server-only like `actions.body`: it is NOT on the
  // teams shape, so this is the ONE read path for the settings editors (web
  // + IDE) and for the launcher at prepare/resume time.
  getAgentPrompt: authedProcedure
    .input(z.object({ teamId: z.string().uuid() }))
    .query(async ({ ctx, input }) => {
      await assertTeamMember(ctx.session.user.id, input.teamId)
      const [row] = await ctx.db
        .select({
          agentPrompt: teams.agentPrompt,
          agentPromptUpdatedAt: teams.agentPromptUpdatedAt,
        })
        .from(teams)
        .where(eq(teams.id, input.teamId))
        .limit(1)
      if (!row) {
        throw new TRPCError({ code: `NOT_FOUND` })
      }
      return {
        agentPrompt: row.agentPrompt,
        agentPromptUpdatedAt: row.agentPromptUpdatedAt,
        maxBytes: TEAM_AGENT_PROMPT_MAX_BYTES,
      }
    }),

  // #EXP-2593: the team's rotation accounts, member-readable (the row reads
  // them read-only), owner-written through `update`. Server-only like the
  // team prompt: NOT on the teams shape, so this is the one read path for
  // the settings rows ×4 and for the devices' account rotation.
  getRotationAccounts: authedProcedure
    .input(z.object({ teamId: z.string().uuid() }))
    .query(async ({ ctx, input }) => {
      await assertTeamMember(ctx.session.user.id, input.teamId)
      const [row] = await ctx.db
        .select({ rotationAccounts: teams.rotationAccounts })
        .from(teams)
        .where(eq(teams.id, input.teamId))
        .limit(1)
      if (!row) {
        throw new TRPCError({ code: `NOT_FOUND` })
      }
      return { rotationAccounts: row.rotationAccounts }
    }),

  delete: authedProcedure
    .input(z.object({ teamId: z.string().uuid() }))
    .mutation(async ({ ctx, input }) => {
      await assertTeamOwner(ctx.session.user.id, input.teamId)
      await assertWebForProtectingTeam(ctx, input.teamId)

      // Collected inside the tx BEFORE the cascade drops the attachment rows;
      // the cascade never touches S3, so without this the blobs orphan.
      let storageKeys: string[] = []
      // #EXP-2138: the team's sessions, read before the cascade drops them.
      let kills: KillTarget[] = []
      let endedSpaces: EndedSpace[] = []
      // No last-team guard (EXP-188): deleting your only team is allowed —
      // nothing self-heals a replacement anymore, clients route the
      // team-less state back into onboarding.
      const result = await ctx.db.transaction(async (tx) => {
        const txId = await generateTxId(tx)
        storageKeys = await collectTeamStorageKeys(tx, [input.teamId])
        // EXP-1132: the cascade drops the placeholders' seats, never their
        // user rows — purge the ones nothing references any more.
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

      // No remote cancellation here — the gate above already proved there is
      // nothing live left to cancel (a scheduled cancellation keeps serving
      // the period the customer paid for and then ends by itself).
      await deleteStorageObjects(storageKeys)

      return result
    }),

  // Member-only read of minimal team metadata by slug (used by the web
  // route guard). Returns NOT_FOUND for non-members and anonymous callers
  // alike, to avoid leaking existence.
  getBySlug: publicProcedure
    .input(z.object({ slug: z.string().min(1).max(255) }))
    .query(async ({ ctx, input }) => {
      const [team] = await ctx.db
        .select({
          id: teams.id,
          name: teams.name,
          slug: teams.slug,
          iconUrl: teams.iconUrl,
        })
        .from(teams)
        .where(eq(teams.slug, input.slug))
        .limit(1)

      if (!team) {
        throw new TRPCError({ code: `NOT_FOUND` })
      }

      const userId = ctx.session?.user?.id
      const member = userId ? await getTeamMember(userId, team.id) : undefined

      if (!member) {
        throw new TRPCError({ code: `NOT_FOUND` })
      }
      return { ...team, membership: member.role }
    }),
})

type Db = typeof import("@/db/connection").db

/** #EXP-2277: links `fromTeamId`'s GitHub repositories into `toTeamId`, each
 * in its own transaction, best effort (a repository the caller's GitHub
 * connection no longer reaches is skipped). Returns how many were linked. */
async function linkRepositoriesFrom(db: Db, userId: string, fromTeamId: string, toTeamId: string): Promise<number> {
  const source = await db
    .select({ fullName: repositories.fullName, defaultBranch: repositories.defaultBranch, private: repositories.private })
    .from(repositories)
    .where(
      and(
        eq(repositories.teamId, fromTeamId),
        eq(repositories.provider, `github`),
        isNull(repositories.archivedAt),
        isNull(repositories.inaccessibleAt)
      )
    )
  let linked = 0
  for (const repo of source) {
    try {
      await db.transaction((tx) =>
        connectRepositoryInTx(tx, {
          userId,
          teamId: toTeamId,
          fullName: repo.fullName,
          defaultBranch: repo.defaultBranch,
          private: repo.private,
        })
      )
      linked += 1
    } catch {
      // No access through the caller's connection: the person links it later.
    }
  }
  return linked
}

async function setupPeopleFor(db: Db, userId: string, teamId: string): Promise<SetupPerson[]> {
  const mine = await db
    .select({ teamId: teamMembers.teamId })
    .from(teamMembers)
    .where(and(eq(teamMembers.userId, userId), ne(teamMembers.teamId, teamId)))
  if (mine.length === 0) return []
  const rows = await db
    .select({ userId: users.id, name: users.name, email: users.email, image: users.image, team: teams.name })
    .from(teamMembers)
    .innerJoin(users, eq(users.id, teamMembers.userId))
    .innerJoin(teams, eq(teams.id, teamMembers.teamId))
    .where(
      and(
        inArray(
          teamMembers.teamId,
          mine.map((m) => m.teamId)
        ),
        ne(teamMembers.userId, userId),
        isNull(users.placeholderAt)
      )
    )
  const here = await db.select({ userId: teamMembers.userId }).from(teamMembers).where(eq(teamMembers.teamId, teamId))
  const invited = await db
    .select({ email: teamInvites.email })
    .from(teamInvites)
    .where(and(eq(teamInvites.teamId, teamId), isNull(teamInvites.acceptedAt), gt(teamInvites.expiresAt, new Date())))
  const exclude = new Set<string>([
    ...here.map((h) => h.userId),
    ...invited.flatMap((i) => (i.email ? [i.email.toLowerCase()] : [])),
  ])
  return rankSetupPeople(rows, exclude)
}
