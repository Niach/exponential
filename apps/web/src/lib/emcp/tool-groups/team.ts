// #EXP-2407: Team members and repositories (incl. CI). Moved verbatim out of
// tools.ts's registerExponentialTools, which composes the groups in
// registration order.
import { z } from "zod"
import { and, asc, desc, eq, inArray, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { ciJobs, ciRuns, repositories, teamMembers, users } from "@/db/schema"
import { resolveTeamAccess } from "@/lib/team-membership"
import { emitEventInTx } from "@/lib/events"
import { err, ok } from "../helpers"
import { assertFullAccess, assertTeamFullyGranted, assertTeamVisible, isBoardGranted } from "../scope"
import { caller, page, pageInput, READ_ONLY, REPOSITORY_CI_CONFIGURED_EVENT, strictInput, uuidString } from "./shared"
import type { ToolScope } from "./scope"
import { listFlakes } from "@/lib/merge-train/retry"

export function registerTeamTools(scope: ToolScope) {
  const { server, user, request, access, loadCallerSession } = scope

  // -----------------------------------------------------------------------
  // Members (resolve assignees)
  // -----------------------------------------------------------------------

  server.registerTool(
    `exponential_members_list`,
    {
      annotations: READ_ONLY,
      description: `List the members of a team. id is the USER id (use it for assigneeId); memberId is the team_members row id. placeholder: no account yet (added or invited, not joined).`,
      inputSchema: strictInput({
        teamId: uuidString,
        limit: z.number().int().min(1).max(200).default(50),
        offset: z.number().int().min(0).default(0),
      }),
    },
    async ({ teamId, limit, offset }) => {
      try {
        assertTeamVisible(access, teamId)
        await resolveTeamAccess(user.id, teamId)
        const rows = await db
          .select({
            id: users.id,
            memberId: teamMembers.id,
            name: users.name,
            email: users.email,
            image: users.image,
            role: teamMembers.role,
            // FEED-108: a placeholder member (EXP-630) has no account — the
            // flag itself is server-only, so this is where agents learn it.
            placeholder: sql<boolean>`${users.placeholderAt} is not null`,
          })
          .from(teamMembers)
          .innerJoin(users, eq(users.id, teamMembers.userId))
          .where(eq(teamMembers.teamId, teamId))
          .orderBy(asc(users.name))
          .limit(limit)
          .offset(offset)
        return ok(rows)
      } catch (e) {
        return err(e)
      }
    }
  )

  // FEED-108: the by-hand placeholder member — what the Linear import does
  // for the people it finds, for ONE person: on the roster at once, assignable,
  // no mail. Owner-only (teamMembers.addPlaceholder).
  server.registerTool(
    `exponential_members_add`,
    {
      description: `Add a person to a team WITHOUT inviting them: a placeholder member (no account) to assign issues to; id is the assigneeId. No mail; Send invite brings them in later. Owner only. Fails for an address that has an account: use exponential_invites_create then.`,
      inputSchema: strictInput({
        teamId: uuidString,
        email: z.string().email().max(255),
        name: z.string().trim().max(180).optional(),
      }),
    },
    async (input) => {
      try {
        assertTeamFullyGranted(access, input.teamId)
        const result = await caller(user, request).teamMembers.addPlaceholder(
          input
        )
        return ok(result.member)
      } catch (e) {
        return err(e)
      }
    }
  )

  // -----------------------------------------------------------------------
  // Repositories
  // -----------------------------------------------------------------------

  server.registerTool(
    `exponential_repositories_list`,
    {
      annotations: READ_ONLY,
      description: `List the repositories registered in a team, each with the boards it backs. The MCP user must be a member of the team.`,
      inputSchema: strictInput({ teamId: uuidString, ...pageInput }),
    },
    async ({ teamId, limit, offset }) => {
      try {
        assertTeamVisible(access, teamId)
        const result = await caller(user, request).repositories.list({
          teamId,
        })
        if (access.full) return ok(page(result, limit, offset))
        // Each repo rides with the boards it backs — a board-scoped
        // grant must not enumerate ungranted sibling boards through them.
        return ok(
          page(
            result.map((repo) => ({
              ...repo,
              boards: repo.boards.filter((p) =>
                isBoardGranted(access, p.id, teamId)
              ),
            })),
            limit,
            offset
          )
        )
      } catch (e) {
        return err(e)
      }
    }
  )

  // #EXP-2170 (Phase 0 dogfood): `provider: "exponential"` creates a hosted
  // repo (eCode's own git, `repositories.create`, owners) so an agent can
  // start one; without it, the GitHub connect as before.
  server.registerTool(
    `exponential_repositories_add`,
    {
      description: `Register a GitHub repository ("owner/name") in a team so boards can be backed by it: any member, the repo must be one YOUR GitHub connection grants. provider "exponential" = a new empty repository hosted on Exponential (fullName = its name; owners; sync = {mode: "mirror" (pushed on every change) | "import" (copied once), url: https}).`,
      inputSchema: strictInput({
        teamId: uuidString,
        fullName: z.string().min(1).max(255),
        provider: z.enum([`github`, `exponential`]).optional(),
        defaultBranch: z.string().min(1).max(255).optional(),
        private: z.boolean().optional(),
        installationId: z.number().int().optional(),
        sync: z.object({ mode: z.enum([`mirror`, `import`]), url: z.string().min(1).max(400) }).strict().optional(),
      }),
    },
    async ({ provider, sync, ...input }) => {
      try {
        assertTeamFullyGranted(access, input.teamId)
        if (provider === `exponential`) {
          const result = await caller(user, request).repositories.create({
            teamId: input.teamId,
            name: input.fullName,
            ...(input.defaultBranch ? { defaultBranch: input.defaultBranch } : {}),
            ...(sync ? { sync } : {}),
          })
          return ok(result.repository)
        }
        if (!/^[^/\s]+\/[^/\s]+$/.test(input.fullName)) throw new Error(`Expected "owner/name"`)
        const result = await caller(user, request).repositories.add(input)
        return ok(result.repository)
      } catch (e) {
        return err(e)
      }
    }
  )

  // #EXP-1614: how a machine reaches a repository's git remote,
  // provider-neutral (GitHub: the https remote, x-access-token and a
  // short-lived installation token). Full access only: a raw credential sits
  // outside any selectable grant.
  server.registerTool(
    `exponential_repositories_credentials`,
    {
      description: `Mint the git remote and a short-lived credential for a team repository: {remoteUrl, username, token, expiresAt} (+ fullName, defaultBranch; boardId = that board's branch). Use it as HTTP basic auth for git fetch/push; refresh before expiresAt. Any member; full access only.`,
      inputSchema: strictInput({ repositoryId: uuidString, boardId: uuidString.optional() }),
    },
    async (input) => {
      try {
        assertFullAccess(access)
        return ok(await caller(user, request).repositories.credentials(input))
      } catch (e) {
        return err(e)
      }
    }
  )

  // #EXP-2172: the CI list (our runs + GitHub Actions runs, one table) for
  // an agent: the newest runs of a repository or a team, a job's log (the
  // first failing job when only a run is named) and Re-run (GitHub re-runs
  // need the App's Actions: write on that installation).
  server.registerTool(
    `exponential_repositories_runs`,
    {
      annotations: READ_ONLY,
      description: `CI runs, newest first (ours and GitHub Actions; source = provider), with their jobs (conclusion cancelled = stopped, not failed). flakes: true = the flake registry instead (checks that passed on the merge train's retry, most first).`,
      inputSchema: strictInput({
        repositoryId: uuidString.optional(),
        teamId: uuidString.optional(),
        state: z.enum([`pending`, `success`, `failure`]).optional(),
        flakes: z.boolean().optional(),
        ...pageInput,
      }),
    },
    async ({ repositoryId, teamId, state, flakes, limit, offset }) => {
      try {
        if (!repositoryId && !teamId) throw new Error(`Name a repositoryId or a teamId`)
        let team = teamId ?? null
        if (repositoryId) {
          const [repo] = await db.select({ teamId: repositories.teamId }).from(repositories).where(eq(repositories.id, repositoryId)).limit(1)
          if (!repo) throw new Error(`Repository not found`)
          team = repo.teamId
        }
        assertTeamVisible(access, team!)
        await resolveTeamAccess(user.id, team!)
        const take = Math.min(limit ?? 20, 50)
        // #EXP-2580 (merge-train.json `pipeline.retry`): the flake registry.
        if (flakes) return ok({ flakes: await listFlakes({ teamId: team!, repositoryId }, take) })
        const runs = await db
          .select({
            id: ciRuns.id,
            repositoryId: ciRuns.repositoryId,
            fullName: repositories.fullName,
            number: ciRuns.number,
            name: ciRuns.name,
            source: ciRuns.provider,
            ref: ciRuns.ref,
            sha: ciRuns.sha,
            trigger: ciRuns.trigger,
            state: ciRuns.state,
            conclusion: ciRuns.conclusion,
            error: ciRuns.error,
            url: ciRuns.externalUrl,
            startedAt: ciRuns.startedAt,
            completedAt: ciRuns.completedAt,
          })
          .from(ciRuns)
          .innerJoin(repositories, eq(repositories.id, ciRuns.repositoryId))
          .where(
            and(
              eq(ciRuns.teamId, team!),
              repositoryId ? eq(ciRuns.repositoryId, repositoryId) : undefined,
              state ? eq(ciRuns.state, state) : undefined
            )
          )
          .orderBy(desc(ciRuns.createdAt))
          .limit(take)
          .offset(offset ?? 0)
        const jobs =
          runs.length === 0
            ? []
            : await db
                .select({ id: ciJobs.id, runId: ciJobs.runId, check: ciJobs.check, status: ciJobs.status, conclusion: ciJobs.conclusion })
                .from(ciJobs)
                .where(inArray(ciJobs.runId, runs.map((run) => run.id)))
                .orderBy(asc(ciJobs.position))
        // #EXP-2742 (inline-refs.json): `link` = the in-app link to write in
        // chat (`~/ci/<run>`, `?job=<job>`), next to `url` (GitHub's run).
        return ok(
          runs.map((run) => ({
            ...run,
            link: `~/ci/${run.id}`,
            jobs: jobs.filter((job) => job.runId === run.id).map(({ runId: _r, ...job }) => ({ ...job, link: `~/ci/${run.id}?job=${job.id}` })),
          }))
        )
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_repositories_run_log`,
    {
      annotations: READ_ONLY,
      description: `A CI job's log (jobId, or runId = its first failing job); page with offset = nextOffset until complete.`,
      inputSchema: strictInput({ runId: uuidString.optional(), jobId: uuidString.optional(), offset: z.number().int().min(0).optional() }),
    },
    async ({ runId, jobId, offset }) => {
      try {
        let id = jobId ?? null
        if (!id && runId) {
          const [run] = await db.select({ teamId: ciRuns.teamId }).from(ciRuns).where(eq(ciRuns.id, runId)).limit(1)
          if (!run) throw new Error(`Run not found`)
          assertTeamVisible(access, run.teamId)
          const rows = await db
            .select({ id: ciJobs.id, status: ciJobs.status, conclusion: ciJobs.conclusion })
            .from(ciJobs)
            .where(eq(ciJobs.runId, runId))
            .orderBy(asc(ciJobs.position))
          const failing = rows.find((row) => row.status === `completed` && row.conclusion !== null && ![`success`, `skipped`, `neutral`].includes(row.conclusion))
          id = (failing ?? rows.find((row) => row.status === `in_progress`) ?? rows[0])?.id ?? null
        }
        if (!id) throw new Error(`Name a jobId or a runId with jobs`)
        const [job] = await db.select({ teamId: ciJobs.teamId, check: ciJobs.check }).from(ciJobs).where(eq(ciJobs.id, id)).limit(1)
        if (!job) throw new Error(`Job not found`)
        assertTeamVisible(access, job.teamId)
        const page = await caller(user, request).ci.log({ jobId: id, offset: offset ?? 0 })
        return ok({ jobId: id, check: job.check, ...page })
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_repositories_rerun`,
    {
      description: `Re-run a CI run (failedOnly default true); ours = a new run, GitHub = a new attempt of the same run.`,
      inputSchema: strictInput({ runId: uuidString, failedOnly: z.boolean().optional() }),
    },
    async ({ runId, failedOnly }) => {
      try {
        const [run] = await db.select({ teamId: ciRuns.teamId }).from(ciRuns).where(eq(ciRuns.id, runId)).limit(1)
        if (!run) throw new Error(`Run not found`)
        assertTeamFullyGranted(access, run.teamId)
        return ok(await caller(user, request).ci.rerun({ runId, failedOnly: failedOnly ?? true }))
      } catch (e) {
        return err(e)
      }
    }
  )

  // #EXP-2994: a merge train's run is not an agent's to stop: its pull
  // requests would go back as failed. Holding the pull request takes it out.
  server.registerTool(
    `exponential_repositories_cancel_run`,
    {
      description: `Stop a CI run that waits or runs, all its jobs (your own PR's, else only when a person says so). It reads cancelled, never failed; rerun brings its jobs back. Not a merge train's: hold its PR instead.`,
      inputSchema: strictInput({ runId: uuidString }),
    },
    async ({ runId }) => {
      try {
        const [run] = await db.select({ teamId: ciRuns.teamId, state: ciRuns.state, trigger: ciRuns.trigger, trainId: ciRuns.mergeTrainId }).from(ciRuns).where(eq(ciRuns.id, runId)).limit(1)
        if (!run) throw new Error(`Run not found`)
        assertTeamFullyGranted(access, run.teamId)
        if (run.trigger === `merge_train` || run.trainId) throw new Error(`This run tests a merge train: hold its pull request instead (exponential_pr_write update {hold: true}).`)
        await caller(user, request).ci.cancel({ runId })
        const [after] = await db.select({ state: ciRuns.state, conclusion: ciRuns.conclusion }).from(ciRuns).where(eq(ciRuns.id, runId)).limit(1)
        return ok({ runId, link: `~/ci/${runId}`, state: after?.state ?? null, conclusion: after?.conclusion ?? null })
      } catch (e) {
        return err(e)
      }
    }
  )

  // #EXP-2377 (the repo-home cutover): a hosted repository's sync with
  // another git host, the same owner-only `repositories.setSync` as its
  // Settings tab (import once into an empty repo, mirror on every change,
  // none). A team-registry write: a full team grant.
  server.registerTool(
    `exponential_repositories_sync`,
    {
      description: `Set a hosted (Exponential) repository's sync: mode "mirror" (push every branch and tag to url; prune false keeps the other side's own branches), "import" (copy url once, empty repo only) or "none"; url = https git URL (omitted = keep). Owners.`,
      inputSchema: strictInput({
        repositoryId: uuidString,
        mode: z.enum([`none`, `mirror`, `import`]),
        url: z.string().min(1).max(400).optional(),
        prune: z.boolean().optional(),
      }),
    },
    async ({ repositoryId, mode, url, prune }) => {
      try {
        const [repo] = await db
          .select({ teamId: repositories.teamId })
          .from(repositories)
          .where(eq(repositories.id, repositoryId))
          .limit(1)
        if (!repo) throw new Error(`Repository not found`)
        assertTeamFullyGranted(access, repo.teamId)
        return ok(await caller(user, request).repositories.setSync({ repositoryId, mode, ...(url !== undefined ? { url } : {}), ...(prune !== undefined ? { prune } : {}) }))
      } catch (e) {
        return err(e)
      }
    }
  )

  // #EXP-2745: a hosted repository's new name, the same owner-only
  // `repositories.rename` (id, PRs, CI and sessions stay; the old name keeps
  // resolving). A team-registry write: a full team grant.
  server.registerTool(
    `exponential_repositories_rename`,
    {
      description: `Rename a hosted (Exponential) repository (name = [A-Za-z0-9._-]): its id, PRs, issue links, CI and sessions stay; its slug and PR urls follow; exp://<team>/<old> and /repos/<old>/… keep resolving while no repository takes the old name. Owners. → {repository}.`,
      inputSchema: strictInput({ repositoryId: uuidString, name: z.string().min(1).max(100) }),
    },
    async ({ repositoryId, name }) => {
      try {
        const [repo] = await db
          .select({ teamId: repositories.teamId })
          .from(repositories)
          .where(eq(repositories.id, repositoryId))
          .limit(1)
        if (!repo) throw new Error(`Repository not found`)
        assertTeamFullyGranted(access, repo.teamId)
        const { repository } = await caller(user, request).repositories.rename({ repositoryId, name })
        return ok({ repository: { id: repository.id, fullName: repository.fullName, slug: repository.slug, remoteUrl: repository.remoteUrl } })
      } catch (e) {
        return err(e)
      }
    }
  )

  // #EXP-2170 (Phase 0's restore drill): a hosted repository back to one of
  // its bundle backups, the same owner-only `repositories.restore` as the
  // repository's Settings tab (a device job replaces every pack and ref).
  // No backupId = the newest. A team-registry write: a full team grant.
  server.registerTool(
    `exponential_repositories_restore`,
    {
      description: `Restore a hosted (Exponential) repository from a bundle backup: every pack and ref is replaced by the backup's, on a team runner, after a fresh backup of the current state. backupId omitted = the newest. Refused when it would change refs (named) unless force. Owners. → {commandId, backup, backups, changes}.`,
      inputSchema: strictInput({ repositoryId: uuidString, backupId: uuidString.optional(), force: z.boolean().optional() }),
    },
    async ({ repositoryId, backupId, force }) => {
      try {
        const [repo] = await db
          .select({ teamId: repositories.teamId })
          .from(repositories)
          .where(eq(repositories.id, repositoryId))
          .limit(1)
        if (!repo) throw new Error(`Repository not found`)
        assertTeamFullyGranted(access, repo.teamId)
        const trpc = caller(user, request)
        const { backups } = await trpc.repositories.settings({ repositoryId })
        const newest = [...backups].sort((a, b) => new Date(b.createdAt).getTime() - new Date(a.createdAt).getTime())[0]
        const backup = backupId ? backups.find((b) => b.id === backupId) : newest
        if (!backup) throw new Error(backupId ? `Backup not found` : `This repository has no backup yet`)
        const { commandId, changes } = await trpc.repositories.restore({ repositoryId, backupId: backup.id, force: force ?? false })
        return ok({ commandId, backup, backups: backups.length, changes })
      } catch (e) {
        return err(e)
      }
    }
  )

  // #FEED-303: Exponential's own CI for a repository, switched by an agent.
  // The SAME mutation as the repository's CI settings screen
  // (`ci.setRepoConfig`: the member who shared the repository or a team
  // owner, `assertRepoManager`); a team-registry write, so a full team grant.
  // The `mcp_calls` audit keeps only the arguments' hash, so every change
  // also goes to the team's event stream with the repository and the values.
  server.registerTool(
    `exponential_repositories_configure_ci`,
    {
      description: `Switch Exponential's own CI on or off for a team repository (enabled); actionsRunners = the team's runner devices also serve its GitHub Actions (independent of enabled; runs-on: [self-hosted, exp-actions-runner]; the GitHub App needs Administration: write); requiredChecks = check names the merge train also requires (replaces the list); maxRunning = at most that many of its jobs run at once over all runners (0 = no cap); lightChecks = checks that may use a runner's lightSlots while they run under 2 min (replaces the list). The member who shared the repository or a team owner. Logged as a repository.ci_configured team event.`,
      inputSchema: strictInput({
        repositoryId: uuidString,
        enabled: z.boolean(),
        actionsRunners: z.boolean().optional(),
        // #EXP-2377: the repository's own required checks (ci_config.requiredChecks).
        requiredChecks: z.array(z.string().min(1).max(255)).max(64).optional(),
        maxRunning: z.number().int().min(0).max(64).optional(),
        lightChecks: z.array(z.string().min(1).max(255)).max(64).optional(),
      }),
    },
    async ({ repositoryId, enabled, actionsRunners, requiredChecks, maxRunning, lightChecks }) => {
      try {
        const [repo] = await db
          .select({ teamId: repositories.teamId, fullName: repositories.fullName })
          .from(repositories)
          .where(eq(repositories.id, repositoryId))
          .limit(1)
        if (!repo) throw new Error(`Repository not found`)
        assertTeamFullyGranted(access, repo.teamId)
        const { config } = await caller(user, request).ci.setRepoConfig({
          repositoryId,
          enabled,
          ...(actionsRunners !== undefined ? { actionsRunners } : {}),
          ...(requiredChecks !== undefined ? { requiredChecks } : {}),
          ...(maxRunning !== undefined ? { maxRunning } : {}),
          ...(lightChecks !== undefined ? { lightChecks } : {}),
        })
        const own = await loadCallerSession()
        await db.transaction((tx) =>
          emitEventInTx(tx, {
            teamId: repo.teamId,
            name: REPOSITORY_CI_CONFIGURED_EVENT,
            payload: {
              repositoryId,
              fullName: repo.fullName,
              enabled,
              ...(actionsRunners !== undefined ? { actionsRunners } : {}),
              ...(requiredChecks !== undefined ? { requiredChecks } : {}),
              ...(maxRunning !== undefined ? { maxRunning } : {}),
              ...(lightChecks !== undefined ? { lightChecks } : {}),
              userId: user.id,
              sessionId: own?.id ?? null,
            },
            emittedBy: own ? { sessionId: own.id } : { userId: user.id },
          })
        )
        return ok({ repositoryId, fullName: repo.fullName, config })
      } catch (e) {
        return err(e)
      }
    }
  )
}
