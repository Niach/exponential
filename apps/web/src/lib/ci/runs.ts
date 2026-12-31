// #EXP-1617 eCode's own CI on the server: runs, dispatch, claims, results.
//
// - A run is planned from `.exponential/ci.json` at its commit (@exp/ecode
//   `validatePipeline` + `planPipeline`, fixtures/pipeline.json) into
//   `ci_jobs` rows. Fork PRs plan to the spec's `fork` skip: they never run.
// - Every state change of a run's jobs goes through @exp/ecode `schedule`
//   (fixtures/runner.json) under the run's advisory lock: enqueue (planned
//   skips), finish (the skip chain), cancel, tick (timeouts, lost runners,
//   the queued flag). `lib/ci/state.ts` converts rows ↔ the spec's state.
// - Dispatch = a `ci_job` device command (payload `{jobId, memoryMaxMb,
//   pauseWhenBusy}`: the job and the runner's limits, never a secret) plus the relay nudge to an enabled runner whose labels cover
//   the job; the runner CLAIMS the job by compare-and-swap and gets a
//   one-time job token (its sha256 is stored) for beats, logs, its secrets
//   (ONCE) and the finish.
// - Results write `commit_checks` + `pull_request_checks` (details_url = our
//   run page), so the Merge pill, the session wake-ups and the merge train
//   read them like any provider's; optionally GitHub commit statuses too.

import { linkedTrainId } from "@/lib/merge-train/commit-checks"
import { createHash, randomBytes } from "node:crypto"
import { TRPCError } from "@trpc/server"
import { and, asc, desc, eq, gt, inArray, isNotNull, isNull, lt, ne, notInArray, or, sql, type SQL } from "drizzle-orm"
import { ciEnabled } from "@/lib/ci/enabled"
import { LIVE_PR_STATES } from "@/lib/pr-merge-guard"
import { WAITING_JOB_KEY } from "@/lib/ci/waiting-job"
import { isOwnersDevice, keepsSecrets, ownersDevice, secretsOf } from "@/lib/ci/owner-devices"
import { servesTeam } from "@/lib/ci/serves-team"
import { CI_RUNNER_CAP, OFFLINE, OWNER, repositoryStanding, runnerStanding } from "@/lib/ci/standing"
import {
  PIPELINE_FILE,
  RUNNER_LOST_MS,
  claimOrder,
  planPipeline,
  schedule,
  validatePipeline,
  type Job as SpecJob,
  type PlannedJob,
  type RunnerState,
  type Trigger,
} from "@exp/ecode"
import { readWorkflowText } from "@exp/ecode/workflow-text"
import { RUNNER_DEFAULTS as RUNNER_SETTINGS_DEFAULTS, runnerUnsupported } from "@exp/domain-contract/ci-run"
import { ciHeldReason } from "@exp/domain-contract/pr-checks"
import { db } from "@/db/connection"
import {
  ciJobs,
  ciRuns,
  commitChecks,
  devices,
  mergeTrains,
  pullRequestChecks,
  pullRequests,
  repositories,
  teams,
  type CiJob,
  type CiJobSpec,
  type CiRun,
  type CiStepState,
  type DeviceRunnerSettings,
  type RepositoryCiConfig,
} from "@/db/schema"
import { ForgeError, forgeFor, type ForgeFile, type ForgeRepo } from "@/lib/ecode/forge"
import { repoGithubId, repoInstallationId } from "@/lib/ecode/provider-config"
import { writePullRequestChecks, type CheckInput } from "@/lib/integrations/pr-checks"
import { writeCommitCheck } from "@/lib/merge-train/commit-checks"
import { appBaseUrl } from "@/lib/notification-email-policy"
import { conclusionOf, jobDiff, rollupOf, runState, runnerLabels } from "@/lib/ci/state"
import { withRepoRequired } from "@/lib/ci/required"
import { hasPlace, isLightJob, LIGHT_JOB_MEMORY_MB } from "@/lib/ci/light"
import { mirrorChecksAt } from "@/lib/ci/mirror-checks"
import { prefixWorkflowChecks } from "@/lib/ci/check-names"
import { capStoredSteps } from "@/lib/ci/sync-cap"
import { changedFilesEnv, changedPaths, readWithin } from "@/lib/ci/changed-files"

export { CI_RUNNER_CAP, ciEnabled }
/** The device command kind that hands a runner one job. */
export const CI_JOB_COMMAND = `ci_job`
/** A dispatched job its runner has not claimed by then goes to another. */
export const CI_DISPATCH_STALE_MS = 90_000
/** #EXP-2172: `ci_runs.provider` / `ci_jobs.provider` of OUR runs; a
 *  `github` row (lib/ci/github-runs.ts) is never planned, numbered,
 *  dispatched, ticked or reported here. */
export const OWN_CI = `exponential`

type Tx = Parameters<Parameters<typeof db.transaction>[0]>[0]

export function hashJobToken(token: string): string {
  return createHash(`sha256`).update(token).digest(`hex`)
}

/** The run page (`ci-run`), the `details_url` of every check we write. */
export function ciRunUrl(teamSlug: string, runId: string, jobId?: string | null): string {
  return `${appBaseUrl()}/t/${teamSlug}/ci/${runId}${jobId ? `?job=${jobId}` : ``}`
}

type RepoRow = {
  id: string
  teamId: string
  fullName: string
  provider: `github` | `ecode`
  installationId: number | null
  githubId: number | null
  ciConfig: RepositoryCiConfig
}

async function loadRepo(repositoryId: string): Promise<RepoRow | null> {
  const [repo] = await db
    .select({
      id: repositories.id,
      teamId: repositories.teamId,
      fullName: repositories.fullName,
      provider: repositories.provider,
      installationId: repoInstallationId(),
      githubId: repoGithubId(),
      ciConfig: repositories.ciConfig,
    })
    .from(repositories)
    .where(eq(repositories.id, repositoryId))
    .limit(1)
  return (repo as RepoRow | undefined) ?? null
}

function forgeRepo(repo: RepoRow): ForgeRepo {
  return { id: repo.id, fullName: repo.fullName, provider: repo.provider, installationId: repo.installationId, githubId: repo.githubId }
}

// ── planning ────────────────────────────────────────────────────────────

export interface StartRunInput {
  repositoryId: string
  sha: string
  trigger: Trigger
  /** push: the branch; tag: the tag; pull_request: the head branch. */
  ref?: string | null
  /** pull_request: the base branch. */
  base?: string | null
  pullRequestId?: string | null
  /** A pull request from outside the team: planned, never run. */
  fork?: boolean
  changedFiles?: string[] | null
  createdByUserId?: string | null
  rerunOf?: string | null
  /** The pull request was closed and opened again: closing it stopped its
   *  runs, so a cancelled one never stands for this commit's. */
  reopened?: boolean
  /** A file already read (tests, a re-run): skips the forge read. */
  file?: unknown
  /** #EXP-2866: only the commit's pipeline of this name. */
  only?: string
  /** #EXP-2172: the head commit's message (its first line is kept); a pull
   *  request run takes its PR's title. */
  title?: string | null
}

/** A commit message's first line, as a run's title (null when empty). */
export function runTitle(text: string | null | undefined): string | null {
  const line = (text ?? ``).split(`\n`)[0]?.trim() ?? ``
  return line ? line.slice(0, 255) : null
}

export type StartRunResult =
  | { started: true; runId: string }
  | { started: false; reason: `no_pipeline` | `not_triggered` | `exists` | `disabled` | `no_runner` }


/** The planned job's spec as a runner gets it; `extraEnv` = the run's own
 *  (the changed paths), under the job's: a pipeline's env wins. */
function specOf(job: PlannedJob, extraEnv: Record<string, string> = {}): CiJobSpec {
  return {
    env: { ...extraEnv, ...job.env },
    secrets: job.secrets,
    steps: job.steps.map((step) => ({
      name: step.name,
      run: step.run,
      env: step.env,
      timeoutMin: step.timeoutMin,
      continueOnError: step.continueOnError,
      workingDirectory: step.workingDirectory,
    })),
  }
}

async function nextRunNumber(tx: Tx, repositoryId: string): Promise<number> {
  await tx.execute(sql`SELECT pg_advisory_xact_lock(hashtext(${`ci_runs:` + repositoryId}))`)
  const [row] = await tx
    .select({ max: sql<number | null>`max(${ciRuns.number})` })
    .from(ciRuns)
    .where(and(eq(ciRuns.repositoryId, repositoryId), eq(ciRuns.provider, OWN_CI)))
  return (row?.max ?? 0) + 1
}

/** Plan and queue a run. Reads the pipeline file at `sha` through the forge;
 *  a file that does not validate is a FAILED run naming its errors (a
 *  `pipeline` check), never a silent no-op. */
/** One pipeline to plan: a parsed file, or why there is none to plan. */
interface PipelineSource {
  /** The run's name when the file has none (a workflow's file name). */
  fallbackName: string
  file?: unknown
  /** Reading or converting failed: the run fails with these lines. */
  failure?: string[]
  /** The read itself failed, for every pipeline of the commit. */
  unread?: boolean
  /** #EXP-2866: `CiJobSpec.ownerRead` of its jobs. */
  ownerRead?: boolean
}

const WORKFLOW_DIR = `.github/workflows`

function parseJson(text: string): unknown {
  try {
    return JSON.parse(text)
  } catch (err) {
    return { __unparsable: err instanceof Error ? err.message : String(err) }
  }
}

/** What to plan at a commit: `.exponential/ci.json`, else every GitHub
 *  workflow in `.github/workflows` through the workflow reader
 *  (packages/ecode fixtures/workflow.json). On a GitHub repo (#EXP-2078:
 *  Actions runs the same workflows there) their checks are named
 *  `ecode <job>`, so a GitHub check of the same job never hides ours. A read that
 *  fails (the forge, no device for the job) is a source that FAILS (#EXP-1807):
 *  a push never plans silently. [] = no pipeline at all. null (#EXP-2942) = a
 *  runner has to read it and none answers now: the run waits. */
async function pipelineSources(repo: RepoRow, sha: string): Promise<PipelineSource[] | null> {
  // #EXP-2866: a secret that is there before and after the read was there all
  // along, so every file came from an owner's device.
  const before = repo.provider === `ecode` ? await secretsOf(repo.id) : []
  const sources = await readSources(repo, sha)
  const after = before.length > 0 ? new Set((await secretsOf(repo.id)).map((secret) => secret.id)) : null
  const ownerRead = repo.provider !== `ecode` || before.some((secret) => after!.has(secret.id))
  return sources?.map((source) => ({ ...source, ownerRead })) ?? null
}

async function readSources(repo: RepoRow, sha: string): Promise<PipelineSource[] | null> {
  try {
    const forge = await forgeFor(forgeRepo(repo))
    const text = await forge.readFile(forgeRepo(repo), PIPELINE_FILE, sha)
    if (text !== null) return [{ fallbackName: `ci`, file: parseJson(text) }]
    const ours = repo.provider === `ecode`
    const names = ((await forge.listFiles(forgeRepo(repo), WORKFLOW_DIR, sha)) ?? [])
      .filter((name) => /\.ya?ml$/.test(name))
      .sort()
    const sources: PipelineSource[] = []
    for (const name of names) {
      const fallbackName = name.replace(/\.ya?ml$/, ``).slice(0, 64)
      const workflowText = await forge.readFile(forgeRepo(repo), `${WORKFLOW_DIR}/${name}`, sha)
      if (workflowText === null) continue
      const read = readWorkflowText(workflowText)
      sources.push(
        read.file
          ? { fallbackName, file: ours ? read.file : prefixWorkflowChecks(read.file) }
          : { fallbackName, failure: read.errors.map((e) => `${WORKFLOW_DIR}/${name}${e.path || ``}: ${e.code}`) }
      )
    }
    return sources
  } catch (err) {
    if (err instanceof ForgeError && err.reason === `runner`) return null
    return [{ fallbackName: `ci`, unread: true, failure: [`Could not read the pipeline: ${err instanceof Error ? err.message : String(err)}`] }]
  }
}

/** Plan and queue a run per pipeline at the commit. A file that does not
 *  validate, a workflow the reader refuses or a read that fails is a FAILED
 *  run naming the cause (a `pipeline` check), never a silent no-op. */
export async function startRun(input: StartRunInput): Promise<StartRunResult> {
  const repo = await loadRepo(input.repositoryId)
  if (!repo) return { started: false, reason: `no_pipeline` }
  if (!ciEnabled(repo)) return { started: false, reason: `disabled` }
  // No runner set up = no run is planned: queued rows nobody can take only
  // hold pending checks. One that is away or switched off is waited for.
  if ((await runnerStanding(repo.teamId)).state === `none`) return { started: false, reason: `no_runner` }
  if (runsOnce(input) && ((await waitingRunAt(db, repo.id, input)) || (await gaveWay(repo, input)))) return { started: false, reason: `exists` }
  const sources = input.file !== undefined ? [{ fallbackName: `ci`, file: input.file, ownerRead: true }] : await pipelineSources(repo, input.sha)
  // The read may take a minute: a commit pushed meanwhile waits instead.
  if (sources === null) return runsOnce(input) && (await movedOn(repo, input)) ? { started: false, reason: `exists` } : startWaitingRun(repo, input)
  if (sources.length === 0) return { started: false, reason: `no_pipeline` }
  const results: StartRunResult[] = []
  for (const source of sources) results.push(await startOneRun(repo, input, source))
  return results.find((r) => r.started) ?? results.find((r) => !r.started && r.reason === `exists`) ?? results[0]!
}

/** One run per (commit, trigger, PR, pipeline) unless a re-run or a manual one. */
const runsOnce = (input: StartRunInput) => !input.rerunOf && input.trigger !== `manual`

/** A run that never ran anything: it waits or waited unplanned, or was
 *  cancelled before a job started. It never stands for its commit's run. */
const neverRan = sql`(EXISTS (SELECT 1 FROM ${ciJobs} WHERE ${ciJobs.runId} = ${ciRuns.id} AND ${ciJobs.key} = ${WAITING_JOB_KEY})
  OR (${ciRuns.conclusion} IS NOT DISTINCT FROM 'cancelled' AND NOT EXISTS (SELECT 1 FROM ${ciJobs} WHERE ${ciJobs.runId} = ${ciRuns.id} AND ${ciJobs.startedAt} IS NOT NULL)))`

const isWaitingRun = sql`EXISTS (SELECT 1 FROM ${ciJobs} WHERE ${ciJobs.runId} = ${ciRuns.id} AND ${ciJobs.key} = ${WAITING_JOB_KEY} AND ${ciJobs.status} = 'queued')`

/** The run that already waits to be planned for this commit and trigger. */
async function waitingRunAt(tx: Tx | typeof db, repositoryId: string, input: StartRunInput): Promise<boolean> {
  const [row] = await tx
    .select({ id: ciRuns.id })
    .from(ciRuns)
    .where(
      and(
        eq(ciRuns.repositoryId, repositoryId),
        eq(ciRuns.sha, input.sha),
        eq(ciRuns.trigger, input.trigger),
        input.pullRequestId ? eq(ciRuns.pullRequestId, input.pullRequestId) : isNull(ciRuns.pullRequestId),
        input.ref ? eq(ciRuns.ref, input.ref) : undefined,
        isWaitingRun
      )
    )
    .limit(1)
  return row !== undefined
}

/** Whether this commit's run gave way to a newer commit's that is still the
 *  head: a delivery that comes late starts nothing. A branch set back to the
 *  commit runs it again. */
async function gaveWay(repo: RepoRow, input: StartRunInput): Promise<boolean> {
  if (input.trigger !== `push` && input.trigger !== `pull_request`) return false
  const [cancelled] = await db
    .select({ id: ciRuns.id })
    .from(ciRuns)
    .where(
      and(
        eq(ciRuns.repositoryId, repo.id),
        eq(ciRuns.sha, input.sha),
        eq(ciRuns.trigger, input.trigger),
        eq(ciRuns.conclusion, `cancelled`),
        input.pullRequestId ? eq(ciRuns.pullRequestId, input.pullRequestId) : and(isNull(ciRuns.pullRequestId), input.ref ? eq(ciRuns.ref, input.ref) : undefined),
        neverRan
      )
    )
    .limit(1)
  return cancelled !== undefined && (await movedOn(repo, input))
}

/** Whether the pull request or branch points at another commit by now;
 *  unknown = no. */
async function movedOn(repo: RepoRow, input: StartRunInput): Promise<boolean> {
  if (input.trigger !== `push` && input.trigger !== `pull_request`) return false
  const forge = await forgeFor(forgeRepo(repo)).catch(() => null)
  const [pr] = input.pullRequestId ? await db.select({ number: pullRequests.number }).from(pullRequests).where(eq(pullRequests.id, input.pullRequestId)).limit(1) : []
  const head = pr
    ? (await forge?.readPullRequest(forgeRepo(repo), pr.number).catch(() => null))?.headSha
    : input.ref
      ? await forge?.readBranch(forgeRepo(repo), input.ref).catch(() => null)
      : null
  return !!head && head !== input.sha
}

/** #EXP-2942: the run of a commit whose pipeline file no runner can read now:
 *  pending on its one `pipeline` job, so its commit and PR are never green. */
async function startWaitingRun(repo: RepoRow, input: StartRunInput): Promise<StartRunResult> {
  const title = await titleOf(input)
  const mergeTrainId = await linkedTrainId(repo.id, input.ref)
  const standing = await repositoryStanding(repo)
  const heldReason = standing.state === `away` && standing.owner ? OWNER : OFFLINE
  const runId = await db.transaction(async (tx) => {
    const number = await nextRunNumber(tx, repo.id)
    if (runsOnce(input) && (await waitingRunAt(tx, repo.id, input))) return null
    const [run] = await tx
      .insert(ciRuns)
      .values({
        teamId: repo.teamId,
        repositoryId: repo.id,
        number,
        name: `ci`,
        sha: input.sha,
        ref: input.ref ?? null,
        trigger: input.trigger,
        pullRequestId: input.pullRequestId ?? null,
        mergeTrainId,
        rerunOf: input.rerunOf ?? null,
        createdByUserId: input.createdByUserId ?? null,
        title,
      })
      .returning({ id: ciRuns.id })
    await tx.insert(ciJobs).values({
      teamId: repo.teamId,
      runId: run!.id,
      key: WAITING_JOB_KEY,
      check: PIPELINE_CHECK,
      position: 0,
      heldReason,
      spec: { env: {}, secrets: [], steps: [], plan: { base: input.base ?? null, fork: input.fork === true, ...(input.only !== undefined ? { only: input.only } : {}) } },
    })
    return run!.id
  })
  if (runId === null) return { started: false, reason: `exists` }
  await supersedeWaitingRuns(runId)
  await reportRun(runId, { all: true })
  return { started: true, runId }
}

/** A pull request run takes its PR's title, else the commit's first line. */
async function titleOf(input: StartRunInput): Promise<string | null> {
  const prTitle = input.pullRequestId
    ? ((await db.select({ title: pullRequests.title }).from(pullRequests).where(eq(pullRequests.id, input.pullRequestId)).limit(1))[0]?.title ?? null)
    : null
  return runTitle(prTitle) ?? runTitle(input.title)
}

/** `waited` (#EXP-2942) = a commit whose run waited is planned: `into` = that
 *  run, filled instead of a new one; its `pipeline` row stays pending until
 *  every pipeline of the commit is written (`planWaitingRun` drops it). */
async function startOneRun(repo: RepoRow, input: StartRunInput, source: PipelineSource, waited?: { into?: string }): Promise<StartRunResult> {
  const into = waited?.into
  const file = source.file
  const named = file && typeof file === `object` && typeof (file as { name?: unknown }).name === `string` ? (file as { name: string }).name : null
  // Nothing of the commit could be read: that is the asked pipeline's failure.
  const runName = (source.unread && input.only !== undefined ? input.only : (named ?? source.fallbackName)).slice(0, 64)
  if (input.only !== undefined && runName !== input.only) return { started: false, reason: `not_triggered` }
  // One run per (commit, trigger, PR, pipeline) unless a re-run or a manual
  // one. Asked again under the number lock below: opening a PR and the push
  // before it start the same run seconds apart, and the changed paths are
  // read in between (#EXP-2377: both were queued, so every job ran twice).
  const once = runsOnce(input)
  const existingRun = async (tx: Tx | typeof db) => {
    const [row] = await tx
      .select({ id: ciRuns.id })
      .from(ciRuns)
      .where(
        and(
          eq(ciRuns.repositoryId, repo.id),
          eq(ciRuns.sha, input.sha),
          eq(ciRuns.trigger, input.trigger),
          eq(ciRuns.name, runName),
          into ? ne(ciRuns.id, into) : undefined,
          // A train's commit runs once, whatever became of it.
          input.trigger === `merge_train` ? undefined : sql`NOT ${neverRan}`,
          input.reopened ? sql`${ciRuns.conclusion} IS DISTINCT FROM 'cancelled'` : undefined,
          input.pullRequestId ? eq(ciRuns.pullRequestId, input.pullRequestId) : isNull(ciRuns.pullRequestId)
        )
      )
      .limit(1)
    return row !== undefined
  }
  if (once && (await existingRun(db))) return { started: false, reason: `exists` }

  const errorLines: string[] | null = source.failure
    ? source.failure
    : file && typeof file === `object` && `__unparsable` in (file as object)
      ? [`/: invalid_json`]
      : validatePipeline(file as never).map((e) => `${e.path || `/`}: ${e.code}`)
  const errors = errorLines ?? []
  // #EXP-2826: the paths the run changes, read BEFORE planning, so a job's
  // `paths` skips it (null = unknown: every job runs). #EXP-2787: its steps
  // see the same list.
  const changed = errors.length === 0 ? await runChangedPaths(repo, input) : null
  const plan = errors.length === 0 ? planPipeline(file as never, {
    kind: input.trigger,
    branch: input.trigger === `push` ? input.ref ?? null : null,
    base: input.base ?? null,
    tag: input.trigger === `tag` ? input.ref ?? null : null,
    changedFiles: changed,
    fork: input.fork === true,
  }) : null
  if (errors.length === 0 && !plan) return { started: false, reason: `not_triggered` }
  // #EXP-2192: a landed train's push to its base is the commit the train's
  // `merge_train` run tested (green or still running): no second run.
  // Not so a job that reads secrets only the push gets (#EXP-2861).
  const secretsNow = async () => {
    if (!plan?.jobs.some((job) => !job.skip && job.secrets.length > 0)) return false
    const { secretsOnlyOnPush } = await import(`@/lib/ci/secrets`)
    return secretsOnlyOnPush(repo.id, input.ref ?? null)
  }
  if (plan && input.trigger === `push` && !input.rerunOf && !(await secretsNow()) && (await trainTested(repo.id, input.sha, (plan.name ?? runName).slice(0, 64), plan.jobs))) {
    return { started: false, reason: `exists` }
  }

  // #EXP-2787: the paths this run changes, for its steps (changed-files.ts).
  const runEnv = plan && plan.jobs.some((job) => !job.skip) ? changedFilesEnv(changed) : {}

  const now = new Date()
  const title = await titleOf(input)
  // #EXP-2214: a merge queue run names the train it tests.
  const mergeTrainId = await linkedTrainId(repo.id, input.ref)
  const runId = await db.transaction(async (tx) => {
    const number = await nextRunNumber(tx, repo.id)
    if (once && (await existingRun(tx))) return null
    const planned = {
      name: (plan?.name ?? runName).slice(0, 64),
      state: errors.length > 0 ? `failure` : `pending`,
      conclusion: errors.length > 0 ? `failure` : null,
      error: errors.length > 0 ? errors.join(`\n`).slice(0, 4000) : null,
      completedAt: errors.length > 0 ? now : null,
      title,
    }
    if (into && !(await takeWaitingJob(tx, into))) return null
    const [run] = into ? await tx.update(ciRuns).set(planned).where(eq(ciRuns.id, into)).returning({ id: ciRuns.id }) : await tx
      .insert(ciRuns)
      .values({
        ...planned,
        teamId: repo.teamId,
        repositoryId: repo.id,
        number,
        sha: input.sha,
        ref: input.ref ?? null,
        trigger: input.trigger,
        pullRequestId: input.pullRequestId ?? null,
        mergeTrainId,
        rerunOf: input.rerunOf ?? null,
        createdByUserId: input.createdByUserId ?? null,
      })
      .returning({ id: ciRuns.id })
    if (!plan) return run.id

    // The planner's `needs` are check names; the scheduler's are job ids.
    const ids = plan.jobs.map(() => crypto.randomUUID())
    const idOfCheck = new Map(plan.jobs.map((job, i) => [job.check, ids[i]]))
    const rows = plan.jobs.map((job, i) => ({
      id: ids[i],
      teamId: repo.teamId,
      runId: run.id,
      key: job.job.slice(0, 64),
      check: job.check.slice(0, 255),
      position: i,
      runsOn: job.runsOn,
      needs: job.needs.flatMap((check) => (idOfCheck.has(check) ? [idOfCheck.get(check)!] : [])),
      matrix: job.matrix,
      timeoutMin: job.timeoutMin,
      // #ERR-52: the runner's and GitHub's caps hold for the planner too.
      steps: capStoredSteps(job.steps.map((step): CiStepState => ({ name: step.name, status: `queued`, conclusion: null, startedAt: null, completedAt: null }))),
      queuedAt: now,
      spec: { ...specOf(job, runEnv), ...(source.ownerRead ? { ownerRead: true } : {}) },
    }))
    if (rows.length > 0) await tx.insert(ciJobs).values(rows)
    // Planned skips (fork, paths) complete at once, by the spec's enqueue.
    const outcome = schedule({ jobs: [], runners: [] }, `enqueue`, {
      jobs: plan.jobs.map((job, i) => ({
        id: ids[i],
        check: job.check,
        runsOn: job.runsOn,
        needs: rows[i].needs,
        timeoutMin: job.timeoutMin,
        ...(job.skip ? { skip: job.skip } : {}),
      })),
    }, now.getTime())
    for (const job of outcome.state.jobs) {
      if (job.status !== `completed`) continue
      await tx
        .update(ciJobs)
        .set({
          status: `completed`,
          conclusion: job.conclusion,
          reason: job.reason,
          completedAt: now,
          steps: rows.find((r) => r.id === job.id)!.steps.map((step) => ({ ...step, status: `completed`, conclusion: `skipped` })),
        })
        .where(eq(ciJobs.id, job.id))
    }
    const rollup = plan.jobs.length === 0 ? `success` : rollupOf(outcome.state.jobs)
    if (rollup !== `pending`) {
      await tx
        .update(ciRuns)
        .set({ state: rollup, conclusion: conclusionOf(rollup, outcome.state.jobs), completedAt: now })
        .where(eq(ciRuns.id, run.id))
    }
    return run.id
  })
  if (runId === null) return { started: false, reason: `exists` }

  if (input.trigger === `pull_request` && input.pullRequestId && !input.rerunOf) {
    await supersedeOlderRuns({ repositoryId: repo.id, pullRequestId: input.pullRequestId, name: runName, sha: input.sha, keep: runId })
  }
  await markWaiting(repo.teamId)
  await supersedeWaitingRuns(runId)
  await reportRun(runId, { all: true, keepPipeline: waited !== undefined })
  await dispatchQueued({ teamId: repo.teamId })
  return { started: true, runId }
}

/** The run, under its lock, with its team and repository kept from being
 *  deleted until `tx` ends; null = gone. A delete takes their rows first and
 *  then cascades to the run's jobs in an order of its own (#EXP-2963): it
 *  waits here, before either side holds a job. */
async function lockRun(tx: Tx, runId: string): Promise<CiRun | null> {
  await tx.execute(sql`SELECT pg_advisory_xact_lock(hashtext(${`ci_run:` + runId}))`)
  const [run] = await tx.select().from(ciRuns).where(eq(ciRuns.id, runId)).limit(1)
  if (!run) return null
  // The team first: its delete cascades to the repository.
  const team = await tx.select({ id: teams.id }).from(teams).where(eq(teams.id, run.teamId)).for(`key share`)
  const repo = await tx.select({ id: repositories.id }).from(repositories).where(eq(repositories.id, run.repositoryId)).for(`key share`)
  return team.length > 0 && repo.length > 0 ? run : null
}

/** Takes the waiting job off run `runId`; false = it no longer waits
 *  (cancelled, ended, or another instance planned it). */
async function takeWaitingJob(tx: Tx, runId: string): Promise<boolean> {
  if (!(await lockRun(tx, runId))) return false
  const taken = await tx
    .delete(ciJobs)
    .where(and(eq(ciJobs.runId, runId), eq(ciJobs.key, WAITING_JOB_KEY), eq(ciJobs.status, `queued`)))
    .returning({ id: ciJobs.id })
  return taken.length > 0
}

/** #EXP-2942: only the newest commit of a branch or pull request waits for a
 *  runner: the older runs of `runId`'s that wait (nothing of them runs) are
 *  cancelled and their check rows go, so nothing floods it when it is back. */
async function supersedeWaitingRuns(runId: string): Promise<void> {
  const [run] = await db.select().from(ciRuns).where(eq(ciRuns.id, runId)).limit(1)
  if (!run || (!run.pullRequestId && !run.ref)) return
  const older = await db
    .select({ id: ciRuns.id, sha: ciRuns.sha })
    .from(ciRuns)
    .where(
      and(
        eq(ciRuns.repositoryId, run.repositoryId),
        eq(ciRuns.provider, OWN_CI),
        eq(ciRuns.trigger, run.trigger),
        run.pullRequestId ? eq(ciRuns.pullRequestId, run.pullRequestId) : and(isNull(ciRuns.pullRequestId), eq(ciRuns.ref, run.ref!)),
        lt(ciRuns.number, run.number),
        // The same commit's other pipelines stay; its waiting run does not.
        // A re-run may be of an older commit: it replaces only its own.
        run.rerunOf ? and(eq(ciRuns.sha, run.sha), isWaitingRun) : or(ne(ciRuns.sha, run.sha), isWaitingRun),
        sql`EXISTS (SELECT 1 FROM ${ciJobs} WHERE ${ciJobs.runId} = ${ciRuns.id} AND ${ciJobs.status} = 'queued' AND ${ciJobs.heldReason} IN (${OFFLINE}, ${OWNER}))`,
        sql`NOT EXISTS (SELECT 1 FROM ${ciJobs} WHERE ${ciJobs.runId} = ${ciRuns.id} AND ${ciJobs.status} = 'in_progress')`
      )
    )
  for (const old of older) {
    const { changed } = await applyToRun(old.id, `cancel`, {}, new Date())
    if (changed.length === 0) continue
    const checks = (await db.select({ check: ciJobs.check }).from(ciJobs).where(eq(ciJobs.runId, old.id))).map((job) => job.check)
    await dropCheckRows(run.repositoryId, run.pullRequestId, old.sha, checks)
  }
}

/** #EXP-2942 (pr-checks.json HELD `offline`): the team's queued jobs say
 *  whether they wait because none of its runners is online or switched on. */
async function markWaiting(teamId: string, now: Date = new Date()): Promise<void> {
  const queued = and(eq(ciJobs.teamId, teamId), eq(ciJobs.provider, OWN_CI), eq(ciJobs.status, `queued`))
  // #EXP-2963: a job that is being changed right now is passed over (the next
  // tick marks it): waiting for it while holding others could deadlock.
  const free = (where: SQL | undefined) => inArray(ciJobs.id, db.select({ id: ciJobs.id }).from(ciJobs).where(where).for(`update`, { skipLocked: true }))
  if ((await runnerStanding(teamId, now)).state === `away`) {
    await db
      .update(ciJobs)
      .set({ heldReason: OFFLINE, heldBy: null, heldDeviceId: null })
      .where(free(and(queued, sql`${ciJobs.heldReason} IS DISTINCT FROM ${OFFLINE}`)))
    return
  }
  // #EXP-2866: a job with secrets waits for an owner's device.
  const forOwners = (await runnerStanding(teamId, now, true)).state === `online` ? [] : await jobsWithSecrets(teamId)
  // A run still to be planned says why until it is; none = its turn comes.
  const unplanned = await db
    .select({ id: ciJobs.id, repositoryId: ciRuns.repositoryId })
    .from(ciJobs)
    .innerJoin(ciRuns, eq(ciRuns.id, ciJobs.runId))
    .where(and(queued, eq(ciJobs.key, WAITING_JOB_KEY)))
  for (const repositoryId of new Set(unplanned.map((job) => job.repositoryId))) {
    const standing = await repositoryStanding({ id: repositoryId, teamId }, now)
    if (standing.state === `away` && standing.owner) forOwners.push(...unplanned.flatMap((job) => (job.repositoryId === repositoryId ? [job.id] : [])))
  }
  if (forOwners.length > 0) {
    await db
      .update(ciJobs)
      .set({ heldReason: OWNER, heldBy: null, heldDeviceId: null })
      .where(free(and(queued, inArray(ciJobs.id, forOwners), sql`${ciJobs.heldReason} IS DISTINCT FROM ${OWNER}`)))
  }
  await db
    .update(ciJobs)
    .set({ heldReason: null })
    .where(free(and(queued, inArray(ciJobs.heldReason, [OFFLINE, OWNER]), ne(ciJobs.key, WAITING_JOB_KEY), forOwners.length > 0 ? notInArray(ciJobs.id, forOwners) : undefined)))
}

/** The team's queued jobs that get secrets now (#EXP-2866). */
export async function jobsWithSecrets(teamId: string): Promise<string[]> {
  const rows = await db
    .select({ id: ciJobs.id, runId: ciJobs.runId })
    .from(ciJobs)
    .where(and(eq(ciJobs.teamId, teamId), eq(ciJobs.provider, OWN_CI), eq(ciJobs.status, `queued`), namesSecrets))
  const { runsGivenSecrets } = await import(`@/lib/ci/secrets`)
  const given = await runsGivenSecrets([...new Set(rows.map((row) => row.runId))])
  return rows.filter((row) => given.has(row.runId)).map((row) => row.id)
}

const namesSecrets = sql`jsonb_array_length(coalesce(${ciJobs.spec}->'secrets', '[]'::jsonb)) > 0`

const TRIGGER_RANK: Record<string, number> = { merge_train: 0, pull_request: 1 }

/** #EXP-2942: plans the runs that wait for their pipeline file, in place, for
 *  every team with a runner online: a merge train's first, then pull
 *  requests', oldest first. A read that finds no runner ends the team's turn
 *  (the next tick asks again). → the runs planned. */
export async function planWaitingRuns(scope: { teamId?: string } = {}): Promise<number> {
  const { pickJobDevice } = await import(`@/lib/ecode/jobs`)
  const waits = and(eq(ciJobs.key, WAITING_JOB_KEY), eq(ciJobs.status, `queued`))
  const teamIds = scope.teamId ? [scope.teamId] : (await db.selectDistinct({ id: ciJobs.teamId }).from(ciJobs).where(waits)).map((team) => team.id)
  let planned = 0
  await Promise.all(
    teamIds.map(async (teamId) => {
      if (!(await pickJobDevice(teamId))) return
      const waiting = await db
        .select({ run: ciRuns, plan: ciJobs.spec })
        .from(ciJobs)
        .innerJoin(ciRuns, eq(ciRuns.id, ciJobs.runId))
        .where(and(waits, eq(ciJobs.teamId, teamId)))
        .orderBy(asc(ciRuns.createdAt))
        .limit(500)
      waiting.sort((a, b) => (TRIGGER_RANK[a.run.trigger] ?? 2) - (TRIGGER_RANK[b.run.trigger] ?? 2))
      const stuck = new Set<string>()
      for (const { run, plan } of waiting) {
        // #EXP-2866: one that waits for an owner's device holds up no other.
        if (stuck.has(run.repositoryId)) continue
        if (!(await pickJobDevice(teamId, new Date(), run.repositoryId))) {
          stuck.add(run.repositoryId)
          continue
        }
        const outcome = await planWaitingRun(run, plan).catch((err: unknown) => {
          console.error(`[ci] planning the waiting run ${run.id} failed`, err)
          return `failed` as const
        })
        // Its device did not answer: the team's other repositories go on.
        if (outcome === `away`) stuck.add(run.repositoryId)
        if (outcome === `planned`) planned++
      }
    })
  )
  return planned
}

async function planWaitingRun(run: CiRun, spec: CiJobSpec): Promise<`planned` | `dropped` | `away`> {
  const repo = await loadRepo(run.repositoryId)
  if (!repo) return `dropped`
  const sources = ciEnabled(repo) ? await pipelineSources(repo, run.sha) : []
  if (sources === null) return `away`
  const [pr] = run.pullRequestId
    ? await db.select({ base: pullRequests.base }).from(pullRequests).where(eq(pullRequests.id, run.pullRequestId)).limit(1)
    : []
  const input: StartRunInput = {
    repositoryId: run.repositoryId,
    sha: run.sha,
    trigger: run.trigger as Trigger,
    ref: run.ref,
    base: pr?.base ?? spec.plan?.base ?? null,
    pullRequestId: run.pullRequestId,
    fork: spec.plan?.fork === true,
    only: spec.plan?.only,
    createdByUserId: run.createdByUserId,
    rerunOf: run.rerunOf,
    title: run.title,
  }
  const started: string[] = []
  for (const source of sources) {
    const result = await startOneRun(repo, input, source, started.length === 0 ? { into: run.id } : {})
    if (result.started) started.push(result.runId)
  }
  if (started.length > 0) {
    await endWaitingRow(run, started)
    return `planned`
  }
  // Nothing of this commit runs on that trigger: no run, as if a runner had
  // been there at the push.
  const gone = await db.transaction(async (tx) => {
    if (!(await takeWaitingJob(tx, run.id))) return false
    await tx.delete(ciRuns).where(eq(ciRuns.id, run.id))
    return true
  })
  if (gone) await endWaitingRow(run, [])
  return `dropped`
}

/** The waiting run's `pipeline` row goes once the runs planned for its commit
 *  (`started`) have written theirs: never before, or a few finished rows
 *  would read as a green commit. One that is a planned run's own (a broken
 *  file, a job of that name) stays. */
async function endWaitingRow(run: Pick<CiRun, `repositoryId` | `sha` | `pullRequestId`>, started: string[]): Promise<void> {
  const planned = started.length > 0 ? await db.select({ name: ciRuns.name, error: ciRuns.error }).from(ciRuns).where(inArray(ciRuns.id, started)) : []
  const jobs = started.length > 0 ? await db.select({ check: ciJobs.check }).from(ciJobs).where(inArray(ciJobs.runId, started)) : []
  const own = planned.some((row) => row.error && pipelineCheckName(row.name) === PIPELINE_CHECK) || jobs.some((job) => job.check === PIPELINE_CHECK)
  if (own) return
  await dropCheckRows(run.repositoryId, run.pullRequestId, run.sha, [PIPELINE_CHECK])
  if (run.pullRequestId) {
    const repo = await loadRepo(run.repositoryId)
    const [pr] = await db.select({ base: pullRequests.base }).from(pullRequests).where(eq(pullRequests.id, run.pullRequestId)).limit(1)
    const required = repo && pr ? await requiredOn(repo, pr.base) : undefined
    await writePullRequestChecks({ pullRequestId: run.pullRequestId, headSha: run.sha, checks: [], ...(required ? { required } : {}) })
  }
  const { mergeTrainEdge } = await import(`@/lib/merge-train/worker`)
  mergeTrainEdge({ repositoryId: run.repositoryId })
}

/** Longer than planning a commit takes once its first pipeline is written. */
const PLANNING_MAX_MS = 5 * 60_000

/** #EXP-2964: `pipeline` rows whose waiting job is gone. Planning takes that
 *  job in its transaction and ends the row only once every run has reported
 *  (`endWaitingRow`). Stopped in between (a restart, a failed write), nothing
 *  else ended it: the commit and its PR stayed pending for good. So the runs
 *  there report again and the row goes. → the commits it was ended on. */
export async function endLostWaits(scope: { teamId?: string } = {}, now: Date = new Date()): Promise<number> {
  const lost = (table: typeof commitChecks | typeof pullRequestChecks) => {
    // The job our row links to (`ciRunUrl`); another provider's row has none.
    const jobId = sql`substring(${table.detailsUrl} from '/ci/[0-9a-f-]{36}[?]job=([0-9a-f-]{36})$')::uuid`
    return and(eq(table.name, PIPELINE_CHECK), ne(table.status, `completed`), sql`${jobId} IS NOT NULL`, sql`NOT EXISTS (SELECT 1 FROM ${ciJobs} WHERE ${ciJobs.id} = ${jobId})`)
  }
  const onCommits = await db
    .select({ repositoryId: commitChecks.repositoryId, sha: commitChecks.sha })
    .from(commitChecks)
    .innerJoin(repositories, eq(repositories.id, commitChecks.repositoryId))
    .where(and(lost(commitChecks), scope.teamId ? eq(repositories.teamId, scope.teamId) : undefined))
    .limit(100)
  const onPrs = await db
    .select({ repositoryId: pullRequests.repositoryId, sha: pullRequestChecks.headSha, pullRequestId: pullRequests.id })
    .from(pullRequestChecks)
    .innerJoin(pullRequests, eq(pullRequests.id, pullRequestChecks.pullRequestId))
    .where(and(lost(pullRequestChecks), inArray(pullRequests.state, [`open`, `draft`]), scope.teamId ? eq(pullRequests.teamId, scope.teamId) : undefined))
    .limit(100)
  const commits = new Map([...onCommits, ...onPrs].map((row) => [`${row.repositoryId} ${row.sha}`, row]))
  let ended = 0
  for (const { repositoryId, sha } of commits.values()) {
    try {
      const at = await db
        .select()
        .from(ciRuns)
        .where(and(eq(ciRuns.repositoryId, repositoryId), eq(ciRuns.sha, sha), eq(ciRuns.provider, OWN_CI)))
        .orderBy(desc(ciRuns.number))
      const ids = at.map((run) => run.id)
      // Maybe still being planned, by this instance or another.
      const [recent] = ids.length === 0 ? [] : await db
        .select({ id: ciJobs.id })
        .from(ciJobs)
        .where(and(inArray(ciJobs.runId, ids), gt(ciJobs.createdAt, new Date(now.getTime() - PLANNING_MAX_MS))))
        .limit(1)
      if (recent) continue
      // The newest run of each pipeline; a cancelled one's rows stay as they are.
      const newest = new Map<string, CiRun>()
      for (const run of at) {
        const key = `${run.trigger} ${run.pullRequestId} ${run.name}`
        if (!newest.has(key)) newest.set(key, run)
      }
      for (const run of newest.values()) if (run.conclusion !== `cancelled`) await reportRun(run.id, { all: true, keepPipeline: true })
      const prs = onPrs.filter((row) => row.repositoryId === repositoryId && row.sha === sha).map((row) => row.pullRequestId)
      for (const pullRequestId of prs.length > 0 ? prs : [null]) await endWaitingRow({ repositoryId, sha, pullRequestId }, ids)
      ended++
    } catch (err) {
      console.error(`[ci] ending the lost wait at ${sha} failed`, err)
    }
  }
  return ended
}

const planning = new Map<string | undefined, Promise<unknown>>()

/** Plans what waits (of one team, or of all), in the background, one pass of
 *  a kind at a time: a read asks a device and may take a minute, which the
 *  clock never waits for. */
function planWaiting(teamId?: string): void {
  if (planning.has(teamId)) return
  planning.set(
    teamId,
    planWaitingRuns({ teamId })
      .then(() => endLostWaits({ teamId }))
      .catch((err: unknown) => console.error(`[ci] planning waiting runs failed`, err))
      .finally(() => planning.delete(teamId))
  )
}

/** A runner was switched on for `teamIds`: their waiting work starts now. */
export async function runnerBack(teamIds: readonly string[]): Promise<void> {
  for (const teamId of teamIds) {
    try {
      await markWaiting(teamId)
      await dispatchQueued({ teamId })
    } catch (err) {
      console.error(`[ci] dispatch failed`, err)
    }
    planWaiting(teamId)
  }
}

async function teamsWithQueuedJobs(): Promise<string[]> {
  const rows = await db.selectDistinct({ id: ciJobs.teamId }).from(ciJobs).where(and(eq(ciJobs.status, `queued`), eq(ciJobs.provider, OWN_CI)))
  return rows.map((row) => row.id)
}

/** #EXP-2787: what a `pull_request` run (the PR against its base, at the
 *  head the forge has now) or a `merge_train` run (the train ref against the
 *  default branch: every PR of the train together) changes; null = unknown
 *  (a push or another trigger, a failed or slow read, a list GitHub may have
 *  cut off). An explicit `changedFiles` (tests, callers that know) wins.
 *  #EXP-2826: the planner skips by it, so a list that may be short must be
 *  null, never a part. */
async function runChangedPaths(repo: RepoRow, input: StartRunInput): Promise<string[] | null> {
  if (input.changedFiles) return [...input.changedFiles].sort()
  const at = forgeRepo(repo)
  const whole = (files: ReadonlyArray<Pick<ForgeFile, `path` | `previousPath`>> | null) =>
    files && !(repo.provider === `github` && files.length >= GITHUB_FILES_PAGE) ? changedPaths(files) : null
  if (input.trigger === `pull_request` && input.pullRequestId) {
    return readWithin(async () => {
      const [pr] = await db.select({ number: pullRequests.number }).from(pullRequests).where(eq(pullRequests.id, input.pullRequestId!)).limit(1)
      if (!pr) return null
      return whole(await (await forgeFor(at)).files(at, pr.number))
    })
  }
  if (input.trigger === `merge_train` && input.ref) {
    return readWithin(async () => {
      const forge = await forgeFor(at)
      const base = await forge.defaultBranch(at)
      if (!base) return null
      return whole(await forge.branchFiles(at, { base, branch: input.ref! }))
    })
  }
  return null
}

/** GitHub lists a PR's files one page of 100 (and a compare at most 300):
 *  a list this long may be cut off. */
const GITHUB_FILES_PAGE = 100

/** A `merge_train` run of ours at `sha`, pending or green, that holds every
 *  check the push would run (a push-only job, a deploy, still runs). */
async function trainTested(repositoryId: string, sha: string, name: string, jobs: ReadonlyArray<{ check: string; skip?: unknown }>): Promise<boolean> {
  const runs = await db
    .select({ id: ciRuns.id })
    .from(ciRuns)
    .where(
      and(
        eq(ciRuns.repositoryId, repositoryId),
        eq(ciRuns.sha, sha),
        eq(ciRuns.trigger, `merge_train`),
        eq(ciRuns.provider, OWN_CI),
        eq(ciRuns.name, name),
        inArray(ciRuns.state, [`pending`, `success`])
      )
    )
  if (runs.length === 0) return false
  const wanted = jobs.filter((job) => !job.skip).map((job) => job.check)
  const rows = await db.select({ runId: ciJobs.runId, check: ciJobs.check }).from(ciJobs).where(inArray(ciJobs.runId, runs.map((run) => run.id)))
  return runs.some((run) => {
    const checks = new Set(rows.filter((row) => row.runId === run.id).map((row) => row.check))
    return wanted.every((check) => checks.has(check))
  })
}

/** A push to a PR supersedes its older heads (like GitHub's `concurrency`
 *  with cancel-in-progress): their unfinished runs of the same pipeline are
 *  cancelled (a running job stops at its next log or beat), so a busy runner
 *  never works through stale heads; the dogfood queued three heads of one PR.
 *  Their check rows are DELETED, never reported `cancelled`: a cancelled row
 *  counts as failing and would paint the PR's checks red. Runs before the new
 *  run reports, so its rows are the PR's. */
async function supersedeOlderRuns(args: { repositoryId: string; pullRequestId: string; name: string; sha: string; keep: string }): Promise<void> {
  const older = await db
    .select({ id: ciRuns.id, sha: ciRuns.sha })
    .from(ciRuns)
    .where(
      and(
        eq(ciRuns.repositoryId, args.repositoryId),
        eq(ciRuns.pullRequestId, args.pullRequestId),
        eq(ciRuns.trigger, `pull_request`),
        eq(ciRuns.provider, OWN_CI),
        eq(ciRuns.name, args.name),
        // #EXP-2377: a run already red still holds queued jobs (a failure
        // rolls the run up at once): an older head's are cancelled too.
        or(
          eq(ciRuns.state, `pending`),
          sql`EXISTS (SELECT 1 FROM ${ciJobs} WHERE ${ciJobs.runId} = ${ciRuns.id} AND ${ciJobs.status} <> 'completed')`
        ),
        sql`${ciRuns.sha} <> ${args.sha}`,
        sql`${ciRuns.id} <> ${args.keep}`
      )
    )
  const now = new Date()
  for (const run of older) {
    await applyToRun(run.id, `cancel`, {}, now)
    const checks = (await db.select({ check: ciJobs.check }).from(ciJobs).where(eq(ciJobs.runId, run.id))).map((job) => job.check)
    await dropCheckRows(args.repositoryId, args.pullRequestId, run.sha, checks)
  }
}

/** Deletes `checks`' rows at `sha` (commit, and the PR's when given): a
 *  cancelled row counts as failing, so a cancelled stale job leaves none. */
async function dropCheckRows(repositoryId: string, pullRequestId: string | null, sha: string, checks: readonly string[]): Promise<void> {
  if (checks.length === 0) return
  await db.transaction(async (tx) => {
    await tx
      .delete(commitChecks)
      .where(and(eq(commitChecks.repositoryId, repositoryId), eq(commitChecks.sha, sha), inArray(commitChecks.name, [...checks])))
    if (!pullRequestId) return
    await tx
      .delete(pullRequestChecks)
      .where(
        and(eq(pullRequestChecks.pullRequestId, pullRequestId), eq(pullRequestChecks.headSha, sha), inArray(pullRequestChecks.name, [...checks]))
      )
  })
}

/** #EXP-2824: jobs nobody can use any more stop (a running one at its next
 *  beat, which the runner kills cleanly): every unfinished job of a merge
 *  train's run once that train finished (landed, red, conflict, cancelled,
 *  error), every one of a PR's run once the PR is closed, those of a PR's run
 *  that a newer run of the same commit repeats (a retarget, a re-run), and the
 *  unfinished OPTIONAL jobs of a PR's run once the PR is merged or a newer head
 *  of it has a run of the same pipeline. Their check rows go, as
 *  `supersedeOlderRuns`' do. → the jobs cancelled. */
export async function cancelStaleJobs(now: Date = new Date(), scope: { teamId?: string; pullRequestId?: string } = {}): Promise<number> {
  const unfinished = sql`EXISTS (SELECT 1 FROM ${ciJobs} WHERE ${ciJobs.runId} = ${ciRuns.id} AND ${ciJobs.status} <> 'completed')`
  const inScope = scope.teamId ? sql`${ciRuns.repositoryId} IN (SELECT id FROM ${repositories} WHERE ${repositories.teamId} = ${scope.teamId})` : sql`TRUE`
  const trainRuns = scope.pullRequestId ? [] : await db
    .select({ id: ciRuns.id, repositoryId: ciRuns.repositoryId, sha: ciRuns.sha })
    .from(ciRuns)
    .innerJoin(mergeTrains, eq(mergeTrains.id, ciRuns.mergeTrainId))
    .where(and(eq(ciRuns.provider, OWN_CI), sql`${mergeTrains.finishedAt} IS NOT NULL`, unfinished, inScope))
    .limit(100)
  const newer = db
    .select({ one: sql`1` })
    .from(sql`${ciRuns} AS newer`)
    .where(
      sql`newer.pull_request_id = ${ciRuns.pullRequestId} AND newer.name = ${ciRuns.name} AND newer.provider = ${ciRuns.provider}
        AND newer.trigger = 'pull_request' AND newer.sha <> ${ciRuns.sha} AND newer.created_at > ${ciRuns.createdAt}
        AND newer.rerun_of IS NULL` // A re-run may be of an older head.
    )
  /** The checks a newer run of the same commit repeats. */
  const repeated = sql<string[]>`ARRAY(SELECT DISTINCT again_job.check FROM ${ciRuns} AS again JOIN ${ciJobs} AS again_job ON again_job.run_id = again.id
    WHERE again.pull_request_id = ${ciRuns.pullRequestId} AND again.name = ${ciRuns.name} AND again.provider = ${ciRuns.provider}
      AND again.trigger = 'pull_request' AND again.sha = ${ciRuns.sha} AND again.number > ${ciRuns.number}
      AND again.rerun_of IS NOT NULL AND again.conclusion IS DISTINCT FROM 'cancelled')`
  const prRuns = await db
    .select({ id: ciRuns.id, repositoryId: ciRuns.repositoryId, sha: ciRuns.sha, pullRequestId: ciRuns.pullRequestId, prState: pullRequests.state, outdated: sql<boolean>`EXISTS (${newer})`, repeated, ciConfig: repositories.ciConfig })
    .from(ciRuns)
    .innerJoin(pullRequests, eq(pullRequests.id, ciRuns.pullRequestId))
    .innerJoin(repositories, eq(repositories.id, ciRuns.repositoryId))
    .where(
      and(
        eq(ciRuns.provider, OWN_CI),
        eq(ciRuns.trigger, `pull_request`),
        unfinished,
        inScope,
        scope.pullRequestId ? eq(ciRuns.pullRequestId, scope.pullRequestId) : undefined,
        or(inArray(pullRequests.state, [`merged`, `closed`]), sql`EXISTS (${newer})`, sql`cardinality(${repeated}) > 0`)
      )
    )
    .limit(100)
  let cancelled = 0
  const stop = async (run: { id: string; repositoryId: string; sha: string }, pullRequestId: string | null, keeps: (check: string) => boolean) => {
    const jobs = (await db
      .select({ id: ciJobs.id, check: ciJobs.check })
      .from(ciJobs)
      .where(and(eq(ciJobs.runId, run.id), sql`${ciJobs.status} <> 'completed'`)))
      .filter((job) => !keeps(job.check))
    if (jobs.length === 0) return
    const { changed } = await applyToRun(run.id, `cancel`, { jobs: jobs.map((job) => job.id) }, now)
    cancelled += changed.length
    const checks = jobs.map((job) => job.check)
    await dropCheckRows(run.repositoryId, pullRequestId, run.sha, checks)
    await reportOthersAt(run, checks)
  }
  for (const run of trainRuns) await stop(run, null, () => false)
  for (const run of prRuns) {
    const required = new Set((run.ciConfig as RepositoryCiConfig | null)?.requiredChecks ?? [])
    const again = new Set(run.repeated)
    // Only the checks a newer run repeats, when that is all that is stale.
    const live = run.prState !== `merged` && run.prState !== `closed` && !run.outdated
    await stop(run, run.pullRequestId, (check) => run.prState !== `closed` && !again.has(check) && (live || required.has(check)))
  }
  // Nothing of a closed one runs any more: what was pending is unknown.
  const closed = [...new Set(prRuns.flatMap((run) => (run.prState === `closed` && run.pullRequestId ? [run.pullRequestId] : [])))]
  if (closed.length > 0) {
    await db
      .update(pullRequests)
      .set({ checksState: `none`, updatedAt: now })
      .where(and(inArray(pullRequests.id, closed), eq(pullRequests.state, `closed`), eq(pullRequests.checksState, `pending`)))
  }
  return cancelled
}

/** Two runs of one commit share its check rows: the newest other run of each
 *  of `checks` at `run`'s commit writes its own again. */
async function reportOthersAt(run: { id: string; repositoryId: string; sha: string }, checks: readonly string[]): Promise<void> {
  const others = await db
    .selectDistinctOn([ciJobs.check], { id: ciJobs.id, runId: ciJobs.runId })
    .from(ciJobs)
    .innerJoin(ciRuns, eq(ciRuns.id, ciJobs.runId))
    .where(
      and(
        eq(ciRuns.repositoryId, run.repositoryId),
        eq(ciRuns.sha, run.sha),
        ne(ciRuns.id, run.id),
        inArray(ciJobs.check, [...checks]),
        sql`${ciJobs.conclusion} IS DISTINCT FROM 'cancelled'`
      )
    )
    .orderBy(ciJobs.check, desc(ciRuns.number))
  for (const runId of new Set(others.map((job) => job.runId))) {
    await reportRun(runId, { jobIds: others.filter((job) => job.runId === runId).map((job) => job.id) })
  }
}

// ── results → check rows ────────────────────────────────────────────────

const PIPELINE_CHECK = `pipeline`

/** The check a run that could not plan reports as: `pipeline` for
 *  `.exponential/ci.json`, `pipeline (<name>)` for a workflow, so two broken
 *  workflows never share one row. */
export function pipelineCheckName(runName: string): string {
  return runName === `ci` ? PIPELINE_CHECK : `${PIPELINE_CHECK} (${runName})`
}

function checkInputOf(job: CiJob, detailsUrl: string): CheckInput {
  return {
    name: job.check,
    status: job.status,
    conclusion: job.conclusion,
    startedAt: job.startedAt ?? (job.status === `queued` ? job.queuedAt : null),
    completedAt: job.completedAt,
    detailsUrl,
  }
}

function githubState(job: Pick<CiJob, `status` | `conclusion`>): `pending` | `success` | `failure` | `error` {
  // #FEED-315: a stopped check is no red one; its next run decides.
  if (job.status !== `completed` || job.conclusion === `cancelled`) return `pending`
  if (job.conclusion === `success` || job.conclusion === `skipped` || job.conclusion === `neutral`) return `success`
  return job.conclusion === `startup_failure` ? `error` : `failure`
}

/** Drops the `pipeline` check of `run`'s pipeline at its commit (commit and
 *  PR rows); true = one was there. */
async function clearPipelineCheck(run: Pick<CiRun, `repositoryId` | `sha` | `name` | `pullRequestId`>): Promise<boolean> {
  const name = pipelineCheckName(run.name)
  const commit = await db
    .delete(commitChecks)
    .where(and(eq(commitChecks.repositoryId, run.repositoryId), eq(commitChecks.sha, run.sha), eq(commitChecks.name, name)))
    .returning({ id: commitChecks.id })
  const pr = run.pullRequestId
    ? await db
        .delete(pullRequestChecks)
        .where(and(eq(pullRequestChecks.pullRequestId, run.pullRequestId), eq(pullRequestChecks.headSha, run.sha), eq(pullRequestChecks.name, name)))
        .returning({ id: pullRequestChecks.id })
    : []
  return commit.length + pr.length > 0
}

/** The names a pull request into `base` needs; undefined = unreadable. */
async function requiredOn(repo: RepoRow, base: string): Promise<Set<string> | undefined> {
  const forge = await forgeFor(forgeRepo(repo)).catch(() => null)
  const names = forge ? await forge.requiredChecks(forgeRepo(repo), base).catch(() => null) : null
  return names ? new Set(withRepoRequired(repo.ciConfig, names)) : undefined
}

/** Write the run's jobs (`jobIds`, or every one) as check rows: per commit,
 *  on its PR, and as GitHub statuses when the repo asked for that. */
export async function reportRun(runId: string, which: { all: true; keepPipeline?: boolean } | { jobIds: readonly string[] }): Promise<void> {
  const [run] = await db.select().from(ciRuns).where(eq(ciRuns.id, runId)).limit(1)
  if (!run) return
  const [team] = await db.select({ slug: teams.slug }).from(teams).where(eq(teams.id, run.teamId)).limit(1)
  const repo = await loadRepo(run.repositoryId)
  if (!team || !repo) return
  const jobs = await db
    .select()
    .from(ciJobs)
    .where(`all` in which ? eq(ciJobs.runId, runId) : and(eq(ciJobs.runId, runId), inArray(ciJobs.id, [...which.jobIds])))
  const inputs: CheckInput[] = jobs.map((job) => checkInputOf(job, ciRunUrl(team.slug, run.id, job.id)))
  if (`all` in which && run.error) {
    inputs.push({
      name: pipelineCheckName(run.name),
      status: `completed`,
      conclusion: `failure`,
      startedAt: run.createdAt,
      completedAt: run.completedAt ?? run.createdAt,
      detailsUrl: ciRunUrl(team.slug, run.id),
    })
  }
  // A run that planned proves the pipeline reads at this commit: an earlier
  // run's `pipeline` failure there (a read that timed out, no runner online)
  // no longer stands, or a green re-run would leave its PR failing.
  const waits = jobs.some((job) => job.key === WAITING_JOB_KEY)
  const cleared = `all` in which && !run.error && !waits && !which.keepPipeline && (await clearPipelineCheck(run))
  if (inputs.length === 0 && !cleared) return

  for (const check of inputs) {
    await writeCommitCheck({ repositoryIds: [repo.id], sha: run.sha, check }).catch((err) =>
      console.error(`[ci] commit check write failed`, err)
    )
  }
  if (run.pullRequestId) {
    const [pr] = await db
      .select({ id: pullRequests.id, base: pullRequests.base })
      .from(pullRequests)
      .where(eq(pullRequests.id, run.pullRequestId))
      .limit(1)
    if (pr) {
      const required = await requiredOn(repo, pr.base)
      // #EXP-2857: the mirror's checks may have finished before the PR was opened.
      const mirrored = `all` in which && repo.provider === `ecode` ? await mirrorChecksAt(repo.id, run.sha) : []
      await writePullRequestChecks({
        pullRequestId: pr.id,
        headSha: run.sha,
        checks: [...inputs, ...mirrored],
        ...(required ? { required } : {}),
      }).catch((err) => console.error(`[ci] PR check write failed`, err))
    }
  }
  if (repo.ciConfig?.githubStatuses && repo.provider === `github`) {
    const forge = await forgeFor(forgeRepo(repo)).catch(() => null)
    for (const check of inputs) {
      await forge
        ?.reportStatus(forgeRepo(repo), run.sha, {
          context: check.name,
          state: githubState({ status: check.status, conclusion: check.conclusion as CiJob[`conclusion`] }),
          description: check.status === `completed` ? `${check.conclusion}` : check.status === `queued` ? `Queued` : `Running`,
          targetUrl: check.detailsUrl,
        })
        .catch((err) => console.error(`[ci] GitHub status failed`, err))
    }
  }
  // The merge train reads these rows: a completed one may advance it.
  if (inputs.some((check) => check.status === `completed`)) {
    const { mergeTrainEdge } = await import(`@/lib/merge-train/worker`)
    mergeTrainEdge({ repositoryId: repo.id })
  }
}

// ── the scheduler over rows ─────────────────────────────────────────────

interface RunnerRow {
  id: string
  userId: string
  deviceId: string
  platform: string | null
  caps: string[]
  runner: DeviceRunnerSettings | null
  lastSeenAt: Date
}

/** #EXP-2193: the limits a runner applies to every job (runner-settings
 *  defaults fill an older row), carried in the `ci_job` payload. */
export function runnerLimits(settings: DeviceRunnerSettings | null): { memoryMaxMb: number; pauseWhenBusy: boolean } {
  return {
    memoryMaxMb: settings?.memoryMaxMb ?? RUNNER_SETTINGS_DEFAULTS.memoryMaxMb,
    pauseWhenBusy: settings?.pauseWhenBusy ?? RUNNER_SETTINGS_DEFAULTS.pauseWhenBusy,
  }
}

/** `runnerLimits` for one job: a light one gets the smaller memory cap, on a
 *  runner with light slots (lib/ci/light.ts). */
export function jobLimits(settings: DeviceRunnerSettings | null, light: boolean): { memoryMaxMb: number; pauseWhenBusy: boolean } {
  const limits = runnerLimits(settings)
  if (!light || !settings?.lightSlots) return limits
  return { ...limits, memoryMaxMb: limits.memoryMaxMb > 0 ? Math.min(limits.memoryMaxMb, LIGHT_JOB_MEMORY_MB) : LIGHT_JOB_MEMORY_MB }
}

/** #EXP-2377: a running job that has not beaten for this long is no longer
 *  run by anyone (the runner beats every 15 s while a step runs; a job's
 *  checkout does not beat, hence the margin). */
export const JOB_SILENT_MS = 10 * 60_000
const SILENT_RUNNER = `silent:`

function runnerSpec(row: RunnerRow, lastBeat: number | null) {
  return {
    id: row.id,
    labels: runnerLabels(row.platform, row.runner?.labels),
    slots: Math.max(1, row.runner?.slots ?? 1),
    lightSlots: Math.max(0, row.runner?.lightSlots ?? 0),
    lastSeen: Math.max(row.lastSeenAt.getTime(), lastBeat ?? 0),
  }
}

/** Apply ONE scheduler op to a run under its lock; persist what moved.
 *  Returns the op's outcome and the ids of the jobs that changed. */
async function applyToRun(
  runId: string,
  op: string,
  args: Record<string, unknown>,
  now: Date
): Promise<{ changed: string[]; outcome: ReturnType<typeof schedule> | null; teamId: string | null }> {
  return db.transaction(async (tx) => {
    const run = await lockRun(tx, runId)
    if (!run) return { changed: [], outcome: null, teamId: null }
    const rows = await tx.select().from(ciJobs).where(eq(ciJobs.runId, runId)).orderBy(asc(ciJobs.position))
    const runnerIds = [...new Set(rows.flatMap((row) => (row.runnerDeviceId ? [row.runnerDeviceId] : [])))]
    const runnerRows: RunnerRow[] =
      runnerIds.length === 0
        ? []
        : ((await tx
            .select({
              id: devices.id,
              userId: devices.userId,
              deviceId: devices.deviceId,
              platform: devices.platform,
              caps: devices.caps,
              runner: devices.runner,
              lastSeenAt: devices.lastSeenAt,
            })
            .from(devices)
            .where(inArray(devices.id, runnerIds))) as RunnerRow[])
    const state: RunnerState = runState(
      rows,
      runnerRows.map((runner) => {
        const beats = rows.filter((row) => row.runnerDeviceId === runner.id && row.lastBeatAt).map((row) => row.lastBeatAt!.getTime())
        return runnerSpec(runner, beats.length > 0 ? Math.max(...beats) : null)
      })
    )
    // A job whose runner device row is gone: its runner is unseen forever.
    for (const row of rows) {
      if (row.status === `in_progress` && row.runnerDeviceId && !state.runners.some((r) => r.id === row.runnerDeviceId)) {
        state.runners.push({ id: row.runnerDeviceId, labels: [], slots: 1, lastSeen: 0, running: [row.id] })
      }
    }
    // #EXP-2377: a job its runner no longer runs. A daemon that died mid-job
    // (mint's reboot at 12:24Z on 2026-12-16) comes back as the same device,
    // so the device-wide lastSeen never ages and the dead job held a slot
    // until its timeout. On the clock, a job silent for JOB_SILENT_MS sits on
    // a stand-in runner last seen at its last beat, and the tick treats it as
    // a lost runner's (re-queued once, then `runner_lost`).
    if (op === `tick`) {
      for (const job of state.jobs) {
        if (job.status !== `in_progress` || job.runner === null) continue
        const row = rows.find((r) => r.id === job.id)
        const last = (row?.lastBeatAt ?? row?.startedAt)?.getTime()
        if (last === undefined || now.getTime() - last < JOB_SILENT_MS) continue
        const real = state.runners.find((r) => r.id === job.runner)
        if (real) real.running = real.running.filter((id) => id !== job.id)
        state.runners.push({ id: `${SILENT_RUNNER}${job.id}`, labels: [], slots: 1, lastSeen: last, running: [job.id] })
        job.runner = `${SILENT_RUNNER}${job.id}`
      }
    }
    const outcome = schedule(state, op, args, now.getTime())
    if (outcome.failure) return { changed: [], outcome, teamId: run.teamId }
    const changed: string[] = []
    for (const scheduled of outcome.state.jobs) {
      const row = rows.find((r) => r.id === scheduled.id)
      if (!row) continue
      const next = scheduled.runner?.startsWith(SILENT_RUNNER) ? { ...scheduled, runner: row.runnerDeviceId } : scheduled
      const set = jobDiff(row, next)
      if (Object.keys(set).length === 0) continue
      // A job that completes without its runner finishing it: close its steps.
      if (set.status === `completed`) {
        set.steps = row.steps.map((step) =>
          step.status === `completed`
            ? step
            : { ...step, status: `completed`, conclusion: step.status === `in_progress` ? next.conclusion : `skipped`, completedAt: step.status === `in_progress` ? now.getTime() : step.completedAt }
        )
      }
      await tx.update(ciJobs).set(set).where(eq(ciJobs.id, row.id))
      changed.push(row.id)
    }
    const rollup = rollupOf(outcome.state.jobs)
    const conclusion = conclusionOf(rollup, outcome.state.jobs)
    if (rollup !== run.state || conclusion !== (run.conclusion ?? null) || (rollup !== `pending` && !run.completedAt)) {
      await tx
        .update(ciRuns)
        .set({ state: rollup, conclusion, completedAt: rollup === `pending` ? null : run.completedAt ?? now })
        .where(eq(ciRuns.id, runId))
    }
    return { changed, outcome, teamId: run.teamId }
  })
}

async function afterChange(runId: string, changed: readonly string[], teamId: string | null): Promise<void> {
  if (changed.length > 0) {
    await reportRun(runId, { jobIds: changed })
    // #EXP-2994: its pull request went first until its checks passed.
    await import(`@/lib/ci/first`).then((m) => m.endChecksFirst(runId)).catch((err) => console.error(`[ci] ending the first place of run ${runId} failed`, err))
  }
  if (teamId) await dispatchQueued({ teamId })
}

// ── dispatch ────────────────────────────────────────────────────────────

/** Each check's last run duration (ms) per repository: the newest job of
 *  that check that actually ran to an end (a cancelled or lost one says
 *  nothing about how long it takes). Keyed `repositoryId` → `check`. */
async function expectedDurations(tx: Tx, teamId: string, repositoryIds: readonly string[], checks: readonly string[]): Promise<Map<string, Map<string, number>>> {
  const out = new Map<string, Map<string, number>>()
  if (repositoryIds.length === 0 || checks.length === 0) return out
  const rows = await tx
    .selectDistinctOn([ciRuns.repositoryId, ciJobs.check], {
      repositoryId: ciRuns.repositoryId,
      check: ciJobs.check,
      ms: sql<number>`(extract(epoch from (${ciJobs.completedAt} - ${ciJobs.startedAt})) * 1000)::float8`,
    })
    .from(ciJobs)
    .innerJoin(ciRuns, eq(ciRuns.id, ciJobs.runId))
    .where(
      and(
        eq(ciJobs.teamId, teamId),
        eq(ciJobs.provider, OWN_CI),
        inArray(ciRuns.repositoryId, [...repositoryIds]),
        inArray(ciJobs.check, [...checks]),
        eq(ciJobs.status, `completed`),
        inArray(ciJobs.conclusion, [`success`, `failure`, `timed_out`]),
        isNull(ciJobs.reason),
        sql`${ciJobs.startedAt} IS NOT NULL AND ${ciJobs.completedAt} IS NOT NULL`
      )
    )
    .orderBy(ciRuns.repositoryId, ciJobs.check, desc(ciJobs.completedAt))
  for (const row of rows) {
    const byCheck = out.get(row.repositoryId) ?? new Map<string, number>()
    byCheck.set(row.check, Math.max(0, Number(row.ms)))
    out.set(row.repositoryId, byCheck)
  }
  return out
}

/** What `dispatchQueued` and `claimJob` hold while they count a runner's jobs
 *  and add one (#EXP-2953): counted apart, two calls at once both saw the
 *  same free slot. After `ci_run:`, before `ci_repo:` and any job's row. */
async function lockRunner(tx: Tx, deviceRowId: string): Promise<void> {
  await tx.execute(sql`SELECT pg_advisory_xact_lock(hashtext(${`ci_runner:` + deviceRowId}))`)
}

/** Hand every ready queued job of the team (or of every team) to a runner:
 *  an online, enabled device of a team member with the `ci-runner` cap,
 *  whose labels cover the job's `runsOn` and with a free slot. Across the
 *  team's runs the runner gets the job expected to finish first (#EXP-1862,
 *  the scheduler's `claimOrder`; ties = the older run), so a 5-second job
 *  never waits behind a 30-minute typecheck on a one-slot runner. */
export async function dispatchQueued(scope: { teamId?: string } = {}, now: Date = new Date()): Promise<number> {
  if (!scope.teamId) {
    // Team by team: the old jobs of one whose runner is away never fill the
    // list and keep another's waiting.
    let dispatched = 0
    for (const teamId of await teamsWithQueuedJobs()) dispatched += await dispatchQueued({ teamId }, now)
    return dispatched
  }
  return dispatchTeam(scope.teamId, now)
}

const dispatching = new Map<string, { running: Promise<unknown>; next: Promise<number> | null }>()

/** One dispatch per team at a time in this process; calls that come while it
 *  runs share the one after it, which reads what they wrote. Waiting for the
 *  runners' locks in Postgres instead, each would hold a pool connection, and
 *  a burst of finished jobs would stall every other query of the server. */
function dispatchTeam(teamId: string, now: Date): Promise<number> {
  const current = dispatching.get(teamId)
  if (current) return (current.next ??= current.running.then(() => startDispatch(teamId, now)))
  return startDispatch(teamId, now)
}

function startDispatch(teamId: string, now: Date): Promise<number> {
  const result = handOutReady(teamId, now)
  const entry: { running: Promise<unknown>; next: Promise<number> | null } = { running: Promise.resolve(), next: null }
  entry.running = result.catch(() => {}).then(() => {
    if (!entry.next) dispatching.delete(teamId)
  })
  dispatching.set(teamId, entry)
  return result
}

/** What `claimRank` gives at most to a required job or an optional one whose
 *  turn it is. */
const RANK_REQUIRED = 1

/** Hands out jobs of the team and of every team its runners also serve: a
 *  runner's slot is one for all of them. Asked for its own team only, the
 *  team whose job just ended refilled the slot each time, and the others'
 *  jobs never ran. The teams take turns, required jobs before optional ones. */
async function handOutReady(teamId: string, now: Date): Promise<number> {
  let dispatched = 0
  const teams = await teamsInTurn(teamId, now)
  if (teams.length === 0) return 0
  const { nudgeDevice, queueDeviceCommand } = await import(`@/lib/trpc/devices`)
  // One job per transaction: holding several jobs' rows could deadlock with a
  // change to their whole run, and the device is nudged once it can read the command.
  let lastId: string | undefined
  const handOutNext = async (): Promise<boolean> => {
    let candidates = teams.slice()
    for (const maxRank of [RANK_REQUIRED, Infinity]) {
      const later: typeof teams = []
      for (const team of candidates) {
        const given = await db.transaction((tx) => handOutOne(tx, { ...team, now, lastId, maxRank, queueDeviceCommand }))
        if (given === `later`) later.push(team)
        if (given === null || given === `later`) continue
        nudgeDevice(given.userId, given.deviceId)
        lastId = given.id
        // Its turn is over: the others go first now.
        teams.splice(teams.indexOf(team), 1)
        teams.push(team)
        return true
      }
      candidates = later
    }
    return false
  }
  while (await handOutNext()) dispatched++
  return dispatched
}

/** The teams with ready jobs among `teamId` and those that share a runner
 *  with it, the one served longest ago first. */
async function teamsInTurn(teamId: string, now: Date): Promise<{ teamId: string; ready: ReturnType<typeof readyJobs> }[]> {
  const sharing = await db
    .select({ teamIds: devices.runnerTeamIds })
    .from(devices)
    .where(and(servesTeam(teamId), sql`${devices.caps} ? ${CI_RUNNER_CAP}`, gt(devices.lastSeenAt, new Date(now.getTime() - RUNNER_LOST_MS))))
  const ids = [...new Set([teamId, ...sharing.flatMap((device) => device.teamIds)])]
  const teams: { teamId: string; ready: ReturnType<typeof readyJobs> }[] = []
  for (const id of ids) {
    // #EXP-2866: what waits for an owner's device never fills the list.
    const forOwners = (await runnerStanding(id, now, true)).state === `online` ? [] : await jobsWithSecrets(id)
    const ready = readyJobs(id, forOwners, new Date(now.getTime() - CI_DISPATCH_STALE_MS))
    if ((await db.select({ id: ciJobs.id }).from(ciJobs).where(ready).limit(1)).length > 0) teams.push({ teamId: id, ready })
  }
  if (teams.length < 2) return teams
  const served = await db
    .select({ teamId: ciJobs.teamId, at: sql<number>`(extract(epoch from max(${ciJobs.dispatchedAt})) * 1000)::float8` })
    .from(ciJobs)
    .where(and(inArray(ciJobs.teamId, teams.map((team) => team.teamId)), isNotNull(ciJobs.dispatchedAt)))
    .groupBy(ciJobs.teamId)
  const last = new Map(served.map((row) => [row.teamId, Number(row.at)]))
  return teams.sort((a, b) => (last.get(a.teamId) ?? 0) - (last.get(b.teamId) ?? 0))
}

/** The team's queued jobs nobody was handed (or not claimed in time). */
function readyJobs(teamId: string, forOwners: readonly string[], staleBefore: Date) {
  return and(
    eq(ciJobs.status, `queued`),
    eq(ciJobs.provider, OWN_CI),
    ne(ciJobs.key, WAITING_JOB_KEY),
    forOwners.length > 0 ? notInArray(ciJobs.id, [...forOwners]) : undefined,
    eq(ciJobs.teamId, teamId),
    or(isNull(ciJobs.dispatchedAt), lt(ciJobs.dispatchedAt, staleBefore))
  )
}

/** #EXP-2994: the runs of the team's open pull requests that go first. */
function firstRuns(tx: Tx, teamId: string) {
  return tx
    .select({ id: ciRuns.id })
    .from(ciRuns)
    .innerJoin(pullRequests, eq(pullRequests.id, ciRuns.pullRequestId))
    .where(and(eq(pullRequests.teamId, teamId), isNotNull(pullRequests.checksFirstAt), inArray(pullRequests.state, [...LIVE_PR_STATES])))
}

/** Hands the next job to a runner with a free slot, counted and written under
 *  the runners' locks. Every read goes through `tx`: one through the pool could
 *  wait for a connection that calls waiting for these locks hold.
 *  → the runner it went to; `later` = only jobs that rank after `maxRank`;
 *  null = nothing more to hand out. */
async function handOutOne(
  tx: Tx,
  args: {
    teamId: string
    ready: ReturnType<typeof readyJobs>
    now: Date
    /** The runner the last job went to: it is filled up first. */
    lastId: string | undefined
    /** Jobs that `claimRank` puts after this one wait for another team's turn. */
    maxRank: number
    queueDeviceCommand: (typeof import("@/lib/trpc/devices"))[`queueDeviceCommand`]
  }
): Promise<RunnerRow | `later` | null> {
  const { teamId, ready, now, lastId, maxRank } = args
  let later = false
  const staleBefore = new Date(now.getTime() - CI_DISPATCH_STALE_MS)
  const runners = (await tx
    .select({
      id: devices.id,
      userId: devices.userId,
      deviceId: devices.deviceId,
      platform: devices.platform,
      caps: devices.caps,
      runner: devices.runner,
      lastSeenAt: devices.lastSeenAt,
      owners: ownersDevice(teamId),
    })
    .from(devices)
    .where(
      and(
        servesTeam(teamId),
        isNull(devices.spaceHostId),
        sql`${devices.caps} ? ${CI_RUNNER_CAP}`,
        // #EXP-2193: the desktop app on macOS / Windows runs no jobs yet.
        sql`NOT (${devices.kind} = 'desktop' AND ${devices.platform} IN ('macos', 'darwin', 'windows'))`,
        gt(devices.lastSeenAt, new Date(now.getTime() - RUNNER_LOST_MS))
      )
    )) as Array<RunnerRow & { owners: boolean }>
  // One order for everyone, so two dispatches never wait for each other.
  for (const id of runners.map((runner) => runner.id).sort()) await lockRunner(tx, id)
  // Busy = running, or dispatched and not stale yet (across every team). Read
  // before the queue: a slot seen free then goes to what is queued after.
  const busyRows = runners.length === 0 ? [] : await tx
    .select({ device: sql<string>`coalesce(${ciJobs.runnerDeviceId}, ${ciJobs.dispatchedDeviceId})`, count: sql<number>`count(*)::int` })
    .from(ciJobs)
    .where(
      and(
        inArray(sql`coalesce(${ciJobs.runnerDeviceId}, ${ciJobs.dispatchedDeviceId})`, runners.map((r) => r.id)),
        or(
          eq(ciJobs.status, `in_progress`),
          and(eq(ciJobs.status, `queued`), gt(ciJobs.dispatchedAt, staleBefore))
        )
      )
    )
    .groupBy(sql`coalesce(${ciJobs.runnerDeviceId}, ${ciJobs.dispatchedDeviceId})`)
  const busy = new Map(busyRows.map((row) => [row.device, row.count]))
  // Least loaded first, so parallel jobs spread over the runners.
  const order = runners
    .filter((runner) => (busy.get(runner.id) ?? 0) < runnerSpec(runner, null).slots + runnerSpec(runner, null).lightSlots)
    .sort((a, b) => Number(b.id === lastId) - Number(a.id === lastId) || (busy.get(a.id) ?? 0) - (busy.get(b.id) ?? 0))
  if (order.length === 0) return null
  const queued = await tx
    .select({ runId: ciJobs.runId })
    .from(ciJobs)
    .where(ready)
    // #EXP-2994: a pull request put first is always among those read.
    .orderBy(sql`${ciJobs.runId} IN (${firstRuns(tx, teamId)}) DESC`, asc(ciJobs.queuedAt), asc(ciJobs.position))
    .limit(200)
  if (queued.length === 0) return null

  const runIds = [...new Set(queued.map((job) => job.runId))]
  const rowsByRun = new Map<string, CiJob[]>()
  for (const runId of runIds) {
    rowsByRun.set(runId, await tx.select().from(ciJobs).where(eq(ciJobs.runId, runId)).orderBy(asc(ciJobs.position)))
  }
  const runMeta = await tx
    .select({ id: ciRuns.id, repositoryId: ciRuns.repositoryId, trigger: ciRuns.trigger, firstAt: pullRequests.checksFirstAt, prState: pullRequests.state })
    .from(ciRuns)
    .leftJoin(pullRequests, eq(pullRequests.id, ciRuns.pullRequestId))
    .where(inArray(ciRuns.id, runIds))
  const runRepos = new Map(runMeta.map((run) => [run.id, run.repositoryId]))
  // #EXP-2377: a merge train's jobs before any single PR's.
  const trainRuns = new Set(runMeta.filter((run) => run.trigger === `merge_train`).map((run) => run.id))
  // #EXP-2994: since when a run's pull request goes first.
  const first = new Map(runMeta.flatMap((run) => (run.firstAt && (LIVE_PR_STATES as readonly string[]).includes(run.prState ?? ``) ? [[run.id, run.firstAt.getTime()] as const] : [])))
  // #EXP-2377: a repository's `maxRunning` caps its jobs running (or
  // dispatched) at once over every runner, so one repo never fills them all.
  const repoBusy = await repositoryLoad(tx, [...new Set(runRepos.values())], staleBefore)
  const expected = await expectedDurations(
    tx,
    teamId,
    [...new Set(runRepos.values())],
    [...new Set([...rowsByRun.values()].flatMap((rows) => rows.filter((row) => row.status === `queued`).map((row) => row.check)))]
  )
  const longLoad = await longOptionalLoad(tx, runners.map((r) => r.id), staleBefore, teamId)
  await longLoad.load(
    [...new Set(runRepos.values())],
    [...new Set([...rowsByRun.values()].flatMap((rows) => rows.filter((row) => row.status === `queued`).map((row) => row.check)))]
  )
  const optionalTurn = await runnersOwingOptional(tx, runners.map((r) => r.id), now)
  // #EXP-2866: a job that gets secrets goes to an owner's device only.
  const { runsGivenSecrets } = await import(`@/lib/ci/secrets`)
  const given = await runsGivenSecrets([...rowsByRun].flatMap(([id, rows]) => (rows.some((row) => row.status === `queued` && row.spec.secrets?.length > 0) ? [id] : [])), tx)
  for (const runner of order) {
    const spec = runnerSpec(runner, null)
    // A job that changed since it was read is passed over.
    const gone = new Set<string>()
    for (;;) {
      // #EXP-2377: a runner with 2+ slots keeps one free of long optional
      // jobs, so a train never waits behind them; they still run, one by one.
      const load = { running: busy.get(runner.id) ?? 0, light: longLoad.light.get(runner.id) ?? 0 }
      const longFull = spec.slots >= 2 && (longLoad.count.get(runner.id) ?? 0) >= spec.slots - 1
      // Each run's claim for this runner; the best of them wins.
      let best: SpecJob | null = null
      let bestRank = Infinity
      let bestLight = false
      for (const runId of runIds) {
        if (repoBusy.full(runRepos.get(runId))) continue
        const rows = rowsByRun.get(runId)!
        const repoId = runRepos.get(runId) ?? ``
        // Jobs dispatched to someone else (and not stale) are not claimable here.
        const claimable = rows.filter(
          (row) =>
            !gone.has(row.id) &&
            (runner.owners || !given.has(runId) || !(row.spec.secrets?.length > 0)) &&
            !(row.status === `queued` && row.dispatchedAt && row.dispatchedAt >= staleBefore) &&
            !(longFull && !first.has(runId) && longLoad.isLongOptional(repoId, row.check, row.timeoutMin)) &&
            hasPlace(spec, load, longLoad.isLight(repoId, row.check))
        )
        const pick = (open: CiJob[]): SpecJob | undefined => {
          const state = runState(
            rows.map((row) => (open.includes(row) || row.status !== `queued` ? row : { ...row, status: `in_progress` as const })),
            [{ ...spec, slots: Number.MAX_SAFE_INTEGER }],
            expected.get(runRepos.get(runId) ?? ``)
          )
          const jobId = schedule(state, `claim`, { runner: runner.id }, now.getTime()).result?.job as string | null | undefined
          return jobId ? state.jobs.find((j) => j.id === jobId) : undefined
        }
        // #EXP-2377: a run stands in line with its required job, never with a
        // shorter optional one: that one's rank kept #727's required check
        // behind every other PR's for two hours (2026-12-29).
        const job = pick(claimable.filter((row) => longLoad.isRequired(repoId, row.check))) ?? pick(claimable)
        if (!job) continue
        // #EXP-2377: every required job before any optional one, then a
        // train's before a single PR's, then the scheduler's order.
        const overdue = optionalTurn.has(runner.id) && now.getTime() - job.queuedAt >= OPTIONAL_TURN_MS
        const rank = claimRank(longLoad.isRequired(repoId, job.check), trainRuns.has(runId), overdue, first.get(runId) ?? null)
        if (!best || rank < bestRank || (rank === bestRank && claimOrder(job, best) < 0)) {
          best = job
          bestRank = rank
          bestLight = longLoad.isLight(repoId, job.check)
        }
      }
      if (!best) break
      if (bestRank > maxRank) {
        later = true
        break
      }
      const jobId = best.id
      const [moved] = await tx
        .update(ciJobs)
        .set({ dispatchedDeviceId: runner.id, dispatchedAt: now })
        .where(and(eq(ciJobs.id, jobId), ready))
        .returning({ id: ciJobs.id })
      if (!moved) {
        gone.add(jobId)
        continue
      }
      await args.queueDeviceCommand(tx, {
        deviceRowId: runner.id,
        userId: runner.userId,
        deviceId: runner.deviceId,
        kind: CI_JOB_COMMAND,
        payload: { jobId, ...jobLimits(runner.runner, bestLight) },
        onDuplicate: `reuse`,
        nudge: false,
      })
      return runner
    }
  }
  return later ? `later` : null
}

/** #EXP-2377: a job expected to run at least this long is "long". */
export const LONG_JOB_MS = 10 * 60_000

/** #EXP-2377: how many of a check's last runs decide whether it is long. */
export const LONG_JOB_HISTORY = 10

/** #EXP-2377: whether a job is long (the longest of its last runs, else its
 *  timeout) and optional (not one of its repository's required checks). The
 *  longest, not the last: a job like `desktop-touched` takes seconds when no
 *  crate changed and half an hour when one did, so one quick run made it
 *  "short" and two of them filled both of mint's slots (2026-12-16). */
export function longOptional(required: ReadonlySet<string>, check: string, timeoutMin: number, longestMs: number | null | undefined): boolean {
  return !required.has(check) && (longestMs ?? timeoutMin * 60_000) >= LONG_JOB_MS
}

/** #EXP-2979: an optional job that waited this long gets a slot of a runner
 *  that has run no optional job for as long. */
export const OPTIONAL_TURN_MS = 30 * 60_000

/** #EXP-2377: the dispatch rank of a run's best job (lower first): required
 *  jobs before optional ones, a train's before a single PR's. #EXP-2979: an
 *  optional job whose turn it is (`overdue`) goes right after a train's
 *  required ones, so none waits forever behind other PRs' required jobs.
 *  #EXP-2994: before all of them a pull request an owner put first (`first` =
 *  when, ms; the one chosen earlier goes before). */
export function claimRank(required: boolean, train: boolean, overdue = false, first: number | null = null): number {
  if (first !== null) return first - Number.MAX_SAFE_INTEGER
  if (overdue && !required) return 0.5
  return (required ? 0 : 2) + (train ? 0 : 1)
}

/** The longest of each check's last [`LONG_JOB_HISTORY`] finished runs. */
async function longestRecentDurations(tx: Tx, teamId: string, repositoryIds: readonly string[], checks: readonly string[]): Promise<Map<string, Map<string, number>>> {
  const out = new Map<string, Map<string, number>>()
  if (repositoryIds.length === 0 || checks.length === 0) return out
  const ranked = tx
    .select({
      repositoryId: ciRuns.repositoryId,
      check: ciJobs.check,
      ms: sql<number>`(extract(epoch from (${ciJobs.completedAt} - ${ciJobs.startedAt})) * 1000)::float8`.as(`ms`),
      n: sql<number>`row_number() over (partition by ${ciRuns.repositoryId}, ${ciJobs.check} order by ${ciJobs.completedAt} desc)`.as(`n`),
    })
    .from(ciJobs)
    .innerJoin(ciRuns, eq(ciRuns.id, ciJobs.runId))
    .where(
      and(
        eq(ciJobs.teamId, teamId),
        eq(ciJobs.provider, OWN_CI),
        inArray(ciRuns.repositoryId, [...repositoryIds]),
        inArray(ciJobs.check, [...checks]),
        eq(ciJobs.status, `completed`),
        inArray(ciJobs.conclusion, [`success`, `failure`, `timed_out`]),
        isNull(ciJobs.reason),
        sql`${ciJobs.startedAt} IS NOT NULL AND ${ciJobs.completedAt} IS NOT NULL`
      )
    )
    .as(`ranked`)
  const rows = await tx
    .select({ repositoryId: ranked.repositoryId, check: ranked.check, ms: sql<number>`max(${ranked.ms})::float8` })
    .from(ranked)
    .where(sql`${ranked.n} <= ${LONG_JOB_HISTORY}`)
    .groupBy(ranked.repositoryId, ranked.check)
  for (const row of rows) {
    const byCheck = out.get(row.repositoryId) ?? new Map<string, number>()
    byCheck.set(row.check, Math.max(0, Number(row.ms)))
    out.set(row.repositoryId, byCheck)
  }
  return out
}

/** #EXP-2979: the runners that owe optional jobs a turn: none running or
 *  handed out now, none run in the last OPTIONAL_TURN_MS. One at a time and
 *  counted from its end, so a long queue of them never holds up the required
 *  jobs (#EXP-2377). */
async function runnersOwingOptional(tx: Tx, runnerIds: readonly string[], now: Date): Promise<Set<string>> {
  if (runnerIds.length === 0) return new Set()
  const since = new Date(now.getTime() - OPTIONAL_TURN_MS)
  const device = sql<string>`coalesce(${ciJobs.runnerDeviceId}, ${ciJobs.dispatchedDeviceId})`
  const required = sql`coalesce(${repositories.ciConfig}->'requiredChecks', '[]'::jsonb)`
  const served = await tx
    .selectDistinct({ device })
    .from(ciJobs)
    .innerJoin(ciRuns, eq(ciRuns.id, ciJobs.runId))
    .innerJoin(repositories, eq(repositories.id, ciRuns.repositoryId))
    .where(
      and(
        inArray(device, [...runnerIds]),
        or(eq(ciJobs.status, `in_progress`), gt(ciJobs.dispatchedAt, since), gt(ciJobs.completedAt, since)),
        sql`${required} <> '[]'::jsonb AND NOT (${required} ? ${ciJobs.check})`
      )
    )
  const busy = new Set(served.map((row) => row.device))
  return new Set(runnerIds.filter((id) => !busy.has(id)))
}

/** Long optional jobs each runner runs (or was handed) now. */
async function longOptionalLoad(tx: Tx, runnerIds: readonly string[], staleBefore: Date, teamId: string) {
  const rows = runnerIds.length === 0 ? [] : await tx
    .select({
      device: sql<string>`coalesce(${ciJobs.runnerDeviceId}, ${ciJobs.dispatchedDeviceId})`,
      repositoryId: ciRuns.repositoryId,
      check: ciJobs.check,
      timeoutMin: ciJobs.timeoutMin,
    })
    .from(ciJobs)
    .innerJoin(ciRuns, eq(ciRuns.id, ciJobs.runId))
    .where(
      and(
        inArray(sql`coalesce(${ciJobs.runnerDeviceId}, ${ciJobs.dispatchedDeviceId})`, [...runnerIds]),
        or(eq(ciJobs.status, `in_progress`), and(eq(ciJobs.status, `queued`), gt(ciJobs.dispatchedAt, staleBefore)))
      )
    )
  const required = new Map<string, Set<string>>()
  const lightChecks = new Map<string, Set<string>>()
  const requiredOf = (repositoryId: string) => required.get(repositoryId) ?? new Set<string>()
  const longest = new Map<string, Map<string, number>>()
  const load = async (ids: readonly string[], checks: readonly string[]) => {
    const missing = ids.filter((id) => id && !required.has(id))
    if (missing.length > 0) {
      for (const repo of await tx.select({ id: repositories.id, ciConfig: repositories.ciConfig }).from(repositories).where(inArray(repositories.id, missing))) {
        required.set(repo.id, new Set((repo.ciConfig as RepositoryCiConfig | null)?.requiredChecks ?? []))
        lightChecks.set(repo.id, new Set((repo.ciConfig as RepositoryCiConfig | null)?.lightChecks ?? []))
      }
    }
    for (const [repositoryId, byCheck] of await longestRecentDurations(tx, teamId, ids.filter(Boolean), checks)) {
      const into = longest.get(repositoryId) ?? new Map<string, number>()
      for (const [check, ms] of byCheck) into.set(check, ms)
      longest.set(repositoryId, into)
    }
  }
  const isLongOptional = (repositoryId: string, check: string, timeoutMin: number) =>
    longOptional(requiredOf(repositoryId), check, timeoutMin, longest.get(repositoryId)?.get(check))
  const isLight = (repositoryId: string, check: string) =>
    isLightJob(lightChecks.get(repositoryId) ?? new Set(), check, longest.get(repositoryId)?.get(check))
  await load([...new Set(rows.map((row) => row.repositoryId))], [...new Set(rows.map((row) => row.check))])
  const count = new Map<string, number>()
  const light = new Map<string, number>()
  for (const row of rows) {
    if (isLight(row.repositoryId, row.check)) light.set(row.device, (light.get(row.device) ?? 0) + 1)
    if (isLongOptional(row.repositoryId, row.check, row.timeoutMin)) {
      count.set(row.device, (count.get(row.device) ?? 0) + 1)
    }
  }
  return {
    count,
    /** Light jobs each runner runs (or was handed) now. */
    light,
    load,
    isLongOptional,
    isLight,
    // #EXP-2979: a repository that names no required check has no optional
    // ones either: its jobs line up with the other repositories' required ones.
    isRequired: (repositoryId: string, check: string) => {
      const names = requiredOf(repositoryId)
      return names.size === 0 || names.has(check)
    },
  }
}

/** #EXP-2377: `ci_config.maxRunning` (a positive integer; unset = no cap). */
export function repoMaxRunning(config: RepositoryCiConfig | null | undefined): number | null {
  const max = config?.maxRunning
  return typeof max === `number` && Number.isInteger(max) && max > 0 ? max : null
}

/** The capped repositories' load: jobs running, or dispatched and not stale
 *  yet, over every runner. `full` = no more may start. */
async function repositoryLoad(tx: Tx, repositoryIds: readonly string[], staleBefore: Date) {
  const caps = new Map<string, number>()
  const load = new Map<string, number>()
  if (repositoryIds.length > 0) {
    for (const repo of await tx
      .select({ id: repositories.id, ciConfig: repositories.ciConfig })
      .from(repositories)
      .where(inArray(repositories.id, [...repositoryIds]))) {
      const max = repoMaxRunning(repo.ciConfig as RepositoryCiConfig)
      if (max !== null) caps.set(repo.id, max)
    }
  }
  if (caps.size > 0) {
    const rows = await tx
      .select({ repositoryId: ciRuns.repositoryId, count: sql<number>`count(*)::int` })
      .from(ciJobs)
      .innerJoin(ciRuns, eq(ciRuns.id, ciJobs.runId))
      .where(
        and(
          inArray(ciRuns.repositoryId, [...caps.keys()]),
          or(eq(ciJobs.status, `in_progress`), and(eq(ciJobs.status, `queued`), gt(ciJobs.dispatchedAt, staleBefore)))
        )
      )
      .groupBy(ciRuns.repositoryId)
    for (const row of rows) load.set(row.repositoryId, row.count)
  }
  return {
    full: (repositoryId: string | undefined) => {
      const max = repositoryId ? caps.get(repositoryId) : undefined
      return max !== undefined && (load.get(repositoryId!) ?? 0) >= max
    },
  }
}

// ── the runner's side ───────────────────────────────────────────────────

/** #EXP-2512 (pr-checks.json HELD): a runner answered its `ci_job` command
 *  without claiming (a game, a full-screen app, an update; old builds'
 *  texts too): while the job is still queued and dispatched to that device,
 *  the job records who holds it and why, until a claim clears it. → held. */
export async function recordJobDecline(args: {
  deviceRowId: string
  payload: Record<string, unknown>
  ok: boolean
  message: string | null
}): Promise<boolean> {
  const jobId = typeof args.payload.jobId === `string` ? args.payload.jobId : null
  const reason = ciHeldReason(args.ok, args.message)
  if (!jobId || !reason) return false
  const [device] = await db.select({ label: devices.label }).from(devices).where(eq(devices.id, args.deviceRowId)).limit(1)
  const held = await db
    .update(ciJobs)
    .set({ heldDeviceId: args.deviceRowId, heldBy: device?.label ?? null, heldReason: reason })
    .where(and(eq(ciJobs.id, jobId), eq(ciJobs.status, `queued`), eq(ciJobs.dispatchedDeviceId, args.deviceRowId)))
    .returning({ id: ciJobs.id })
  return held.length > 0
}

export interface ClaimedJob {
  token: string
  job: {
    id: string
    check: string
    sha: string
    gitRef: string | null
    timeoutMin: number
    env: Record<string, string>
    secrets: string[]
    steps: CiJobSpec[`steps`]
  }
  runId: string
  repositoryId: string
}

/** A runner claims a job (by compare-and-swap): it must be queued, ready
 *  (its needs satisfied), within the runner's labels and slots. */
export async function claimJob(args: { userId: string; deviceId: string; jobId: string; now?: Date }): Promise<ClaimedJob | null> {
  const now = args.now ?? new Date()
  const [device] = (await db
    .select({
      id: devices.id,
      userId: devices.userId,
      deviceId: devices.deviceId,
      kind: devices.kind,
      platform: devices.platform,
      caps: devices.caps,
      runner: devices.runner,
      lastSeenAt: devices.lastSeenAt,
      runnerTeamIds: devices.runnerTeamIds,
    })
    .from(devices)
    .where(and(eq(devices.userId, args.userId), eq(devices.deviceId, args.deviceId)))
    .limit(1)) as Array<RunnerRow & { kind: string; runnerTeamIds: string[] | null }>
  if (!device) throw new TRPCError({ code: `NOT_FOUND`, message: `Device not found` })
  if ((device.runnerTeamIds ?? []).length === 0 || runnerUnsupported(device.kind, device.platform)) {
    throw new TRPCError({ code: `FORBIDDEN`, message: `This device is not a CI runner` })
  }
  const [job] = await db.select().from(ciJobs).where(eq(ciJobs.id, args.jobId)).limit(1)
  if (!job || job.key === WAITING_JOB_KEY) return null
  // #EXP-2305 (device-sharing.json `dispatchCases`): only a team the runner
  // serves (its owner's pick).
  if (!(device.runnerTeamIds ?? []).includes(job.teamId)) return null

  // #EXP-2866: a job that gets secrets, only on an owner's device.
  if (job.spec.secrets?.length > 0 && !(await isOwnersDevice(job.teamId, device.id))) {
    const { runsGivenSecrets } = await import(`@/lib/ci/secrets`)
    if ((await runsGivenSecrets([job.runId])).size > 0) return null
  }

  const token = `expci_${randomBytes(32).toString(`base64url`)}`
  const claimed = await db.transaction(async (tx) => {
    if (!(await lockRun(tx, job.runId))) return null
    const rows = await tx.select().from(ciJobs).where(eq(ciJobs.runId, job.runId)).orderBy(asc(ciJobs.position))
    await lockRunner(tx, device.id)
    const [{ running }] = await tx
      .select({ running: sql<number>`count(*)::int` })
      .from(ciJobs)
      .where(and(eq(ciJobs.runnerDeviceId, device.id), eq(ciJobs.status, `in_progress`)))
    const spec = runnerSpec(device, null)
    if (running >= spec.slots + spec.lightSlots) return null
    // #EXP-2377: the repository's cap, over every runner (one lock per
    // repository, so two claims never both take its last place).
    const [repo] = await tx
      .select({ id: repositories.id, ciConfig: repositories.ciConfig })
      .from(repositories)
      .innerJoin(ciRuns, eq(ciRuns.repositoryId, repositories.id))
      .where(eq(ciRuns.id, job.runId))
      .limit(1)
    // The same count as the dispatch's, of the jobs that run (lib/ci/light.ts).
    if (repo && running >= spec.slots) {
      const load = await longOptionalLoad(tx, [device.id], now, job.teamId)
      await load.load([repo.id], [job.check])
      if (!hasPlace(spec, { running, light: load.light.get(device.id) ?? 0 }, load.isLight(repo.id, job.check))) return null
    }
    const max = repoMaxRunning(repo?.ciConfig as RepositoryCiConfig | undefined)
    if (repo && max !== null) {
      await tx.execute(sql`SELECT pg_advisory_xact_lock(hashtext(${`ci_repo:` + repo.id}))`)
      const [{ repoRunning }] = await tx
        .select({ repoRunning: sql<number>`count(*)::int` })
        .from(ciJobs)
        .innerJoin(ciRuns, eq(ciRuns.id, ciJobs.runId))
        .where(and(eq(ciRuns.repositoryId, repo.id), eq(ciJobs.status, `in_progress`)))
      if (repoRunning >= max) return null
    }
    // Only THIS job is claimable: every other queued one is hidden.
    const state = runState(
      rows.map((row) => (row.id === job.id || row.status !== `queued` ? row : { ...row, status: `in_progress` as const })),
      [{ ...spec, slots: Number.MAX_SAFE_INTEGER }]
    )
    const outcome = schedule(state, `claim`, { runner: device.id }, now.getTime())
    if (outcome.result?.job !== job.id) return null
    const [moved] = await tx
      .update(ciJobs)
      .set({
        status: `in_progress`,
        runnerDeviceId: device.id,
        startedAt: now,
        lastBeatAt: now,
        jobTokenHash: hashJobToken(token),
        logKey: `ci-logs/${job.teamId}/${job.id}`,
        // #EXP-2512: a claim ends any runner's hold.
        heldDeviceId: null,
        heldBy: null,
        heldReason: null,
      })
      .where(and(eq(ciJobs.id, job.id), eq(ciJobs.status, `queued`)))
      .returning()
    if (!moved) return null
    await tx
      .update(ciRuns)
      .set({ startedAt: sql`coalesce(${ciRuns.startedAt}, ${now})` })
      .where(eq(ciRuns.id, job.runId))
    return moved
  })
  if (!claimed) return null
  const [run] = await db.select().from(ciRuns).where(eq(ciRuns.id, claimed.runId)).limit(1)
  await reportRun(claimed.runId, { jobIds: [claimed.id] })
  const cap = device.runner?.timeoutMin && device.runner.timeoutMin > 0 ? device.runner.timeoutMin : null
  return {
    token,
    runId: claimed.runId,
    repositoryId: run.repositoryId,
    job: {
      id: claimed.id,
      check: claimed.check,
      sha: run.sha,
      gitRef: run.ref ? (run.trigger === `tag` ? `refs/tags/${run.ref}` : `refs/heads/${run.ref}`) : null,
      timeoutMin: cap ? Math.min(cap, claimed.timeoutMin) : claimed.timeoutMin,
      env: claimed.spec.env,
      secrets: claimed.spec.secrets,
      steps: claimed.spec.steps,
    },
  }
}

/** The job behind a runner's token, while it runs. */
export async function jobForToken(jobId: string, token: string): Promise<CiJob | null> {
  const [job] = await db
    .select()
    .from(ciJobs)
    .where(and(eq(ciJobs.id, jobId), eq(ciJobs.jobTokenHash, hashJobToken(token))))
    .limit(1)
  return job ?? null
}

function cleanSteps(steps: unknown): CiStepState[] | null {
  if (!Array.isArray(steps)) return null
  return steps.slice(0, 256).map((step) => {
    const s = (step ?? {}) as Record<string, unknown>
    const status = s.status === `in_progress` || s.status === `completed` ? s.status : `queued`
    return {
      name: String(s.name ?? ``).slice(0, 255),
      status,
      conclusion: typeof s.conclusion === `string` ? s.conclusion.slice(0, 32) : null,
      startedAt: typeof s.startedAt === `number` ? s.startedAt : null,
      completedAt: typeof s.completedAt === `number` ? s.completedAt : null,
    }
  })
}

/** A runner's beat: `cancel` = stop (cancelled, timed out, lost, re-run). */
export async function beatJob(args: { jobId: string; token: string; steps?: unknown; now?: Date }): Promise<{ cancel: boolean }> {
  const job = await jobForToken(args.jobId, args.token)
  if (!job || job.status !== `in_progress`) return { cancel: true }
  const steps = cleanSteps(args.steps)
  await db
    .update(ciJobs)
    .set({ lastBeatAt: args.now ?? new Date(), ...(steps ? { steps } : {}) })
    .where(and(eq(ciJobs.id, job.id), eq(ciJobs.status, `in_progress`)))
  return { cancel: false }
}

/** The runner reports the job's end. A job the server already concluded
 *  (timed out, cancelled, lost) keeps that conclusion. */
export async function finishJob(args: {
  jobId: string
  token: string
  conclusion: string
  steps?: unknown
  now?: Date
}): Promise<{ ok: boolean }> {
  const now = args.now ?? new Date()
  const job = await jobForToken(args.jobId, args.token)
  if (!job) return { ok: false }
  const steps = cleanSteps(args.steps)
  if (steps) {
    await db.update(ciJobs).set({ steps }).where(and(eq(ciJobs.id, job.id), eq(ciJobs.status, `in_progress`)))
  }
  const { changed, outcome, teamId } = await applyToRun(
    job.runId,
    `finish`,
    { runner: job.runnerDeviceId, job: job.id, conclusion: args.conclusion },
    now
  )
  await afterChange(job.runId, changed, teamId)
  // #PERF-33: the job's last log chunks go to the bucket now (not awaited).
  void import(`@/lib/ci/logs`).then((m) => m.flushJobLog(job.logKey))
  return { ok: !!outcome && !outcome.failure }
}

/** #EXP-2193: a runner quitting or updating mid-job hands it back
 *  (fixtures/runner.json `release`): re-queued at once the first time (no
 *  wait for RUNNER_LOST_MS), a second loss fails it `runner_lost`. A wrong
 *  token or a job that no longer runs = `{requeued: false}`. */
export async function releaseJob(args: { jobId: string; token: string; now?: Date }): Promise<{ requeued: boolean }> {
  const now = args.now ?? new Date()
  const job = await jobForToken(args.jobId, args.token)
  if (!job || job.status !== `in_progress`) return { requeued: false }
  const { changed, outcome, teamId } = await applyToRun(job.runId, `release`, { runner: job.runnerDeviceId, job: job.id }, now)
  await afterChange(job.runId, changed, teamId)
  return { requeued: outcome?.result?.requeued === true }
}

// ── people's side ───────────────────────────────────────────────────────

/** Cancel a run's queued and running jobs (runners see it on their beat). */
export async function cancelRun(runId: string, now: Date = new Date()): Promise<void> {
  const { changed, teamId } = await applyToRun(runId, `cancel`, {}, now)
  await afterChange(runId, changed, teamId)
}

/** A new run of the same commit; `failedOnly` keeps the jobs that passed
 *  (completed `success`, reason `reused`, their logs) and runs the rest. */
export async function rerunRun(args: { runId: string; failedOnly: boolean; userId: string | null }): Promise<string> {
  const [run] = await db.select().from(ciRuns).where(eq(ciRuns.id, args.runId)).limit(1)
  if (!run) throw new TRPCError({ code: `NOT_FOUND`, message: `Run not found` })
  const old = await db.select().from(ciJobs).where(eq(ciJobs.runId, run.id)).orderBy(asc(ciJobs.position))
  const now = new Date()
  const runId = await db.transaction(async (tx) => {
    const number = await nextRunNumber(tx, run.repositoryId)
    const [next] = await tx
      .insert(ciRuns)
      .values({
        teamId: run.teamId,
        repositoryId: run.repositoryId,
        number,
        name: run.name,
        sha: run.sha,
        ref: run.ref,
        trigger: run.trigger,
        mergeTrainId: run.mergeTrainId,
        pullRequestId: run.pullRequestId,
        state: `pending`,
        rerunOf: run.id,
        createdByUserId: args.userId,
        title: run.title,
      })
      .returning({ id: ciRuns.id })
    const ids = new Map(old.map((job) => [job.id, crypto.randomUUID()]))
    // #EXP-2826: a job its paths skipped stays skipped (same commit, same
    // paths), on a full re-run too; it never queues for a runner.
    // #EXP-2994: one skipped because a job it needs did not pass comes back.
    const skipped = (job: CiJob) => job.status === `completed` && job.conclusion === `skipped` && job.reason !== `needs`
    const keep = (job: CiJob) => skipped(job) || (args.failedOnly && job.status === `completed` && job.conclusion === `success`)
    if (old.length > 0) {
      await tx.insert(ciJobs).values(
        old.map((job) => ({
          id: ids.get(job.id)!,
          teamId: job.teamId,
          runId: next.id,
          key: job.key,
          check: job.check,
          position: job.position,
          runsOn: job.runsOn,
          needs: job.needs.map((need) => ids.get(need) ?? need),
          matrix: job.matrix,
          timeoutMin: job.timeoutMin,
          spec: job.spec,
          queuedAt: now,
          ...(keep(job)
            ? {
                status: `completed` as const,
                conclusion: skipped(job) ? (`skipped` as const) : (`success` as const),
                reason: skipped(job) ? job.reason : `reused`,
                steps: capStoredSteps(job.steps),
                logKey: job.logKey,
                logBytes: 0,
                logChunks: job.logChunks,
                startedAt: job.startedAt,
                completedAt: job.completedAt,
                runnerDeviceId: job.runnerDeviceId,
              }
            : {
                steps: capStoredSteps(job.steps.map((step): CiStepState => ({ name: step.name, status: `queued`, conclusion: null, startedAt: null, completedAt: null }))),
              }),
        }))
      )
    }
    if (old.length === 0 || old.every(keep)) {
      await tx.update(ciRuns).set({ state: `success`, conclusion: `success`, completedAt: now }).where(eq(ciRuns.id, next.id))
    }
    return next.id
  })
  // A run that never planned (a broken file, or #EXP-2942 one that waited for
  // a runner to read it) is planned again from the file.
  const waited = old.find((job) => job.key === WAITING_JOB_KEY)
  // #EXP-2866: so is one whose file was read before the repository had secrets.
  const readAgain = old.some((job) => job.spec.secrets?.length > 0 && !job.spec.ownerRead) && (await keepsSecrets(run.repositoryId))
  if (waited || readAgain || (old.length === 0 && run.error)) {
    const [pr] = run.pullRequestId
      ? await db.select({ base: pullRequests.base }).from(pullRequests).where(eq(pullRequests.id, run.pullRequestId)).limit(1)
      : []
    const fork = old.some((job) => job.reason === `fork`) || (!waited && (await fromFork(run)))
    await db.delete(ciRuns).where(eq(ciRuns.id, runId))
    const result = await startRun({
      repositoryId: run.repositoryId,
      sha: run.sha,
      trigger: run.trigger as Trigger,
      ref: run.ref,
      pullRequestId: run.pullRequestId,
      base: pr?.base ?? null,
      fork,
      ...(waited?.spec.plan ?? {}),
      ...(readAgain && !waited ? { only: run.name } : {}),
      createdByUserId: args.userId,
      rerunOf: run.id,
      title: run.title,
    })
    if (!result.started) throw new TRPCError({ code: `PRECONDITION_FAILED`, message: `The pipeline file is gone` })
    return result.runId
  }
  await reportRun(runId, { all: true })
  await dispatchQueued({ teamId: run.teamId })
  return runId
}

/** Whether a pull request run's code is a fork's, asked of the forge: only a
 *  GitHub repository has any, and no answer = yes (planned, never run). */
async function fromFork(run: CiRun): Promise<boolean> {
  if (run.trigger !== `pull_request`) return false
  const repo = await loadRepo(run.repositoryId)
  if (!repo || repo.provider === `ecode`) return false
  const [pr] = run.pullRequestId ? await db.select({ number: pullRequests.number }).from(pullRequests).where(eq(pullRequests.id, run.pullRequestId)).limit(1) : []
  const forge = await forgeFor(forgeRepo(repo)).catch(() => null)
  const read = pr ? await forge?.readPullRequest(forgeRepo(repo), pr.number).catch(() => null) : null
  return read?.fork !== false
}

// ── the clock (the session watchdog, every minute) ──────────────────────

/** fixtures/runner.json `tick` over every open run: timeouts, lost runners,
 *  the queued-too-long flag; then dispatch whatever is ready or stale. */
export async function ciTick(now: Date = new Date(), scope: { teamId?: string } = {}): Promise<number> {
  await cancelStaleJobs(now, scope)
  for (const teamId of scope.teamId ? [scope.teamId] : await teamsWithQueuedJobs()) await markWaiting(teamId, now)
  // What runs first (a lost runner), then the oldest (its queue limit).
  const open = await db
    .select({ runId: ciJobs.runId })
    .from(ciJobs)
    .where(and(sql`${ciJobs.status} <> 'completed'`, eq(ciJobs.provider, OWN_CI), scope.teamId ? eq(ciJobs.teamId, scope.teamId) : undefined))
    .groupBy(ciJobs.runId)
    .orderBy(sql`bool_or(${ciJobs.status} = 'in_progress') DESC`, sql`min(${ciJobs.queuedAt}) ASC`)
    .limit(500)
  let moved = 0
  for (const { runId } of open) {
    const { changed } = await applyToRun(runId, `tick`, {}, now)
    moved += changed.length
    if (changed.length > 0) await reportRun(runId, { jobIds: changed })
  }
  await dispatchQueued(scope, now)
  planWaiting(scope.teamId)
  return moved
}

// ── reads ───────────────────────────────────────────────────────────────

export async function loadRunForMember(runId: string): Promise<CiRun> {
  const [run] = await db.select().from(ciRuns).where(eq(ciRuns.id, runId)).limit(1)
  if (!run) throw new TRPCError({ code: `NOT_FOUND`, message: `Run not found` })
  return run
}

export async function recentRuns(repositoryId: string, limit = 50): Promise<CiRun[]> {
  return db.select().from(ciRuns).where(eq(ciRuns.repositoryId, repositoryId)).orderBy(desc(ciRuns.createdAt)).limit(limit)
}
