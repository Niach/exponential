// #EXP-1617 eCode's own CI (`lib/ci`). Two audiences:
// - the RUNNER (a team device's daemon, its owner's bearer): claim a
//   dispatched job, beat, append log chunks, take its secrets once, finish.
//   Every call after the claim carries the job's one-time token.
// - PEOPLE: read a job's log (on demand + tail; logs are never synced),
//   re-run, cancel, start a run by hand, the repo's CI settings and secrets,
//   and a device's runner settings (its owner).

import { TRPCError } from "@trpc/server"
import { isMirrorCheck } from "@/lib/ci/mirror-names"
import { and, eq, isNull } from "drizzle-orm"
import { z } from "zod"
import { LABEL_MAX, checkConclusionValues } from "@exp/ecode"
import { RUNNER_DEFAULTS, RUNNER_LIMITS, RUNNER_SETTINGS_COPY, runnerUnsupported } from "@exp/domain-contract/ci-run"
import { ciJobs, devices, repositories, type DeviceRunnerSettings, type RepositoryCiConfig } from "@/db/schema"
import { authedProcedure, router, standingProcedure } from "@/lib/trpc"
import { assertTeamMember, getMemberTeamIds } from "@/lib/team-membership"
import { assertRepoManager } from "@/lib/trpc/repositories"
import { forgeFor } from "@/lib/ecode/forge"
import { repoGithubId, repoInstallationId } from "@/lib/ecode/provider-config"
import {
  beatJob,
  cancelRun,
  claimJob,
  runnerBack,
  finishJob,
  jobForToken,
  releaseJob,
  loadRunForMember,
  rerunRun,
  startRun,
} from "@/lib/ci/runs"
import { appendLog, CI_LOG_CHUNK_MAX, CI_LOG_READ_MAX, readLog } from "@/lib/ci/logs"
import { isStorageStall } from "@/lib/storage/call-stats"
import { repoCheckNames, runJobs } from "@/lib/ci/run-reads"
import { assertOwnerInWeb, assertWebForProtected, REQUIRED_CHECKS_EVENT } from "@/lib/ecode/protected-branch"
import { cancelGithubRun, GITHUB_CI, githubJobLog, rerunGithubRun } from "@/lib/ci/github-runs"
import { actionsRunnerTargets, actionsRunnerToken } from "@/lib/ci/actions-runners"
import { emitEventInTx } from "@/lib/events"
import {
  CI_PULL_REQUEST_SECRETS_EVENT,
  CI_SECRET_NAME,
  CI_SECRET_VALUE_MAX,
  deleteSecret, 
  listSecretNames,
  setSecret,
  takeJobSecrets,
} from "@/lib/ci/secrets"

const jobToken = z.object({ jobId: z.string().uuid(), token: z.string().min(16).max(128) })
const stepsInput = z.array(z.unknown()).max(256).optional()
const LABEL = new RegExp(`^[a-z0-9][a-z0-9._-]{0,${LABEL_MAX - 1}}$`)

async function memberRepo(userId: string, repositoryId: string) {
  const [repo] = await (await import(`@/db/connection`)).db
    .select({
      id: repositories.id,
      teamId: repositories.teamId,
      fullName: repositories.fullName,
      provider: repositories.provider,
      installationId: repoInstallationId(),
      githubId: repoGithubId(),
      sharedByUserId: repositories.sharedByUserId,
      ciConfig: repositories.ciConfig,
    })
    .from(repositories)
    .where(eq(repositories.id, repositoryId))
    .limit(1)
  if (!repo) throw new TRPCError({ code: `NOT_FOUND`, message: `Repository not found` })
  await assertTeamMember(userId, repo.teamId)
  return repo
}

async function runningJob(jobId: string, token: string) {
  const job = await jobForToken(jobId, token)
  if (!job) throw new TRPCError({ code: `NOT_FOUND`, message: `Job not found` })
  return job
}

export const ciRouter = router({
  // ── the runner ────────────────────────────────────────────────────────
  claim: authedProcedure
    .input(z.object({ deviceId: z.string().min(1).max(128), jobId: z.string().uuid() }))
    .mutation(async ({ ctx, input }) => {
      const claimed = await claimJob({ userId: ctx.session.user.id, deviceId: input.deviceId, jobId: input.jobId })
      return { claimed }
    }),

  beat: authedProcedure.input(jobToken.extend({ steps: stepsInput })).mutation(async ({ input }) => {
    return beatJob({ jobId: input.jobId, token: input.token, steps: input.steps })
  }),

  appendLog: authedProcedure
    .input(jobToken.extend({ seq: z.number().int().min(0).max(1_000_000), text: z.string().max(CI_LOG_CHUNK_MAX) }))
    .mutation(async ({ input }) => {
      const job = await runningJob(input.jobId, input.token)
      return appendLog(job, input.seq, input.text)
    }),

  jobSecrets: standingProcedure.input(jobToken).mutation(async ({ input }) => {
    const job = await runningJob(input.jobId, input.token)
    const run = await loadRunForMember(job.runId)
    const secrets = await takeJobSecrets({ jobId: job.id, token: input.token, repositoryId: run.repositoryId })
    if (!secrets) throw new TRPCError({ code: `CONFLICT`, message: `This job's secrets were already handed out` })
    // `notice` = the one log line saying which secrets were withheld and why.
    return secrets
  }),

  /** #EXP-2193: a runner quitting or updating mid-job hands it back: it is
   *  re-queued at once the first time, a second loss fails it `runner_lost`. */
  release: authedProcedure.input(jobToken).mutation(async ({ input }) => {
    return releaseJob({ jobId: input.jobId, token: input.token })
  }),

  finish: authedProcedure
    .input(jobToken.extend({ conclusion: z.enum(checkConclusionValues), steps: stepsInput }))
    .mutation(async ({ input }) => {
      return finishJob({ jobId: input.jobId, token: input.token, conclusion: input.conclusion, steps: input.steps })
    }),

  // ── people ────────────────────────────────────────────────────────────
  log: authedProcedure
    .input(z.object({ jobId: z.string().uuid(), offset: z.number().int().min(0).default(0) }))
    .query(async ({ ctx, input }) => {
      const db = (await import(`@/db/connection`)).db
      const [job] = await db.select().from(ciJobs).where(eq(ciJobs.id, input.jobId)).limit(1)
      if (!job) throw new TRPCError({ code: `NOT_FOUND`, message: `Job not found` })
      await assertTeamMember(ctx.session.user.id, job.teamId)
      // #EXP-2172: a GitHub Actions job's log comes from GitHub.
      if (job.provider === GITHUB_CI) return githubJobLog(job, await loadRunForMember(job.runId), input.offset, CI_LOG_READ_MAX)
      return readLog(job, input.offset).catch((err) => {
        // #PERF-33: a slow bucket is an answer to retry, not a fault to report.
        if (!isStorageStall(err)) throw err
        throw new TRPCError({ code: `SERVICE_UNAVAILABLE`, message: `The log store is slow right now. Try again in a minute.`, cause: err })
      })
    }),

  // #ERR-52: a job's every step, on demand (the synced row's `steps` stop at
  // 64 KiB of JSON, `lib/ci/sync-cap`).
  jobSteps: authedProcedure.input(z.object({ jobId: z.string().uuid() })).query(async ({ ctx, input }) => {
    const db = (await import(`@/db/connection`)).db
    const [job] = await db
      .select({ teamId: ciJobs.teamId, steps: ciJobs.steps })
      .from(ciJobs)
      .where(eq(ciJobs.id, input.jobId))
      .limit(1)
    if (!job) throw new TRPCError({ code: `NOT_FOUND`, message: `Job not found` })
    await assertTeamMember(ctx.session.user.id, job.teamId)
    return { steps: job.steps }
  }),

  // #EXP-2724 (ci-run.json DATA): a run's jobs, on demand. The ci-jobs shape
  // keeps only open jobs + the last 24–30 h; a finished run's page reads
  // this once and shows the union with its synced rows.
  runJobs: authedProcedure.input(z.object({ runId: z.string().uuid() })).query(async ({ ctx, input }) => {
    const run = await loadRunForMember(input.runId)
    await assertTeamMember(ctx.session.user.id, run.teamId)
    return { jobs: await runJobs(run.id) }
  }),

  rerun: authedProcedure
    .input(z.object({ runId: z.string().uuid(), failedOnly: z.boolean().default(true) }))
    .mutation(async ({ ctx, input }) => {
      const run = await loadRunForMember(input.runId)
      await assertTeamMember(ctx.session.user.id, run.teamId)
      // #EXP-2172: GitHub re-runs in place (same run, a new attempt).
      if (run.provider === GITHUB_CI) return { runId: await rerunGithubRun(run, input.failedOnly) }
      const runId = await rerunRun({ runId: run.id, failedOnly: input.failedOnly, userId: ctx.session.user.id })
      return { runId }
    }),

  cancel: authedProcedure.input(z.object({ runId: z.string().uuid() })).mutation(async ({ ctx, input }) => {
    const run = await loadRunForMember(input.runId)
    await assertTeamMember(ctx.session.user.id, run.teamId)
    if (run.provider === GITHUB_CI) await cancelGithubRun(run)
    else await cancelRun(run.id)
    return { ok: true }
  }),

  /** A run by hand (`on.manual`) at a branch's head. */
  start: authedProcedure
    .input(z.object({ repositoryId: z.string().uuid(), branch: z.string().min(1).max(255) }))
    .mutation(async ({ ctx, input }) => {
      const repo = await memberRepo(ctx.session.user.id, input.repositoryId)
      const fr = { id: repo.id, fullName: repo.fullName, provider: repo.provider, installationId: repo.installationId, githubId: repo.githubId }
      const sha = await (await forgeFor(fr)).readBranch(fr, input.branch)
      if (!sha) throw new TRPCError({ code: `NOT_FOUND`, message: `No branch ${input.branch}` })
      const result = await startRun({
        repositoryId: repo.id,
        sha,
        trigger: `manual`,
        ref: input.branch,
        createdByUserId: ctx.session.user.id,
      })
      if (!result.started) {
        throw new TRPCError({
          code: `PRECONDITION_FAILED`,
          message:
            result.reason === `no_pipeline`
              ? `This repository has no .exponential/ci.json`
              : result.reason === `disabled`
                ? `CI is off for this repository`
                : result.reason === `no_runner`
                  ? `No device of this team runs CI`
                  : `The pipeline has no manual trigger`,
        })
      }
      return { runId: result.runId }
    }),

  // #EXP-2580 (ci-page.json FLAKY CHECKS): the flake registry of the
  // viewer's teams, or one repository's; read on open (not synced).
  flakes: authedProcedure.input(z.object({ repositoryId: z.string().uuid().optional() })).query(async ({ ctx, input }) => {
    const { listFlakes } = await import(`@/lib/merge-train/retry`)
    const { getUserTeamIds } = await import(`@/lib/team-membership`)
    const teamIds = input.repositoryId ? [(await memberRepo(ctx.session.user.id, input.repositoryId)).teamId] : await getUserTeamIds(ctx.session.user.id)
    const rows = (await Promise.all(teamIds.map((teamId) => listFlakes({ teamId, repositoryId: input.repositoryId ?? null }, 20)))).flat()
    return rows.map((row) => ({ repositoryId: row.repositoryId, name: row.name, flakes: row.flakes, lastSeenAt: row.lastSeenAt.toISOString() }))
  }),

  repoSettings: authedProcedure.input(z.object({ repositoryId: z.string().uuid() })).query(async ({ ctx, input }) => {
    const repo = await memberRepo(ctx.session.user.id, input.repositoryId)
    const [secrets, checks] = await Promise.all([listSecretNames(repo.id), repoCheckNames(repo.id)])
    // #EXP-2724 (repo-ci.json `checkSuggestions`): `checks` = the newest
    // run's checks of each pipeline, from the database (not the synced jobs).
    return { config: repo.ciConfig as RepositoryCiConfig, secrets, checks }
  }),

  setRepoConfig: authedProcedure
    .input(
      z.object({
        repositoryId: z.string().uuid(),
        enabled: z.boolean().optional(),
        requiredChecks: z.array(z.string().min(1).max(255)).max(64).optional(),
        githubStatuses: z.boolean().optional(),
        actionsRunners: z.boolean().optional(),
        pullRequestSecrets: z.boolean().optional(),
        // #EXP-2377: 0 = no cap.
        maxRunning: z.number().int().min(0).max(64).optional(),
        // Which checks may use the runners' light slots (lib/ci/light.ts).
        lightChecks: z.array(z.string().min(1).max(255)).max(64).optional(),
      })
    )
    .mutation(async ({ ctx, input }) => {
      const repo = await memberRepo(ctx.session.user.id, input.repositoryId)
      await assertRepoManager(ctx.session.user.id, repo)
      // #EXP-2860: what a protected branch requires is part of its protection.
      if (input.requiredChecks) await assertWebForProtected(ctx, repo.id, { owner: true })
      // #EXP-2857: a hosted train's commit never gets a `github …` row, so
      // requiring one would hold every train until its timeout.
      const mirrored = repo.provider === `ecode` ? (input.requiredChecks ?? []).filter(isMirrorCheck) : []
      if (mirrored.length > 0) {
        throw new TRPCError({
          code: `BAD_REQUEST`,
          message: `${mirrored.join(`, `)}: checks from the GitHub mirror are warnings only and cannot be required on a hosted repository`,
        })
      }
      // #EXP-2861: pull request runs read the secrets only on an owner's word.
      if (input.pullRequestSecrets === true) await assertOwnerInWeb(ctx, repo.teamId)
      const next = await ctx.db.transaction(async (tx) => {
        // Locked: two changes at once both land.
        const [row] = await tx.select({ ciConfig: repositories.ciConfig }).from(repositories).where(eq(repositories.id, repo.id)).for(`update`)
        const stored = row?.ciConfig as RepositoryCiConfig | null | undefined
        const before = stored?.pullRequestSecrets === true
        const next: RepositoryCiConfig = {
          ...stored,
          ...(input.enabled !== undefined ? { enabled: input.enabled } : {}),
          ...(input.requiredChecks ? { requiredChecks: [...new Set(input.requiredChecks)] } : {}),
          ...(input.githubStatuses !== undefined ? { githubStatuses: input.githubStatuses } : {}),
          ...(input.actionsRunners !== undefined ? { actionsRunners: input.actionsRunners } : {}),
          ...(input.pullRequestSecrets !== undefined ? { pullRequestSecrets: input.pullRequestSecrets } : {}),
          ...(input.maxRunning ? { maxRunning: input.maxRunning } : {}),
          ...(input.lightChecks ? { lightChecks: [...new Set(input.lightChecks)] } : {}),
        }
        if (input.maxRunning === 0) delete next.maxRunning
        await tx.update(repositories).set({ ciConfig: next }).where(eq(repositories.id, repo.id))
        const had = stored?.requiredChecks ?? []
        const now = next.requiredChecks ?? []
        if (had.length !== now.length || had.some((name) => !now.includes(name))) {
          await emitEventInTx(tx, {
            teamId: repo.teamId,
            name: REQUIRED_CHECKS_EVENT,
            payload: { repositoryId: repo.id, before: had, after: now },
            emittedBy: { userId: ctx.session.user.id },
          })
        }
        // #EXP-2180: who let pull request runs take the secrets (or stopped it).
        if (input.pullRequestSecrets !== undefined && input.pullRequestSecrets !== before) {
          await emitEventInTx(tx, {
            teamId: repo.teamId,
            name: CI_PULL_REQUEST_SECRETS_EVENT,
            payload: { repositoryId: repo.id, enabled: input.pullRequestSecrets },
            emittedBy: { userId: ctx.session.user.id },
          })
        }
        return next
      })
      return { config: next }
    }),

  setSecret: standingProcedure
    .input(
      z.object({
        repositoryId: z.string().uuid(),
        name: z.string().regex(CI_SECRET_NAME).max(128),
        value: z.string().min(1).max(CI_SECRET_VALUE_MAX),
      })
    )
    .mutation(async ({ ctx, input }) => {
      const repo = await memberRepo(ctx.session.user.id, input.repositoryId)
      await assertRepoManager(ctx.session.user.id, repo)
      await setSecret({ teamId: repo.teamId, repositoryId: repo.id, name: input.name, value: input.value, userId: ctx.session.user.id })
      return { ok: true }
    }),

  deleteSecret: authedProcedure
    .input(z.object({ repositoryId: z.string().uuid(), name: z.string().min(1).max(128) }))
    .mutation(async ({ ctx, input }) => {
      const repo = await memberRepo(ctx.session.user.id, input.repositoryId)
      await assertRepoManager(ctx.session.user.id, repo)
      return { ok: await deleteSecret({ teamId: repo.teamId, repositoryId: repo.id, name: input.name, userId: ctx.session.user.id }) }
    }),

  /** #EXP-1617: the GitHub repos this device serves Actions for (its daemon). */
  actionsRunners: authedProcedure
    .input(z.object({ deviceId: z.string().min(1).max(128) }))
    .query(async ({ ctx, input }) => ({ targets: await actionsRunnerTargets(ctx.session.user.id, input.deviceId) })),

  /** #EXP-1617: a runner registration (or removal) token for one target. */
  actionsRunnerToken: standingProcedure
    .input(z.object({ deviceId: z.string().min(1).max(128), repositoryId: z.string().uuid(), kind: z.enum([`registration`, `remove`]) }))
    .mutation(async ({ ctx, input }) =>
      actionsRunnerToken({ userId: ctx.session.user.id, deviceId: input.deviceId, repositoryId: input.repositoryId, kind: input.kind })
    ),

  /** The device owner's runner settings (`devices.runner`). */
  setRunner: standingProcedure
    .input(
      z.object({
        deviceId: z.string().min(1).max(128),
        // #EXP-2305 (device-sharing.json): the teams are `setRunnerTeams`';
        // `enabled` = the old switch and the onboarding one: on = the picked
        // teams, else every team the owner is in; off = none; omitted = kept.
        enabled: z.boolean().optional(),
        labels: z.array(z.string().regex(LABEL)).max(16),
        slots: z.number().int().min(1).max(16),
        timeoutMin: z.number().int().min(1).max(360),
        // #EXP-2193 (runner-settings.json limits.memoryMaxMb); omitted = kept.
        memoryMaxMb: z
          .number()
          .int()
          .min(RUNNER_LIMITS.memoryMaxMb.min)
          .max(RUNNER_LIMITS.memoryMaxMb.max)
          .refine((mb) => mb % RUNNER_LIMITS.memoryMaxMb.step === 0, `A multiple of ${RUNNER_LIMITS.memoryMaxMb.step} MB`)
          .optional(),
        pauseWhenBusy: z.boolean().optional(),
        // #FEED-378: omitted = kept (the clients' settings forms never send it).
        actionsDocker: z.boolean().optional(),
        // Extra places for short jobs (lib/ci/light.ts); omitted = kept.
        lightSlots: z.number().int().min(0).max(4).optional(),
      })
    )
    .mutation(async ({ ctx, input }) => {
      const userId = ctx.session.user.id
      const mine = and(eq(devices.userId, userId), eq(devices.deviceId, input.deviceId), isNull(devices.spaceHostId))
      const [device] = await ctx.db
        .select({ kind: devices.kind, platform: devices.platform, runner: devices.runner, runnerTeamIds: devices.runnerTeamIds })
        .from(devices)
        .where(mine)
        .limit(1)
      if (!device) throw new TRPCError({ code: `NOT_FOUND`, message: `Device not found` })
      const current = device.runnerTeamIds ?? []
      const teams =
        input.enabled === undefined ? current : !input.enabled ? [] : current.length > 0 ? current : await getMemberTeamIds(userId)
      // #EXP-2193: the desktop app on macOS / Windows runs no jobs yet.
      if (teams.length > 0 && current.length === 0 && runnerUnsupported(device.kind, device.platform)) {
        throw new TRPCError({ code: `PRECONDITION_FAILED`, message: RUNNER_SETTINGS_COPY.notice.unsupported.title })
      }
      const runner: DeviceRunnerSettings = {
        enabled: teams.length > 0,
        labels: [...new Set(input.labels)].sort(),
        slots: input.slots,
        timeoutMin: input.timeoutMin,
        memoryMaxMb: input.memoryMaxMb ?? device.runner?.memoryMaxMb ?? RUNNER_DEFAULTS.memoryMaxMb,
        pauseWhenBusy: input.pauseWhenBusy ?? device.runner?.pauseWhenBusy ?? RUNNER_DEFAULTS.pauseWhenBusy,
        ...((input.actionsDocker ?? device.runner?.actionsDocker) ? { actionsDocker: true } : {}),
        ...((input.lightSlots ?? device.runner?.lightSlots) ? { lightSlots: input.lightSlots ?? device.runner?.lightSlots } : {}),
      }
      const updated = await ctx.db
        .update(devices)
        .set({ runner, runnerTeamIds: [...new Set(teams)].sort(), ...(teams.length > 0 || input.enabled === false ? { runnerPausedTeamIds: [] } : {}) })
        .where(mine)
        .returning({ id: devices.id })
      if (updated.length === 0) throw new TRPCError({ code: `NOT_FOUND`, message: `Device not found` })
      if (runner.enabled) void runnerBack(teams).catch((err) => console.error(`[ci] dispatch failed`, err))
      return { runner }
    }),

  /** #EXP-2305 (device-sharing.json `ci`): the teams whose CI and hosted
   *  repository jobs the owner's device runs (the whole set; empty = none).
   *  Adding a team needs the owner in it; an unsupported platform takes none.
   *  #EXP-2942 `paused` with an empty set = switched off, not taken away: the
   *  teams it served keep a runner that is set up, their runs wait for it. */
  setRunnerTeams: authedProcedure
    .input(z.object({ deviceId: z.string().min(1).max(128), teamIds: z.array(z.string().uuid()).max(256), paused: z.boolean().optional() }))
    .mutation(async ({ ctx, input }) => {
      const userId = ctx.session.user.id
      const mine = and(eq(devices.userId, userId), eq(devices.deviceId, input.deviceId), isNull(devices.spaceHostId))
      const [device] = await ctx.db
        .select({ kind: devices.kind, platform: devices.platform, runner: devices.runner, runnerTeamIds: devices.runnerTeamIds, pausedTeamIds: devices.runnerPausedTeamIds })
        .from(devices)
        .where(mine)
        .limit(1)
      if (!device) throw new TRPCError({ code: `NOT_FOUND`, message: `Device not found` })
      const next = [...new Set(input.teamIds)].sort()
      const current = device.runnerTeamIds ?? []
      const added = next.filter((id) => !current.includes(id))
      if (added.length > 0 && runnerUnsupported(device.kind, device.platform)) {
        throw new TRPCError({ code: `PRECONDITION_FAILED`, message: RUNNER_SETTINGS_COPY.notice.unsupported.title })
      }
      for (const teamId of added) await assertTeamMember(userId, teamId)
      const base: DeviceRunnerSettings = device.runner ?? { ...RUNNER_DEFAULTS, labels: [...RUNNER_DEFAULTS.labels] }
      const runner: DeviceRunnerSettings = { ...base, enabled: next.length > 0 }
      // Off pressed twice keeps what the first press remembered.
      const paused = input.paused && next.length === 0 ? (current.length > 0 ? current : device.pausedTeamIds) : []
      await ctx.db.update(devices).set({ runner, runnerTeamIds: next, runnerPausedTeamIds: paused }).where(mine)
      if (added.length > 0) void runnerBack(added).catch((err) => console.error(`[ci] dispatch failed`, err))
      return { runnerTeamIds: next, runner }
    }),
})
