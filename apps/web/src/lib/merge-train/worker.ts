// EXP-1709 (merge-train.json, epic #EXP-1704): THE MERGE TRAIN WORKER. It
// runs on the watchdog tick and on every lifecycle edge (a turn ending, a
// session ending, pr open/update, a checks change, a push), serialized per
// repository by an advisory lock, and applies the contract's pure half
// (`mergeStep`, `composeBatch`, `trainVerdict`, the texts and routing):
//   1. readiness + the 24 h clock for every live PR of the repo;
//   2. the repo's ONE live run: read the pipeline's report and the checks at
//      its head; green = fast-forward the base to the tested commit
//      (expected old sha; moved = recompose), close the PRs as landed and
//      apply `pr_merged`; red = retry the head once, then bisect by units
//      (#EXP-2787: fail fast, the suspects of its red checks last, never the
//      same units again);
//      conflicts bounce; 3 bounces / 24 h = held;
//   3. no live run: compose the next batch and dispatch the pipeline (a
//      repo without it lands directly, serialized: lone PRs and stack
//      bottoms through the forge's own merge, by the repo's method);
//   4. the queue positions (`Queued · 2nd`).
// Every outcome posts ONE waking `pr_merge` line (messages.ts). The train is
// the only merge, for every team and every repository (#EXP-1711).
import { redactUrlQueries } from "@/lib/ecode/redact-urls"
import { repoGithubId, repoInstallationId } from "@/lib/ecode/provider-config"
import { TRPCError } from "@trpc/server"
import { and, asc, desc, eq, gte, inArray, isNotNull, ne, notInArray, sql } from "drizzle-orm"
import { gatedChecks, isFailingCheck, requiredChecksState, trainChecksState } from "@exp/domain-contract/pr-checks"
import { gatingRows } from "@/lib/ci/mirror-names"
import type { RepositoryCiConfig } from "@exp/db-schema"
import { withRepoRequired } from "@/lib/ci/required"
import { defaultBranchProtected } from "@/lib/ecode/protection"
import {
  approvalStands,
  approvalMovedText,
  approvalUnreadText,
  baseChecks,
  composeBatch,
  MERGE_TRAIN_LIMITS,
  conflictText,
  driftCulprits,
  driftText,
  failingText,
  heldText,
  stuckText,
  mergeStep,
  mergeWait,
  mergedText,
  mergedNowText,
  mergedSideText,
  mergeNowFollowUp,
  mergeNowRefusal,
  NO_CHECKS_GRACE_MS,
  noChecksVerdict,
  trainQueue,
  trainRef,
  trainVerdict,
  trainSuspects,
  failFastRed,
  type TrainFailFastPolicy,
  bridgeRequired,
  passedOnRetry,
  trainDriftRed,
  trainMergeMethod,
  trainRetry,
  TRAIN_PIPELINE_CHECK,
  landRefusal,
  type HoldReason,
  type MergeEvent,
  type MergeOutcome,
  type MergeWait,
  type MergePr,
  type PrMergeState,
  type TeamMergeMode,
  type TrainCheck,
  type TrainChecksMode,
  type TrainDriftCheck,
  type TrainDriftPolicy,
  type TrainMergeMethod,
  type TrainRepoConfig,
  type TrainVerdict,
  type TrainPipelineUnit,
  type TrainUnit,
  HELD_WAKE,
} from "@exp/domain-contract/merge-train"
import { db, pool } from "@/db/connection"
import { ciJobs, ciRuns, commitChecks, mergeTrainEvents, mergeTrains, pullRequestChecks, pullRequests, repositories, sessions, sessionWatches, teams, users } from "@/db/schema"
import { ForgeError, forgeFor, type Forge, type ForgeRepo } from "@/lib/ecode/forge"
import { readBridgedChecks, readCommitChecks, TRAIN_REF_PREFIX } from "@/lib/merge-train/commit-checks"
import { confirmLanding } from "@/lib/merge-train/confirm"
import { cancelRunningAt, recordFlakes, retryFailedAt, retryForgeRunsAt } from "@/lib/merge-train/retry"
import {
  closedIssueIdentifiers,
  postAssistantBatch,
  postAssistantLine,
  postPrMerge,
} from "@/lib/merge-train/messages"
import { missingPrPictures, postedMissingPictures, postPicturesWait } from "@/lib/merge-train/pictures"
import { buildUnits, decideRun, passClock, queuePositions, subtreeIdle, subtreeWorking, type PlanRun } from "@/lib/merge-train/plan"
import { ciEnabled } from "@/lib/ci/enabled"
import { ownersOnlySince } from "@/lib/ci/owner-devices"
import { repositoryStanding, runnerStanding } from "@/lib/ci/standing"
import { WAITING_JOB_KEY } from "@/lib/ci/waiting-job"
import { isRepoDefaultBranch, LIVE_PR_STATES, loadRepoDefaultBranches } from "@/lib/pr-merge-guard"
import type { Tx } from "@/lib/sessions/tx"
import { generateTxId } from "@/lib/trpc"

/** #EXP-1711: `MERGE_TRAIN_BATCH_MAX` caps a batch below merge-train.json
 *  `limits.batchMax` (8); unset or invalid = the limit. */
export const MERGE_TRAIN_BATCH_MAX_ENV = `MERGE_TRAIN_BATCH_MAX`
export function mergeTrainBatchMax(): number {
  const value = Number.parseInt(process.env[MERGE_TRAIN_BATCH_MAX_ENV] ?? ``, 10)
  return Number.isFinite(value) && value >= 1 ? Math.min(value, MERGE_TRAIN_LIMITS.batchMax) : MERGE_TRAIN_LIMITS.batchMax
}
/** A run's report must arrive within this (else the run is an error). */
export const PIPELINE_REPORT_TIMEOUT_MS = 30 * 60_000
/** A run's checks must settle within this (else the run is an error). */
export const RUN_TIMEOUT_MS = 6 * 60 * 60_000
/** #EXP-1711: a pipeline error (not a red check, not a conflict): wait. */
export const PIPELINE_ERROR_BACKOFF_MS = 10 * 60_000
/** The forge refused a fast-forward (the App off the bypass list): wait. */
export const REFUSED_BACKOFF_MS = 30 * 60_000
/** #EXP-2942: a CI runner that did not answer is back by then, or shown away
 *  (and the queue waits for it without a clock). */
export const NO_RUNNER_BACKOFF_MS = 2 * 60_000

/** #EXP-2942: a live run that only waits for a CI runner is given up once the
 *  runners have been away this long (a restarted one is back sooner). */
export const RUNNER_AWAY_MS = 10 * 60_000

const LIVE_RUN_STATES = [`dispatching`, `testing`] as const
const PASSING = new Set([`success`, `neutral`, `skipped`])

type PrRow = typeof pullRequests.$inferSelect
type RunRow = typeof mergeTrains.$inferSelect
type RepoRow = Pick<
  typeof repositories.$inferSelect,
  `id` | `teamId` | `fullName` | `defaultBranch` | `defaultBranchOverride` | `provider`
> & { installationId: number | null; githubId?: number | null; ciConfig?: RepositoryCiConfig | null }

const backoff = new Map<string, number>()

/** #EXP-2377 (merge-train.json `mergeNowRules.followUps`): a red run's
 *  follow-up that yielded to a Merge now, per repository: it starts once no
 *  Merge now waits, instead of the queue recomposing the same red batch (on
 *  2026-12-16 two PRs red only together went red five times while Merge nows
 *  waited, the isolation that would bounce one never ran). In memory like
 *  `backoff`: a restart falls back to the queue. */
const yielded = new Map<string, { plan: PlanRun<string>; base: string; bisectOf: string | null; at: number }>()
/** A yielded follow-up older than this is dropped: the queue composes again. */
const YIELDED_TTL_MS = 3 * 60 * 60_000

function toMergePr(pr: PrRow): MergePr {
  return {
    state: pr.mergeState as PrMergeState,
    attempts: pr.mergeAttempts,
    queuedSince: pr.mergeQueuedSince?.toISOString() ?? null,
    holdReason: (pr.mergeHold as HoldReason | null) ?? null,
    mergeNow: pr.mergeNow,
  }
}

// #EXP-2170: the provider picks the forge (forgeFor): without it a hosted
// repo got GitHub's, whose reads 404, so its train never started a run.
function forgeRepo(repo: RepoRow): ForgeRepo {
  return { id: repo.id, fullName: repo.fullName, installationId: repo.installationId, githubId: repo.githubId ?? null, ...(repo.provider ? { provider: repo.provider } : {}) }
}

// ── one PR edge ──────────────────────────────────────────────────────────

export interface StepContext {
  base: string
  now: Date
  files?: string[]
  failing?: Array<{ name: string; detailsUrl?: string | null }>
  /** #EXP-2580 (merge-train.json `pipeline.drift`): red on drift alone: the
   *  bounce names what drifted, the landed PRs that change it, the command. */
  drift?: { labels: string[]; command: string; culprits: number[] }
  /** #EXP-2860: the head a Merge now was asked for (its event's `sha`). */
  forcedHead?: string | null
  /** #EXP-2860: a session's or an API key's Merge now (its event's `reason`). */
  forcedBySession?: boolean
  /** #EXP-2214: the commit a landing put on the base (the Landed history). */
  landedSha?: string | null
  /** Extra columns written with the step (merge_wait, the run id, …). */
  extra?: Partial<Pick<PrRow, `mergeWait` | `mergeTrainId` | `mergeHeadSha` | `mergePosition` | `mergeNowBy` | `mergeNowRed` | `mergeQueuedSince`>>
  /** The holder's words (`pr update {hold: true, note}`) for the held line. */
  holdNote?: string | null
}

export interface StepOutcome {
  post: MergeOutcome | null
  /** The starter's Assistant the PR's route reached (merged: the caller's
   *  batch line; held by the limits: already posted). */
  assistant: string | null
  state: PrMergeState
  holdReason: HoldReason | null
}

/** Apply ONE event to a PR inside `tx` (row locked by the caller or here),
 *  persist what changed and post its `pr_merge` line. */
export async function stepPullRequestInTx(
  tx: Tx,
  prId: string,
  event: MergeEvent,
  ctx: StepContext
): Promise<StepOutcome | null> {
  const [pr] = await tx.select().from(pullRequests).where(eq(pullRequests.id, prId)).limit(1).for(`update`)
  if (!pr) return null
  const before = toMergePr(pr)
  const { pr: after, post } = mergeStep(before, event)
  const leftTesting = before.state === `testing` && after.state !== `testing`
  const set: Partial<PrRow> = {}
  if (after.state !== before.state) set.mergeState = after.state
  if (after.attempts !== before.attempts) set.mergeAttempts = after.attempts
  if (after.holdReason !== before.holdReason) set.mergeHold = after.holdReason
  if (after.queuedSince !== before.queuedSince) set.mergeQueuedSince = after.queuedSince ? new Date(after.queuedSince) : null
  if (after.mergeNow !== before.mergeNow) set.mergeNow = after.mergeNow
  if (after.state === `queued` && before.state !== `queued` && before.state !== `testing`) set.mergeReadyAt = ctx.now
  if (after.state !== `queued`) set.mergePosition = null
  if (leftTesting) set.mergeTrainId = null
  for (const [key, value] of Object.entries(ctx.extra ?? {})) {
    if ((pr as Record<string, unknown>)[key] !== value) (set as Record<string, unknown>)[key] = value
  }
  // A bounce is a train verdict, not a readiness wait: the pill reads the state.
  if (post === `conflict` || post === `failing`) set.mergeWait = null
  if (after.state === `held` || after.state === `merged`) set.mergeWait = null
  // #ERR-40: a value the row already has is no change. Every write is a synced
  // update (the trigger stamps `updated_at`), and a pass steps every live PR:
  // clearing an empty `mergePosition` rewrote each waiting PR every ~25 s.
  for (const key of Object.keys(set) as Array<keyof PrRow>) if (set[key] === pr[key]) delete set[key]
  if (Object.keys(set).length > 0) {
    await generateTxId(tx)
    await tx.update(pullRequests).set(set).where(eq(pullRequests.id, pr.id))
  }
  await recordTrainEvent(tx, pr, before, after, event, post, ctx)
  let assistant: string | null = null
  if (post) {
    // #FEED-293: a Merge now's merged line names who forced it and what was red.
    const forcedBy = post === `merged` && before.mergeNow && pr.mergeNowBy ? await userName(tx, pr.mergeNowBy) : null
    const text =
      post === `merged`
        ? forcedBy
          ? mergedNowText(pr.number, ctx.base, forcedBy, pr.mergeNowRed ?? [])
          : await mergedLine(tx, pr, ctx.base)
        : post === `conflict`
          ? conflictText(pr.number, ctx.base, ctx.files ?? [], after.attempts)
          : post === `failing`
            ? ctx.drift
              ? driftText(pr.number, ctx.base, ctx.drift.labels, ctx.drift.command, ctx.drift.culprits, after.attempts)
              : failingText(pr.number, ctx.failing ?? [], after.attempts)
            : heldText(pr.number, after.holdReason ?? `person`, ctx.holdNote ?? null)
    const routed = await postPrMerge(tx, pr, post, text, after.holdReason)
    assistant = routed.assistant
    // merge-train.json HELD WAKE: what no live session takes is the Assistant's.
    if (post !== `merged` && assistant) {
      const limits = after.holdReason === `person` ? null : after.holdReason
      const line = !routed.woke ? `${text} ${HELD_WAKE.orphan}` : limits ? stuckText(pr.number, limits) : null
      if (line) await postAssistantLine(tx, assistant, pr, post, line)
    }
  }
  return { post, assistant, state: after.state, holdReason: after.holdReason }
}

/** #EXP-2214 (ci-page.json MERGE QUEUE TAB): the queue's history row of
 *  one PR edge: a landing, a bounce (failing: its red checks and the job to
 *  open; conflict: its files), a hold, a Merge now, a Resume. Other edges
 *  (readiness, requeues) write nothing. */
async function recordTrainEvent(
  tx: Tx,
  pr: PrRow,
  before: MergePr,
  after: MergePr,
  event: MergeEvent,
  post: MergeOutcome | null,
  ctx: StepContext
): Promise<void> {
  const kind =
    post === `merged`
      ? `landed`
      : post === `failing` || post === `conflict` || post === `held`
        ? post
        : event.type === `merge_now`
          ? `merge_now`
          : event.type === `resume` && before.state === `held`
            ? `resumed`
            : null
  if (!kind) return
  const trainId = pr.mergeTrainId
  const checks = kind === `failing` ? [...new Set((ctx.failing ?? []).map((check) => check.name))] : []
  let ciJobId: string | null = null
  let jobUrl: string | null = null
  if (checks.length > 0 && trainId) {
    // The first red check's job in a run of this train: ours by its check
    // name, a GitHub job by its name (the check GitHub reports).
    const jobs = await tx
      .select({ id: ciJobs.id, check: ciJobs.check, provider: ciJobs.provider, externalUrl: ciJobs.externalUrl, conclusion: ciJobs.conclusion })
      .from(ciJobs)
      .innerJoin(ciRuns, eq(ciRuns.id, ciJobs.runId))
      .where(and(eq(ciRuns.mergeTrainId, trainId), inArray(ciJobs.check, checks)))
    const job = jobs.find((j) => j.conclusion !== null && j.conclusion !== `success`) ?? jobs[0]
    if (job) {
      ciJobId = job.id
      jobUrl = job.provider === `github` ? job.externalUrl : null
    }
    if (!job) jobUrl = (ctx.failing ?? []).find((check) => check.detailsUrl)?.detailsUrl ?? null
  }
  await tx.insert(mergeTrainEvents).values({
    teamId: pr.teamId,
    repositoryId: pr.repositoryId,
    pullRequestId: pr.id,
    mergeTrainId: trainId,
    kind,
    base: pr.base,
    attempt: after.attempts,
    reason: kind === `held` ? (after.holdReason ?? null) : kind === `merge_now` && ctx.forcedBySession ? `session` : null,
    checks,
    ciJobId,
    jobUrl,
    files: kind === `conflict` ? (ctx.files ?? []).slice(0, 50) : [],
    sha: kind === `landed` ? (ctx.landedSha ?? null) : kind === `merge_now` ? (ctx.forcedHead ?? null) : null,
    byUserId: kind === `merge_now` ? (ctx.extra?.mergeNowBy ?? null) : null,
  })
}

/** #EXP-2385 (merge-train.json `texts` merged_side): a PR that landed on a
 *  branch that is no development branch of its repo and that no live PR of
 *  the repo takes anywhere says its change is not on the repo's branch. */
async function mergedLine(tx: Tx, pr: PrRow, base: string): Promise<string> {
  const [repo] = await tx
    .select({
      teamId: repositories.teamId,
      fullName: repositories.fullName,
      defaultBranch: repositories.defaultBranch,
      defaultBranchOverride: repositories.defaultBranchOverride,
    })
    .from(repositories)
    .where(eq(repositories.id, pr.repositoryId))
    .limit(1)
  if (!repo) return mergedText([pr.number], base)
  const target = repo.defaultBranchOverride ?? repo.defaultBranch
  if (!target || base === target) return mergedText([pr.number], base)
  const defaults = await loadRepoDefaultBranches(tx, { teamId: repo.teamId, repoFullName: repo.fullName })
  if (isRepoDefaultBranch(defaults, base)) return mergedText([pr.number], base)
  const [onward] = await tx
    .select({ id: pullRequests.id })
    .from(pullRequests)
    .where(
      and(
        eq(pullRequests.repositoryId, pr.repositoryId),
        eq(pullRequests.head, base),
        inArray(pullRequests.state, [...LIVE_PR_STATES])
      )
    )
    .limit(1)
  return onward ? mergedText([pr.number], base) : mergedSideText([pr.number], base, target)
}

async function userName(tx: Tx, userId: string): Promise<string> {
  const [user] = await tx.select({ name: users.name, email: users.email }).from(users).where(eq(users.id, userId)).limit(1)
  return user?.name || user?.email || `a person`
}

function stepPullRequest(prId: string, event: MergeEvent, ctx: StepContext): Promise<StepOutcome | null> {
  return db.transaction((tx) => stepPullRequestInTx(tx, prId, event, ctx))
}

// ── readiness ────────────────────────────────────────────────────────────

/** #FEED-388 (merge-train.json `holders` closeWatchers): per PR, the
 *  sessions waiting on its close (a `pr_closed` watch: their own End parked
 *  them on it, or `pr:N:closed`). They wait for the merge, so they never
 *  hold it. */
async function closeWatchersOf(prIds: readonly string[]): Promise<Map<string, string[]>> {
  const out = new Map<string, string[]>()
  if (prIds.length === 0) return out
  const rows = await db
    .select({ subjectId: sessionWatches.subjectId, sessionId: sessionWatches.sessionId })
    .from(sessionWatches)
    .where(and(eq(sessionWatches.kind, `pr_closed`), inArray(sessionWatches.subjectId, [...prIds]), isNotNull(sessionWatches.sessionId)))
  for (const row of rows) {
    if (!row.subjectId || !row.sessionId) continue
    out.set(row.subjectId, [...(out.get(row.subjectId) ?? []), row.sessionId])
  }
  return out
}

/** #FEED-400 (merge-train.json `holders` `prBases`): the repo's live PRs,
 *  head branch → base, so a descendant delivering through its own PR into
 *  another base never holds its ancestor's PR. */
async function livePrBases(repositoryId: string): Promise<Record<string, string>> {
  const rows = await db
    .select({ head: pullRequests.head, base: pullRequests.base })
    .from(pullRequests)
    .where(and(eq(pullRequests.repositoryId, repositoryId), inArray(pullRequests.state, [...LIVE_PR_STATES]), ne(pullRequests.mergeState, `merged`)))
  return Object.fromEntries(rows.map((row) => [row.head, row.base]))
}

/** #FEED-415: when a check ran, for the retarget rule (`baseChecks`). A job
 *  its `paths` skip never starts: it counts from when the run settled it.
 *  The row's own `createdAt` is no answer there: a re-run at the same head
 *  updates the row, so it stays older than the retarget and the PR waited
 *  `checks` until a push, with every check green. */
function checkRanAt(row: { startedAt: Date | null; completedAt: Date | null; createdAt: Date }): Date {
  return row.startedAt ?? row.completedAt ?? row.createdAt
}

type ReadinessInputs = Awaited<ReturnType<typeof readinessInputs>>

async function readinessInputs(prs: PrRow[], repo: RepoRow, forge: Forge) {
  const roots = [...new Set(prs.flatMap((pr) => (pr.rootSessionId ? [pr.rootSessionId] : [])))]
  const tree =
    roots.length === 0
      ? []
      : await db
          .select({
            id: sessions.id,
            parentId: sessions.parentId,
            status: sessions.status,
            busy: sessions.busy,
            background: sessions.background,
            rootId: sessions.rootId,
            branch: sessions.branch,
            baseBranch: sessions.baseBranch,
          })
          .from(sessions)
          .where(inArray(sessions.rootId, roots))
  const closeWatchers = await closeWatchersOf(prs.flatMap((pr) => (pr.sessionId ? [pr.id] : [])))
  const prBases = tree.length === 0 ? {} : await livePrBases(repo.id)
  const modes = new Map<string, TeamMergeMode>()
  for (const teamId of new Set(prs.map((pr) => pr.teamId))) {
    const [team] = await db.select({ mode: teams.mergeMode }).from(teams).where(eq(teams.id, teamId)).limit(1)
    modes.set(teamId, (team?.mode as TeamMergeMode | undefined) ?? `auto`)
  }
  // #EXP-3000 (merge-train.json `approval`): an approval is for one commit.
  // An unreadable head keeps it here: `startRun` reads it again.
  const approved = new Set<string>()
  for (const pr of prs) {
    if (modes.get(pr.teamId) !== `approval` || !pr.mergeApprovedHead) continue
    const live = await forge.readPullRequest(forgeRepo(repo), pr.number).catch(() => null)
    if (approvalStands({ approvedHead: pr.mergeApprovedHead, head: live?.headSha ?? pr.mergeApprovedHead })) approved.add(pr.id)
  }
  // #FEED-221: the base's required names, per base; unreadable = none known
  // (the rows' flags decide, and nothing is held for missing CI).
  const required = new Map<string, string[]>()
  for (const base of new Set(prs.map((pr) => pr.base))) {
    required.set(base, withRepoRequired(repo.ciConfig, await forge.requiredChecks(forgeRepo(repo), base).catch(() => [])))
  }
  // #EXP-1711: readiness reads the GATED checks (required when the base
  // names any), never an informational leg.
  const ids = prs.map((pr) => pr.id)
  const rows =
    ids.length === 0
      ? []
      : await db
          .select({
            pullRequestId: pullRequestChecks.pullRequestId,
            name: pullRequestChecks.name,
            status: pullRequestChecks.status,
            conclusion: pullRequestChecks.conclusion,
            required: pullRequestChecks.required,
            startedAt: pullRequestChecks.startedAt,
            completedAt: pullRequestChecks.completedAt,
            createdAt: pullRequestChecks.createdAt,
          })
          .from(pullRequestChecks)
          .where(inArray(pullRequestChecks.pullRequestId, ids))
  const checks = new Map<string, typeof rows>()
  for (const row of rows) checks.set(row.pullRequestId, [...(checks.get(row.pullRequestId) ?? []), row])
  // #FEED-307 (`baseChecks`): what those rows say about the base as it is now
  // (a retarget voids the required runs before it). `reported` = CI ran.
  const reported = new Set<string>()
  for (const pr of prs) {
    const based = baseChecks({
      required: required.get(pr.base) ?? [],
      baseChangedAt: pr.mergeBaseChangedAt?.toISOString() ?? null,
      checks: (checks.get(pr.id) ?? []).map((row) => ({ name: row.name, startedAt: checkRanAt(row).toISOString(), row })),
    })
    checks.set(pr.id, based.counted.map((check) => check.row))
    if (based.reported) reported.add(pr.id)
  }
  // #FEED-307: the PRs based on a live PR of the repo, or on one that landed
  // and whose retarget is still to come (a closed parent is no stack).
  const parentIds = [...new Set(prs.flatMap((pr) => (pr.basePullRequestId ? [pr.basePullRequestId] : [])))]
  const parents =
    parentIds.length === 0
      ? []
      : await db
          .select({ id: pullRequests.id })
          .from(pullRequests)
          .where(
            and(
              inArray(pullRequests.id, parentIds),
              eq(pullRequests.repositoryId, repo.id),
              ne(pullRequests.state, `closed`)
            )
          )
  const stackParents = new Set(parents.map((parent) => parent.id))
  const stacked = new Set(prs.flatMap((pr) => (pr.basePullRequestId && stackParents.has(pr.basePullRequestId) ? [pr.id] : [])))
  // #EXP-1862 (merge-train.json `gating`): our own CI's checks of these PRs
  // are informational unless the repo names them required.
  const own =
    ids.length === 0
      ? []
      : await db
          .selectDistinct({ pullRequestId: ciRuns.pullRequestId, check: ciJobs.check })
          .from(ciJobs)
          .innerJoin(ciRuns, eq(ciRuns.id, ciJobs.runId))
          // #EXP-2172: GitHub Actions jobs are not ours.
          .where(and(inArray(ciRuns.pullRequestId, ids), eq(ciRuns.provider, `exponential`)))
  const informational = new Map<string, string[]>()
  for (const row of own) {
    if (!row.pullRequestId) continue
    informational.set(row.pullRequestId, [...(informational.get(row.pullRequestId) ?? []), row.check])
  }
  // #FEED-282: the repo reports CI on its PRs (any check row on another
  // PR of it in the last two weeks): a fresh PR without rows waits for them.
  const bare = prs.some((pr) => pr.state === `open` && !reported.has(pr.id))
  const [seen] = !bare
    ? []
    : await db
        .select({ id: pullRequestChecks.id })
        .from(pullRequestChecks)
        .innerJoin(pullRequests, eq(pullRequests.id, pullRequestChecks.pullRequestId))
        .where(and(eq(pullRequests.repositoryId, repo.id), sql`${pullRequests.createdAt} > now() - interval '14 days'`))
        .limit(1)
  return { tree, closeWatchers, prBases, modes, approved, checks, reported, stacked, required, informational, ciSeen: seen !== undefined }
}

function waitOf(
  pr: PrRow,
  { tree, closeWatchers, prBases, modes, approved, checks, stacked, required, informational }: ReadinessInputs,
  missingPictures: readonly string[] = []
): MergeWait | null {
  const rows = checks.get(pr.id) ?? []
  const names = required.get(pr.base) ?? []
  return mergeWait({
    draft: pr.state === `draft`,
    checksState:
      rows.length > 0 || names.length > 0
        ? trainChecksState(gatingRows(rows, names), names, informational.get(pr.id) ?? [])
        : pr.checksState,
    subtreeIdle: subtreeIdle(
      pr.sessionId,
      pr.head,
      tree.filter((s) => s.rootId === pr.rootSessionId),
      closeWatchers.get(pr.id) ?? [],
      prBases
    ),
    mode: modes.get(pr.teamId) ?? `auto`,
    approved: approved.has(pr.id),
    stacked: stacked.has(pr.id),
    withStack: pr.mergeWithStack,
    missingPictures,
  })
}

/** #FEED-221 (merge-train.json `noChecks`): a PR with no check runs at its
 *  head where the base expects some. → the hold it takes, else null. */
async function noChecksHold(
  repo: RepoRow,
  pr: PrRow,
  inputs: ReadinessInputs,
  forge: Forge,
  now: Date
): Promise<`no_checks` | `conflict` | `wait` | null> {
  if (inputs.reported.has(pr.id) || pr.state !== `open` || pr.mergeNow) return null
  const expected = (inputs.required.get(pr.base)?.length ?? 0) > 0
  // #FEED-282: no required names but CI on the repo: wait out the grace.
  // #EXP-2090: a repo whose CI is new has no other PR reporting it; only a
  // PR the forge touched within the grace is worth the read of its head.
  const fresh = now.getTime() - (pr.providerUpdatedAt ?? pr.createdAt).getTime() < NO_CHECKS_GRACE_MS
  if (!expected && !inputs.ciSeen && !fresh) return null
  const live = await forge.readPullRequest(forgeRepo(repo), pr.number).catch(() => null)
  if (!live) return null
  const since = live.updatedAt ?? pr.createdAt
  const ageMs = now.getTime() - since.getTime()
  // The runs the forge shows at this head, their rows not written yet.
  const headRuns =
    !expected && !inputs.ciSeen && ageMs < NO_CHECKS_GRACE_MS && live.headSha
      ? ((await forge.checksAt(forgeRepo(repo), live.headSha).catch(() => null))?.length ?? 0) > 0
      : false
  const verdict = noChecksVerdict({
    expected,
    ciSeen: inputs.ciSeen,
    headRuns,
    mergeable: live.mergeable ?? null,
    ageMs,
  })
  // `wait` with required names = the names already read pending (waitOf);
  // without, only this rule makes the PR wait.
  return verdict === `wait` ? (expected ? null : `wait`) : verdict
}

/** #FEED-401: when each draft PR was last re-read on its forge. */
const draftReads = new Map<string, number>()
const DRAFT_REREAD_MS = 5 * 60_000

/** #FEED-401: a draft readied on the forge whose delivery never reached us
 *  (a lost webhook, a polling instance) is ready here too: our row follows
 *  the forge, read at most every few minutes per PR. → still a draft. */
async function stillDraft(repo: RepoRow, pr: PrRow, forge: Forge, now: Date): Promise<boolean> {
  const last = draftReads.get(pr.id)
  if (last !== undefined && now.getTime() - last < DRAFT_REREAD_MS) return true
  draftReads.set(pr.id, now.getTime())
  const live = await forge.readPullRequest(forgeRepo(repo), pr.number).catch(() => null)
  if (!live || live.state !== `open` || live.merged || live.draft) return true
  const { applyPullRequestDraft } = await import(`@/lib/integrations/pr-sync`)
  await applyPullRequestDraft({ pullRequestId: pr.id, draft: false })
  draftReads.delete(pr.id)
  return false
}

/** #EXP-2942 (merge-train.json NO RUNNER ONLINE): which of `prs` can go on only
 *  with one of the team's CI runners: every PR of a hosted repository (a
 *  runner composes its train), else one whose own CI run at its newest head
 *  holds a gating job that its paths did not skip. With no required names
 *  that job gates a train only where our CI also runs on trains: a
 *  repository whose CI never did says so with its first one (`pollRun`). */
async function needRunner(repo: RepoRow, prs: readonly PrRow[], requiredOf: (base: string) => readonly string[]): Promise<Set<string>> {
  if (repo.provider === `ecode`) return new Set(prs.map((pr) => pr.id))
  if (prs.length === 0 || !ciEnabled({ provider: repo.provider, ciConfig: repo.ciConfig ?? null })) return new Set()
  const jobs = await db
    .select({ pullRequestId: ciRuns.pullRequestId, sha: ciRuns.sha, check: ciJobs.check, conclusion: ciJobs.conclusion })
    .from(ciJobs)
    .innerJoin(ciRuns, eq(ciRuns.id, ciJobs.runId))
    .where(and(inArray(ciRuns.pullRequestId, prs.map((pr) => pr.id)), eq(ciRuns.provider, `exponential`), eq(ciRuns.trigger, `pull_request`)))
    .orderBy(desc(ciRuns.number))
  const [onTrains] = await db
    .select({ id: ciRuns.id })
    .from(ciRuns)
    .where(and(eq(ciRuns.repositoryId, repo.id), eq(ciRuns.provider, `exponential`), eq(ciRuns.trigger, `merge_train`)))
    .limit(1)
  const needs = new Set<string>()
  for (const pr of prs) {
    const mine = jobs.filter((job) => job.pullRequestId === pr.id)
    const names = requiredOf(pr.base)
    if (mine.some((job) => job.sha === mine[0]!.sha && job.conclusion !== `skipped` && (names.length === 0 ? onTrains !== undefined : names.includes(job.check)))) needs.add(pr.id)
  }
  return needs
}

/** `merge_wait` of a PR that waits for a CI runner: any of the team's, or
 *  (#EXP-2866) an owner's while others are online. */
type RunnerWait = `runner` | `owner`
const waitsRunner = (pr: PrRow) => pr.mergeWait === `runner` || pr.mergeWait === `owner`
async function runnerWait(repo: RepoRow, now: Date): Promise<RunnerWait> {
  const standing = await repositoryStanding(repo, now)
  return standing.state === `away` && standing.owner ? `owner` : `runner`
}

/** The PRs that wait for a CI runner now; empty while one is online or the
 *  team never set one up. A Merge now off a hosted repository is untested. */
async function runnerWaits(repo: RepoRow, prs: readonly PrRow[], inputs: ReadinessInputs, now: Date): Promise<{ away: Set<string>; as: RunnerWait }> {
  if (prs.length === 0) return { away: new Set(), as: `runner` }
  const standing = repo.provider === `ecode` ? await repositoryStanding(repo, now) : await runnerStanding(repo.teamId, now)
  if (standing.state !== `away`) return { away: new Set(), as: `runner` }
  const waits = await needRunner(repo, prs, (base) => inputs.required.get(base) ?? [])
  for (const pr of prs) {
    if (pr.mergeNow && repo.provider !== `ecode`) waits.delete(pr.id)
    // A train it rode was given up for want of a runner (a Merge now that is
    // tested too: the press itself cleared the wait).
    if (pr.mergeState === `queued` && waitsRunner(pr)) waits.add(pr.id)
  }
  return { away: waits, as: standing.owner ? `owner` : `runner` }
}

/** Its 24 h clock stands still while it waits for a runner; written twice a
 *  day at most (#ERR-40: every write is a synced update). */
const heldClock = (pr: PrRow, now: Date) =>
  pr.mergeQueuedSince && now.getTime() - pr.mergeQueuedSince.getTime() > (MERGE_TRAIN_LIMITS.hours / 2) * 3_600_000 ? { mergeQueuedSince: now } : {}

async function readiness(repo: RepoRow, prs: PrRow[], forge: Forge, now: Date): Promise<void> {
  for (const pr of prs) {
    if (pr.state === `draft` && !(await stillDraft(repo, pr, forge, now))) pr.state = `open`
  }
  const inputs = await readinessInputs(prs, repo, forge)
  const { away, as } = await runnerWaits(repo, prs, inputs, now)
  const at = now.toISOString()
  for (const pr of prs) {
    const base = pr.base
    const state = pr.mergeState as PrMergeState
    if (state === `conflict` || state === `failing`) {
      if (pr.mergeWait === null) {
        // A train bounce re-queues only once the head moved (a push the
        // webhook may have missed: a polling instance gets none).
        if (pr.mergeHeadSha) {
          const live = await forge.readPullRequest(forgeRepo(repo), pr.number).catch(() => null)
          if (live?.headSha && live.headSha !== pr.mergeHeadSha) {
            await stepPullRequest(pr.id, { type: `push` }, { base, now })
            pr.mergeState = `checks`
          }
        }
        // #EXP-1711: a conflict the train never tested (no head it ran: a
        // row from before the train, when the forge's `mergeable` set it) is no bounce:
        // readiness re-reads it, so the train composes it and either lands
        // it or bounces it with its files to the agent.
        const untested = state === `conflict` && !pr.mergeHeadSha
        if (pr.mergeState !== `checks` && !untested) {
          await stepPullRequest(pr.id, { type: `tick`, now: at }, { base, now })
          continue
        }
      }
    }
    // #FEED-221: CI showed up on a head held for having none.
    if (pr.mergeState === `held` && inputs.reported.has(pr.id)) {
      const released = await stepPullRequest(pr.id, { type: `checks_appeared` }, { base, now })
      if (released) pr.mergeState = released.state
    }
    if (pr.mergeState !== `testing` && pr.mergeState !== `held`) {
      const hold = pr.mergeState === `draft` ? null : await noChecksHold(repo, pr, inputs, forge, now)
      if (hold && hold !== `wait`) {
        await stepPullRequest(pr.id, { type: `forge_hold`, reason: hold }, { base, now })
        continue
      }
      let wait = hold === `wait` ? `checks` : waitOf(pr, inputs)
      // #EXP-2631: the picture rule reads the diff only once nothing earlier
      // holds the PR (a Merge now skips it like every wait but a draft).
      const missing =
        !pr.mergeNow && (wait === null || wait === `approval` || wait === `stack`)
          ? await missingPrPictures(forge, forgeRepo(repo), pr)
          : []
      if (missing.length > 0) wait = waitOf(pr, inputs, missing)
      // #EXP-3000: a queued PR pushed since its approval gives up its place,
      // also while its opener works.
      if (pr.mergeState === `queued` && wait === `session` && !pr.mergeNow && inputs.modes.get(pr.teamId) === `approval` && !inputs.approved.has(pr.id)) wait = `approval`
      // A queued PR stays queued through its opener's work: no `session` pill.
      // #FEED-293: a Merge now waits for no check (only a draft stops it).
      const ready = (pr.mergeState === `queued` && wait === `session`) || (pr.mergeNow && wait !== `draft`) ? null : wait
      // #FEED-314: a queued PR the forge refused keeps saying so until a
      // run composes it again (`train_start` clears it).
      // #EXP-2942: one that needs a CI runner says so while none is online.
      const shown = ready === null && away.has(pr.id) ? as : ready === null && pr.mergeState === `queued` && pr.mergeWait === `forge` ? `forge` : ready
      const stands = shown === `runner` || shown === `owner` || (shown === `checks` && away.has(pr.id))
      await stepPullRequest(pr.id, { type: `readiness`, wait, at }, { base, now, extra: { mergeWait: shown, ...(stands ? heldClock(pr, now) : {}) } })
      if (wait === `pictures`) await db.transaction((tx) => postPicturesWait(tx, pr, missing))
      if (stands) continue
    }
    await stepPullRequest(pr.id, { type: `tick`, now: at }, { base, now })
  }
}

// ── runs ─────────────────────────────────────────────────────────────────

async function loadPrs(ids: string[]): Promise<Map<string, PrRow>> {
  if (ids.length === 0) return new Map()
  const rows = await db.select().from(pullRequests).where(inArray(pullRequests.id, ids))
  return new Map(rows.map((row) => [row.id, row]))
}

/** #EXP-2334: runs finished in this pass, per repository: their refs go at
 *  the pass's end (`releaseFinished`). */
const finished = new Map<string, Set<string>>()

async function finishRun(run: RunRow, state: string, extra: Partial<RunRow> = {}): Promise<void> {
  // #EXP-2191: a forge's or device's error never stores a URL's query.
  const error = extra.error ? { error: redactUrlQueries(extra.error) } : {}
  await db
    .update(mergeTrains)
    .set({ state, finishedAt: new Date(), ...extra, ...error })
    .where(eq(mergeTrains.id, run.id))
  const ids = finished.get(run.repositoryId) ?? new Set<string>()
  ids.add(run.id)
  finished.set(run.repositoryId, ids)
}

/** #EXP-2334: a GitHub train's `exp-train/<id>` branch is deleted once its
 *  run is over (landed, red, cancelled, an error); a run still live (a
 *  bisect's next half is a NEW run) keeps its own. Best effort: a ref left
 *  behind is the backlog sweep's (scripts/sweep-train-refs.ts). */
async function releaseFinished(repo: RepoRow, forge: Forge): Promise<void> {
  const ids = finished.get(repo.id)
  finished.delete(repo.id)
  if (!ids || !forge.releasePipeline) return
  for (const id of ids) {
    await forge.releasePipeline(forgeRepo(repo), id).catch((err: unknown) =>
      console.error(`[merge-train] ${repo.fullName}: deleting ${TRAIN_REF_PREFIX}${id} failed`, err)
    )
  }
}

async function requeue(ids: string[], base: string, now: Date, wait?: `forge` | RunnerWait): Promise<void> {
  for (const id of ids) await stepPullRequest(id, { type: `train_requeued` }, { base, now, ...(wait ? { extra: { mergeWait: wait } } : {}) })
}

/** #FEED-212: a landing the forge refused or never confirmed: its PRs back to
 *  the queue with the attempt counted (never closed, never merged), the rest
 *  of the run re-queued, the run an error. */
async function unland(run: RunRow, ids: string[], rest: string[], now: Date, error: string): Promise<void> {
  for (const id of ids) await stepPullRequest(id, { type: `train_unlanded` }, { base: run.base, now })
  await requeue(rest.filter((id) => !ids.includes(id)), run.base, now)
  await finishRun(run, `error`, { error })
}

/** Units whose members a push, a hold or a close pulled out of `runId`. */
function pulled(units: string[][], prs: Map<string, PrRow>, runId: string | null): boolean {
  return units.some((unit) =>
    unit.some((id) => {
      const pr = prs.get(id)
      if (!pr || pr.mergeState !== `testing` || !(LIVE_PR_STATES as readonly string[]).includes(pr.state)) return true
      return runId !== null && pr.mergeTrainId !== runId
    })
  )
}

/** The required checks at the train commit that make it red. */
function failingAt(checks: TrainCheck[], required: string[]): Array<{ name: string; detailsUrl: string | null }> {
  const latest = new Map(checks.map((c) => [c.name, c]))
  return required.flatMap((name) => {
    const c = latest.get(name)
    return c && c.status === `completed` && !PASSING.has(c.conclusion ?? ``) ? [{ name, detailsUrl: null }] : []
  })
}

/** #EXP-2580: the gated checks that make a run red (no required names =
 *  every check of the run but the pipeline's own result). */
function failingNames(checks: TrainCheck[], required: string[]): string[] {
  if (required.length > 0) return failingAt(checks, required).map((c) => c.name)
  const latest = new Map(checks.map((c) => [c.name, c]))
  return [...latest.values()]
    .filter((c) => c.name !== TRAIN_PIPELINE_CHECK && c.status === `completed` && !PASSING.has(c.conclusion ?? ``))
    .map((c) => c.name)
}

/** #EXP-2580 (`pipeline.drift`): every check red at the head (newest per
 *  name, completed, not passing), the aggregates and our result included. */
function redNames(checks: TrainCheck[]): string[] {
  const latest = new Map(checks.map((c) => [c.name, c]))
  return [...latest.values()].filter((c) => c.status === `completed` && !PASSING.has(c.conclusion ?? ``)).map((c) => c.name)
}

/** The base's `.exponential/merge-train.json` (null = none), by repo + base
 *  sha. Throws when the forge cannot read it or it is no JSON. */
const trainConfigs = new Map<string, Partial<TrainRepoConfig> | null>()

async function trainConfigAt(forge: Forge, fr: ForgeRepo, baseSha: string): Promise<Partial<TrainRepoConfig> | null> {
  const key = `${fr.id}:${baseSha}`
  if (trainConfigs.has(key)) return trainConfigs.get(key)!
  const text = await forge.readFile(fr, `.exponential/merge-train.json`, baseSha)
  const config = text ? (JSON.parse(text) as Partial<TrainRepoConfig> | null) : null
  if (trainConfigs.size > 200) trainConfigs.clear()
  trainConfigs.set(key, config)
  return config
}

/** #FEED-318 (`pipeline.mergeMethods`): how PRs land on `base`, as the file
 *  at `baseSha` says. Never throws: an unreadable rule is an error the
 *  caller lands nothing on (a squash in its place cannot be undone). */
async function mergeMethodAt(
  forge: Forge,
  fr: ForgeRepo,
  baseSha: string,
  base: string
): Promise<{ method: TrainMergeMethod } | { error: string; noRunner: boolean }> {
  try {
    return { method: trainMergeMethod(await trainConfigAt(forge, fr, baseSha), base) }
  } catch (err) {
    return {
      error: `.exponential/merge-train.json at ${base}: ${err instanceof Error ? err.message : String(err)}`,
      noRunner: err instanceof ForgeError && err.reason === `runner`,
    }
  }
}

/** #EXP-2580: the base's `drift` policy. */
async function driftPolicy(forge: Forge, fr: ForgeRepo, baseSha: string): Promise<TrainDriftPolicy | null> {
  // Unreadable = no drift policy: every red is a real red, as before.
  return (await trainConfigAt(forge, fr, baseSha).catch(() => null))?.drift ?? null
}

/** #EXP-2787: the base's `failFast` policy (unreadable = none: wait for
 *  the gates, bisect, as before). */
async function failFastPolicy(forge: Forge, fr: ForgeRepo, baseSha: string): Promise<TrainFailFastPolicy | null> {
  return (await trainConfigAt(forge, fr, baseSha).catch(() => null))?.failFast ?? null
}

/** #EXP-2787 (`pipeline.failFast`): the red checks that make a run red, as
 *  the bounce names them: every red check at the head but the aggregates
 *  and the pipeline's own result (the gates alone when that leaves none),
 *  each with its link (`commit_checks.details_url`). */
async function failingChecks(
  repositoryId: string,
  head: string,
  checks: TrainCheck[],
  required: string[],
  policy: TrainFailFastPolicy | null
): Promise<Array<{ name: string; detailsUrl: string | null }>> {
  const skip = new Set(policy?.aggregates ?? [])
  const names = policy ? failFastRed(checks, required, policy).filter((name) => !skip.has(name)) : []
  if (names.length === 0) return failingAt(checks, required)
  const links = await db
    .select({ name: commitChecks.name, detailsUrl: commitChecks.detailsUrl })
    .from(commitChecks)
    .where(and(eq(commitChecks.repositoryId, repositoryId), eq(commitChecks.sha, head), inArray(commitChecks.name, names)))
    .catch(() => [])
  return names.map((name) => ({ name, detailsUrl: links.find((l) => l.name === name)?.detailsUrl ?? null }))
}

/** #EXP-2787 (`pipeline.failFast.suspects`): the units of a red run its red
 *  checks point at (null = no attribution: bisect). */
async function runSuspects(
  forge: Forge,
  fr: ForgeRepo,
  composed: number[][],
  checks: TrainCheck[],
  required: string[],
  policy: TrainFailFastPolicy | null
): Promise<number[][] | null> {
  if (!policy?.checks?.length || composed.length < 2) return null
  const units: Array<{ prs: number[]; files: string[] }> = []
  for (const prs of composed) {
    const files: string[] = []
    for (const number of prs) {
      const read = await Promise.resolve()
        .then(() => forge.files(fr, number))
        .catch(() => null)
      // A diff we cannot read could be the culprit: no attribution.
      if (!read) return null
      files.push(...read.map((f) => f.path))
    }
    units.push({ prs, files })
  }
  return trainSuspects(failFastRed(checks, required, policy), policy, units)
}

/** #EXP-2580 (`pipeline.drift.culprits`): the PRs that landed on `base` in
 *  the train's window and changed what the drift checks compare. */
async function landedDriftCulprits(repo: RepoRow, forge: Forge, base: string, drift: TrainDriftCheck[], exclude: Set<string>, now: Date): Promise<number[]> {
  const since = new Date(now.getTime() - MERGE_TRAIN_LIMITS.hours * 3_600_000)
  const landed = await db
    .select({ id: pullRequests.id, number: pullRequests.number })
    .from(pullRequests)
    .where(and(eq(pullRequests.repositoryId, repo.id), eq(pullRequests.base, base), isNotNull(pullRequests.mergedAt), gte(pullRequests.mergedAt, since)))
    .orderBy(asc(pullRequests.mergedAt))
    .limit(20)
  const withFiles: Array<{ number: number; files: string[] }> = []
  for (const pr of landed) {
    if (exclude.has(pr.id)) continue
    const files = await Promise.resolve()
      .then(() => forge.files(forgeRepo(repo), pr.number))
      .catch(() => [])
    withFiles.push({ number: pr.number, files: files.map((f) => f.path) })
  }
  return driftCulprits(drift, withFiles)
}

/** Train heads whose own-CI run is settled (started, or the pipeline does
 *  not fire on `merge_train`): not asked again by this process. */
const ownTrainRuns = new Set<string>()

/** #EXP-2377: a GitHub repo's train ref gets our CI's `merge_train` run from
 *  the worker, not from a push webhook (the App's push deliveries never
 *  planned one). Retried each poll while no runner is online, so a required
 *  `ecode …` check waits for the desktop runner instead of never coming. */
async function startOwnTrainRun(repo: RepoRow, trainId: string, head: string): Promise<void> {
  const key = `${repo.id}:${head}`
  if (ownTrainRuns.has(key)) return
  const [existing] = await db
    .select({ id: ciRuns.id })
    .from(ciRuns)
    .where(and(eq(ciRuns.repositoryId, repo.id), eq(ciRuns.sha, head), eq(ciRuns.trigger, `merge_train`), eq(ciRuns.provider, `exponential`)))
    .limit(1)
  if (existing) {
    ownTrainRuns.add(key)
    return
  }
  const { startRun } = await import(`@/lib/ci/runs`)
  const result = await startRun({ repositoryId: repo.id, sha: head, trigger: `merge_train`, ref: `${TRAIN_REF_PREFIX}${trainId}` }).catch((err) => {
    console.warn(`[merge-train] ${repo.fullName}: our CI's merge_train run did not start`, err)
    return null
  })
  if (result && (result.started || result.reason !== `no_runner`)) ownTrainRuns.add(key)
}

/** #EXP-2534: a bridged run's GitHub side: the target (keyed by the hosted
 *  row, with the mirror's credentials), its forge and its required names
 *  for the run's base (null = unreadable). */
async function bridgeOf(repo: RepoRow, run: RunRow, target: string, runIds: readonly string[]) {
  const { bridgeTarget } = await import(`@/lib/ci/train-bridge`)
  const fr = await bridgeTarget(repo.id, target)
  const forge = await forgeFor(fr)
  // No credential = no read of the target's rules: no verdict (never "none required").
  const required = fr.token ? await forge.requiredChecks(fr, run.base).catch(() => null) : null
  // #EXP-2866: what counts there are the runs this train started.
  const only = { branch: trainRef(run.id), runIds }
  return { target: fr, forge, required, only }
}

/** #EXP-2942: whether what still holds run at `head` is only the wait for a CI
 *  runner, and the team's have been away for `RUNNER_AWAY_MS`: every open
 *  gating check is one of our own jobs that nobody can take. */
async function waitsForRunner(repo: RepoRow, head: string, checks: TrainCheck[], required: readonly string[], now: Date): Promise<boolean> {
  const standing = await repositoryStanding(repo, now)
  if (standing.state !== `away` || (standing.since && now.getTime() - standing.since.getTime() < RUNNER_AWAY_MS)) return false
  // #EXP-2866: with another runner of the team online, only the jobs that
  // wait for an owner's device.
  const others = (await runnerStanding(repo.teamId, now)).state === `online`
  const forOwners = others ? new Set(await (await import(`@/lib/ci/runs`)).jobsWithSecrets(repo.teamId)) : null
  const all = await db
    .select({ id: ciJobs.id, key: ciJobs.key, check: ciJobs.check })
    .from(ciJobs)
    .innerJoin(ciRuns, eq(ciRuns.id, ciJobs.runId))
    .where(and(eq(ciRuns.repositoryId, repo.id), eq(ciRuns.sha, head), eq(ciRuns.trigger, `merge_train`), eq(ciRuns.provider, `exponential`), eq(ciJobs.status, `queued`)))
  const queued = all.filter((job) => !forOwners || job.key === WAITING_JOB_KEY || forOwners.has(job.id))
  if (queued.length === 0) return false
  // A run that could not be planned yet: its checks have no names.
  const unplanned = queued.some((job) => job.key === WAITING_JOB_KEY)
  const ours = new Set(queued.map((job) => job.check))
  const open = checks.filter((check) => check.status !== `completed` && (required.length === 0 || required.includes(check.name))).map((check) => check.name)
  const missing = required.filter((name) => !checks.some((check) => check.name === name))
  if (missing.length > 0 && !unplanned) return false
  return open.length + missing.length > 0 && open.every((name) => ours.has(name))
}

async function trainHasRun(trainId: string): Promise<boolean> {
  const [row] = await db.select({ id: ciRuns.id }).from(ciRuns).where(eq(ciRuns.mergeTrainId, trainId)).limit(1)
  return row !== undefined
}

async function pollRun(repo: RepoRow, run: RunRow, forge: Forge, now: Date): Promise<boolean> {
  const fr = forgeRepo(repo)
  const units = run.units
  const pendingIds = run.pending.flat(2)
  const prs = await loadPrs([...units.flat(), ...pendingIds])
  if (pulled(units, prs, run.id)) {
    // merge-train.json: a pushed or held unit is pulled from its run; the
    // worker recomposes without it.
    const still = [...units.flat(), ...pendingIds].filter((id) => prs.get(id)?.mergeState === `testing`)
    await requeue(still, run.base, now)
    await finishRun(run, `cancelled`, { error: `a unit left the run (push, hold or close)` })
    return false
  }
  // #EXP-2866: a train is composed under the rule in force: one older than
  // it is composed again. Asked now, and again as the base moves.
  const since = repo.provider === `ecode` ? await ownersOnlySince(repo.id) : null
  if (since && run.createdAt < since) {
    await requeue([...units.flat(), ...pendingIds], run.base, now)
    await finishRun(run, `cancelled`, { error: `composed again: this repository's jobs run on a team owner's device` })
    return false
  }
  const report = await forge.readPipeline(fr, run.id, run.runRef)
  if (!report.outcome) {
    // #EXP-2795: a compose whose process is gone is picked up again (its
    // device job lives on); one still beating may take longer than the report.
    const age = now.getTime() - run.createdAt.getTime()
    const lost = report.composing === `lost`
    if (lost && age <= RUN_TIMEOUT_MS && (await forge.resumePipeline?.(fr, run.id, run.runRef))) return true
    if (report.finished || lost || age > (report.composing ? RUN_TIMEOUT_MS : PIPELINE_REPORT_TIMEOUT_MS)) {
      await requeue([...units.flat(), ...pendingIds], run.base, now)
      await finishRun(run, `error`, { error: report.finished ? `the pipeline finished without a report` : lost ? `the compose was lost with its server process` : `no report in time` })
      return false
    }
    return true
  }
  let outcome = report.outcome
  // #FEED-318: a merge commit was asked and the engine squashed (a device
  // from before the method): the tree is right, the history is not.
  const riding = outcome.error ? [] : outcome.units.filter((unit) => unit.outcome === `composed`)
  // #EXP-2942: a hosted base's file is read by a CI runner. One that is away
  // says nothing about this run: it goes on, and ends only once it is read.
  let unread: string | null = null
  if (riding.length > 0) {
    const asked = await mergeMethodAt(forge, fr, outcome.base_sha, run.base)
    if (`error` in asked && asked.noRunner) unread = asked.error
    else if (`error` in asked) outcome = { ...outcome, error: asked.error }
    else if (riding.some((unit) => (unit.method ?? `squash`) !== asked.method)) {
      outcome = { ...outcome, error: `${run.base} takes a ${asked.method} commit but the composing engine made another: update the device that runs the team's repository jobs` }
    }
  }
  if (outcome.head && run.testedSha !== outcome.head) {
    await db.update(mergeTrains).set({ testedSha: outcome.head, state: `testing` }).where(eq(mergeTrains.id, run.id))
  }
  const dispatched = outcome.checks === `dispatched` && !!outcome.head
  if (dispatched && repo.provider === `github`) await startOwnTrainRun(repo, run.id, outcome.head!)
  // #EXP-2534 (`pipeline.mirrorBridge`): a hosted train also ran on its
  // GitHub mirror: the target's required names for the base gate it too, and
  // the checks of the runs it started there are read through the target.
  const bridged = dispatched && report.bridge ? await bridgeOf(repo, run, report.bridge, report.bridgeRuns ?? []) : null
  const checks = !dispatched
    ? []
    : bridged
      ? ((await readBridgedChecks(bridged.forge, bridged.target, outcome.head!, { want: bridged.required ?? [], only: bridged.only })) ?? [])
      : ((await readCommitChecks(forge, fr, outcome.head!)) ?? [])
  // #FEED-221: unreadable is no verdict (an empty list would read as green).
  const ownRequired = dispatched ? await forge.requiredChecks(fr, run.base).catch(() => null) : []
  const forgeRequired = ownRequired && (!bridged || bridged.required) ? bridgeRequired(ownRequired, bridged?.required ?? []) : null
  if (!forgeRequired) {
    // #FEED-314: but never forever: the run's timeout still applies.
    if (now.getTime() - run.createdAt.getTime() <= RUN_TIMEOUT_MS) return true
    await requeue([...units.flat(), ...pendingIds], run.base, now)
    backoff.set(repo.id, now.getTime() + PIPELINE_ERROR_BACKOFF_MS)
    await finishRun(run, `error`, { error: `the required checks of ${run.base} were unreadable until the run timed out` })
    return false
  }
  // #EXP-1617: the repo's own required checks gate the train too.
  const required = withRepoRequired(repo.ciConfig, forgeRequired)
  // #EXP-2787 (merge-train.json `pipeline.failFast`): one red check ends
  // the run; the gate that rolls it up is not awaited.
  const policy = dispatched && !unread ? await failFastPolicy(forge, fr, outcome.base_sha) : null
  const verdict = trainVerdict({ outcome, checks, required, failFast: policy })
  // #FEED-340: no required names = every check of the run gates: green only
  // once the forge says every started suite finished (a job waiting on
  // `needs` has no check yet).
  const settles = bridged ? { forge: bridged.forge, target: bridged.target } : { forge, target: fr }
  if (verdict.state === `green` && dispatched && required.length === 0 && settles.forge.checksSettled) {
    const settled = await settles.forge.checksSettled(settles.target, outcome.head!, bridged?.only).catch(() => null)
    if (settled !== true) verdict.state = `pending`
  }
  if (verdict.state === `pending` && dispatched && (await waitsForRunner(repo, outcome.head!, checks, required, now))) {
    // #EXP-2942: it would hold the queue until its timeout. Its PRs that need
    // a runner wait outside the batches; the others go on without them.
    const ids = [...units.flat(), ...pendingIds]
    const needs = await needRunner(repo, ids.flatMap((id) => prs.get(id) ?? []), () => required)
    const as = await runnerWait(repo, now)
    for (const id of ids) await requeue([id], run.base, now, needs.size === 0 || needs.has(id) ? as : undefined)
    await finishRun(run, `cancelled`, { error: as === `owner` ? `no CI runner of a team owner is online or switched on` : `no CI runner of the team is online or switched on` })
    return false
  }
  if (verdict.state === `pending` && dispatched && !bridged && repo.provider === `ecode` && checks.length === 0 && !(await trainHasRun(run.id))) {
    // #EXP-2942: its run waited for a runner and then had nothing to run (the
    // file fires on no train, or CI was switched off): composed again, the
    // train says so itself.
    await requeue([...units.flat(), ...pendingIds], run.base, now)
    await finishRun(run, `cancelled`, { error: `the train's CI run had nothing to run` })
    return false
  }
  if (verdict.state === `pending`) {
    if (now.getTime() - run.createdAt.getTime() <= RUN_TIMEOUT_MS) return true
    verdict.state = `error`
  }
  if (unread) {
    // Nothing lands, bounces or splits on a rule nobody read.
    if (now.getTime() - run.createdAt.getTime() <= RUN_TIMEOUT_MS) return true
    outcome = { ...outcome, error: unread }
    Object.assign(verdict, trainVerdict({ outcome, checks, required, failFast: null }))
  }
  // #EXP-2580 (merge-train.json `pipeline.drift`): red only on checks of a
  // committed output the compose cannot regenerate (the eDE goldens) = drift
  // between the units: no same-head retry, one unit per run, a bounce that
  // names the PR it drifts with.
  const drift = verdict.state === `red` && dispatched ? trainDriftRed(redNames(checks), await driftPolicy(forge, fr, outcome.base_sha)) : null
  // #EXP-2580 (merge-train.json `pipeline.retry`): a red run re-runs its
  // failed jobs once on the same head; what passes then is a flake.
  const retry = trainRetry({
    verdict: verdict.state,
    checks: outcome.checks,
    retriedAt: run.retriedAt?.getTime() ?? null,
    now: now.getTime(),
    drift: drift !== null,
    failFast: policy !== null,
    split: run.bisectOf !== null || units.length > 1,
  })
  if (retry === `wait`) return true
  if (retry === `retry`) {
    // #EXP-2787: a lone unit's early red retries once its run is over (a
    // forge re-runs only a finished run); a split decides at once instead.
    if (verdict.early) return true
    const failing = failingNames(checks, required)
    let started = await retryFailedAt(repo.id, outcome.head!, failing)
    // #EXP-2787: a bridged train's GitHub runs have no row here: retry them
    // on the mirror (before, nothing re-ran and the same units ran again).
    if (bridged?.forge.retryFailedRunsAt) {
      const target = bridged
      started += await retryForgeRunsAt(repo.id, outcome.head!, failing, () => target.forge.retryFailedRunsAt!(target.target, outcome.head!, target.only))
    }
    if (started > 0) {
      await db.update(mergeTrains).set({ retriedAt: now, retryFailing: failing }).where(eq(mergeTrains.id, run.id))
      return true
    }
  }
  if (verdict.early) {
    // #EXP-2787: red is decided; what still runs at the head is waste.
    const target = bridged ?? (forge.cancelRunsAt ? { forge, target: fr, only: undefined } : null)
    await cancelRunningAt(repo.id, outcome.head!, target?.forge.cancelRunsAt ? () => target.forge.cancelRunsAt!(target.target, outcome.head!, target.only) : null)
  }
  if (run.retriedAt && (verdict.state === `green` || verdict.state === `red`)) {
    const flakes = passedOnRetry(run.retryFailing ?? [], checks)
    if (flakes.length > 0) await recordFlakes(run, outcome.head!, flakes, now)
  }
  const byNumber = new Map([...prs.values()].map((pr) => [pr.number, pr.id]))
  const unitOf = (numbers: number[]): string[] | null => {
    const ids = numbers.map((n) => byNumber.get(n))
    if (ids.some((id) => !id)) return null
    return units.find((unit) => unit.length === ids.length && unit.every((id, i) => id === ids[i])) ?? null
  }
  // #EXP-2787: red never runs the same units again: it bisects, isolates
  // the suspects of its red checks, or bounces.
  const plan: PlanRun<string> = { units, attempt: run.attempt, bisect: run.bisectOf !== null, pending: run.pending }
  const suspected = verdict.state === `red` && drift === null ? await runSuspects(forge, fr, verdict.composed, checks, required, policy) : null
  const suspects = suspected?.flatMap((numbers) => {
    const unit = unitOf(numbers)
    return unit ? [unit] : []
  })
  const decision = decideRun(plan, verdict, unitOf, drift !== null, suspects ?? null)
  if (!decision) return true
  const conflicts: Record<string, string[]> = {}
  for (const c of decision.conflicts) {
    for (const id of c.unit) {
      conflicts[String(prs.get(id)?.number ?? id)] = c.files
      // #EXP-1711: only an unlanded sibling of this batch is in the way:
      // back to the queue, no bounce, no post; it composes after it lands.
      if (c.against === `batch`) await requeue([id], run.base, now)
      else await stepPullRequest(id, { type: `train_conflict` }, { base: run.base, now, files: c.files })
    }
  }
  const failing = decision.failing.length > 0 ? await failingChecks(repo.id, outcome.head!, checks, required, policy) : []
  for (const unit of decision.failing) {
    const drifted = drift
      ? {
          labels: drift.map((c) => c.label),
          command: [...new Set(drift.map((c) => c.command))].join(` && `),
          culprits: await landedDriftCulprits(repo, forge, run.base, drift, new Set(unit), now),
        }
      : undefined
    for (const id of unit) await stepPullRequest(id, { type: `train_failing` }, { base: run.base, now, failing, ...(drifted ? { drift: drifted } : {}) })
  }
  await requeue(decision.requeue.flat(), run.base, now)
  if (decision.land.length > 0) {
    const landed = await land(repo, run, decision.land, outcome.head!, forge, now, { verdict, checks: outcome.checks })
    if (!landed) return false
  }
  const state = verdict.state === `green` ? `landed` : verdict.state
  // #EXP-1711: a pipeline error (infra: a fetch, a resolver) keeps its
  // message and backs the repository off, so a broken compose never re-runs
  // every pass.
  if (state === `error`) {
    console.error(`[merge-train] ${repo.fullName}: pipeline error: ${outcome.error ?? `the run timed out`}`)
    backoff.set(repo.id, now.getTime() + PIPELINE_ERROR_BACKOFF_MS)
  }
  await finishRun(run, state, {
    conflicts: Object.keys(conflicts).length > 0 ? conflicts : null,
    ...(state === `error` ? { error: (outcome.error ?? `the run timed out`).slice(0, 2000) } : {}),
  })
  if (decision.next) {
    // #FEED-293 (merge-train.json `mergeNowRules.followUps`): a queued Merge
    // now goes before this run's next bisect half or isolation run: their units
    // re-queue (attempts kept) and the pass picks the Merge now.
    const yields = mergeNowFollowUp({ followUp: true, mergeNowQueued: await mergeNowQueued(repo.id), runIsMergeNow: run.untested })
    if (yields === `merge_now`) {
      await requeue([...decision.next.units.flat(), ...decision.next.pending.flat(2)], run.base, now)
      // #EXP-2377: the plan goes on after the Merge now (`yieldedPlan`).
      yielded.set(repo.id, { plan: decision.next, base: run.base, bisectOf: decision.next.bisect ? run.id : null, at: now.getTime() })
      return false
    }
    await startRun(repo, forge, decision.next, { base: run.base, bisectOf: decision.next.bisect ? run.id : null, now })
    return true
  }
  return false
}

/** #FEED-293: a Merge now waits in this repository's queue. */
async function mergeNowQueued(repositoryId: string): Promise<boolean> {
  const [row] = await db
    .select({ id: pullRequests.id })
    .from(pullRequests)
    .where(
      and(
        eq(pullRequests.repositoryId, repositoryId),
        eq(pullRequests.mergeNow, true),
        eq(pullRequests.mergeState, `queued`),
        inArray(pullRequests.state, [...LIVE_PR_STATES])
      )
    )
    .limit(1)
  return row !== undefined
}

/** Fast-forward the base to the tested commit, then close and apply every
 *  landed PR. False = not landed (moved: recompose; refused: back off). */
async function land(
  repo: RepoRow,
  run: RunRow,
  units: string[][],
  head: string,
  forge: Forge,
  now: Date,
  tested: { verdict: Pick<TrainVerdict, `state` | `head`>; checks: TrainChecksMode }
): Promise<boolean> {
  const fr = forgeRepo(repo)
  const ids = units.flat()
  const rest = [...run.units.flat(), ...run.pending.flat(2)]
  // A head pushed since the run composed it never lands from it.
  for (const id of ids) {
    const pr = (await loadPrs([id])).get(id)
    const live = pr ? await forge.readPullRequest(fr, pr.number).catch(() => null) : null
    // #FEED-283/#FEED-284: held or drafted since the verdict: the run is
    // cancelled, the PR keeps its hold (or waits as a draft), never lands.
    if (pr && live && live.state === `open` && live.headSha === run.heads[id] && !(await stillLandable(id, run.id, live))) {
      await requeue(rest.filter((other) => other !== id), run.base, now)
      await finishRun(run, `cancelled`, { error: `#${pr.number} was held or made a draft before landing` })
      return false
    }
    // #EXP-3000: the team asks for approvals since this run began.
    if (pr && live && live.state === `open` && live.headSha === run.heads[id] && (await unapproved([{ pr, head: live.headSha }]))) {
      await db.update(pullRequests).set({ mergeNow: false }).where(eq(pullRequests.id, id))
      await requeue(rest, run.base, now)
      await finishRun(run, `cancelled`, { error: `#${pr.number} is not approved at this commit` })
      return false
    }
    if (!pr || !live || live.state !== `open` || live.headSha !== run.heads[id]) {
      if (pr) await stepPullRequest(id, { type: `push` }, { base: run.base, now })
      await requeue(rest.filter((other) => other !== id), run.base, now)
      await finishRun(run, `cancelled`, { error: `#${pr?.number ?? `?`} moved before landing` })
      return false
    }
  }
  if (!run.baseSha) return false
  // #EXP-1711: a last check: the base landed while this run tested. The
  // next pass moves the units onto the live base (`repairStranded`).
  if (await baseLandedUnder(repo, run.base, rest)) {
    await requeue(rest, run.base, now)
    await finishRun(run, `cancelled`, { error: `${run.base} already landed: nothing lands onto it` })
    return false
  }
  // #FEED-212: a head equal to the base composed nothing (an empty squash):
  // fast-forwarding onto itself "succeeds" and lands nothing.
  if (head === run.baseSha) {
    // #FEED-222: nothing composed because an earlier run already landed
    // these heads (its confirmation read missed it): they landed there.
    const heads = new Map(ids.flatMap((id) => (run.heads[id] ? [[id, run.heads[id]!] as const] : [])))
    const earlier = await landedEarlier(repo, run.base, heads, forge, now)
    for (const [sha, landedIds] of earlier) await landPullRequests(repo, landedIds, run.base, sha, forge, now)
    const done = new Set([...earlier.values()].flat())
    if (ids.every((id) => done.has(id))) return true
    console.error(`[merge-train] ${repo.fullName}: run ${run.id} composed nothing onto ${run.base}`)
    const left = (list: string[]) => list.filter((id) => !done.has(id))
    await unland(run, left(ids), left(rest), now, `the train head is ${run.base} itself: nothing to land`)
    return false
  }
  // #EXP-2595 (merge-train.json `pipeline.landGuard`): the invariant, read
  // last: never land without a green run on the composed head.
  const lone = run.units.length === 1 && run.units[0]!.length === 1 ? (await loadPrs(ids)).get(ids[0]!) : undefined
  const proven = tested.checks === `proven` && !!lone && ids.length === 1 && !(await bridgedRepo(repo)) && (await provenHead(lone, run.heads[lone.id] ?? ``))
  const refusal = landRefusal({
    verdict: tested.verdict.state,
    verdictHead: tested.verdict.head,
    head,
    checks: tested.checks,
    mode: run.untested ? `untested` : `test`,
    proven,
  })
  if (refusal) {
    console.error(`[merge-train] ${repo.fullName}: run ${run.id} never lands: ${refusal}`)
    backoff.set(repo.id, now.getTime() + PIPELINE_ERROR_BACKOFF_MS)
    await requeue(rest, run.base, now)
    await finishRun(run, `error`, { error: `not landed: ${refusal}` })
    return false
  }
  const ff = await forge.fastForward(fr, { branch: run.base, from: run.baseSha, to: head, composedAt: run.createdAt })
  if (!ff.ok) {
    if (ff.reason === `moved`) {
      await requeue(rest, run.base, now)
      await finishRun(run, `cancelled`, { error: `${run.base} moved: recompose` })
      return false
    }
    backoff.set(repo.id, now.getTime() + REFUSED_BACKOFF_MS)
    console.error(`[merge-train] ${repo.fullName}: fast-forward of ${run.base} refused: ${ff.message}`)
    await unland(run, ids, rest, now, ff.message)
    return false
  }
  // #FEED-212: reported only once the base holds the landed commit.
  if (!(await confirmLanding(forge, fr, { base: run.base, from: run.baseSha, landed: head }))) {
    console.error(`[merge-train] ${repo.fullName}: ${run.base} does not hold ${head} after the fast-forward`)
    await unland(run, ids, rest, now, `${run.base} does not hold ${head} after the fast-forward`)
    return false
  }
  await landPullRequests(repo, ids, run.base, head, forge, now)
  return true
}

/** #FEED-222: whether `base` holds an earlier run's tested commit. A
 *  settled answer (its run finished a while ago) is remembered: the tick
 *  never asks the forge about it again. */
const holdsCache = new Map<string, boolean>()
const SETTLED_MS = 5 * 60_000
async function baseHolds(repo: RepoRow, forge: Forge, base: string, sha: string, finishedAt: Date | null, now: Date): Promise<boolean> {
  const key = `${repo.id}:${base}:${sha}`
  const known = holdsCache.get(key)
  if (known !== undefined) return known
  const holds = (await forge.branchContains(forgeRepo(repo), base, sha).catch(() => null)) === true
  if (finishedAt && now.getTime() - finishedAt.getTime() > SETTLED_MS) holdsCache.set(key, holds)
  return holds
}

/** #FEED-222: the PRs of `heads` (id → its head) an earlier unconfirmed run
 *  of `base` already landed: that run tested the same head and the base
 *  holds its tested commit. → that commit → its PR ids. */
async function landedEarlier(
  repo: RepoRow,
  base: string,
  heads: Map<string, string>,
  forge: Forge,
  now: Date
): Promise<Map<string, string[]>> {
  const found = new Map<string, string[]>()
  if (heads.size === 0) return found
  const earlier = await db
    .select({ testedSha: mergeTrains.testedSha, baseSha: mergeTrains.baseSha, heads: mergeTrains.heads, finishedAt: mergeTrains.finishedAt })
    .from(mergeTrains)
    .where(
      and(
        eq(mergeTrains.repositoryId, repo.id),
        eq(mergeTrains.base, base),
        eq(mergeTrains.state, `error`),
        isNotNull(mergeTrains.testedSha)
      )
    )
    .orderBy(desc(mergeTrains.createdAt))
    .limit(50)
  for (const [id, head] of heads) {
    for (const prior of earlier) {
      const sha = prior.testedSha!
      if (sha === prior.baseSha || prior.heads[id] !== head) continue
      if (!(await baseHolds(repo, forge, base, sha, prior.finishedAt, now))) continue
      found.set(sha, [...(found.get(sha) ?? []), id])
      break
    }
  }
  return found
}

/** #FEED-222 (merge-train.json `landed_earlier`): a live PR whose exact head
 *  an unconfirmed run already landed is merged here, before a batch composes
 *  it again (onto the moved base it would read as a conflict, or compose
 *  nothing). #EXP-2438: a PR a re-run is testing again counts too (the
 *  compare lagged past the landing pass, which composed the re-run): the
 *  first pass that sees the base hold it merges it, never the re-run's
 *  pipeline 20 minutes later; the re-run, pulled, is cancelled. */
async function landEarlierLandings(repo: RepoRow, prs: PrRow[], forge: Forge, now: Date): Promise<void> {
  const candidates = prs.filter((pr) => pr.mergeHeadSha && pr.state === `open`)
  for (const base of new Set(candidates.map((pr) => pr.base))) {
    const heads = new Map(candidates.filter((pr) => pr.base === base).map((pr) => [pr.id, pr.mergeHeadSha!]))
    for (const [sha, ids] of await landedEarlier(repo, base, heads, forge, now)) {
      // A head pushed since is new work: it never lands from the old commit.
      const still: string[] = []
      for (const id of ids) {
        const pr = candidates.find((c) => c.id === id)!
        const live = await forge.readPullRequest(forgeRepo(repo), pr.number).catch(() => null)
        if (live?.state === `open` && live.headSha === pr.mergeHeadSha) still.push(id)
      }
      if (still.length > 0) await landPullRequests(repo, still, base, sha, forge, now, true, { type: `landed_earlier` })
    }
  }
}

/** The landing of PRs whose commits are on `base` as `sha`: pr_merged (the
 *  issues' merge automation via applyLandedInTx), the PR's merged line, the
 *  forge's Closed with a comment, then ONE Assistant line for the batch. */
async function landPullRequests(
  repo: RepoRow,
  ids: string[],
  base: string,
  sha: string | null,
  forge: Forge,
  now: Date,
  closeOnForge = true,
  event: MergeEvent = { type: `train_landed` }
): Promise<void> {
  const { applyPullRequestMerged } = await import(`@/lib/integrations/pr-sync`)
  const batch: Array<{ id: string; number: number; assistant: string | null; issues: string[] }> = []
  // Every PR is merged in Exponential BEFORE the forge closes any: a
  // stack's close (or its branch going) must find the rows above merged.
  for (const id of ids) {
    await applyPullRequestMerged({ pullRequestId: id, mergedAt: now, base, actorUserId: null, trainLanding: true })
    const result = await db.transaction(async (tx) => {
      const step = await stepPullRequestInTx(tx, id, event, { base, now, landedSha: sha })
      const [pr] = await tx.select({ number: pullRequests.number }).from(pullRequests).where(eq(pullRequests.id, id)).limit(1)
      return { step, number: pr?.number ?? 0, issues: await closedIssueIdentifiers(tx, id) }
    })
    batch.push({ id, number: result.number, assistant: result.step?.assistant ?? null, issues: result.issues })
  }
  if (closeOnForge && sha) {
    for (const pr of batch) {
      await forge.closeAsLanded(forgeRepo(repo), { number: pr.number, sha, base }).catch((err) => {
        console.error(`[merge-train] closing ${repo.fullName}#${pr.number} as landed failed`, err)
      })
    }
  }
  await db.transaction((tx) => postAssistantBatch(tx, batch, base))
}

/** #FEED-283/#FEED-284 (merge-train.json `landing`): the last gate before
 *  any landing reaches the forge, read fresh: the PR is still `testing` in
 *  `runId` (a person's Hold, a push or a close took it out), open (not a
 *  draft) here and no draft on the forge. */
async function stillLandable(id: string, runId: string, live: { draft: boolean } | null): Promise<boolean> {
  if (!live || live.draft) return false
  const [row] = await db
    .select({ mergeState: pullRequests.mergeState, mergeTrainId: pullRequests.mergeTrainId, state: pullRequests.state, mergeHold: pullRequests.mergeHold })
    .from(pullRequests)
    .where(eq(pullRequests.id, id))
    .limit(1)
  return !!row && row.mergeState === `testing` && row.mergeTrainId === runId && row.state === `open` && row.mergeHold === null
}

/** A hosted repo mirrored to GitHub (`pipeline.mirrorBridge`): its PR
 *  checks are only ours, so a lone unit is never `proven` there. */
async function bridgedRepo(repo: RepoRow): Promise<boolean> {
  if (repo.provider !== `ecode`) return false
  const { mirrorTargetOf } = await import(`@/lib/ci/train-bridge`)
  return (await mirrorTargetOf(repo.id)) !== null
}

/** The required checks of a PR's head all green, on the base it has now
 *  (a lone unit's tested_sha). */
async function provenHead(pr: PrRow, head: string): Promise<boolean> {
  const rows = await db
    .select({ required: pullRequestChecks.required, status: pullRequestChecks.status, conclusion: pullRequestChecks.conclusion, headSha: pullRequestChecks.headSha, startedAt: pullRequestChecks.startedAt, completedAt: pullRequestChecks.completedAt, createdAt: pullRequestChecks.createdAt })
    .from(pullRequestChecks)
    .where(eq(pullRequestChecks.pullRequestId, pr.id))
  const required = rows.filter((r) => r.required && r.headSha === head)
  // #FEED-307: a run from before a retarget proves nothing on the new base.
  const changed = pr.mergeBaseChangedAt
  if (changed && required.some((r) => checkRanAt(r) < changed)) return false
  return required.length > 0 && required.every((r) => r.status === `completed` && PASSING.has(r.conclusion ?? ``))
}

/** #EXP-2860: every required check of the PR's base is green at `head`
 *  (unreadable names = red; none named = `none`). A stack's member is read
 *  against the base the stack lands on. A protected repository's Merge now from a
 *  session needs it, when it asks and when the PR rides. */
async function requiredGreen(repo: RepoRow, forge: Forge, pr: Pick<PrRow, `id` | `base` | `mergeBaseChangedAt`>, head: string | null): Promise<`green` | `red` | `none`> {
  const names = await forge.requiredChecks(forgeRepo(repo), pr.base).catch(() => null)
  if (!names || !head) return `red`
  const rows = await db.select().from(pullRequestChecks).where(and(eq(pullRequestChecks.pullRequestId, pr.id), eq(pullRequestChecks.headSha, head)))
  const since = pr.mergeBaseChangedAt
  const required = withRepoRequired(repo.ciConfig, names)
  // None required: nothing proves green.
  if (required.length === 0) return `none`
  const counted = rows.filter((row) => !since || checkRanAt(row) >= since)
  return requiredChecksState(counted, required) === `success` ? `green` : `red`
}

/** The head the PR's latest Merge now was asked for (null = unread then). */
async function forcedHeadOf(pullRequestId: string): Promise<string | null> {
  const [event] = await db
    .select({ sha: mergeTrainEvents.sha })
    .from(mergeTrainEvents)
    .where(and(eq(mergeTrainEvents.pullRequestId, pullRequestId), eq(mergeTrainEvents.kind, `merge_now`)))
    .orderBy(desc(mergeTrainEvents.createdAt))
    .limit(1)
  return event?.sha ?? null
}

/** #EXP-3000 (merge-train.json `approval`): a member needs an approval and
 *  has none for the head about to be composed or landed. A Merge now needs
 *  none for the commit it was asked for. */
async function unapproved(members: Array<{ pr: PrRow; head: string | null }>): Promise<boolean> {
  const modes = await db
    .select({ id: teams.id })
    .from(teams)
    .where(and(inArray(teams.id, [...new Set(members.map(({ pr }) => pr.teamId))]), eq(teams.mergeMode, `approval`)))
  const needs = new Set(modes.map((team) => team.id))
  for (const { pr, head } of members) {
    if (!needs.has(pr.teamId) || approvalStands({ approvedHead: pr.mergeApprovedHead, head })) continue
    if (!pr.mergeNow || !approvalStands({ approvedHead: await forcedHeadOf(pr.id), head })) return true
  }
  return false
}

async function startRun(
  repo: RepoRow,
  forge: Forge,
  plan: PlanRun<string>,
  opts: { base: string; bisectOf: string | null; now: Date; mergeNow?: boolean }
): Promise<void> {
  const fr = forgeRepo(repo)
  const { now, base } = opts
  const prs = await loadPrs([...plan.units.flat(), ...plan.pending.flat(2)])
  const units: string[][] = []
  const pipelineUnits: TrainPipelineUnit[] = []
  const heads: Record<string, string> = {}
  for (const unit of plan.units) {
    const members = unit.map((id) => prs.get(id))
    const ok = members.every(
      (pr) => pr && (pr.mergeState === `queued` || pr.mergeState === `testing`) && pr.state === `open`
    )
    const reads = ok ? await Promise.all(members.map((pr) => forge.readPullRequest(fr, pr!.number).catch(() => null))) : []
    if (!ok || reads.some((r) => !r || r.state !== `open` || r.draft || !r.headSha)) {
      // Not ready any more (a push, a hold, a close): back to readiness.
      // #FEED-314: never silently.
      const why = !ok
        ? `left the queue`
        : reads.some((r) => !r)
          ? `unreadable on the forge`
          : reads.some((r) => r!.state !== `open`)
            ? `not open on the forge`
            : reads.some((r) => r!.draft)
              ? `a draft on the forge`
              : `no head on the forge`
      console.warn(`[merge-train] ${repo.fullName}: skipped ${members.map((pr) => `#${pr?.number ?? `?`}`).join(`, `)}: ${why}`)
      await requeue(unit.filter((id) => prs.get(id)?.mergeState === `testing`), base, now)
      continue
    }
    // #EXP-2860: a Merge now is for the head it was asked for; with another
    // one the PR rides the queue like any other. A session's is tested below.
    if (opts.mergeNow) {
      const shielded = defaultBranchProtected(repo)
      const late: string[] = []
      for (const [i, pr] of members.entries()) {
        if (!pr!.mergeNow) continue
        const head = reads[i]!.headSha!
        const asked = await forcedHeadOf(pr!.id)
        const same = asked ? asked === head : !shielded
        if (!same) late.push(pr!.id)
      }
      if (late.length > 0) {
        await db.update(pullRequests).set({ mergeNow: false }).where(inArray(pullRequests.id, unit))
        await requeue(unit.filter((id) => prs.get(id)?.mergeState === `testing`), base, now)
        continue
      }
    }
    // #EXP-3000: a head pushed since readiness read it was never approved;
    // the next pass asks again.
    if (await unapproved(members.map((pr, i) => ({ pr: pr!, head: reads[i]!.headSha! })))) {
      console.warn(`[merge-train] ${repo.fullName}: skipped ${members.map((pr) => `#${pr!.number}`).join(`, `)}: not approved at this commit`)
      await db.update(pullRequests).set({ mergeNow: false }).where(inArray(pullRequests.id, unit))
      await requeue(unit.filter((id) => prs.get(id)?.mergeState === `testing`), base, now)
      continue
    }
    units.push(unit)
    const pipelinePrs = members.map((pr, i) => {
      heads[pr!.id] = reads[i]!.headSha!
      return {
        number: pr!.number,
        head_sha: reads[i]!.headSha!,
        title: reads[i]!.title || pr!.title || `#${pr!.number}`,
        ...(reads[i]!.author ? { author: reads[i]!.author! } : {}),
      }
    })
    const lone = plan.units.length === 1 && members.length === 1
    // #EXP-2534: a repo mirrored to GitHub may gate on the mirror's checks
    // (`gate`), which never ran on the PR head: nothing is proven there.
    const tested = lone && !(await bridgedRepo(repo)) && (await provenHead(members[0]!, pipelinePrs[0]!.head_sha)) ? pipelinePrs[0]!.head_sha : null
    pipelineUnits.push({ prs: pipelinePrs, ...(tested ? { tested_sha: tested } : {}) })
  }
  if (units.length === 0) {
    const next = plan.pending.length > 0 ? { units: plan.pending[0]!, attempt: Math.max(1, plan.attempt), bisect: true, pending: plan.pending.slice(1) } : null
    if (next) await startRun(repo, forge, next, opts)
    return
  }
  const baseSha = await forge.readBranch(fr, base)
  if (!baseSha) {
    await requeue([...units.flat(), ...plan.pending.flat(2)], base, now)
    return
  }
  // #EXP-2860: a session's Merge now in a protected repository skips the
  // waiting order only: the train tests it like any other PR.
  const tested = defaultBranchProtected(repo) && units.flat().some((id) => prs.get(id)!.mergeNowRed === null)
  const untested = opts.mergeNow === true && !tested
  const rule = await mergeMethodAt(forge, fr, baseSha, base)
  if (`method` in rule && rule.method === `merge`) {
    // #FEED-318: a merge commit carries a whole history: it lands alone.
    for (const id of units.splice(1).flat()) {
      delete heads[id]
      await requeue([id], base, now)
    }
    pipelineUnits.splice(1)
    pipelineUnits[0]!.method = `merge`
  }
  const [run] = await db
    .insert(mergeTrains)
    .values({
      teamId: repo.teamId,
      repositoryId: repo.id,
      base,
      baseSha,
      units,
      attempt: plan.attempt,
      bisectOf: opts.bisectOf,
      pending: plan.pending,
      heads,
      untested,
    })
    .returning()
  for (const id of units.flat()) {
    await stepPullRequest(id, { type: `train_start` }, { base, now, extra: { mergeTrainId: run!.id, mergeHeadSha: heads[id], mergeWait: null } })
  }
  const dispatch = `error` in rule
    ? { ok: false as const, missing: false, message: rule.error }
    : await forge.dispatchPipeline(fr, {
        train_id: run!.id,
        base,
        base_sha: baseSha,
        mode: untested ? `untested` : `test`,
        units: JSON.stringify(pipelineUnits),
      })
  if (dispatch.ok) {
    await db.update(mergeTrains).set({ state: `testing`, runRef: dispatch.runRef }).where(eq(mergeTrains.id, run!.id))
    return
  }
  if (dispatch.missing) {
    await landDirect(repo, forge, run!, units, base, now)
    return
  }
  console.error(`[merge-train] ${repo.fullName}: dispatch failed: ${redactUrlQueries(dispatch.message)}`)
  const noRunner = `error` in rule && rule.noRunner
  backoff.set(repo.id, now.getTime() + (noRunner ? NO_RUNNER_BACKOFF_MS : 5 * 60_000))
  // #FEED-314: the pill and the reply say the forge refused it.
  await requeue([...units.flat(), ...plan.pending.flat(2)], base, now, noRunner ? await runnerWait(repo, now) : `forge`)
  await finishRun(run!, `error`, { error: dispatch.message })
}

/** No pipeline in the repo (self-hosted without CI, a repo not set up):
 *  serialized, untested, unresolved. Only a unit's bottom lands per pass
 *  (the forge retargets the PR above onto the base after it). */
async function landDirect(
  repo: RepoRow,
  forge: Forge,
  run: RunRow,
  units: string[][],
  base: string,
  now: Date
): Promise<void> {
  const fr = forgeRepo(repo)
  // #FEED-207: the direct path re-checks too: nothing ever merges onto a
  // landed branch (the next pass moves the units onto the live base).
  if (await baseLandedUnder(repo, base, units.flat())) {
    await requeue(units.flat(), base, now)
    await finishRun(run, `cancelled`, { untested: true, error: `${base} already landed: nothing lands onto it` })
    return
  }
  const rule = await mergeMethodAt(forge, fr, run.baseSha ?? base, base)
  if (`error` in rule) {
    backoff.set(repo.id, now.getTime() + PIPELINE_ERROR_BACKOFF_MS)
    await requeue(units.flat(), base, now, `forge`)
    await finishRun(run, `error`, { untested: true, error: rule.error.slice(0, 2000) })
    return
  }
  const prs = await loadPrs(units.flat())
  const landed: string[] = []
  let conflicted = false
  const refusals: string[] = []
  for (const unit of units) {
    const [bottom, ...above] = unit
    await requeue(above, base, now)
    const pr = prs.get(bottom!)!
    const read = await forge.readPullRequest(fr, pr.number).catch(() => null)
    if (!read || read.baseRef !== base) {
      await requeue([bottom!], base, now)
      continue
    }
    // #FEED-282: nothing tests a direct landing, so its own checks gate it
    // as they are NOW (readiness read them before this pass composed the
    // run: a PR opened seconds ago reports its CI meanwhile). Running or
    // red = back to readiness, never merged. A Merge now lands untested.
    if (!run.untested) {
      const inputs = await readinessInputs([pr], repo, forge)
      const hold = await noChecksHold(repo, pr, inputs, forge, now)
      const wait = hold !== null ? `checks` : waitOf(pr, inputs)
      if (wait === `checks` || wait === `failing` || wait === `draft`) {
        await requeue([bottom!], base, now)
        await stepPullRequest(bottom!, { type: `readiness`, wait, at: now.toISOString() }, { base, now, extra: { mergeWait: wait } })
        continue
      }
    }
    // #FEED-283/#FEED-284: a person's Hold or a draft that arrived after
    // the run was composed stops the landing here, the last read before
    // the forge's merge: only a PR still testing in THIS run, open and no
    // draft on the forge, ever merges.
    if (!(await stillLandable(bottom!, run.id, read))) {
      await requeue([bottom!], base, now)
      continue
    }
    const merged = await forge.mergeDirect(fr, {
      number: pr.number,
      title: read.title || pr.title || `#${pr.number}`,
      expectedHead: run.heads[bottom!] ?? null,
      method: rule.method,
    })
    if (merged.ok && (await confirmLanding(forge, fr, { base, from: run.baseSha, landed: merged.sha }))) {
      await landPullRequests(repo, [bottom!], base, merged.sha, forge, now, false)
      landed.push(bottom!)
    } else if (merged.ok) {
      // #FEED-212: the forge said merged but the base does not hold it.
      console.error(`[merge-train] ${repo.fullName}: #${pr.number}'s merge ${merged.sha ?? `(no sha)`} is not on ${base}`)
      await stepPullRequest(bottom!, { type: `train_unlanded` }, { base, now })
    } else if (merged.conflict) {
      conflicted = true
      await stepPullRequest(bottom!, { type: `train_conflict` }, { base, now, files: [merged.message] })
    } else {
      // #FEED-314 (merge-train.json `landing` refusals): the forge refused
      // the merge (no conflict): its message is the run's error (the PR's
      // `pr merge` reply says it); a forge error (5xx) backs the repository
      // off and re-queues, any other refusal counts as an attempt, so a
      // persistent one reaches held instead of re-trying every pass.
      refusals.push(`#${pr.number}: ${merged.message}`)
      console.error(`[merge-train] ${repo.fullName}: GitHub refused merging #${pr.number}: ${redactUrlQueries(merged.message)}`)
      if (merged.transient) {
        backoff.set(repo.id, now.getTime() + PIPELINE_ERROR_BACKOFF_MS)
        await requeue([bottom!], base, now, `forge`)
      } else {
        await stepPullRequest(bottom!, { type: `train_unlanded` }, { base, now, extra: { mergeWait: `forge` } })
      }
    }
  }
  const state = landed.length > 0 ? `landed` : conflicted ? `conflict` : refusals.length > 0 ? `error` : `cancelled`
  const error = refusals.length > 0 ? `no pipeline: ${refusals.join(`; `)}` : `no pipeline: landed directly`
  await finishRun(run, state, { untested: true, error: error.slice(0, 2000) })
}

// ── one repository pass ──────────────────────────────────────────────────

function unitsOf(
  prs: PrRow[],
  eligible: (pr: PrRow) => boolean = (pr) => pr.mergeState === `queued`
): { units: PrRow[][]; train: TrainUnit[] } {
  const units = buildUnits(prs)
  const numberOf = new Map(prs.map((pr) => [pr.id, pr.number]))
  const train = units.map((unit) => {
    // #FEED-307: a Merge now unit is its forced bottom with the members
    // forced with it: nothing else lands untested.
    const mergeNow = unit[0]!.mergeNow
    return { mergeNow, members: unit.map((pr) => {
      // #EXP-1711: a tree-shaped stack's ready prefix follows parents.
      const parent = pr.basePullRequestId ? numberOf.get(pr.basePullRequestId) : undefined
      return {
        number: pr.number,
        ready: eligible(pr) && (!mergeNow || pr.mergeNow),
        readyAt: pr.mergeReadyAt?.toISOString() ?? null,
        ...(parent !== undefined ? { parent } : {}),
      }
    }) }
  })
  return { units, train }
}

/** #EXP-1711: which of `branches` are the head of a PR that already merged
 *  (never the repo's own branch: a promotion's head stays alive). */
async function landedBranches(
  repo: RepoRow,
  branches: string[]
): Promise<Array<{ id: string; head: string; mergedAt: Date | null }>> {
  // #FEED-314: every branch the repo is developed on (its default, the
  // override, a board's pin), like pr-sync: a develop → master promotion
  // never strands the PRs on develop.
  const defaults = await loadRepoDefaultBranches(db, { teamId: repo.teamId, repoFullName: repo.fullName })
  const target = repo.defaultBranchOverride ?? repo.defaultBranch
  const names = branches.filter((name) => name !== target && !isRepoDefaultBranch(defaults, name))
  if (names.length === 0) return []
  return db
    .select({ id: pullRequests.id, head: pullRequests.head, mergedAt: pullRequests.mergedAt })
    .from(pullRequests)
    .where(and(eq(pullRequests.repositoryId, repo.id), eq(pullRequests.state, `merged`), inArray(pullRequests.head, names)))
}

/** #FEED-252 (merge-train.json CHILDREN): the landing that strands each of
 *  `prs` = a merged PR whose head is its base and that landed AFTER it was
 *  opened (an unknown merge time counts as after). A PR opened on a branch
 *  after that branch's PR landed sits on a LIVE branch (its session kept
 *  working on it, a child stacked on it): never stranded. → pr id → landing. */
async function strandingLandings(
  repo: RepoRow,
  prs: Array<Pick<PrRow, `id` | `base` | `createdAt`>>
): Promise<Map<string, { id: string; head: string }>> {
  const stranded = new Map<string, { id: string; head: string }>()
  const landed = await landedBranches(repo, [...new Set(prs.map((pr) => pr.base))])
  for (const pr of prs) {
    const landing = landed.find((row) => row.head === pr.base && (!row.mergedAt || row.mergedAt >= pr.createdAt))
    if (landing) stranded.set(pr.id, { id: landing.id, head: landing.head })
  }
  return stranded
}

/** Whether `base` landed under any of the run's PRs that sit on it. */
async function baseLandedUnder(repo: RepoRow, base: string, ids: string[]): Promise<boolean> {
  const prs = [...(await loadPrs(ids)).values()].filter((pr) => pr.base === base)
  return (await strandingLandings(repo, prs.length > 0 ? prs : [{ id: ``, base, createdAt: new Date(0) }])).size > 0
}

/** #EXP-1711 (merge-train.json CHILDREN): a live PR whose parent already
 *  landed and that still sits on the parent's branch (a move that failed, a
 *  stack from before the train). Moved onto the base here, and it rides no
 *  batch meanwhile: nothing ever lands onto a landed branch. → their ids.
 *  #FEED-252: only the PRs that landing stranded move; a newer PR on the
 *  same, re-pushed branch keeps the base its opener chose. */
async function repairStranded(repo: RepoRow, prs: PrRow[]): Promise<Set<string>> {
  const live = new Set(prs.map((pr) => pr.id))
  const bottoms = prs.filter((pr) => !(pr.basePullRequestId && live.has(pr.basePullRequestId)))
  const stranded = await strandingLandings(repo, bottoms)
  if (stranded.size === 0) return new Set()
  const { retargetChildrenOfMergedPr } = await import(`@/lib/integrations/pr-sync`)
  for (const landing of new Map([...stranded.values()].map((row) => [row.id, row])).values()) {
    const only = new Set(bottoms.filter((pr) => stranded.get(pr.id)?.id === landing.id).map((pr) => pr.number))
    await retargetChildrenOfMergedPr(landing.id, { trainLanding: true, only }).catch((err) => {
      console.error(`[merge-train] ${repo.fullName}: moving the PRs on ${landing.head} failed`, err)
    })
  }
  return new Set(stranded.keys())
}

async function livePrs(repositoryId: string): Promise<PrRow[]> {
  return db
    .select()
    .from(pullRequests)
    .where(
      and(
        eq(pullRequests.repositoryId, repositoryId),
        inArray(pullRequests.state, [...LIVE_PR_STATES]),
        ne(pullRequests.mergeState, `merged`)
      )
    )
    .orderBy(asc(pullRequests.createdAt))
}

/** One pass over a repository (the caller holds its lock). */
export async function advanceRepository(repositoryId: string, now: Date = new Date()): Promise<void> {
  const [repo] = await db
    .select({
      id: repositories.id,
      teamId: repositories.teamId,
      fullName: repositories.fullName,
      installationId: repoInstallationId(),
      githubId: repoGithubId(),
      provider: repositories.provider,
      defaultBranch: repositories.defaultBranch,
      defaultBranchOverride: repositories.defaultBranchOverride,
      ciConfig: repositories.ciConfig,
    })
    .from(repositories)
    .where(eq(repositories.id, repositoryId))
    .limit(1)
  if (!repo) return
  const forge = await forgeFor(forgeRepo(repo))
  try {
    await readiness(repo, await livePrs(repo.id), forge, now)

    const [live] = await db
      .select()
      .from(mergeTrains)
      .where(and(eq(mergeTrains.repositoryId, repo.id), inArray(mergeTrains.state, [...LIVE_RUN_STATES])))
      .orderBy(asc(mergeTrains.createdAt))
      .limit(1)
    let busy = live ? await pollRun(repo, live, forge, now) : false
    // #EXP-2192: a finished train (landed, red, cancelled, an error) leaves no ref.
    if (forge.releasePipelines) await releaseTrains(repo, forge)
    await landEarlierLandings(repo, await livePrs(repo.id), forge, now)

    const until = backoff.get(repo.id)
    if (!busy && (until === undefined || until <= now.getTime())) {
      backoff.delete(repo.id)
      const prs = await livePrs(repo.id)
      const stranded = await repairStranded(repo, prs)
      const all = unitsOf(prs)
      // #EXP-2942: a unit that needs a CI runner while none is online never
      // holds up the ones behind it.
      const waiting = new Set(prs.flatMap((pr) => (pr.mergeState === `queued` && waitsRunner(pr) ? [pr.id] : [])))
      const rides = all.units.map((unit) => !stranded.has(unit[0]!.id) && !unit.some((pr) => waiting.has(pr.id)))
      const units = all.units.filter((_, i) => rides[i])
      const train = all.train.filter((_, i) => rides[i])
      const queue = trainQueue(train)
      const first = queue[0]
      // #EXP-2377: a follow-up that yielded to a Merge now continues once
      // none waits (its units are queued again; one that left is skipped).
      const paused = yielded.get(repo.id)?.plan.units.flat().some((id) => waiting.has(id)) === true
      const resume = paused ? null : yieldedPlan(repo.id, first?.mergeNow === true, now)
      if (resume) {
        await startRun(repo, forge, resume.plan, { base: resume.base, bisectOf: resume.bisectOf, now })
        busy = true
      } else if (first) {
        const byNumber = new Map(prs.map((pr) => [pr.number, pr]))
        const bottom = byNumber.get(first.members[0]!.number)!
        const base = bottom.base
        const sameBase = train.filter((_, i) => units[i]![0]!.base === base)
        const batch = composeBatch(sameBase, mergeTrainBatchMax())
        if (batch.length > 0) {
          const ids = batch.map((unit) => unit.map((n) => byNumber.get(n)!.id))
          await startRun(repo, forge, { units: ids, attempt: 0, bisect: false, pending: [] }, {
            base,
            bisectOf: null,
            now,
            mergeNow: first.mergeNow === true,
          })
          busy = true
        }
      }
    }

    // Queue positions (the pill's `Queued · 2nd`), written only when changed.
    const prs = await livePrs(repo.id)
    // #FEED-221: the live run's units hold the first places, so a re-queued
    // batch never pushes the PRs behind it back.
    const { train } = unitsOf(prs, (pr) => pr.mergeState === `queued` || pr.mergeState === `testing`)
    const byNumber = new Map(prs.map((pr) => [pr.number, pr]))
    const queue = trainQueue(train).map((unit) => unit.members.map((m) => byNumber.get(m.number)!))
    const testing = (unit: PrRow[]) => unit.some((pr) => pr.mergeState === `testing`)
    const positions = queuePositions([...queue.filter(testing), ...queue.filter((unit) => !testing(unit))].map((unit) => unit.map((pr) => pr.id)))
    for (const pr of prs) {
      const position = pr.mergeState === `queued` ? (positions.get(pr.id) ?? null) : null
      if (pr.mergePosition !== position) {
        await db.update(pullRequests).set({ mergePosition: position }).where(eq(pullRequests.id, pr.id))
      }
    }
    // A PR closed in the queue keeps no place.
    await db
      .update(pullRequests)
      .set({ mergePosition: null })
      .where(
        and(
          eq(pullRequests.repositoryId, repo.id),
          notInArray(pullRequests.state, [...LIVE_PR_STATES]),
          isNotNull(pullRequests.mergePosition)
        )
      )
  } finally {
    await releaseFinished(repo, forge)
  }
}

/** #EXP-2377: the yielded follow-up to start now: none while a Merge now
 *  heads the queue (it keeps waiting), none once stale (dropped). */
function yieldedPlan(repositoryId: string, mergeNowFirst: boolean, now: Date) {
  const entry = yielded.get(repositoryId)
  if (!entry || mergeNowFirst) return null
  yielded.delete(repositoryId)
  return now.getTime() - entry.at <= YIELDED_TTL_MS ? entry : null
}

async function releaseTrains(repo: RepoRow, forge: Forge): Promise<void> {
  const live = await db
    .select({ id: mergeTrains.id })
    .from(mergeTrains)
    .where(and(eq(mergeTrains.repositoryId, repo.id), inArray(mergeTrains.state, [...LIVE_RUN_STATES])))
  await forge.releasePipelines!(forgeRepo(repo), live.map((row) => row.id)).catch((err: unknown) =>
    console.error(`[merge-train] ${repo.fullName}: releasing train refs failed`, err)
  )
}

// ── serialization, edges, the tick ───────────────────────────────────────

const inFlight = new Map<string, { run: Promise<void>; dirty: boolean }>()

/** One pass per repository at a time: in process (a late edge marks the
 *  running pass dirty and it runs once more) and across instances (a
 *  session advisory lock; another instance's pass = skipped, the next edge
 *  or tick catches up). Never throws. */
export function runRepository(repositoryId: string, now?: Date): Promise<void> {
  const running = inFlight.get(repositoryId)
  if (running) {
    running.dirty = true
    return running.run
  }
  const entry = { dirty: false, run: Promise.resolve() }
  entry.run = (async () => {
    const started = Date.now()
    do {
      entry.dirty = false
      const at = passClock(now, started, Date.now())
      await locked(repositoryId, () => advanceRepository(repositoryId, at)).catch((err) =>
        console.error(`[merge-train] repository ${repositoryId} pass failed`, err)
      )
    } while (entry.dirty)
  })().finally(() => inFlight.delete(repositoryId))
  inFlight.set(repositoryId, entry)
  return entry.run
}

async function locked(repositoryId: string, fn: () => Promise<void>): Promise<void> {
  const client = await pool.connect()
  const key = `merge_train:${repositoryId}`
  let broken: Error | undefined
  try {
    const { rows } = await client.query<{ locked: boolean }>(`SELECT pg_try_advisory_lock(hashtext($1)) AS locked`, [key])
    if (!rows[0]?.locked) return
    try {
      await fn()
    } finally {
      try {
        await client.query(`SELECT pg_advisory_unlock(hashtext($1))`, [key])
      } catch (err) {
        // Back in the pool it would hold the lock forever: discard it.
        broken = err instanceof Error ? err : new Error(String(err))
      }
    }
  } finally {
    client.release(broken)
  }
}

const pending = new Set<Promise<void>>()

export type EdgeScope = { rootId: string } | { pullRequestId: string } | { repositoryId: string }

async function repositoriesOf(scope: EdgeScope): Promise<string[]> {
  if (`repositoryId` in scope) return [scope.repositoryId]
  const where =
    `rootId` in scope ? eq(pullRequests.rootSessionId, scope.rootId) : eq(pullRequests.id, scope.pullRequestId)
  const rows = await db.selectDistinct({ id: pullRequests.repositoryId }).from(pullRequests).where(where)
  return rows.map((r) => r.id)
}

/** A lifecycle edge (fire and forget, after its write committed); the
 *  switch off = the display pass. */
export function mergeTrainEdge(scope: EdgeScope | null | undefined): void {
  if (!scope) return
  const edge: Promise<void> = repositoriesOf(scope)
    .then((ids) => Promise.all(ids.map((id) => runRepository(id))))
    .then(() => {})
    .catch((err) => console.error(`[merge-train] edge failed`, err))
    .finally(() => pending.delete(edge))
  pending.add(edge)
}

/** Tests: resolves once every fired edge finished. */
export async function drainMergeTrainEdges(): Promise<void> {
  while (pending.size > 0) await Promise.all([...pending])
}

/** The watchdog tick: every repository with a live PR in the train's hands
 *  or a live run. → how many repositories were passed. */
export async function runMergeTrainTick(now: Date = new Date()): Promise<number> {
  const rows = await db
    .selectDistinct({ id: pullRequests.repositoryId })
    .from(pullRequests)
    .where(and(inArray(pullRequests.state, [...LIVE_PR_STATES]), ne(pullRequests.mergeState, `merged`)))
  const runs = await db
    .selectDistinct({ id: mergeTrains.repositoryId })
    .from(mergeTrains)
    .where(inArray(mergeTrains.state, [...LIVE_RUN_STATES]))
  const ids = [...new Set([...rows, ...runs].map((r) => r.id))]
  for (const id of ids) await runRepository(id, now)
  return ids.length
}

// ── a person's and an agent's controls ───────────────────────────────────

async function personEvent(pullRequestId: string, event: MergeEvent, holdNote: string | null = null): Promise<StepOutcome | null> {
  const [pr] = await db.select({ base: pullRequests.base }).from(pullRequests).where(eq(pullRequests.id, pullRequestId)).limit(1)
  if (!pr) return null
  const outcome = await stepPullRequest(pullRequestId, event, { base: pr.base, now: new Date(), holdNote })
  mergeTrainEdge({ pullRequestId })
  return outcome
}

/** A new head (the forge's push): checks again; a testing unit leaves its run. */
export function onPullRequestPush(pullRequestId: string): Promise<StepOutcome | null> {
  return personEvent(pullRequestId, { type: `push` })
}
/** A Hold: it wakes its agent, never a person (HELD WAKE). */
export function holdPullRequest(pullRequestId: string, holdNote: string | null = null): Promise<StepOutcome | null> {
  return personEvent(pullRequestId, { type: `hold` }, holdNote)
}
/** Resume auto-merge / Needs you Retry: checks again, bounces and clock reset. */
export function resumePullRequest(pullRequestId: string): Promise<StepOutcome | null> {
  return personEvent(pullRequestId, { type: `resume` })
}
export interface MergeNowResult {
  /** #FEED-293 (`mergeNowRules.refusals`): why the train does not take it
   *  (a draft, a person's Hold), null = queued next. */
  refused: string | null
  /** The PR's gated checks red when it was forced (it lands past them). */
  red: string[]
  /** #EXP-2860: a session's in a protected repository: next and alone, but
   *  through the train's test. */
  tested: boolean
}

async function repoRow(repositoryId: string): Promise<RepoRow | null> {
  const [repo] = await db
    .select({
      id: repositories.id,
      teamId: repositories.teamId,
      fullName: repositories.fullName,
      installationId: repoInstallationId(),
      provider: repositories.provider,
      defaultBranch: repositories.defaultBranch,
      defaultBranchOverride: repositories.defaultBranchOverride,
      ciConfig: repositories.ciConfig,
    })
    .from(repositories)
    .where(eq(repositories.id, repositoryId))
    .limit(1)
  return repo ?? null
}

/** An owner's Merge now: next, alone, untested (`stack`: its stack lands
 *  whole; without it only this PR, #FEED-307), past its own red checks; `by` = who forced it (#FEED-293: recorded with the
 *  red checks, named in the merged line). A draft is refused, and so is a
 *  person's Hold when `keepPersonHolds` (an agent's force, #FEED-283).
 *  `viaKey` = an API key asked: no person's untested way in a protected
 *  repository (#EXP-2860). It holds for the head it was asked for. */
export async function mergeNowPullRequest(
  pullRequestId: string,
  opts: { keepPersonHolds?: boolean; viaKey?: boolean; by?: string | null; stack?: boolean } = {}
): Promise<MergeNowResult> {
  const line = await stackLine(pullRequestId)
  const ids = opts.stack ? await stackOf(pullRequestId) : [pullRequestId]
  const rows = await db
    .select({
      id: pullRequests.id,
      number: pullRequests.number,
      state: pullRequests.state,
      mergeState: pullRequests.mergeState,
      mergeHold: pullRequests.mergeHold,
      repositoryId: pullRequests.repositoryId,
      base: pullRequests.base,
      head: pullRequests.head,
      mergeBaseChangedAt: pullRequests.mergeBaseChangedAt,
    })
    .from(pullRequests)
    .where(inArray(pullRequests.id, ids))
  const self = rows.find((row) => row.id === pullRequestId)
  // #EXP-2860: in a repository with a protected default branch a session's
  // force never goes past a red or missing required check (a person's does).
  const of = self ? await repoRow(self.repositoryId) : null
  const repo = of && (opts.keepPersonHolds || opts.viaKey) && defaultBranchProtected(of) ? of : null
  // The forge's own heads: a hosted PR's row carries none.
  const heads = new Map<string, string | null>()
  let notGreen = false
  let noRequired = false
  if (of) {
    const forge = await forgeFor(forgeRepo(of))
    // A stack lands on its bottom's base: its required checks count for all.
    const heads_ = new Set(rows.map((row) => row.head))
    const landing = rows.find((row) => !heads_.has(row.base))?.base ?? self!.base
    for (const row of rows) {
      const read = await forge.readPullRequest(forgeRepo(of), row.number).catch(() => null)
      heads.set(row.id, read?.headSha ?? null)
      if (!repo) continue
      const state = await requiredGreen(repo, forge, { ...row, base: landing }, read?.headSha ?? null)
      noRequired ||= state === `none`
      notGreen ||= state === `red`
    }
  }
  const refused = mergeNowRefusal({
    number: self?.number ?? 0,
    draft: rows.some((row) => row.state === `draft` || row.mergeState === `draft`),
    // #FEED-283: an agent's `pr merge {force}` never lifts a person's Hold
    // (only that person's Resume does): a held stack stays as it is.
    personHold: opts.keepPersonHolds === true && rows.some((row) => row.mergeState === `held` && row.mergeHold === `person`),
    stackedOn: opts.stack ? null : (line[1]?.number ?? null),
    notGreen,
    noRequired,
  })
  const checks = await db
    .select({ pullRequestId: pullRequestChecks.pullRequestId, name: pullRequestChecks.name, status: pullRequestChecks.status, conclusion: pullRequestChecks.conclusion, required: pullRequestChecks.required })
    .from(pullRequestChecks)
    .where(inArray(pullRequestChecks.pullRequestId, ids))
  const redOf = (id: string) => [...new Set(gatedChecks(gatingRows(checks.filter((c) => c.pullRequestId === id))).filter(isFailingCheck).map((c) => c.name))]
  const tested = repo !== null
  if (refused) return { refused, red: redOf(pullRequestId), tested }
  const now = new Date()
  for (const id of ids) {
    await stepPullRequest(id, { type: `merge_now`, at: now.toISOString() }, {
      base: ``,
      now,
      forcedHead: heads.get(id) ?? null,
      forcedBySession: Boolean(opts.keepPersonHolds || opts.viaKey),
      extra: { mergeWait: null, mergeNowBy: opts.by ?? null, mergeNowRed: repo ? null : redOf(id) },
    })
  }
  mergeTrainEdge({ pullRequestId })
  return { refused: null, red: redOf(pullRequestId), tested }
}
/** #FEED-233 (merge-train.json `merge_now`): an agent's plain `pr merge`
 *  (a person asked for it) re-queues a PR (`stack`: its whole stack) held by the limits (bounces,
 *  timeout, no_checks, conflict) like Needs you Retry; a person's Hold
 *  stays. #EXP-3000: in an `approval` team it never approves: → the PRs of
 *  `ids` that wait for a person's Needs approval. */
export async function queuePullRequest(pullRequestId: string, opts: { stack?: boolean; now?: Date } = {}): Promise<number[]> {
  const now = opts.now ?? new Date()
  const ids = opts.stack ? await stackOf(pullRequestId) : [pullRequestId]
  const held = await db
    .select({ id: pullRequests.id, base: pullRequests.base })
    .from(pullRequests)
    .where(and(inArray(pullRequests.id, ids), eq(pullRequests.mergeState, `held`), ne(pullRequests.mergeHold, `person`)))
  for (const pr of held) await stepPullRequest(pr.id, { type: `resume` }, { base: pr.base, now })
  const { asks, others } = await unapprovedOf(ids)
  if (opts.stack) await db.update(pullRequests).set({ mergeWithStack: true }).where(inArray(pullRequests.id, ids))
  await approve(others, false, now)
  mergeTrainEdge({ pullRequestId })
  return asks
}

/** `ids` split: the numbers a person has to approve at their newest commit
 *  (an unreadable one too), and the PRs of teams that ask for none. */
async function unapprovedOf(ids: string[]): Promise<{ asks: number[]; others: string[] }> {
  const rows = await db
    .select({ id: pullRequests.id, number: pullRequests.number, repositoryId: pullRequests.repositoryId, approvedHead: pullRequests.mergeApprovedHead, mode: teams.mergeMode })
    .from(pullRequests)
    .innerJoin(teams, eq(teams.id, pullRequests.teamId))
    .where(inArray(pullRequests.id, ids))
    .orderBy(asc(pullRequests.number))
  const asks: number[] = []
  const others = rows.filter((row) => row.mode !== `approval`).map((row) => row.id)
  for (const row of rows) {
    if (row.mode !== `approval`) continue
    const repo = await repoRow(row.repositoryId)
    const live = repo ? await (await forgeFor(forgeRepo(repo))).readPullRequest(forgeRepo(repo), row.number).catch(() => null) : null
    if (!approvalStands({ approvedHead: row.approvedHead, head: live?.headSha ?? null })) asks.push(row.number)
  }
  return { asks, others }
}

/** `approval` mode: a person's Needs approval (then it queues). `stack` =
 *  their stack confirm: it and every PR beneath it land together; the PRs
 *  above stay open (#FEED-307, stack-merge-choice.json `staysOpen`). */
export async function approvePullRequest(pullRequestId: string, opts: { stack?: boolean; headSha?: string; heads?: Record<string, string>; onMoved?: OnMoved; now?: Date } = {}): Promise<void> {
  const ids = opts.stack ? (await stackLine(pullRequestId)).map((pr) => pr.id) : [pullRequestId]
  await approve(ids, opts.stack === true, opts.now ?? new Date(), { ...opts.heads, ...(opts.headSha ? { [pullRequestId]: opts.headSha } : {}) }, opts.onMoved)
  mergeTrainEdge({ pullRequestId })
}

/** Told the commit a PR has now when an approval named another. */
type OnMoved = (pullRequestId: string, headSha: string | null) => Promise<void>

/** Each PR's approval is for the head it has now (`merge_approved_head`);
 *  `seen` = the commits the person looked at, by PR id, refused when one is
 *  another. An `auto` team asks nobody: nothing is read or compared there. */
async function approve(ids: string[], withStack: boolean, now: Date, seen: Record<string, string> = {}, onMoved?: OnMoved): Promise<void> {
  const rows = await db
    .select({ id: pullRequests.id, number: pullRequests.number, repositoryId: pullRequests.repositoryId, parentId: pullRequests.basePullRequestId, mode: teams.mergeMode })
    .from(pullRequests)
    .innerJoin(teams, eq(teams.id, pullRequests.teamId))
    .where(inArray(pullRequests.id, ids))
  const repo = rows[0] ? await repoRow(rows[0].repositoryId) : null
  if (!repo) return
  const forge = await forgeFor(forgeRepo(repo))
  const readLive = (number: number) => forge.readPullRequest(forgeRepo(repo), number).catch(() => null)
  const heads = new Map<string, { head: string | null; parentHead: string | null }>()
  for (const row of rows) {
    // The stack parent's head first: one that moves meanwhile never counts.
    const [parent] = row.mode === `approval` && row.parentId ? await db.select({ number: pullRequests.number }).from(pullRequests).where(eq(pullRequests.id, row.parentId)).limit(1) : []
    // One that landed already has no say: its branch may hold more by now.
    const parentLive = parent ? await readLive(parent.number) : null
    const parentHead = parentLive?.state === `open` ? parentLive.headSha : null
    const read = row.mode === `approval`
    const head = read ? ((await readLive(row.number))?.headSha ?? null) : null
    if (read && !head) throw new TRPCError({ code: `BAD_GATEWAY`, message: approvalUnreadText(row.number) })
    if (read && seen[row.id] && !approvalStands({ approvedHead: seen[row.id]!, head })) {
      await onMoved?.(row.id, head)
      throw new TRPCError({ code: `CONFLICT`, message: approvalMovedText(row.number) })
    }
    heads.set(row.id, { head, parentHead })
  }
  if (withStack) await db.update(pullRequests).set({ mergeWithStack: true }).where(inArray(pullRequests.id, ids))
  for (const [id, { head, parentHead }] of heads) {
    await db
      .update(pullRequests)
      .set({ mergeApprovedAt: now, mergeApprovedHead: head, mergeApprovedParentHead: parentHead })
      .where(and(eq(pullRequests.id, id), sql`(${pullRequests.mergeApprovedAt} IS NULL OR ${pullRequests.mergeApprovedHead} IS DISTINCT FROM ${head} OR ${pullRequests.mergeApprovedParentHead} IS DISTINCT FROM ${parentHead})`))
  }
}

/** A PR and the live PRs beneath it, top first (cycle-safe). */
async function stackLine(pullRequestId: string): Promise<Array<Pick<PrRow, `id` | `number`>>> {
  const [pr] = await db.select({ repositoryId: pullRequests.repositoryId }).from(pullRequests).where(eq(pullRequests.id, pullRequestId)).limit(1)
  const byId = new Map((pr ? await livePrs(pr.repositoryId) : []).map((row) => [row.id, row]))
  const line: PrRow[] = []
  for (let at = byId.get(pullRequestId); at && !line.includes(at); at = at.basePullRequestId ? byId.get(at.basePullRequestId) : undefined) {
    line.push(at)
  }
  return line
}

/** The live PRs of the stack a PR belongs to (itself when alone). */
export async function stackOf(pullRequestId: string): Promise<string[]> {
  const [pr] = await db.select({ repositoryId: pullRequests.repositoryId }).from(pullRequests).where(eq(pullRequests.id, pullRequestId)).limit(1)
  if (!pr) return [pullRequestId]
  const units = buildUnits(await livePrs(pr.repositoryId))
  return units.find((unit) => unit.some((member) => member.id === pullRequestId))?.map((m) => m.id) ?? [pullRequestId]
}

export interface QueueReport {
  state: PrMergeState
  wait: string | null
  position: number | null
  /** The other PRs of its testing run. */
  testingWith: number
  /** #FEED-293: a queued PR waits for the live run of these PRs. */
  behind: number[]
  holdReason: HoldReason | null
  attempts: number
  /** #FEED-314: why its last run did not land it (the forge's refusal, a
   *  pipeline error), while it waits again; null = none. */
  error: string | null
  /** #EXP-2631: while it waits `pictures`, the UI platforms its diff
   *  touches without a result picture; else empty. */
  missingPictures: string[]
  /** #FEED-348: while it waits `session`, the sessions of its opener's
   *  subtree it waits on (queued or in a turn, feeding its head: `holders`),
   *  opener first; else empty. */
  waitingOn: Array<{ sessionId: string; title: string | null; branch: string | null; status: string }>
}

/** Where a PR stands (MCP `pr merge`). */
export async function queueReport(pullRequestId: string): Promise<QueueReport | null> {
  const [pr] = await db.select().from(pullRequests).where(eq(pullRequests.id, pullRequestId)).limit(1)
  if (!pr) return null
  let testingWith = 0
  if (pr.mergeState === `testing` && pr.mergeTrainId) {
    const [row] = await db
      .select({ count: sql<number>`count(*)::int` })
      .from(pullRequests)
      .where(and(eq(pullRequests.mergeTrainId, pr.mergeTrainId), ne(pullRequests.id, pr.id), eq(pullRequests.mergeState, `testing`)))
    testingWith = row?.count ?? 0
  }
  const behind =
    pr.mergeState !== `queued`
      ? []
      : (
          await db
            .select({ number: pullRequests.number })
            .from(pullRequests)
            .where(and(eq(pullRequests.repositoryId, pr.repositoryId), eq(pullRequests.mergeState, `testing`), ne(pullRequests.id, pr.id)))
            .orderBy(asc(pullRequests.number))
        ).map((row) => row.number)
  // #FEED-314: the newest run that composed it, when it ended in an error.
  const [last] =
    pr.mergeState === `queued` || pr.mergeState === `held`
      ? await db
          .select({ state: mergeTrains.state, error: mergeTrains.error })
          .from(mergeTrains)
          .where(and(eq(mergeTrains.repositoryId, pr.repositoryId), sql`jsonb_exists(${mergeTrains.heads}, ${pr.id})`))
          .orderBy(desc(mergeTrains.createdAt))
          .limit(1)
      : []
  const tree =
    pr.mergeWait === `session` && pr.sessionId && pr.rootSessionId
      ? await db
          .select({
            id: sessions.id,
            parentId: sessions.parentId,
            status: sessions.status,
            busy: sessions.busy,
            background: sessions.background,
            title: sessions.title,
            branch: sessions.branch,
            baseBranch: sessions.baseBranch,
          })
          .from(sessions)
          .where(eq(sessions.rootId, pr.rootSessionId))
      : []
  const watchers = tree.length > 0 ? ((await closeWatchersOf([pr.id])).get(pr.id) ?? []) : []
  const prBases = tree.length > 0 ? await livePrBases(pr.repositoryId) : {}
  const waitingOn = subtreeWorking(pr.sessionId, pr.head, tree, watchers, prBases).map((s) => ({ sessionId: s.id, title: s.title, branch: s.branch, status: s.status }))
  return {
    state: pr.mergeState as PrMergeState,
    wait: pr.mergeWait,
    waitingOn,
    missingPictures: pr.mergeWait === `pictures` ? await postedMissingPictures(db, pr) : [],
    error: last?.state === `error` ? (last.error ?? null) : null,
    position: pr.mergePosition,
    testingWith,
    behind,
    holdReason: (pr.mergeHold as HoldReason | null) ?? null,
    attempts: pr.mergeAttempts,
  }
}

export function resetMergeTrainForTests(): void {
  backoff.clear()
  holdsCache.clear()
  inFlight.clear()
  finished.clear()
  trainConfigs.clear()
}

/** Tests: the direct landing of one run (its base landing meanwhile is a
 *  race no single pass reproduces). */
export async function landDirectForTests(repositoryId: string, runId: string): Promise<void> {
  const [repo] = await db
    .select({
      id: repositories.id,
      teamId: repositories.teamId,
      fullName: repositories.fullName,
      installationId: repoInstallationId(),
      githubId: repoGithubId(),
      provider: repositories.provider,
      defaultBranch: repositories.defaultBranch,
      defaultBranchOverride: repositories.defaultBranchOverride,
      ciConfig: repositories.ciConfig,
    })
    .from(repositories)
    .where(eq(repositories.id, repositoryId))
    .limit(1)
  const [run] = await db.select().from(mergeTrains).where(eq(mergeTrains.id, runId)).limit(1)
  await landDirect(repo!, await forgeFor(forgeRepo(repo!)), run!, run!.units, run!.base, new Date())
}
