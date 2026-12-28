// #EXP-1617: a repository's CI secrets, sealed with the eMCP vault. People
// write them (the repo's manager) and see only names; a runner reads the
// ones its job names ONCE, at job start, with the job's one-time token.
// #EXP-2180, #EXP-2861: only a run of landed or landing code gets them
// (`secretsReachRun`): the push runs of the repository's protected default
// branch; pull request and merge-train runs only when an owner allowed
// them in the web app (`ciConfig.pullRequestSecrets`).
// Every set and delete is an audit event in the team's stream.

import { and, asc, eq, inArray, isNull, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { ciJobs, ciRuns, ciSecrets, repoRefs, repositories, type RepositoryCiConfig } from "@/db/schema"
import { emitEventInTx } from "@/lib/events"
import { ciSecretSlot, openSecret, sealSecret } from "@/lib/emcp/vault"
import { isOwnersDevice, reposWithSecrets } from "@/lib/ci/owner-devices"
import { hashJobToken } from "@/lib/ci/runs"
import { defaultBranchProtected } from "@/lib/ecode/protected-branch"

/** Env var names (the pipeline's secret rule). */
export const CI_SECRET_NAME = /^[A-Z_][A-Z0-9_]*$/
export const CI_SECRET_VALUE_MAX = 32 * 1024

export async function listSecretNames(repositoryId: string) {
  return db
    .select({ name: ciSecrets.name, updatedAt: ciSecrets.updatedAt, updatedByUserId: ciSecrets.updatedByUserId })
    .from(ciSecrets)
    .where(eq(ciSecrets.repositoryId, repositoryId))
    .orderBy(asc(ciSecrets.name))
}

/** #EXP-2180: the audit events (team stream, names only, never a value). */
export const CI_SECRET_SET_EVENT = `ci.secret_set`
export const CI_SECRET_DELETED_EVENT = `ci.secret_deleted`
export const CI_PULL_REQUEST_SECRETS_EVENT = `ci.pull_request_secrets`

export async function setSecret(args: { teamId: string; repositoryId: string; name: string; value: string; userId: string }) {
  const id = crypto.randomUUID()
  const added = await db.transaction(async (tx) => {
    await emitEventInTx(tx, {
      teamId: args.teamId,
      name: CI_SECRET_SET_EVENT,
      payload: { repositoryId: args.repositoryId, name: args.name },
      emittedBy: { userId: args.userId },
    })
    const [existing] = await tx
      .select({ id: ciSecrets.id })
      .from(ciSecrets)
      .where(and(eq(ciSecrets.repositoryId, args.repositoryId), eq(ciSecrets.name, args.name)))
      .limit(1)
    if (existing) {
      await tx
        .update(ciSecrets)
        .set({ valueCiphertext: sealSecret(args.value, ciSecretSlot(existing.id)), updatedByUserId: args.userId })
        .where(eq(ciSecrets.id, existing.id))
      return false
    }
    await tx.insert(ciSecrets).values({
      id,
      teamId: args.teamId,
      repositoryId: args.repositoryId,
      name: args.name,
      valueCiphertext: sealSecret(args.value, ciSecretSlot(id)),
      updatedByUserId: args.userId,
    })
    return true
  })
  // #EXP-2866: its repository jobs are an owner's device's from here on.
  if (added) {
    const { withdrawOthersJobs } = await import(`@/lib/ecode/jobs`)
    await withdrawOthersJobs({ id: args.repositoryId, teamId: args.teamId })
  }
}

export async function deleteSecret(args: { teamId: string; repositoryId: string; name: string; userId: string }): Promise<boolean> {
  return db.transaction(async (tx) => {
    const gone = await tx
      .delete(ciSecrets)
      .where(and(eq(ciSecrets.repositoryId, args.repositoryId), eq(ciSecrets.name, args.name)))
      .returning({ id: ciSecrets.id })
    if (gone.length === 0) return false
    await emitEventInTx(tx, {
      teamId: args.teamId,
      name: CI_SECRET_DELETED_EVENT,
      payload: { repositoryId: args.repositoryId, name: args.name },
      emittedBy: { userId: args.userId },
    })
    return true
  })
}

/** #EXP-2180, #EXP-2861: does a run of this repository get its secrets?
 *  - a push run of a hosted repository's default branch while it is
 *    protected (`protectedDefaultBranch`: only the merge queue and the
 *    server's own merge move it); a re-run only while its commit is still
 *    the branch's head;
 *  - a pull request run, and a merge-train run whose ref names one of the
 *    repository's trains (`mergeTrainId`, set by `linkedTrainId`; a pushed
 *    `exp-train/<anything>` branch is a plain branch), re-runs included:
 *    only when an owner switched `pullRequestSecrets` on, because both run
 *    code that has not landed.
 *  Nothing else: no manual run, no other branch, no tag run. Fork pull
 *  requests never run at all (the planner's `fork` skip). */
export function secretsReachRun(
  run: {
    trigger: string
    ref: string | null
    sha?: string | null
    rerunOf?: string | null
    mergeTrainId?: string | null
    /** The commit the run's ref names now. */
    refHead?: string | null
  },
  repo: { provider: string; defaultBranch: string; defaultBranchOverride?: string | null; ciConfig: RepositoryCiConfig | null }
): boolean {
  const allowed = repo.ciConfig?.pullRequestSecrets === true
  if (run.trigger === `pull_request`) return allowed
  if (run.trigger === `merge_train`) return allowed && repo.provider === `ecode` && !!run.mergeTrainId
  if (run.trigger !== `push` || repo.provider !== `ecode` || !defaultBranchProtected(repo)) return false
  return run.ref === (repo.defaultBranchOverride ?? repo.defaultBranch) && (!run.rerunOf || (!!run.sha && run.sha === run.refHead))
}

/** A push of the default branch gets the secrets its merge-train run did
 *  not: a job that names some is not tested by the train's run. */
export async function secretsOnlyOnPush(repositoryId: string, ref: string | null): Promise<boolean> {
  const [repo] = await db
    .select({
      provider: repositories.provider,
      defaultBranch: repositories.defaultBranch,
      defaultBranchOverride: repositories.defaultBranchOverride,
      ciConfig: repositories.ciConfig,
    })
    .from(repositories)
    .where(eq(repositories.id, repositoryId))
    .limit(1)
  return !!repo && secretsReachRun({ trigger: `push`, ref }, repo) && !secretsReachRun({ trigger: `merge_train`, ref, mergeTrainId: repositoryId }, repo)
}

/** What `secretsReachRun` reads of a run and its repository. */
const REACH = {
  trigger: ciRuns.trigger,
  ref: ciRuns.ref,
  sha: ciRuns.sha,
  rerunOf: ciRuns.rerunOf,
  mergeTrainId: ciRuns.mergeTrainId,
  refHead: repoRefs.sha,
  provider: repositories.provider,
  defaultBranch: repositories.defaultBranch,
  defaultBranchOverride: repositories.defaultBranchOverride,
  ciConfig: repositories.ciConfig,
}
const refOfRun = and(eq(repoRefs.repositoryId, ciRuns.repositoryId), eq(repoRefs.ref, sql`'refs/heads/' || ${ciRuns.ref}`))

/** #EXP-2866: the runs whose jobs with secrets get them now: those jobs go
 *  to an owner's device only. */
export async function runsGivenSecrets(runIds: readonly string[], from: Pick<typeof db, `select` | `selectDistinct`> = db): Promise<Set<string>> {
  if (runIds.length === 0) return new Set()
  const rows = await from
    .select({ id: ciRuns.id, repositoryId: ciRuns.repositoryId, ...REACH })
    .from(ciRuns)
    .innerJoin(repositories, eq(repositories.id, ciRuns.repositoryId))
    .leftJoin(repoRefs, refOfRun)
    .where(inArray(ciRuns.id, [...runIds]))
  const keep = await reposWithSecrets([...new Set(rows.map((row) => row.repositoryId))], from)
  return new Set(rows.filter((row) => keep.has(row.repositoryId) && secretsReachRun(row, row)).map((row) => row.id))
}

/** The log line of a job that was not on an owner's device, or whose
 *  pipeline file was read before the repository had secrets. */
export function ownerDeviceNotice(names: readonly string[]): string {
  return `Secrets withheld from this run: ${names.join(`, `)}. Only a job on a team owner's own CI runner gets them. Run it again.`
}

/** The one log line a runner writes when a job's secrets were withheld. */
export function withheldNotice(names: readonly string[], trigger: string): string {
  const what = trigger === `pull_request` ? `this pull request run` : trigger === `merge_train` ? `this merge-train run` : `this run`
  return `Secrets withheld from ${what}: ${names.join(`, `)}. Only push runs of the protected default branch get them, and pull request and merge-train runs when an owner allows it.`
}

export interface JobSecrets {
  values: Record<string, string>
  /** Names the job asked for that this run may not have (#EXP-2180). */
  withheld: string[]
  /** One log line for the runner to write (null = nothing withheld). */
  notice: string | null
}

/** #EXP-2861: every fetch is an event in the team's stream (names and ids,
 *  never a value): taken, or withheld with the run's trigger. */
export const CI_SECRETS_TAKEN_EVENT = `ci.secrets_taken`
export const CI_SECRETS_WITHHELD_EVENT = `ci.secrets_withheld`

/** The running job's secrets, ONCE: the first call with the job's token
 *  marks them fetched; any later call (a replay, a leaked token) gets
 *  nothing. Only the names the job's plan lists, only this repo's. */
export async function takeJobSecrets(args: { jobId: string; token: string; repositoryId: string }): Promise<JobSecrets | null> {
  const taken = await db.transaction(async (tx) => {
    const [job] = await tx
      .update(ciJobs)
      .set({ secretsFetchedAt: new Date() })
      .where(
        and(
          eq(ciJobs.id, args.jobId),
          eq(ciJobs.jobTokenHash, hashJobToken(args.token)),
          eq(ciJobs.status, `in_progress`),
          isNull(ciJobs.secretsFetchedAt)
        )
      )
      .returning({ spec: ciJobs.spec, runId: ciJobs.runId, teamId: ciJobs.teamId, deviceId: ciJobs.runnerDeviceId })
    if (!job) return null
    const names = job.spec.secrets
    if (names.length === 0) return { names, reach: true }
    const [scope] = await tx
      .select(REACH)
      .from(ciRuns)
      .innerJoin(repositories, eq(repositories.id, ciRuns.repositoryId))
      .leftJoin(repoRefs, refOfRun)
      .where(and(eq(ciRuns.id, job.runId), eq(ciRuns.repositoryId, args.repositoryId)))
      .limit(1)
    const allowed = !!scope && secretsReachRun(scope, scope)
    // #EXP-2866: asked again here, whatever was true at the claim.
    const owners =
      !allowed ||
      !(await reposWithSecrets([args.repositoryId], tx)).has(args.repositoryId) ||
      (job.spec.ownerRead === true && (await isOwnersDevice(job.teamId, job.deviceId, tx)))
    const reach = allowed && owners
    await emitEventInTx(tx, {
      teamId: job.teamId,
      name: reach ? CI_SECRETS_TAKEN_EVENT : CI_SECRETS_WITHHELD_EVENT,
      payload: {
        repositoryId: args.repositoryId,
        runId: job.runId,
        jobId: args.jobId,
        deviceId: job.deviceId,
        trigger: scope?.trigger ?? null,
        names: [...names],
      },
      emittedBy: { server: true },
    })
    return { names, reach, notice: owners ? withheldNotice(names, scope?.trigger ?? ``) : ownerDeviceNotice(names) }
  })
  if (!taken) return null
  const names = taken.names
  if (names.length === 0) return { values: {}, withheld: [], notice: null }
  if (!taken.reach) return { values: {}, withheld: [...names], notice: taken.notice ?? null }
  const rows = await db
    .select({ id: ciSecrets.id, name: ciSecrets.name, value: ciSecrets.valueCiphertext })
    .from(ciSecrets)
    .where(and(eq(ciSecrets.repositoryId, args.repositoryId), inArray(ciSecrets.name, names)))
  const values: Record<string, string> = {}
  for (const row of rows) {
    const plain = openSecret(row.value, ciSecretSlot(row.id))
    if (plain !== null) values[row.name] = plain
  }
  return { values, withheld: [], notice: null }
}
