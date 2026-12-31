import { repoGithubId, repoInstallationId } from "@/lib/ecode/provider-config"
import { and, desc, eq, gt, inArray, isNotNull, isNull, lt, ne, notInArray, or, sql } from "drizzle-orm"
import {
  checkConclusionFromGithub,
  checkStatusFromGithub,
  checksBrief,
  checksQueuedText,
  checksWakeState,
  checksWakeText,
  headChecksState,
  isFailingCheck,
  PR_CHECKS_QUEUED_FLAG_MINUTES,
  prHeld,
  type PrChecksBrief,
  type PrChecksState,
  type PrChecksUnknown,
} from "@exp/domain-contract/pr-checks"
import { db } from "@/db/connection"
import { ciJobs, ciRuns, messages, pullRequestChecks, pullRequests, repositories, sessions } from "@/db/schema"
import { githubApiHeaders, resolveRepoInstallationToken } from "@/lib/integrations/github-app"
import {
  githubBudgetKey,
  githubBudgetLowForToken,
  githubFetch,
  type GithubClientDeps,
  isGithubRateLimited,
} from "@/lib/integrations/github-client"
import { insertMessage, inSession } from "@/lib/sessions/messages"
import type { Tx } from "@/lib/sessions/tx"
import { generateTxId } from "@/lib/trpc"
import { waitsItsTurn } from "@/lib/ci/busy"
import { gatingRows, mirrorWarning } from "@/lib/ci/mirror-names"
import { TtlPromiseCache } from "@/lib/ttl-promise-cache"
import { LIVE_PR_STATES } from "@/lib/pr-merge-guard"
import { fireWatches } from "@/lib/sessions/watches"
import { mergeOwnChecks } from "@/lib/ci/check-names"
import type { RepositoryCiConfig } from "@exp/db-schema"
import type { ForgeRepo } from "@/lib/ecode/forge"

// EXP-1610 (fixtures/pr-checks.json): CI on a PR, provider-neutral. The ONE
// writer of `pull_request_checks` + `pull_requests.checks_state`: GitHub's
// check_run webhook, the repair read (check_suite/workflow_run completed, the
// next `exponential_pr` op) and — later — eCode's own CI all land here. When
// the aggregate turns success/failure, ONE `pr_checks` line wakes the PR's
// session: that is what replaces agents watching CI.

export interface CheckInput {
  name: string
  status: `queued` | `in_progress` | `completed`
  conclusion: string | null
  startedAt: Date | null
  completedAt: Date | null
  detailsUrl: string | null
}

type CheckRow = typeof pullRequestChecks.$inferSelect

export interface ChecksWrite {
  before: PrChecksState
  after: PrChecksState
  headSha: string
  /** false = a late delivery for an older head, dropped. */
  applied: boolean
  /** #FEED-199: the wake this write settled (null = none yet). */
  wake?: `success` | `failure` | null
}

function parseDate(value: string | null | undefined): Date | null {
  if (!value) return null
  const date = new Date(value)
  return Number.isNaN(date.getTime()) ? null : date
}

/** One GitHub check run (webhook `check_run` or the REST list) → a row. */
export function checkFromGithubRun(run: {
  name?: string
  status?: string | null
  conclusion?: string | null
  started_at?: string | null
  completed_at?: string | null
  details_url?: string | null
  html_url?: string | null
}): CheckInput | null {
  if (!run.name) return null
  const status = checkStatusFromGithub(run.status)
  return {
    name: run.name.slice(0, 255),
    status,
    conclusion: checkConclusionFromGithub(status, run.conclusion),
    startedAt: parseDate(run.started_at),
    completedAt: status === `completed` ? parseDate(run.completed_at) : null,
    // The run's page on GitHub (its logs); `details_url` may point at an
    // external CI, which is the logs link then.
    detailsUrl: run.details_url || run.html_url || null,
  }
}

/** Write the checks of `pullRequestId` at `headSha`. `snapshot` = the
 *  complete list (the repair read): names it lacks are dropped. #FEED-315:
 *  on a GitHub PR whose head is known (`pull_requests.head_sha`), a write
 *  for another commit is dropped; `prHeadSha` = GitHub names the PR's head
 *  (a delivery's `pull_requests[]`, the head branch's tip) and becomes it.
 *  #FEED-392: a hosted (eCode) PR's head = its branch's tip, read here: a
 *  write for another commit (an older head's late job) is dropped, one at
 *  the tip replaces the older head's rows.
 *  Unknown head: a delivery for an older head (its newest start older than
 *  the current head's) is dropped; a newer head replaces the older rows. */
export async function writePullRequestChecks(args: {
  pullRequestId: string
  headSha: string
  checks: readonly CheckInput[]
  snapshot?: boolean
  required?: ReadonlySet<string>
  /** #FEED-199: the PR's current head when the delivery names it (GitHub's
   *  `check_run.pull_requests[].head.sha`). A delivery for another commit
   *  (superseded by a push/rebase) is dropped, never written. */
  prHeadSha?: string | null
  now?: Date
}): Promise<ChecksWrite | null> {
  const now = args.now ?? new Date()
  if (args.prHeadSha && args.prHeadSha !== args.headSha) return null
  const hosted = await hostedHead(args.pullRequestId)
  const result = await db.transaction(async (tx) => {
    const [pr] = await tx
      .select({
        id: pullRequests.id,
        teamId: pullRequests.teamId,
        checksState: pullRequests.checksState,
        headSha: pullRequests.headSha,
        provider: sql<string>`(select ${repositories.provider} from ${repositories} where ${repositories.id} = ${pullRequests.repositoryId})`,
      })
      .from(pullRequests)
      .where(eq(pullRequests.id, args.pullRequestId))
      .limit(1)
      .for(`update`)
    if (!pr) return null
    const before = pr.checksState as PrChecksState
    const github = pr.provider !== `ecode`
    if (hosted && hosted !== args.headSha) {
      // #FEED-392: an older head's job (a late claim or finish after a push)
      // never stands for the branch tip, nor deletes its rows.
      return { before, after: before, headSha: args.headSha, applied: false }
    }
    if (github && args.prHeadSha && pr.headSha !== args.prHeadSha) {
      await tx.update(pullRequests).set({ headSha: args.prHeadSha }).where(eq(pullRequests.id, pr.id))
    } else if (github && !args.prHeadSha && pr.headSha && pr.headSha !== args.headSha) {
      // #FEED-315: an older head's run (cancelled by the push, a
      // workflow_dispatch on the branch) never stands for the head.
      return { before, after: before, headSha: args.headSha, applied: false }
    }
    const existing = await tx
      .select()
      .from(pullRequestChecks)
      .where(eq(pullRequestChecks.pullRequestId, pr.id))
    const older = existing.filter((row) => row.headSha !== args.headSha)
    const headKnown = (github && Boolean(args.prHeadSha || pr.headSha)) || Boolean(hosted)
    if (older.length > 0 && headKnown) {
      await tx
        .delete(pullRequestChecks)
        .where(and(eq(pullRequestChecks.pullRequestId, pr.id), ne(pullRequestChecks.headSha, args.headSha)))
    } else if (older.length > 0) {
      // A late delivery for an older head started before the current head's
      // newest check: drop it. Without start times the newer write wins.
      const oldStarts = older.flatMap((row) => (row.startedAt ? [row.startedAt.getTime()] : []))
      const incoming = args.checks.flatMap((check) => (check.startedAt ? [check.startedAt.getTime()] : []))
      if (oldStarts.length > 0 && incoming.length > 0 && Math.max(...incoming) < Math.max(...oldStarts)) {
        return { before, after: before, headSha: args.headSha, applied: false }
      }
      await tx
        .delete(pullRequestChecks)
        .where(and(eq(pullRequestChecks.pullRequestId, pr.id), ne(pullRequestChecks.headSha, args.headSha)))
    }
    for (const check of args.checks) {
      const required = args.required?.has(check.name) ?? existing.find((row) => row.name === check.name)?.required ?? false
      const values = {
        headSha: args.headSha,
        status: check.status,
        conclusion: check.conclusion as CheckRow[`conclusion`],
        required,
        startedAt: check.startedAt,
        completedAt: check.completedAt,
        detailsUrl: check.detailsUrl,
      }
      await tx
        .insert(pullRequestChecks)
        .values({ teamId: pr.teamId, pullRequestId: pr.id, name: check.name, ...values })
        .onConflictDoUpdate({
          target: [pullRequestChecks.pullRequestId, pullRequestChecks.name],
          set: {
            ...values,
            // Still queued keeps the once-only flag; once it ran, a later
            // re-run's queue wait may be flagged again.
            queuedFlaggedAt: check.status === `queued` ? sql`${pullRequestChecks.queuedFlaggedAt}` : null,
            updatedAt: now,
          },
        })
    }
    if (args.snapshot) {
      const names = args.checks.map((check) => check.name)
      await tx
        .delete(pullRequestChecks)
        .where(
          and(
            eq(pullRequestChecks.pullRequestId, pr.id),
            ...(names.length > 0 ? [notInArray(pullRequestChecks.name, names)] : [])
          )
        )
    }
    const rows = await tx.select().from(pullRequestChecks).where(eq(pullRequestChecks.pullRequestId, pr.id))
    // #FEED-392: a required name without a row yet (a partial write of a new
    // head's run) is not reported: never `success`, so the next read repairs.
    const requiredNames = args.required ?? rows.filter((row) => row.required).map((row) => row.name)
    const after = headChecksState(gatingRows(rows, requiredNames), requiredNames)
    if (after !== before) {
      await generateTxId(tx)
      await tx.update(pullRequests).set({ checksState: after, updatedAt: now }).where(eq(pullRequests.id, pr.id))
    }
    // #FEED-199 (fixture `wake`): a wake means the REQUIRED checks reported
    // a real outcome at this head; a cancelled run reports nothing.
    const required = args.required ?? new Set(rows.filter((row) => row.required).map((row) => row.name))
    // #EXP-2857: a `github …` check neither fails nor delays the wake.
    const wake = checksWakeState(gatingRows(rows, required), required)?.state ?? null
    return { before, after, headSha: args.headSha, applied: true, wake }
  })
  // Once per PR, head and state (postChecksWake dedupes), so every write that
  // settles may ask.
  if (result?.applied && result.wake) {
    await postChecksWake({
      pullRequestId: args.pullRequestId,
      headSha: result.headSha,
      state: result.wake,
      ...(args.required ? { required: args.required } : {}),
    })
  }
  return result
}

/** #FEED-392: a live hosted PR's head = its branch's tip (its
 *  `head_sha` is stamped only on close/merge); null = not hosted, or no tip
 *  readable (the branch is gone: the start-time rule decides). */
async function hostedHead(pullRequestId: string): Promise<string | null> {
  const [row] = await db
    .select({
      head: pullRequests.head,
      state: pullRequests.state,
      repositoryId: repositories.id,
      fullName: repositories.fullName,
      provider: repositories.provider,
    })
    .from(pullRequests)
    .innerJoin(repositories, eq(repositories.id, pullRequests.repositoryId))
    .where(eq(pullRequests.id, pullRequestId))
    .limit(1)
  if (!row || row.provider !== `ecode` || !(LIVE_PR_STATES as readonly string[]).includes(row.state)) return null
  try {
    const { forgeFor } = await import(`@/lib/ecode/forge`)
    const repo: ForgeRepo = { id: row.repositoryId, fullName: row.fullName, provider: `ecode` }
    return (await (await forgeFor(repo)).readBranch(repo, row.head)) || null
  } catch (err) {
    console.error(`[pr-checks] head of ${pullRequestId} unreadable`, err)
    return null
  }
}

/** #FEED-392: a hosted PR's required check names (the forge's + the
 *  repo's own); empty for a GitHub PR (its rows' flags say) or on a failed read. */
async function hostedRequired(pullRequestId: string): Promise<string[]> {
  const [row] = await db
    .select({
      base: pullRequests.base,
      repositoryId: repositories.id,
      fullName: repositories.fullName,
      provider: repositories.provider,
      ciConfig: repositories.ciConfig,
    })
    .from(pullRequests)
    .innerJoin(repositories, eq(repositories.id, pullRequests.repositoryId))
    .where(eq(pullRequests.id, pullRequestId))
    .limit(1)
  if (!row || row.provider !== `ecode`) return []
  try {
    const { forgeFor } = await import(`@/lib/ecode/forge`)
    const repo: ForgeRepo = { id: row.repositoryId, fullName: row.fullName, provider: `ecode` }
    const forgeRequired = await (await forgeFor(repo)).requiredChecks(repo, row.base)
    const { withRepoRequired } = await import(`@/lib/ci/required`)
    return withRepoRequired(row.ciConfig, forgeRequired)
  } catch {
    return []
  }
}

// ── wake ─────────────────────────────────────────────────────────────────

const sessionCols = {
  id: sessions.id,
  rootId: sessions.rootId,
  teamId: sessions.teamId,
  shared: sessions.shared,
  userId: sessions.userId,
  status: sessions.status,
}

/** The live session a PR's CI line wakes: its opener while live, else the
 *  chat's root; null when both ended (nobody to tell). */
async function wakeTarget(
  tx: Tx,
  pr: { rootSessionId: string | null; sessionId: string | null }
) {
  for (const id of [pr.sessionId, pr.rootSessionId]) {
    if (!id) continue
    const [row] = await tx.select(sessionCols).from(sessions).where(eq(sessions.id, id)).limit(1)
    if (row && row.status !== `ended`) return row
  }
  return null
}

async function postPrChecksLine(
  tx: Tx,
  args: {
    pullRequestId: string
    body: string
    checksState: `success` | `failure` | `queued`
    headSha: string | null
    /** Skip when this PR's line for the same head and state exists. */
    dedupe: boolean
  }
): Promise<boolean> {
  const [pr] = await tx
    .select({ rootSessionId: pullRequests.rootSessionId, sessionId: pullRequests.sessionId })
    .from(pullRequests)
    .where(eq(pullRequests.id, args.pullRequestId))
    .limit(1)
  if (!pr) return false
  const target = await wakeTarget(tx, pr)
  if (!target) return false
  if (args.dedupe) {
    const [seen] = await tx
      .select({ id: messages.id })
      .from(messages)
      .where(
        and(
          inSession(target.id),
          sql`${messages.card}->>'event' = 'pr_checks'`,
          sql`${messages.card}->>'pullRequestId' = ${args.pullRequestId}`,
          sql`${messages.card}->>'checksState' = ${args.checksState}`,
          args.headSha ? sql`${messages.card}->>'headSha' = ${args.headSha}` : undefined
        )
      )
      .limit(1)
    if (seen) return false
  }
  await generateTxId(tx)
  // Pending input: the session
  // wakes and reads the line; nobody watches CI.
  await insertMessage(tx, target, {
    authorKind: `user`,
    authorId: target.userId,
    body: args.body,
    card: {
      kind: `event`,
      event: `pr_checks`,
      pullRequestId: args.pullRequestId,
      checksState: args.checksState,
      ...(args.headSha ? { headSha: args.headSha } : {}),
    },
  })
  return true
}

/** CI left pending: `CI on #N: success / failure (names)`, once per PR,
 *  head and state. Never throws. */
export async function postChecksWake(args: {
  pullRequestId: string
  headSha: string
  state: `success` | `failure`
  required?: ReadonlySet<string>
}): Promise<boolean> {
  try {
    return await db.transaction(async (tx) => {
      const [pr] = await tx
        .select({ number: pullRequests.number, state: pullRequests.state })
        .from(pullRequests)
        .where(eq(pullRequests.id, args.pullRequestId))
        .limit(1)
      if (!pr || !(LIVE_PR_STATES as readonly string[]).includes(pr.state)) return false
      const rows = await tx.select().from(pullRequestChecks).where(eq(pullRequestChecks.pullRequestId, args.pullRequestId))
      // Head-only: a line for a commit the rows no longer hold is stale.
      if (rows.length > 0 && rows.every((row) => row.headSha !== args.headSha)) return false
      const required = args.required ?? new Set(rows.filter((row) => row.required).map((row) => row.name))
      const gating = gatingRows(rows, required)
      const gated = checksWakeState(gating, required)?.gated ?? gating
      const failing = gated
        .filter((row) => isFailingCheck(row) && row.conclusion !== `cancelled`)
        .map((row) => ({ name: row.name, detailsUrl: row.detailsUrl }))
      const body = `${checksWakeText(pr.number, args.state, failing)}${mirrorWarning(rows, required)}`
      // #NEW-49: every session watching this PR's CI hears it too (once).
      // #EXP-2384: they stay for the next head; once per head and state.
      const watchers = await fireWatches(tx, {
        kind: `pr_checks`,
        subjectId: args.pullRequestId,
        text: body,
        settled: `${args.headSha}:${args.state}`,
      })
      const posted = await postPrChecksLine(tx, {
        pullRequestId: args.pullRequestId,
        body,
        checksState: args.state,
        headSha: args.headSha,
        dedupe: true,
      })
      return posted || watchers.length > 0
    })
  } catch (err) {
    console.error(`[pr-checks] wake for ${args.pullRequestId} failed`, err)
    return false
  }
}

/** Watchdog: a check still queued `queuedFlagMinutes` after it was created
 *  is flagged into the PR's session ONCE (no runner took it). → how many
 *  PRs were flagged. */
export async function flagQueuedChecks(now: Date = new Date()): Promise<number> {
  const cutoff = new Date(now.getTime() - PR_CHECKS_QUEUED_FLAG_MINUTES * 60_000)
  const stale = await db
    .select({ id: pullRequestChecks.id, pullRequestId: pullRequestChecks.pullRequestId, name: pullRequestChecks.name })
    .from(pullRequestChecks)
    .innerJoin(pullRequests, eq(pullRequests.id, pullRequestChecks.pullRequestId))
    .where(
      and(
        eq(pullRequestChecks.status, `queued`),
        isNull(pullRequestChecks.queuedFlaggedAt),
        // GitHub stamps a queued run's start at creation; eCode may not.
        lt(sql`coalesce(${pullRequestChecks.startedAt}, ${pullRequestChecks.createdAt})`, cutoff),
        inArray(pullRequests.state, [...LIVE_PR_STATES])
      )
    )
    .limit(200)
  const byPr = new Map<string, typeof stale>()
  for (const row of stale) byPr.set(row.pullRequestId, [...(byPr.get(row.pullRequestId) ?? []), row])
  let flagged = 0
  for (const [pullRequestId, rows] of byPr) {
    try {
      const posted = await db.transaction(async (tx) => {
        // The conditional stamp claims the rows (a concurrent tick gets none).
        const claimed = await tx
          .update(pullRequestChecks)
          .set({ queuedFlaggedAt: now })
          .where(and(inArray(pullRequestChecks.id, rows.map((row) => row.id)), isNull(pullRequestChecks.queuedFlaggedAt)))
          .returning({ id: pullRequestChecks.id, name: pullRequestChecks.name })
        if (claimed.length === 0) return false
        const [pr] = await tx
          .select({ number: pullRequests.number })
          .from(pullRequests)
          .where(eq(pullRequests.id, pullRequestId))
          .limit(1)
        if (!pr) return false
        // #EXP-2512: a runner that declined the job = expected, said so.
        const runs = await tx
          .select({ id: ciRuns.id, pullRequestId: ciRuns.pullRequestId, state: ciRuns.state })
          .from(ciRuns)
          .where(and(eq(ciRuns.pullRequestId, pullRequestId), eq(ciRuns.state, `pending`)))
          .orderBy(desc(ciRuns.createdAt))
        const jobs =
          runs.length === 0
            ? []
            : await tx
                .select({
                  runId: ciJobs.runId,
                  status: ciJobs.status,
                  position: ciJobs.position,
                  heldBy: ciJobs.heldBy,
                  heldReason: ciJobs.heldReason,
                })
                .from(ciJobs)
                .where(and(inArray(ciJobs.runId, runs.map((run) => run.id)), isNotNull(ciJobs.heldReason)))
        const held = prHeld({ state: `checks`, pullRequestId }, runs, jobs)
        const names = claimed.map((row) => row.name)
        // #EXP-2994: a busy runner is no missing one.
        const busy = !held && (await waitsItsTurn(tx, pullRequestId, names, now))
        const required = busy
          ? await tx
              .select({ name: pullRequestChecks.name })
              .from(pullRequestChecks)
              .where(and(eq(pullRequestChecks.pullRequestId, pullRequestId), eq(pullRequestChecks.required, true)))
          : []
        const optional = required.length > 0 && !required.some((row) => names.includes(row.name))
        return postPrChecksLine(tx, {
          pullRequestId,
          body: checksQueuedText(pr.number, names, held, busy ? { optional } : null),
          checksState: `queued`,
          headSha: null,
          // The conditional stamp above is the once-only guard.
          dedupe: false,
        })
      })
      if (posted) flagged++
    } catch (err) {
      console.error(`[pr-checks] queued flag for ${pullRequestId} failed`, err)
    }
  }
  return flagged
}

// ── GitHub: webhook routing + the repair read ─────────────────────────────

/** #FEED-315: GitHub's `pull_request` opened / synchronize / reopened names
 *  the PR's head: every team's live row of it records that commit (the one
 *  its check rows are about). → the rows written. */
export async function recordGithubPullRequestHead(opts: {
  repositoryIds: readonly string[]
  number: number
  headSha: string
}): Promise<string[]> {
  const rows = await db
    .update(pullRequests)
    .set({ headSha: opts.headSha })
    .where(
      and(
        inArray(pullRequests.repositoryId, [...opts.repositoryIds]),
        eq(pullRequests.number, opts.number),
        inArray(pullRequests.state, [...LIVE_PR_STATES])
      )
    )
    .returning({ id: pullRequests.id })
  return rows.map((row) => row.id)
}

/** The tracked live PRs a GitHub check delivery is about: the PRs of its repositories by
 *  number (the payload's `pull_requests`) or, when GitHub sends none (a fork
 *  or a push before the PR), by head branch. Every team that connected the
 *  repo has its own row. */
export async function pullRequestsForCheck(opts: {
  repositoryIds: readonly string[]
  numbers: readonly number[]
  headBranch: string | null
}): Promise<Array<{ id: string; number: number; repositoryId: string; base: string }>> {
  const match = [
    ...(opts.numbers.length > 0 ? [inArray(pullRequests.number, [...opts.numbers])] : []),
    ...(opts.headBranch ? [eq(pullRequests.head, opts.headBranch)] : []),
  ]
  if (match.length === 0) return []
  return db
    .select({ id: pullRequests.id, number: pullRequests.number, repositoryId: pullRequests.repositoryId, base: pullRequests.base })
    .from(pullRequests)
    .where(
      and(
        inArray(pullRequests.repositoryId, [...opts.repositoryIds]),
        inArray(pullRequests.state, [...LIVE_PR_STATES]),
        or(...match)
      )
    )
}

// The base branch's required checks (classic branch protection + rulesets),
// cached 10 min per repo+branch; conditional GETs make the refresh free. A
// read the App may not do (no permission, no protection) = none required.
// #FEED-221: a read that FAILED (rate limited, GitHub down) is undefined and
// never cached: "none required" would rewrite every row's flag to false.
const requiredCache = new TtlPromiseCache<Set<string>>({ ttlMs: 10 * 60_000, maxEntries: 500 })

export function requiredChecksFor(repoFullName: string, base: string, token: string): Promise<Set<string> | undefined> {
  // No checks readable on this installation = no checks known: which of them
  // would be required does not matter, so its two reads are not spent.
  if (checksDenied(token)) return Promise.resolve(new Set())
  return requiredCache.get(`${repoFullName}#${base}`, async () => {
    const names = new Set<string>()
    const branch = encodeURIComponent(base)
    {
      const res = await githubFetch(`/repos/${repoFullName}/branches/${branch}`, { headers: githubApiHeaders(token) })
      if (res.status >= 500) throw new Error(`GitHub returned ${res.status}`)
      if (res.ok) {
        const data = (await res.json()) as {
          protection?: { required_status_checks?: { contexts?: string[]; checks?: Array<{ context?: string }> } }
        }
        const rsc = data.protection?.required_status_checks
        for (const context of rsc?.contexts ?? []) names.add(context)
        for (const check of rsc?.checks ?? []) if (check.context) names.add(check.context)
      }
      const rules = await githubFetch(`/repos/${repoFullName}/rules/branches/${branch}`, { headers: githubApiHeaders(token) })
      if (rules.status >= 500) throw new Error(`GitHub returned ${rules.status}`)
      if (rules.ok) {
        const data = (await rules.json()) as Array<{
          type?: string
          parameters?: { required_status_checks?: Array<{ context?: string }> }
        }>
        for (const rule of Array.isArray(data) ? data : []) {
          if (rule.type !== `required_status_checks`) continue
          for (const check of rule.parameters?.required_status_checks ?? []) if (check.context) names.add(check.context)
        }
      }
    }
    return names
  }).catch((err: unknown) => {
    if (!isGithubRateLimited(err)) console.error(`[pr-checks] required checks of ${repoFullName}@${base}`, err)
    return undefined
  })
}

// A GitHub App without "Checks: Read-only" gets a 403 ("Resource not
// accessible by integration") on every check-runs read. github-client already
// turned a rate-limit 403 into a throw, so a 403 that reaches here is that
// refusal: it is remembered PER INSTALLATION for a while, so a missing
// permission costs ~nothing (no checks known) instead of one call per live PR
// per minute, and it is logged once per installation.
export const CHECKS_DENIED_TTL_MS = 45 * 60_000
const deniedUntil = new Map<string, number>()

/** True while `token`'s installation is known to lack checks:read. */
export function checksDenied(token: string, now: number = Date.now()): boolean {
  const key = githubBudgetKey(token)
  const until = deniedUntil.get(key)
  if (until === undefined) return false
  if (until > now) return true
  deniedUntil.delete(key)
  return false
}

function markChecksDenied(token: string, repoFullName: string, now: number): void {
  const key = githubBudgetKey(token)
  const known = deniedUntil.has(key)
  deniedUntil.set(key, now + CHECKS_DENIED_TTL_MS)
  if (!known) {
    console.warn(
      `[pr-checks] GitHub refused the check runs of ${repoFullName} (${key}): the GitHub App needs Repository permissions "Checks: Read-only" and "Actions: Read-only" plus the Check run, Check suite and Workflow run events, accepted on the installation. Until then no checks are known; retrying in ${CHECKS_DENIED_TTL_MS / 60_000} min.`
    )
  }
}

// 100 = GitHub's page cap; past MAX_PAGES the list is not a full snapshot.
const CHECK_RUNS_PER_PAGE = 100
const CHECK_RUNS_MAX_PAGES = 5

/** GitHub's check runs at `ref` (a sha or branch), or null when they cannot
 *  be read (no checks:read yet, rate limited, gone): "no checks known".
 *  `complete` = false when more runs exist than were read (no snapshot). */
export async function fetchGithubCheckRuns(
  repoFullName: string,
  ref: string,
  token: string,
  deps: GithubClientDeps = {}
): Promise<{ headSha: string | null; checks: CheckInput[]; complete: boolean } | null> {
  const now = deps.now?.() ?? Date.now()
  if (checksDenied(token, now)) return null
  const path = ref.split(`/`).map(encodeURIComponent).join(`/`)
  const runs: Array<Parameters<typeof checkFromGithubRun>[0] & { head_sha?: string }> = []
  let complete = false
  for (let page = 1; page <= CHECK_RUNS_MAX_PAGES; page++) {
    let res: Response
    try {
      res = await githubFetch(
        `/repos/${repoFullName}/commits/${path}/check-runs?filter=latest&per_page=${CHECK_RUNS_PER_PAGE}&page=${page}`,
        { headers: githubApiHeaders(token) },
        deps
      )
    } catch (err) {
      if (!isGithubRateLimited(err)) console.error(`[pr-checks] check runs of ${repoFullName}@${ref}`, err)
      return null
    }
    if (res.status === 403) {
      markChecksDenied(token, repoFullName, now)
      return null
    }
    // 404/422 = no such ref.
    if (!res.ok) return null
    const data = (await res.json()) as {
      total_count?: number
      check_runs?: Array<Parameters<typeof checkFromGithubRun>[0] & { head_sha?: string }>
    }
    const batch = data.check_runs ?? []
    runs.push(...batch)
    const total = typeof data.total_count === `number` ? data.total_count : null
    if (batch.length < CHECK_RUNS_PER_PAGE || (total !== null && runs.length >= total)) {
      complete = true
      break
    }
  }
  // filter=latest already keeps one run per name; keep the first anyway.
  const byName = new Map<string, CheckInput>()
  for (const run of runs) {
    const check = checkFromGithubRun(run)
    if (check && !byName.has(check.name)) byName.set(check.name, check)
  }
  return { headSha: runs[0]?.head_sha ?? null, checks: [...byName.values()], complete }
}

// One repair read per PR per minute, however many ops/deliveries ask.
const REPAIR_THROTTLE_MS = 60_000
const lastRepair = new Map<string, number>()
// #FEED-198 (fixture `unknownText`): what the PR's last read found while it
// found no checks, so `exponential_pr` can say why a PR has none.
const lastUnknown = new Map<string, PrChecksUnknown>()

/** Re-read a live PR's checks from GitHub (a missed delivery, the next `pr`
 *  op, the GITHUB_POLLING poller). `headSha` = the PR's head commit when the
 *  caller knows it (read at that commit, never at whatever the branch points
 *  to by then); else the head branch. Throttled; never throws. */
export async function repairPullRequestChecks(
  pullRequestId: string,
  now: number = Date.now(),
  opts: { headSha?: string | null } = {}
): Promise<void> {
  const last = lastRepair.get(pullRequestId)
  if (last !== undefined && now - last < REPAIR_THROTTLE_MS) return
  lastRepair.set(pullRequestId, now)
  if (lastRepair.size > 5_000) {
    lastRepair.clear()
    lastUnknown.clear()
  }
  try {
    const [row] = await db
      .select({
        id: pullRequests.id,
        head: pullRequests.head,
        base: pullRequests.base,
        state: pullRequests.state,
        headSha: pullRequests.headSha,
        repositoryId: repositories.id,
        provider: repositories.provider,
        ciConfig: repositories.ciConfig,
        fullName: repositories.fullName,
        installationId: repoInstallationId(),
        githubId: repoGithubId(),
      })
      .from(pullRequests)
      .innerJoin(repositories, eq(repositories.id, pullRequests.repositoryId))
      .where(eq(pullRequests.id, pullRequestId))
      .limit(1)
    if (!row || !(LIVE_PR_STATES as readonly string[]).includes(row.state)) return
    if (row.provider === `ecode`) {
      await repairOwnChecks(row, opts.headSha ?? null)
      return
    }
    const token = await resolveRepoInstallationToken(row.fullName, { fallbackInstallationId: row.installationId, sameInstallation: true, ...(row.githubId != null ? { repositoryId: row.githubId } : {}) })
    if (!token) {
      lastUnknown.set(row.id, `not_installed`)
      return
    }
    // #FEED-315: a caller's commit is read only when it is the PR's head
    // (or no head is known): a superseded suite's commit says nothing about
    // the head. Else the head branch, whose tip IS the head.
    const atSha = opts.headSha && (!row.headSha || row.headSha === opts.headSha) ? opts.headSha : null
    const runs = await fetchGithubCheckRuns(row.fullName, atSha || row.head, token)
    const headSha = runs?.headSha ?? atSha ?? null
    const branchTip = !atSha && runs?.headSha ? runs.headSha : null
    // #EXP-1617: our own CI's checks are part of the snapshot (GitHub does
    // not know them); a GitHub name wins a clash (so the checks we plan from
    // a GitHub repo's workflows are named `ecode <job>`, #EXP-2078).
    const own =
      headSha && runs
        ? await import(`@/lib/ci/own-checks`)
            .then((m) => m.ownPullRequestChecks(row.id, headSha))
            .catch(() => [])
        : []
    if (runs && own.length > 0) {
      runs.checks = mergeOwnChecks(runs.checks, own)
    }
    if (!runs || !headSha || runs.checks.length === 0) {
      lastUnknown.set(row.id, runs ? `no_runs` : checksDenied(token) ? `no_permission` : `unreadable`)
      // No run at the head at all: nothing known (an older head's rows go).
      if (runs && runs.checks.length === 0) {
        await db.delete(pullRequestChecks).where(eq(pullRequestChecks.pullRequestId, row.id))
        await db.update(pullRequests).set({ checksState: `none`, updatedAt: new Date() }).where(and(eq(pullRequests.id, row.id), ne(pullRequests.checksState, `none`)))
      }
      return
    }
    lastUnknown.delete(row.id)
    const required = await requiredChecksFor(row.fullName, row.base, token)
    // A list cut at the page cap is no full snapshot: upsert, drop nothing.
    await writePullRequestChecks({
      pullRequestId: row.id,
      headSha,
      checks: runs.checks,
      snapshot: runs.complete,
      ...(branchTip ? { prHeadSha: branchTip } : {}),
      ...(required ? { required } : {}),
    })
  } catch (err) {
    lastUnknown.set(pullRequestId, `unreadable`)
    console.error(`[pr-checks] repair of ${pullRequestId} failed`, err)
  }
}

/** #EXP-2192: a hosted PR's checks are our own CI's (no GitHub to ask, so
 *  never `not_installed`): the rows of our runs at its head. */
async function repairOwnChecks(
  row: { id: string; head: string; base: string; headSha: string | null; repositoryId: string; ciConfig: RepositoryCiConfig | null; fullName: string },
  knownHead: string | null
): Promise<void> {
  lastUnknown.delete(row.id)
  const { forgeFor } = await import(`@/lib/ecode/forge`)
  const repo: ForgeRepo = { id: row.repositoryId, fullName: row.fullName, provider: `ecode` }
  const forge = await forgeFor(repo)
  const headSha = knownHead || (await forge.readBranch(repo, row.head)) || row.headSha
  if (!headSha) return
  const { ownPullRequestChecks } = await import(`@/lib/ci/own-checks`)
  const { repairMirrorChecks } = await import(`@/lib/ci/mirror-checks`)
  const own = [
    ...(await ownPullRequestChecks(row.id, headSha)),
    // #EXP-2857: what GitHub's runners reported for the mirrored branch.
    ...(await repairMirrorChecks(row.repositoryId, headSha, row.ciConfig)),
  ]
  if (own.length === 0) {
    // No run of ours at the head: nothing known (an older head's rows go).
    await db.delete(pullRequestChecks).where(eq(pullRequestChecks.pullRequestId, row.id))
    await db.update(pullRequests).set({ checksState: `none`, updatedAt: new Date() }).where(and(eq(pullRequests.id, row.id), ne(pullRequests.checksState, `none`)))
    return
  }
  const forgeRequired = await forge.requiredChecks(repo, row.base).catch(() => null)
  const { withRepoRequired } = await import(`@/lib/ci/required`)
  const required = forgeRequired ? new Set(withRepoRequired(row.ciConfig, forgeRequired)) : undefined
  await writePullRequestChecks({ pullRequestId: row.id, headSha, checks: own, snapshot: true, ...(required ? { required } : {}) })
}

/** The GITHUB_POLLING poller (no webhooks): a live PR's checks are re-read
 *  when they are not settled (none/pending) or were read at an older head
 *  than `headSha` (a push after a green run). → whether it repaired. */
export async function repairPullRequestChecksIfStale(
  pullRequestId: string,
  headSha: string | null,
  now: number = Date.now()
): Promise<boolean> {
  const [pr] = await db
    .select({ checksState: pullRequests.checksState })
    .from(pullRequests)
    .where(eq(pullRequests.id, pullRequestId))
    .limit(1)
  if (!pr) return false
  let stale = pr.checksState === `none` || pr.checksState === `pending`
  if (!stale && headSha) {
    const [other] = await db
      .select({ id: pullRequestChecks.id })
      .from(pullRequestChecks)
      .where(and(eq(pullRequestChecks.pullRequestId, pullRequestId), ne(pullRequestChecks.headSha, headSha)))
      .limit(1)
    stale = Boolean(other)
  }
  if (!stale) return false
  await repairPullRequestChecks(pullRequestId, now, { headSha })
  return true
}

// The watchdog's CI sweep (fixtures/pr-checks.json SWEEP). A live PR whose
// checks are pending is re-read while it moved in the last PENDING window; a
// PR with none known only right after it opened or was pushed (no CI may
// exist at all).
export const CHECKS_SWEEP_PENDING_MS = 6 * 60 * 60_000
export const CHECKS_SWEEP_NONE_MS = 30 * 60_000
export const CHECKS_SWEEP_BATCH = 50

/**
 * Batch 3 (CI wake reliability): the App's check_run/check_suite/
 * workflow_run deliveries are an install-time grant a person accepts, and
 * without them the ONLY writer was the next `exponential_pr` op: a chat
 * that ended its turn as told never heard its CI go green (0f6fb188: #1714
 * green 02:34, its line 03:00 off a merge call). So every watchdog tick
 * repairs the unsettled live PRs itself (throttled per PR, skipped on a low
 * installation budget); the webhook stays the fast path. → PRs re-read.
 * `scope` = one team's PRs only (#EXP-2984: the tests share one database).
 */
export async function sweepUnsettledChecks(now: Date = new Date(), scope: { teamId?: string } = {}): Promise<number> {
  const rows = await db
    .select({
      id: pullRequests.id,
      head: pullRequests.head,
      fullName: repositories.fullName,
      installationId: repoInstallationId(),
      githubId: repoGithubId(),
    })
    .from(pullRequests)
    .innerJoin(repositories, eq(repositories.id, pullRequests.repositoryId))
    .where(
      and(
        inArray(pullRequests.state, [...LIVE_PR_STATES]),
        scope.teamId ? eq(pullRequests.teamId, scope.teamId) : undefined,
        or(
          and(
            eq(pullRequests.checksState, `pending`),
            gt(pullRequests.updatedAt, new Date(now.getTime() - CHECKS_SWEEP_PENDING_MS))
          ),
          and(
            eq(pullRequests.checksState, `none`),
            gt(pullRequests.updatedAt, new Date(now.getTime() - CHECKS_SWEEP_NONE_MS))
          ),
          // #FEED-315: red on rows of another commit than its head (a push
          // whose own runs never reached us): read the head again.
          and(
            eq(pullRequests.checksState, `failure`),
            ne(repositories.provider, `ecode`),
            isNotNull(pullRequests.headSha),
            sql`exists (select 1 from ${pullRequestChecks} where ${pullRequestChecks.pullRequestId} = ${pullRequests.id} and ${pullRequestChecks.headSha} <> ${pullRequests.headSha})`
          )
        )
      )
    )
    .orderBy(desc(pullRequests.updatedAt))
    .limit(CHECKS_SWEEP_BATCH)
  let swept = 0
  for (const row of rows) {
    const last = lastRepair.get(row.id)
    if (last !== undefined && now.getTime() - last < REPAIR_THROTTLE_MS) continue
    try {
      const token = await resolveRepoInstallationToken(row.fullName, { fallbackInstallationId: row.installationId, sameInstallation: true, ...(row.githubId != null ? { repositoryId: row.githubId } : {}) })
      // Interactive reads (an agent's op, a person's merge) keep the rest.
      if (!token || checksDenied(token, now.getTime()) || githubBudgetLowForToken(token, now.getTime())) continue
    } catch {
      continue
    }
    await repairPullRequestChecks(row.id, now.getTime())
    swept++
  }
  return swept
}

/** What `exponential_pr` returns as `checks`. A live PR whose state is not
 *  settled (none/pending, or #FEED-392 success with a required name missing)
 *  is repaired first (throttled), so a lost delivery heals on the agent's
 *  next read. */
export async function pullRequestChecksBrief(
  pullRequestId: string,
  opts: { repair?: boolean } = {}
): Promise<PrChecksBrief> {
  const load = async () => {
    const [pr] = await db
      .select({ checksState: pullRequests.checksState, state: pullRequests.state })
      .from(pullRequests)
      .where(eq(pullRequests.id, pullRequestId))
      .limit(1)
    const rows = await db.select().from(pullRequestChecks).where(eq(pullRequestChecks.pullRequestId, pullRequestId))
    return { pr, rows }
  }
  let { pr, rows } = await load()
  // #FEED-392: every required name shows; a missing one is pending, and a
  // stored success with one missing is repaired like none/pending.
  const hosted = await hostedRequired(pullRequestId)
  const requiredOf = (list: typeof rows) => [...list.filter((row) => row.required).map((row) => row.name), ...hosted]
  const unsettled =
    pr?.checksState === `none` ||
    pr?.checksState === `pending` ||
    (pr?.checksState === `success` && headChecksState(gatingRows(rows, requiredOf(rows)), requiredOf(rows)) === `pending`)
  if (opts.repair !== false && pr && (LIVE_PR_STATES as readonly string[]).includes(pr.state) && unsettled) {
    await repairPullRequestChecks(pullRequestId)
    ;({ pr, rows } = await load())
  }
  const required = rows.length > 0 ? requiredOf(rows) : []
  return checksBrief((pr?.checksState ?? `none`) as PrChecksState, rows, lastUnknown.get(pullRequestId), required)
}

/** The rows the merge gate reads. */
export async function loadPullRequestChecks(pullRequestId: string): Promise<CheckRow[]> {
  return db.select().from(pullRequestChecks).where(eq(pullRequestChecks.pullRequestId, pullRequestId))
}

/** Test hook. */
export function resetPrChecksForTests(): void {
  lastRepair.clear()
  lastUnknown.clear()
  requiredCache.clear()
  deniedUntil.clear()
}
