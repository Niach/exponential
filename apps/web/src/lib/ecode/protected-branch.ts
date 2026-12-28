// #EXP-2860: a hosted repository whose owner protects the default branch
// (`ci_config.protectedDefaultBranch`, off unless set) changes that branch
// only through a pull request: the merge queue and the server's own merge.
// `git push` never moves it, whoever pushes; creating it (a new repository's
// first push) and an import's own job are not a change of it. An owner who
// must push directly switches the protection off, pushes, and switches it on
// again. The check runs inside the push's transaction (`git-store.ts`
// `recordPush`), so it reads the default branch and the setting as they are
// when the refs move.
//
// The setting belongs to an owner in the web app (`fromWeb`): a request
// carrying a key or a bearer token, or driven over MCP or by an app, never
// changes it. Neither does it change what the setting rests on: a protected
// repository's default branch, name or existence, a backup restored over it,
// what counts as green there (its required checks, its sync, whose mirror's
// checks gate the merge train), or the team's merge mode, owners or existence.
import { TRPCError } from "@trpc/server"
import { and, eq, sql } from "drizzle-orm"
import { repositories } from "@/db/schema"
import { resolveTeamAccess } from "@/lib/auth/access"
import { isApiKeySession } from "@/lib/auth/api-key-kind"
import { defaultBranchProtected } from "@/lib/ecode/protection"
import { emitEventInTx } from "@/lib/events"
import type { Context } from "@/lib/trpc"

/** What `git push` prints (the remote's message). */
export const PROTECTED_BRANCH_MESSAGE = `This branch only changes through a pull request. Push your work to another branch and open a pull request.`
export const PROTECTED_SETTINGS_MESSAGE = `The default branch is protected. An owner can change this in the web app, in the repository's settings.`
export const PROTECTED_TEAM_MESSAGE = `This team protects a repository's default branch. An owner can change this in the web app, in the team's settings.`
export const DEFAULT_BRANCH_PROTECTION_EVENT = `repository.default_branch_protection`
export const REQUIRED_CHECKS_EVENT = `repository.required_checks`
/** The events only the server's own write of a setting emits. */
export const PROTECTION_EVENTS: readonly string[] = [DEFAULT_BRANCH_PROTECTION_EVENT, REQUIRED_CHECKS_EVENT]

type AuthedContext = { db: Context[`db`]; session: NonNullable<Context[`session`]>; request: Request; viaMcp?: true; viaAppId?: string }

/** The request came from a browser signed in to the web app: its cookie, no
 *  other credential beside it, and a session that is no key's. */
async function fromWeb(ctx: AuthedContext): Promise<boolean> {
  const { headers } = ctx.request
  if (ctx.viaMcp || ctx.viaAppId || !headers.has(`cookie`) || headers.has(`authorization`) || headers.has(`x-api-key`)) return false
  return !(await isApiKeySession(ctx.db, ctx.session))
}

/** Refuses changing what a protected default branch rests on anywhere but in
 *  the web app (`owner`: by anyone but an owner there, for a change its
 *  sharer may otherwise make); an unprotected repository passes. */
export async function assertWebForProtected(ctx: AuthedContext, repositoryId: string, opts: { owner?: boolean } = {}): Promise<void> {
  const web = await fromWeb(ctx)
  if (web && !opts.owner) return
  const [repo] = await ctx.db
    .select({ teamId: repositories.teamId, provider: repositories.provider, ciConfig: repositories.ciConfig })
    .from(repositories)
    .where(eq(repositories.id, repositoryId))
    .limit(1)
  if (repo?.provider === `ecode` && defaultBranchProtected(repo)) {
    if (web && (await resolveTeamAccess(ctx.session.user.id, repo.teamId)).member?.role === `owner`) return
    throw new TRPCError({ code: `FORBIDDEN`, message: PROTECTED_SETTINGS_MESSAGE })
  }
}

/** #EXP-2861: what a team's owner decides alone and in the web app only
 *  (letting pull request runs read a repository's CI secrets). */
export const OWNER_WEB_MESSAGE = `Only an owner can turn this on, in the web app.`
export async function assertOwnerInWeb(ctx: AuthedContext, teamId: string): Promise<void> {
  if ((await fromWeb(ctx)) && (await resolveTeamAccess(ctx.session.user.id, teamId)).member?.role === `owner`) return
  throw new TRPCError({ code: `FORBIDDEN`, message: OWNER_WEB_MESSAGE })
}

/** Refuses what a protected repository's team rests on (a new owner, the
 *  merge mode, the team's deletion) anywhere but in the web app; a team
 *  without one passes. */
export async function assertWebForProtectingTeam(ctx: AuthedContext, teamId: string): Promise<void> {
  if (await fromWeb(ctx)) return
  const [repo] = await ctx.db
    .select({ id: repositories.id })
    .from(repositories)
    .where(
      and(
        eq(repositories.teamId, teamId),
        eq(repositories.provider, `ecode`),
        sql`(${repositories.ciConfig}->>'protectedDefaultBranch')::boolean`
      )
    )
    .limit(1)
  if (repo) throw new TRPCError({ code: `FORBIDDEN`, message: PROTECTED_TEAM_MESSAGE })
}

/** An owner switches the protection, in the web app only. Switching it on
 *  withdraws an import or a restore that has not finished, and a session's
 *  or an API key's Merge now not yet riding. */
export async function setDefaultBranchProtection(ctx: AuthedContext, input: { repositoryId: string; protected: boolean }): Promise<void> {
  const userId = ctx.session.user.id
  const [repo] = await ctx.db
    .select({ teamId: repositories.teamId })
    .from(repositories)
    .where(and(eq(repositories.id, input.repositoryId), eq(repositories.provider, `ecode`)))
    .limit(1)
  if (!repo) throw new TRPCError({ code: `NOT_FOUND`, message: `Repository not found` })
  const { member } = await resolveTeamAccess(userId, repo.teamId)
  if (member?.role !== `owner` || !(await fromWeb(ctx))) throw new TRPCError({ code: `FORBIDDEN`, message: PROTECTED_SETTINGS_MESSAGE })
  const withdrawn = await ctx.db.transaction(async (tx) => {
    // Locked first: `protectedSince` is after whatever held the row.
    await tx.select({ id: repositories.id }).from(repositories).where(eq(repositories.id, input.repositoryId)).for(`no key update`)
    const changed = await tx
      .update(repositories)
      .set({ ciConfig: sql`coalesce(${repositories.ciConfig}, '{}'::jsonb) || ${JSON.stringify({ protectedDefaultBranch: input.protected, ...(input.protected ? { protectedSince: new Date().toISOString() } : {}) })}::jsonb` })
      .where(
        and(
          eq(repositories.id, input.repositoryId),
          sql`coalesce((${repositories.ciConfig}->>'protectedDefaultBranch')::boolean, false) <> ${input.protected}`
        )
      )
      .returning({ id: repositories.id })
    if (changed.length === 0) return null
    await emitEventInTx(tx, {
      teamId: repo.teamId,
      name: DEFAULT_BRANCH_PROTECTION_EVENT,
      payload: { repositoryId: input.repositoryId, enabled: input.protected },
      emittedBy: { userId },
    })
    if (!input.protected) return null
    // A session's or key's Merge now asked before it was on rides the queue.
    await tx.execute(sql`
      update pull_requests set merge_now = false
      where repository_id = ${input.repositoryId} and merge_now and merge_state <> 'testing' and id in (
        select pull_request_id from (
          select distinct on (pull_request_id) pull_request_id, reason from merge_train_events
          where repository_id = ${input.repositoryId} and kind = 'merge_now'
          order by pull_request_id, created_at desc
        ) latest where reason = 'session'
      )`)
    // Under the row's lock: a push or restore of theirs already past the
    // door reads its job again behind it (git-store.ts `requireJobInTx`).
    const { withdrawRefJobsInTx } = await import(`@/lib/ecode/sync`)
    const refJobs = await withdrawRefJobsInTx(tx, input.repositoryId)
    // #EXP-2866: its repository jobs are an owner's device's from here on.
    const { withdrawOthersJobsIn } = await import(`@/lib/ecode/jobs`)
    return [await withdrawOthersJobsIn(tx, { id: input.repositoryId, teamId: repo.teamId }), refJobs]
  })
  for (const record of withdrawn ?? []) await record()
}
