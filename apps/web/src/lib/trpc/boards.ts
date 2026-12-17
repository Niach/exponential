import { z } from "zod"
import { BOARD_FLOW } from "@exp/domain-contract/board-flow"
import { clampFlowWeeks, loadBoardFlows } from "@/lib/board-flow"
import { REPO_FULL_NAME_RE } from "@/lib/repo-full-name"
import { gitBranchName } from "@/lib/ecode/repo-names"
import { TRPCError } from "@trpc/server"
import { router, authedProcedure, generateTxId } from "@/lib/trpc"
import { boards, repositories } from "@/db/schema"
import { and, eq, isNotNull, isNull, ne, or, sql } from "drizzle-orm"
import { normalizePrefix, RENAMES_COPY, validSlug } from "@exp/domain-contract/renames"
import {
  boardIconSchema,
  BOARD_TRASH_RETENTION_MS,
  DEFAULT_ACCENT_COLOR,
  hexColorSchema,
} from "@exp/db-schema/domain"
import {
  assertBoardMember,
  resolveTeamAccess,
  assertTeamOwner,
} from "@/lib/team-membership"
import type { db } from "@/db/connection"
import { connectRepositoryInTx } from "@/lib/trpc/repositories"
import { uniqueViolationConstraint } from "@/lib/trpc/db-errors"

type Tx = Parameters<Parameters<(typeof db)[`transaction`]>[0]>[0]

// A repository is OPTIONAL on every board (the type collapse): coding
// features gate purely on repo presence. Create either points at an existing
// registry repo (`repositoryId`) or connects one inline (`fullName`, same
// validation as repositories.add).
const fullNameSchema = z
  .string()
  .min(1)
  .max(255)
  .regex(REPO_FULL_NAME_RE, `Expected "owner/name"`)

// EXP-712: a board's own branch (worktree base + PR target). Trimmed,
// never empty — clients send null to follow the repo again. A name git
// itself accepts (`gitBranchName`: GitHub's branches may hold more than ours).
const boardBranchSchema = z.string().trim().pipe(gitBranchName)

const repositoryInputSchema = z.union([
  z.object({ repositoryId: z.string().uuid() }),
  z.object({
    fullName: fullNameSchema,
    defaultBranch: z.string().min(1).max(255).optional(),
    private: z.boolean().optional(),
  }),
])

// Validate that a repo id belongs to the team and isn't archived.
async function assertRepositoryInTeam(
  tx: Tx,
  repositoryId: string,
  teamId: string
): Promise<string> {
  const [repo] = await tx
    .select({ id: repositories.id })
    .from(repositories)
    .where(
      and(
        eq(repositories.id, repositoryId),
        eq(repositories.teamId, teamId),
        isNull(repositories.archivedAt)
      )
    )
    .limit(1)
  if (!repo) {
    throw new TRPCError({
      code: `BAD_REQUEST`,
      message: `Repository not found in this team`,
    })
  }
  return repo.id
}

function slugify(name: string): string {
  return name
    .toLowerCase()
    .trim()
    .replace(/[^\w\s-]/g, ``)
    .replace(/[\s_]+/g, `-`)
    .replace(/-+/g, `-`)
    .replace(/^-|-$/g, ``)
}

/** #EXP-2767 (renames.json TAKEN): another board of the team (trashed and
 *  archived ones too) holding the slug or prefix now or before = CONFLICT;
 *  the board's own may be taken back. */
async function assertBoardNamesFree(
  database: Pick<typeof db, `select`>,
  teamId: string,
  boardId: string,
  names: { slug?: string; prefix?: string }
) {
  const others = await database
    .select({ slug: boards.slug, prefix: boards.prefix, previousSlugs: boards.previousSlugs, previousPrefixes: boards.previousPrefixes })
    .from(boards)
    .where(and(eq(boards.teamId, teamId), ne(boards.id, boardId)))
  const { slug, prefix } = names
  if (slug !== undefined && others.some((other) => other.slug === slug || other.previousSlugs.includes(slug))) {
    throw new TRPCError({ code: `CONFLICT`, message: RENAMES_COPY.slugTaken })
  }
  if (prefix !== undefined && others.some((other) => other.prefix === prefix || other.previousPrefixes.includes(prefix))) {
    throw new TRPCError({ code: `CONFLICT`, message: RENAMES_COPY.prefixTaken })
  }
}

export const boardsRouter = router({
  /** #EXP-2583 (fixtures/board-flow.json): the Flow page's weekly rows. */
  flow: authedProcedure
    .input(z.object({ boardId: z.string().uuid(), weeks: z.number().int().min(1).max(BOARD_FLOW.maxWeeks).optional() }))
    .query(async ({ ctx, input }) => {
      const board = await assertBoardMember(ctx.session.user.id, input.boardId)
      await resolveTeamAccess(ctx.session.user.id, board.teamId)
      const weeks = clampFlowWeeks(input.weeks)
      const flows = await loadBoardFlows([input.boardId], weeks)
      return { weeks, flow: flows.get(input.boardId) ?? [] }
    }),

  create: authedProcedure
    .input(
      z.object({
        teamId: z.string().uuid(),
        name: z.string().min(1).max(255),
        // Identifiers are minted as `{PREFIX}-{number}` and the cross-client
        // issue-ref token contract (lib/issue-refs.ts) only matches
        // letter-led alphanumeric prefixes — reject whitespace/symbol
        // prefixes at the door so a board can never mint unreferenceable
        // identifiers (EXP-46 hardening; stored uppercased below). Max 4
        // chars and unique per team (REV-4) so identifiers stay team-unique.
        prefix: z
          .string()
          .trim()
          .regex(
            /^[A-Za-z][A-Za-z0-9]{0,3}$/,
            `Prefix must be 1-4 letters or digits, starting with a letter`
          ),
        color: hexColorSchema.optional(),
        icon: boardIconSchema.nullish(),
        // Always optional (coding features gate on repo presence). Either
        // target an existing registry repo or connect one inline in the same
        // transaction (onboarding/create dialogs stay a single call).
        repository: repositoryInputSchema.optional(),
        // EXP-712: only meaningful with a repository — ignored without one.
        defaultBranch: boardBranchSchema.nullish(),
      })
    )
    .mutation(async ({ ctx, input }) => {
      await resolveTeamAccess(
        ctx.session.user.id,
        input.teamId,
        `mutate_resources`
      )
      const repositoryInput = input.repository
      // The inline connect path is member-level too (EXP-557): any member may
      // connect a repo their OWN GitHub grants cover — connectRepositoryInTx
      // enforces the actor-scoped grant. Boards & repos are unlimited on
      // every tier (v5 per-seat model), so there is no plan cap here.
      // Symbol/emoji-only names slugify to `` — fall back to the (alphanumeric)
      // prefix, then a generic root, mirroring teams' uniqueSlug fallback,
      // so a board can never insert the unroutable slug '' (EXP-46).
      const slug =
        slugify(input.name) || slugify(input.prefix) || `board`
      let result
      try {
        result = await ctx.db.transaction(async (tx) => {
          const txId = await generateTxId(tx)
          // #EXP-2767: a prefix another board went by keeps naming that
          // board's old identifiers; a new board never takes it.
          const prefix = input.prefix.toUpperCase()
          const [formerHolder] = await tx
            .select({ id: boards.id })
            .from(boards)
            .where(and(eq(boards.teamId, input.teamId), sql`${prefix} = ANY(${boards.previousPrefixes})`))
            .limit(1)
          if (formerHolder) throw new TRPCError({ code: `CONFLICT`, message: RENAMES_COPY.prefixTaken })

          const repositoryId = !repositoryInput
            ? null
            : `fullName` in repositoryInput
              ? await connectRepositoryInTx(tx, {
                  userId: ctx.session.user.id,
                  teamId: input.teamId,
                  fullName: repositoryInput.fullName,
                  defaultBranch: repositoryInput.defaultBranch,
                  private: repositoryInput.private,
                })
              : await assertRepositoryInTeam(
                  tx,
                  repositoryInput.repositoryId,
                  input.teamId
                )

          const [board] = await tx
            .insert(boards)
            .values({
              teamId: input.teamId,
              name: input.name,
              slug,
              prefix: input.prefix.toUpperCase(),
              color: input.color ?? DEFAULT_ACCENT_COLOR,
              icon: input.icon ?? null,
              repositoryId,
              defaultBranch: repositoryId ? (input.defaultBranch ?? null) : null,
            })
            .returning()

          return { board, txId }
        })
      } catch (error) {
        // A trashed board keeps its (team_id, slug) AND (team_id, prefix)
        // reservations for the whole retention window, and an ARCHIVED one
        // keeps them forever; distinguish both from a live clash, and say
        // which of the two fields collided.
        const constraint = uniqueViolationConstraint(error)
        if (constraint !== null) {
          const prefixClash = constraint.includes(`prefix`)
          const field = prefixClash
            ? eq(boards.prefix, input.prefix.toUpperCase())
            : eq(boards.slug, slug)
          const label = prefixClash ? `prefix` : `name`
          const [hidden] = await ctx.db
            .select({
              deletedAt: boards.deletedAt,
              archivedAt: boards.archivedAt,
            })
            .from(boards)
            .where(
              and(
                eq(boards.teamId, input.teamId),
                field,
                or(
                  isNotNull(boards.deletedAt),
                  isNotNull(boards.archivedAt)
                )
              )
            )
            .limit(1)
          const message = !hidden
            ? `A board with this ${label} already exists`
            : hidden.deletedAt
              ? `A board with this ${label} is in the trash. Restore it or wait for the purge.`
              : `A board with this ${label} is archived. Unarchive it or pick another ${label}.`
          throw new TRPCError({ code: `BAD_REQUEST`, message })
        }
        throw error
      }

      return result
    }),

  // Member (`mutate_resources`): retarget a board's backing repo — or detach
  // it entirely (repositoryId: null) from a non-dev board. Pointing a board
  // at an already-shared registry repo is resource wiring, consistent with
  // boards.create's registry path (EXP-557). Existing worktrees for old-repo
  // issues keep working locally (they're just git); new launches use the new
  // repo. EXP-712: the board's branch pin belongs to the OLD repo, so a
  // retarget resets it unless the caller passes the new one.
  setRepository: authedProcedure
    .input(
      z.object({
        boardId: z.string().uuid(),
        repositoryId: z.string().uuid().nullable(),
        defaultBranch: boardBranchSchema.nullish(),
      })
    )
    .mutation(async ({ ctx, input }) => {
      const boardRecord = await assertBoardMember(
        ctx.session.user.id,
        input.boardId
      )
      await resolveTeamAccess(
        ctx.session.user.id,
        boardRecord.teamId,
        `mutate_resources`
      )

      return await ctx.db.transaction(async (tx) => {
        const txId = await generateTxId(tx)
        const repositoryId =
          input.repositoryId === null
            ? null
            : await assertRepositoryInTeam(
                tx,
                input.repositoryId,
                boardRecord.teamId
              )
        const [board] = await tx
          .update(boards)
          .set({
            repositoryId,
            defaultBranch: repositoryId ? (input.defaultBranch ?? null) : null,
          })
          .where(eq(boards.id, input.boardId))
          .returning()
        return { board, txId }
      })
    }),

  update: authedProcedure
    .input(
      z.object({
        boardId: z.string().uuid(),
        name: z.string().min(1).max(255).optional(),
        color: hexColorSchema.optional(),
        icon: boardIconSchema.nullable().optional(),
        // EXP-712: null = follow the repo's default branch again.
        defaultBranch: boardBranchSchema.nullable().optional(),
        // #EXP-2767 (renames.json), owners: the URL slug and the identifier
        // prefix; the old ones stay aliases (`previous_slugs`,
        // `previous_prefixes`) and a prefix change re-identifies the issues.
        slug: z.string().refine(validSlug, RENAMES_COPY.slugInvalid).optional(),
        prefix: z
          .string()
          .refine((value) => normalizePrefix(value) !== null, RENAMES_COPY.prefixInvalid)
          .transform((value) => normalizePrefix(value)!)
          .optional(),
      })
    )
    .mutation(async ({ ctx, input }) => {
      const { boardId, ...updates } = input

      const member = await assertBoardMember(ctx.session.user.id, boardId)
      if (updates.slug !== undefined || updates.prefix !== undefined) {
        await assertTeamOwner(ctx.session.user.id, member.teamId)
        await assertBoardNamesFree(ctx.db, member.teamId, boardId, updates)
      }

      // Every field is optional, so a patch can be effectively empty (a client
      // re-saving an untouched form). Drizzle throws "No values to set" on an
      // empty `.set()`, so read the row back instead — same no-op shape as
      // issues.update (no txId: nothing changed, nothing to await).
      if (Object.keys(updates).length === 0) {
        const [existing] = await ctx.db
          .select()
          .from(boards)
          .where(eq(boards.id, boardId))
          .limit(1)
        return { board: existing! }
      }

      // EXP-707: txId sync barrier like every other synced-table mutation.
      return await ctx.db.transaction(async (tx) => {
        const txId = await generateTxId(tx)
        const [board] = await tx
          .update(boards)
          .set(updates)
          .where(eq(boards.id, boardId))
          .returning()

        return { board, txId }
      })
    }),

  // Soft delete: move the board to the trash. The purge sweep hard-deletes it
  // (cascade) after BOARD_TRASH_RETENTION_HOURS; owners can restore it before
  // then. Direct select (not the trash-filtered helper) so an already-trashed
  // board stays resolvable for the idempotent no-op.
  delete: authedProcedure
    .input(z.object({ boardId: z.string().uuid() }))
    .mutation(async ({ ctx, input }) => {
      const [board] = await ctx.db
        .select({
          teamId: boards.teamId,
          deletedAt: boards.deletedAt,
        })
        .from(boards)
        .where(eq(boards.id, input.boardId))
        .limit(1)

      if (!board) {
        throw new TRPCError({ code: `NOT_FOUND`, message: `Board not found` })
      }

      await assertTeamOwner(ctx.session.user.id, board.teamId)

      // Already trashed → nothing changed, so no sync barrier needed.
      if (board.deletedAt) {
        return { ok: true as const }
      }

      const result = await ctx.db.transaction(async (tx) => {
        const txId = await generateTxId(tx)
        await tx
          .update(boards)
          .set({ deletedAt: new Date() })
          .where(
            and(eq(boards.id, input.boardId), isNull(boards.deletedAt))
          )
        return { ok: true as const, txId }
      })
      return result
    }),

  // Owner-only: pull a board back out of the trash. Direct select bypasses the
  // trash-filtered helper (which would 404 a trashed board). The slug was
  // reserved the whole time, so there is no restore-time conflict.
  restore: authedProcedure
    .input(z.object({ boardId: z.string().uuid() }))
    .mutation(async ({ ctx, input }) => {
      const [board] = await ctx.db
        .select({ teamId: boards.teamId })
        .from(boards)
        .where(eq(boards.id, input.boardId))
        .limit(1)

      if (!board) {
        throw new TRPCError({ code: `NOT_FOUND`, message: `Board not found` })
      }

      await assertTeamOwner(ctx.session.user.id, board.teamId)

      const result = await ctx.db.transaction(async (tx) => {
        const txId = await generateTxId(tx)
        const restored = await tx
          .update(boards)
          .set({ deletedAt: null })
          .where(
            and(eq(boards.id, input.boardId), isNotNull(boards.deletedAt))
          )
          .returning({ id: boards.id })
        if (restored.length === 0) {
          throw new TRPCError({
            code: `NOT_FOUND`,
            message: `Board is not in the trash`,
          })
        }
        return { ok: true as const, txId }
      })
      return result
    }),

  // Owner-only: the trashed boards for the web trash UI. Restore is owner-only
  // and the trash card lives in the owner-gated Boards section, so member
  // visibility buys nothing.
  listDeleted: authedProcedure
    .input(z.object({ teamId: z.string().uuid() }))
    .query(async ({ ctx, input }) => {
      await assertTeamOwner(ctx.session.user.id, input.teamId)
      const rows = await ctx.db
        .select({
          id: boards.id,
          name: boards.name,
          slug: boards.slug,
          prefix: boards.prefix,
          color: boards.color,
          icon: boards.icon,
          repositoryId: boards.repositoryId,
          deletedAt: boards.deletedAt,
        })
        .from(boards)
        .where(
          and(
            eq(boards.teamId, input.teamId),
            isNotNull(boards.deletedAt)
          )
        )
      return rows.map((row) => ({
        ...row,
        purgeAt: row.deletedAt
          ? new Date(row.deletedAt.getTime() + BOARD_TRASH_RETENTION_MS)
          : null,
      }))
    }),

  // Owner-only: archive a board (EXP-500). Trash without the purge — the board
  // and every one of its issues leave the Electric shapes (via the
  // board_archived_at fan-out) and every server read surface, and stay gone
  // until an owner unarchives it. Nothing is ever deleted, and the
  // (team_id, slug)/(team_id, prefix) reservations are kept. Direct select
  // (not the visibility-filtered helper) so an already-archived board stays
  // resolvable for the idempotent no-op.
  archive: authedProcedure
    .input(z.object({ boardId: z.string().uuid() }))
    .mutation(async ({ ctx, input }) => {
      const [board] = await ctx.db
        .select({
          teamId: boards.teamId,
          deletedAt: boards.deletedAt,
          archivedAt: boards.archivedAt,
        })
        .from(boards)
        .where(eq(boards.id, input.boardId))
        .limit(1)

      if (!board) {
        throw new TRPCError({ code: `NOT_FOUND`, message: `Board not found` })
      }

      await assertTeamOwner(ctx.session.user.id, board.teamId)

      // A trashed board is already hidden and on its way out; archiving it
      // would only make the trash card's countdown a lie.
      if (board.deletedAt) {
        throw new TRPCError({
          code: `BAD_REQUEST`,
          message: `This board is in the trash. Restore it before archiving.`,
        })
      }

      // Already archived → nothing changed, so no sync barrier needed.
      if (board.archivedAt) {
        return { ok: true as const }
      }

      return await ctx.db.transaction(async (tx) => {
        const txId = await generateTxId(tx)
        await tx
          .update(boards)
          .set({ archivedAt: new Date() })
          .where(and(eq(boards.id, input.boardId), isNull(boards.archivedAt)))
        return { ok: true as const, txId }
      })
    }),

  // Owner-only: bring an archived board (and all of its history) back. Direct
  // select bypasses the visibility-filtered helper, which would 404 the very
  // row this resolves. The slug and prefix were reserved the whole time, so
  // there is no unarchive-time conflict.
  unarchive: authedProcedure
    .input(z.object({ boardId: z.string().uuid() }))
    .mutation(async ({ ctx, input }) => {
      const [board] = await ctx.db
        .select({ teamId: boards.teamId })
        .from(boards)
        .where(eq(boards.id, input.boardId))
        .limit(1)

      if (!board) {
        throw new TRPCError({ code: `NOT_FOUND`, message: `Board not found` })
      }

      await assertTeamOwner(ctx.session.user.id, board.teamId)

      return await ctx.db.transaction(async (tx) => {
        const txId = await generateTxId(tx)
        const restored = await tx
          .update(boards)
          .set({ archivedAt: null })
          .where(
            and(eq(boards.id, input.boardId), isNotNull(boards.archivedAt))
          )
          .returning({ id: boards.id })
        if (restored.length === 0) {
          throw new TRPCError({
            code: `NOT_FOUND`,
            message: `Board is not archived`,
          })
        }
        return { ok: true as const, txId }
      })
    }),

  // Owner-only: the team's archived boards, for the web + desktop "Archived
  // boards" surfaces. Archived boards are excluded from the Electric shape,
  // so this tRPC read is the ONLY way to see them — which is the whole point:
  // the previous archiving attempt synced them and asked every client to
  // filter, and got deleted for leaking (REV2-103). No purgeAt: nothing
  // purges an archived board.
  listArchived: authedProcedure
    .input(z.object({ teamId: z.string().uuid() }))
    .query(async ({ ctx, input }) => {
      await assertTeamOwner(ctx.session.user.id, input.teamId)
      return await ctx.db
        .select({
          id: boards.id,
          name: boards.name,
          slug: boards.slug,
          prefix: boards.prefix,
          color: boards.color,
          icon: boards.icon,
          repositoryId: boards.repositoryId,
          archivedAt: boards.archivedAt,
        })
        .from(boards)
        .where(
          and(
            eq(boards.teamId, input.teamId),
            isNotNull(boards.archivedAt),
            // A board can be archived and THEN trashed; the trash card owns
            // those, so they must not show up in both lists.
            isNull(boards.deletedAt)
          )
        )
        .orderBy(boards.name)
    }),
})
