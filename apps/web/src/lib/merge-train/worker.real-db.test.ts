// @vitest-environment node
import { afterAll, afterEach, beforeEach, describe, expect, it, vi } from "vitest"
import { and, asc, eq, inArray, sql } from "drizzle-orm"
import { heldText } from "@exp/domain-contract/merge-train"
import type { TrainCheck, TrainPipelineInputs, TrainPipelineOutcome, TrainPipelineUnit } from "@exp/domain-contract/merge-train"
import { db } from "@/db/connection"
import { agents, boards, ciFlakes, ciJobs, ciRuns, commitChecks, devices, mergeTrainEvents, mergeTrains, messages, pullRequestChecks, pullRequests, repositories, sessions, teamMembers, teams } from "@/db/schema"
import { probeRealDb, retryingConflict } from "@/test/real-db"
import { inSession, insertMessage } from "@/lib/sessions/messages"
import { partialForgeForTests, type Forge } from "@/lib/ecode/forge"

// EXP-1709 against the REAL migrated Postgres with an in-memory forge: the
// worker composes, dispatches, reads the verdict, re-runs, bisects,
// fast-forwards, lands (pr_merged + the PR's merged line + Closed with a
// comment), bounces and holds, exactly as merge-train.json says.

vi.mock(`@/lib/pull-requests`, async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/pull-requests")>()),
  syncPullRequestBodies: async () => {},
}))
vi.mock(`@/lib/integrations/notifications`, () => ({
  fireAndForgetSessionMessageNotify: () => {},
  fireAndForgetPrNotify: () => {},
  notifySessionBlocked: async () => {},
}))
vi.mock(`@/lib/steer`, async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/steer")>()),
  relayPostNudge: async () => ({ delivered: false }),
  relayPostKill: async () => ({ delivered: false }),
  relayPostInterrupt: async () => ({ delivered: false }),
}))
vi.mock(`@/lib/integrations/github-app`, async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/integrations/github-app")>()),
  resolveRepoInstallationToken: async () => null,
  // #EXP-2534: the GitHub mirror of a bridged train is covered by the App.
  resolveRepoInstallationTokenInfo: async (fullName: string) => (fullName.startsWith(`gh/`) ? { token: `ghs_bridge`, installationId: 1 } : null),
}))
// #EXP-2580: the same-head retry re-runs CI runs this in-memory world has
// none of: a case decides what the retry does (`retried`).
const retried = { calls: [] as Array<{ sha: string; names: readonly string[] }>, then: null as ((sha: string) => void) | null }
vi.mock(`@/lib/merge-train/retry`, async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/merge-train/retry")>()),
  retryFailedAt: async (repositoryId: string, sha: string, names: readonly string[]) => {
    if (!retried.then) return 0
    retried.calls.push({ sha, names })
    retried.then(sha)
    // As the real one: the retried checks read as queued again.
    const { db: conn } = await import(`@/db/connection`)
    const { commitChecks: rows } = await import(`@/db/schema`)
    const orm = await import(`drizzle-orm`)
    await conn.update(rows).set({ status: `queued`, conclusion: null }).where(orm.and(orm.eq(rows.repositoryId, repositoryId), orm.eq(rows.sha, sha)))
    return 1
  },
}))
vi.mock(`@/lib/integrations/github-client`, async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/integrations/github-client")>()),
  githubFetch: async () => new Response(`{}`, { status: 404 }),
}))

const ready = await probeRealDb(`
  SELECT (EXISTS (SELECT 1 FROM pg_proc WHERE proname = 'populate_message_session_mirrors')
    AND to_regclass('public.merge_trains') IS NOT NULL) AS ok
`)
if (!ready.ok) console.info(`[merge-train worker.real-db] skipped: ${ready.reason}`)

const { sendSession } = await import(`@/lib/sessions/send`)
const { applyPullRequestBase, recordPullRequestOpened } = await import(`@/lib/integrations/pr-sync`)
const worker = await import(`@/lib/merge-train/worker`)
const { endSession } = await import(`@/lib/sessions/lifecycle`)
const { ForgeError, setForgeForTests } = await import(`@/lib/ecode/forge`)
const { confirmRetry } = await import(`@/lib/merge-train/confirm`)
confirmRetry.delaysMs = [0, 0, 0]

const id8 = () => crypto.randomUUID().slice(0, 8)
const made = { teams: [] as string[], users: [] as string[] }

afterAll(async () => {
  if (!ready.ok) return
  if (made.teams.length) await retryingConflict(() => db.execute(sql`DELETE FROM teams WHERE id IN ${sql.raw(`('${made.teams.join(`','`)}')`)}`))
  if (made.users.length) await retryingConflict(() => db.execute(sql`DELETE FROM users WHERE id IN ${sql.raw(`('${made.users.join(`','`)}')`)}`))
})

// ── the in-memory forge ──────────────────────────────────────────────────

interface FakePr {
  headSha: string
  title: string
  state: `open` | `closed`
  draft: boolean
  mergeable?: boolean | null
  updatedAt?: Date | null
}

class FakeForge {
  branch = new Map<string, string>([[`main`, `base0`]])
  prs = new Map<number, FakePr>()
  dispatches: Array<{ inputs: TrainPipelineInputs; units: TrainPipelineUnit[] }> = []
  closed: Array<{ number: number; sha: string }> = []
  squashed: number[] = []
  /** #FEED-318: the direct merges asked with `method: merge`. */
  merged: number[] = []
  /** #FEED-318: an engine from before `units[].method` squashes and echoes nothing. */
  oldEngine = false
  missingPipeline = false
  /** #FEED-314: the forge refuses a direct merge (no conflict). */
  squashRefusal: { message: string; transient: boolean } | null = null
  required = [`gate`]
  /** #FEED-307: a base with its own required names (default `required`). */
  requiredOn = new Map<string, string[]>()
  /** The pipeline reports nothing yet: a run stays live across passes. */
  hold = false
  refuseFastForward = false
  /** #FEED-340: the forge's `checksSettled` (GitHub's check suites); null = absent. */
  settled: boolean | null = null
  /** Every commit a branch ever pointed at (#FEED-212: `branchContains`). */
  history = new Set<string>([`base0`])
  /** #FEED-222: reads after a fast-forward that still see the old base
   *  (GitHub's compare lagging its ref write); each landing check eats one. */
  /** #EXP-2866: `composedAt` of each fast-forward. */
  composedAt: Array<Date | undefined> = []
  staleReads = 0
  private beforeFastForward = new Map<string, string>()
  /** Decides each run: which PR numbers conflict, whether CI is red, and
   *  whether it composed nothing (`empty`: its head is the base itself). */
  judge: (prs: number[]) => { conflicts?: number[]; siblings?: number[]; red?: boolean; error?: string; empty?: boolean; drift?: boolean; checks?: TrainCheck[] } = () => ({})
  /** #EXP-2787: the heads whose CI runs the worker cancelled. */
  cancelled: string[] = []
  /** #EXP-2580: the base's `.exponential/merge-train.json` (null = none). */
  trainConfig: string | null = null
  /** #EXP-2942: reading it needs a CI runner, and that one is gone. */
  noRunner = false
  /** #EXP-2580: a PR's changed paths (`pr.files`). */
  prFiles = new Map<number, string[]>()
  /** Runs as the worker reads a run's verdict (a person acting meanwhile). */
  onReadPipeline: (() => Promise<void>) | null = null
  private outcomes = new Map<string, TrainPipelineOutcome>()
  /** The check runs the forge shows at a sha (public: #EXP-2090 sets a PR head's). */
  checks = new Map<string, TrainCheck[]>()
  checksReads = 0
  /** #EXP-2334: the train refs the worker dropped (`exp-train/<id>`). */
  released: string[] = []
  /** #EXP-2534: the GitHub mirror the pipeline also ran on (readPipeline's `bridge`). */
  bridge: string | null = null
  /** #EXP-2595: the checks mode the pipeline claims (default: what the mode says). */
  claim: TrainPipelineOutcome[`checks`] | null = null

  forge(): Forge {
    return partialForgeForTests({
      kind: `github`,
      releasePipeline: async (_repo, trainId) => {
        this.released.push(trainId)
      },
      readPullRequest: async (_repo, number) => {
        const pr = this.prs.get(number)
        if (!pr) return null
        return {
          number,
          state: pr.state,
          merged: false,
          draft: pr.draft,
          headSha: pr.headSha,
          headRef: `exp/${number}`,
          baseRef: `main`,
          title: pr.title,
          mergedAt: null,
          mergedBy: null,
          author: `dev <dev@example.com>`,
          mergeable: pr.mergeable ?? null,
          updatedAt: pr.updatedAt ?? null,
        }
      },
      readBranch: async (_repo, branch) =>
        (this.staleReads > 0 ? this.beforeFastForward.get(branch) : undefined) ?? this.branch.get(branch) ?? null,
      requiredChecks: async (_repo, base) => this.requiredOn.get(base) ?? this.required,
      dispatchPipeline: async (_repo, inputs) => {
        if (this.missingPipeline) return { ok: false, missing: true, message: `no train.yml` }
        const units = JSON.parse(inputs.units) as TrainPipelineUnit[]
        this.dispatches.push({ inputs, units })
        const numbers = units.flatMap((u) => u.prs.map((p) => p.number))
        const verdict = this.judge(numbers)
        const conflicts = new Set([...(verdict.conflicts ?? []), ...(verdict.siblings ?? [])])
        const siblings = new Set(verdict.siblings ?? [])
        const head = verdict.empty ? inputs.base_sha : `train-${inputs.train_id.slice(0, 8)}`
        if (verdict.error) {
          this.outcomes.set(inputs.train_id, { train: inputs.train_id, base_sha: inputs.base_sha, head: null, checks: `none`, units: [], error: verdict.error })
          return { ok: true, runRef: null }
        }
        this.outcomes.set(inputs.train_id, {
          train: inputs.train_id,
          base_sha: inputs.base_sha,
          head,
          checks: this.claim ?? (inputs.mode === `untested` ? `skipped` : `dispatched`),
          units: units.map((u) => {
            const prs = u.prs.map((p) => p.number)
            const conflict = prs.some((n) => conflicts.has(n))
            const against = prs.some((n) => siblings.has(n)) ? { against: `batch` as const } : {}
            return { prs, outcome: conflict ? `conflict` : `composed`, files: conflict ? [`src/a.ts`] : [], resolved: [], ...against, ...(u.method && !conflict && !this.oldEngine ? { method: u.method } : {}) }
          }),
          error: null,
        })
        this.checks.set(
          head,
          verdict.checks ?? [
            { name: `gate`, status: `completed`, conclusion: verdict.red || verdict.drift ? `failure` : `success` },
            ...(verdict.drift ? [{ name: `ede-goldens-lite`, status: `completed` as const, conclusion: `failure` }] : []),
          ]
        )
        return { ok: true, runRef: null }
      },
      readFile: async (_repo, path) => {
        if (this.noRunner) throw new ForgeError(503, `The team device did not answer the read_file job in time`, `runner`)
        return path === `.exponential/merge-train.json` ? this.trainConfig : null
      },
      listFiles: async () => null,
      cancelRunsAt: async (_repo, sha) => {
        this.cancelled.push(sha)
        return 1
      },
      files: async (_repo, number) => (this.prFiles.get(number) ?? []).map((path) => ({ path }) as never),
      readPipeline: async (_repo, trainId) => {
        await this.onReadPipeline?.()
        const outcome = this.hold ? null : (this.outcomes.get(trainId) ?? null)
        return { outcome, finished: !!outcome, ...(this.bridge ? { bridge: this.bridge } : {}) }
      },
      ...(this.settled !== null ? { checksSettled: async () => this.settled } : {}),
      checksAt: async (_repo, sha) => {
        this.checksReads++
        return this.checks.get(sha) ?? []
      },
      fastForward: async (_repo, { branch, from, to, composedAt }) => {
        this.composedAt.push(composedAt)
        if (this.refuseFastForward) return { ok: false, reason: `refused`, message: `ruleset` }
        if (this.branch.get(branch) !== from) return { ok: false, reason: `moved`, current: this.branch.get(branch) ?? null }
        this.beforeFastForward.set(branch, from)
        this.branch.set(branch, to)
        this.history.add(to)
        return { ok: true }
      },
      branchContains: async (_repo, branch, sha) => {
        if (this.staleReads > 0) {
          this.staleReads--
          return false
        }
        return this.branch.get(branch) === sha || this.history.has(sha)
      },
      closeAsLanded: async (_repo, { number, sha }) => {
        this.closed.push({ number, sha })
        const pr = this.prs.get(number)
        if (pr) pr.state = `closed`
      },
      mergeDirect: async (_repo, { number, method }) => {
        if (this.squashRefusal) return { ok: false, conflict: false, ...this.squashRefusal }
        if (method === `merge`) this.merged.push(number)
        else this.squashed.push(number)
        this.branch.set(`main`, `sq-${number}`)
        this.history.add(`sq-${number}`)
        return { ok: true, sha: `sq-${number}` }
      },
    })
  }
}

let fake: FakeForge
beforeEach(() => {
  fake = new FakeForge()
  setForgeForTests(() => fake.forge())
  worker.resetMergeTrainForTests()
})
afterEach(() => {
  setForgeForTests(null)
})

// ── the world ────────────────────────────────────────────────────────────

async function world() {
  const owner = `mt-${id8()}`
  await db.execute(sql`
    INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
    VALUES (${owner}, 'Tester', ${`${owner}@mt.test`}, true, false, now(), now())
  `)
  made.users.push(owner)
  const [team] = await db.insert(teams).values({ name: `MT`, slug: `mt-${id8()}` }).returning({ id: teams.id })
  const teamId = team!.id
  made.teams.push(teamId)
  await db.insert(teamMembers).values({ teamId, userId: owner, role: `owner` })
  await db.insert(boards).values({ teamId, name: `Core`, slug: `core-${id8()}`, prefix: `MT` })
  const deviceId = `dev-${id8()}`
  await db.insert(devices).values({ userId: owner, deviceId, label: `box`, kind: `server` })
  const chat = (await sendSession({ userId: owner, input: { teamId, deviceId, text: `work` } })).sessionId
  const fullName = `o/mt-${id8()}`
  const [repo] = await db.insert(repositories).values({ teamId, fullName, defaultBranch: `main` }).returning({ id: repositories.id })
  const children: Record<number, string> = {}
  async function pr(number: number, opts: { base?: string; checks?: boolean } = {}) {
    const child = (await sendSession({ userId: owner, input: { parentId: chat, text: `part ${number}` } })).sessionId
    children[number] = child
    const { pullRequest } = await recordPullRequestOpened({
      teamId,
      rootSessionId: chat,
      sessionId: child,
      repositoryId: repo!.id,
      repoFullName: fullName,
      number,
      url: `https://github.com/${fullName}/pull/${number}`,
      title: `Part ${number}`,
      head: `exp/${number}`,
      base: opts.base ?? `main`,
      issueIds: [],
      actorUserId: owner,
    })
    fake.prs.set(number, { headSha: `head-${number}`, title: `Part ${number}`, state: `open`, draft: false })
    // The fake forge requires `gate`: a PR has its green run unless a case says not.
    if (opts.checks !== false) {
      await db.insert(pullRequestChecks).values({ teamId, pullRequestId: pullRequest.id, headSha: `head-${number}`, name: `gate`, status: `completed`, conclusion: `success`, required: true })
    }
    return pullRequest.id
  }
  // Every session idle: the opener's subtree does not hold the PR back.
  const idle = () => db.update(sessions).set({ status: `idle`, busy: false }).where(eq(sessions.rootId, chat))
  return { owner, teamId, deviceId, chat, repoId: repo!.id, fullName, pr, idle, children }
}

const gateRunning = (id: string) =>
  db.update(pullRequestChecks).set({ status: `in_progress`, conclusion: null }).where(and(eq(pullRequestChecks.pullRequestId, id), eq(pullRequestChecks.name, `gate`)))
const messageCols = { id: messages.id, card: messages.card, answeredAt: messages.answeredAt }
const prRow = async (id: string) => (await db.select().from(pullRequests).where(eq(pullRequests.id, id)))[0]!
const lines = (sessionId: string) =>
  db
    .select({ body: messages.body, card: messages.card, consumedAt: messages.consumedAt })
    .from(messages)
    .where(and(inSession(sessionId), sql`${messages.card}->>'event' = 'pr_merge'`))
    .orderBy(asc(messages.createdAt), asc(messages.id))
const outcomeOf = (l: { card: unknown }) => (l.card as { mergeOutcome?: string } | null)?.mergeOutcome
/** The question cards naming a PR in a chat's tree. */
const heldQuestions = (rootId: string, prId: string) =>
  db
    .select({ ...messageCols })
    .from(messages)
    .where(and(eq(messages.rootId, rootId), sql`${messages.card}->>'pullRequestId' = ${prId}`, sql`${messages.card}->>'kind' = 'question'`))
    .orderBy(asc(messages.createdAt), asc(messages.id))
const pass = async (repoId: string, n = 1) => {
  for (let i = 0; i < n; i++) await worker.runRepository(repoId)
}

describe.skipIf(!ready.ok)(`EXP-1709: the merge train worker`, () => {
  // ── #EXP-2942: no CI runner online ──
  const runner = (w: Awaited<ReturnType<typeof world>>, lastSeenAt: Date) =>
    db.update(devices).set({ caps: [`ci-runner`, `ecode-jobs`], runnerTeamIds: [w.teamId], lastSeenAt }).where(and(eq(devices.userId, w.owner), eq(devices.deviceId, w.deviceId)))
  /** The PR's own CI run at its head: one gating job with this conclusion. */
  const ownRun = async (w: Awaited<ReturnType<typeof world>>, pullRequestId: string, number: number, conclusion: `success` | `skipped`) => {
    const [run] = await db
      .insert(ciRuns)
      .values({ teamId: w.teamId, repositoryId: w.repoId, number, name: `ci`, sha: `head-${number}`, trigger: `pull_request`, pullRequestId, state: `success` })
      .returning({ id: ciRuns.id })
    await db.insert(ciJobs).values({ teamId: w.teamId, runId: run!.id, key: `build`, check: `ecode build`, position: 0, status: `completed`, conclusion, spec: { env: {}, secrets: [], steps: [] } })
  }

  it(`#EXP-2942: a train that only waits for a CI runner is given up; its PR waits aside and the one that needs none lands`, async () => {
    const w = await world()
    await db.update(repositories).set({ ciConfig: { enabled: true, requiredChecks: [`ecode build`] } }).where(eq(repositories.id, w.repoId))
    await runner(w, new Date())
    const [a, b] = [await w.pr(901), await w.pr(902)]
    for (const [id, number] of [[a, 901], [b, 902]] as const) {
      await db.insert(pullRequestChecks).values({ teamId: w.teamId, pullRequestId: id, headSha: `head-${number}`, name: `ecode build`, status: `completed`, conclusion: number === 901 ? `success` : `skipped`, required: true })
    }
    await ownRun(w, a, 901, `success`)
    await ownRun(w, b, 902, `skipped`)
    await w.idle()
    const gate: TrainCheck = { name: `gate`, status: `completed`, conclusion: `success` }
    fake.judge = (prs) => ({ checks: [gate, { name: `ecode build`, status: prs.includes(901) ? `queued` : `completed`, conclusion: prs.includes(901) ? null : `skipped` }] })
    await pass(w.repoId)
    expect(fake.dispatches.at(-1)!.units.map((u) => u.prs[0]!.number)).toEqual([901, 902])
    const trainId = (await prRow(a)).mergeTrainId!
    const [run] = await db
      .insert(ciRuns)
      .values({ teamId: w.teamId, repositoryId: w.repoId, number: 1, name: `ci`, sha: `train-${trainId.slice(0, 8)}`, trigger: `merge_train`, mergeTrainId: trainId })
      .returning({ id: ciRuns.id })
    await db.insert(ciJobs).values({ teamId: w.teamId, runId: run!.id, key: `build`, check: `ecode build`, position: 0, spec: { env: {}, secrets: [], steps: [] } })

    // Online, or gone for a moment (a restart): the train goes on waiting.
    await pass(w.repoId)
    await runner(w, new Date(Date.now() - 5 * 60_000))
    await pass(w.repoId)
    expect((await prRow(a)).mergeState).toBe(`testing`)

    await runner(w, new Date(Date.now() - 11 * 60_000))
    await pass(w.repoId)
    expect(await prRow(a)).toMatchObject({ mergeState: `queued`, mergeWait: `runner`, mergeAttempts: 0 })
    expect(fake.dispatches.at(-1)!.units.map((u) => u.prs[0]!.number)).toEqual([902])
    await pass(w.repoId)
    expect((await prRow(b)).mergeState).toBe(`merged`)
    const dispatched = fake.dispatches.length
    await pass(w.repoId, 2)
    expect(fake.dispatches.length).toBe(dispatched)

    // A Merge now whose tested train was given up waits like it: no train
    // after train while the runner is away.
    await db.update(pullRequests).set({ mergeNow: true }).where(eq(pullRequests.id, a))
    await pass(w.repoId, 3)
    expect(fake.dispatches.length).toBe(dispatched)
    expect(await prRow(a)).toMatchObject({ mergeState: `queued`, mergeWait: `runner` })
    await db.update(pullRequests).set({ mergeNow: false }).where(eq(pullRequests.id, a))

    // Days later it still waits, never held for its 24 h.
    await db.update(pullRequests).set({ mergeQueuedSince: new Date(Date.now() - 30 * 3_600_000) }).where(eq(pullRequests.id, a))
    await pass(w.repoId, 2)
    expect(await prRow(a)).toMatchObject({ mergeState: `queued`, mergeWait: `runner` })

    await runner(w, new Date())
    fake.judge = () => ({ checks: [gate, { name: `ecode build`, status: `completed`, conclusion: `success` }] })
    await pass(w.repoId)
    expect(await prRow(a)).toMatchObject({ mergeState: `testing`, mergeWait: null })
    await pass(w.repoId)
    expect((await prRow(a)).mergeState).toBe(`merged`)
  })

  it(`#EXP-2942: a runner that leaves before the base's rules are read ends no train; nothing lands until they are`, async () => {
    const w = await world()
    await db.update(repositories).set({ provider: `ecode` }).where(eq(repositories.id, w.repoId))
    await runner(w, new Date())
    let gate: TrainCheck = { name: `gate`, status: `queued`, conclusion: null }
    fake.judge = () => ({ checks: [gate] })
    const a = await w.pr(941)
    await w.idle()
    await pass(w.repoId)
    const trainId = (await prRow(a)).mergeTrainId!
    // Another server process: it has not read the file yet.
    worker.resetMergeTrainForTests()
    fake.noRunner = true
    await pass(w.repoId, 2)
    expect(await prRow(a)).toMatchObject({ mergeState: `testing`, mergeTrainId: trainId })
    gate = { name: `gate`, status: `completed`, conclusion: `success` }
    fake.checks.set(`train-${trainId.slice(0, 8)}`, [gate])
    await pass(w.repoId, 2)
    expect(await prRow(a)).toMatchObject({ mergeState: `testing`, mergeTrainId: trainId })
    expect(fake.branch.get(`main`)).toBe(`base0`)
    fake.noRunner = false
    await pass(w.repoId)
    expect(await prRow(a)).toMatchObject({ mergeState: `merged`, mergeAttempts: 0 })
  })

  it(`#EXP-2942: a runner gone as a train starts: the queue goes on two minutes later, not ten`, async () => {
    const w = await world()
    await db.update(repositories).set({ provider: `ecode` }).where(eq(repositories.id, w.repoId))
    await runner(w, new Date())
    const a = await w.pr(951)
    await w.idle()
    fake.noRunner = true
    await pass(w.repoId)
    expect(await prRow(a)).toMatchObject({ mergeState: `queued`, mergeWait: `runner`, mergeAttempts: 0 })
    fake.noRunner = false
    await pass(w.repoId)
    expect(fake.dispatches).toEqual([])
    const later = new Date(Date.now() + worker.NO_RUNNER_BACKOFF_MS + 1000)
    await runner(w, later)
    await worker.runRepository(w.repoId, later)
    expect(await prRow(a)).toMatchObject({ mergeState: `testing`, mergeWait: null })
  })

  it(`#EXP-2942: no required names, and our CI never ran on a train: its checks hold no pull request back`, async () => {
    const w = await world()
    fake.required = []
    await db.update(repositories).set({ ciConfig: { enabled: true } }).where(eq(repositories.id, w.repoId))
    await runner(w, new Date(Date.now() - 3 * 3_600_000))
    const a = await w.pr(921)
    await ownRun(w, a, 921, `success`)
    await w.idle()
    await pass(w.repoId)
    expect(await prRow(a)).toMatchObject({ mergeState: `testing`, mergeWait: null })
  })

  it(`#EXP-2942: a hosted train whose waiting run had nothing to run is composed again, never landed`, async () => {
    const w = await world()
    await db.update(repositories).set({ provider: `ecode` }).where(eq(repositories.id, w.repoId))
    await runner(w, new Date())
    fake.judge = () => ({ checks: [] })
    const a = await w.pr(931)
    await w.idle()
    await pass(w.repoId)
    const first = (await prRow(a)).mergeTrainId
    const [run] = await db
      .insert(ciRuns)
      .values({ teamId: w.teamId, repositoryId: w.repoId, number: 1, name: `ci`, sha: `train-${first!.slice(0, 8)}`, trigger: `merge_train`, mergeTrainId: first })
      .returning({ id: ciRuns.id })
    await pass(w.repoId)
    expect((await prRow(a)).mergeTrainId).toBe(first)
    await db.delete(ciRuns).where(eq(ciRuns.id, run!.id))
    await pass(w.repoId)
    expect(await prRow(a)).toMatchObject({ state: `open`, mergeAttempts: 0 })
    expect((await prRow(a)).mergeTrainId).not.toBe(first)
  })

  it(`#EXP-2942: a hosted repository composes no train while its runner is switched off, and goes on by itself`, async () => {
    const w = await world()
    await db.update(repositories).set({ provider: `ecode` }).where(eq(repositories.id, w.repoId))
    await runner(w, new Date())
    await db.update(devices).set({ runnerTeamIds: [], runnerPausedTeamIds: [w.teamId] }).where(eq(devices.userId, w.owner))
    const a = await w.pr(911)
    await w.idle()
    await pass(w.repoId, 2)
    expect(fake.dispatches).toEqual([])
    expect(await prRow(a)).toMatchObject({ mergeState: `queued`, mergeWait: `runner`, mergePosition: 1 })
    await db.update(devices).set({ runnerTeamIds: [w.teamId], runnerPausedTeamIds: [], lastSeenAt: new Date() }).where(eq(devices.userId, w.owner))
    await pass(w.repoId)
    expect(await prRow(a)).toMatchObject({ mergeState: `testing`, mergeWait: null })
  })

  it(`#EXP-2866: a hosted repository with CI secrets composes no train until an owner's runner is there`, async () => {
    const { setSecret } = await import(`@/lib/ci/secrets`)
    const w = await world()
    await db.update(repositories).set({ provider: `ecode` }).where(eq(repositories.id, w.repoId))
    await runner(w, new Date())
    await setSecret({ teamId: w.teamId, repositoryId: w.repoId, name: `KEY`, value: `v-1`, userId: w.owner })
    await db.update(teamMembers).set({ role: `member` }).where(and(eq(teamMembers.teamId, w.teamId), eq(teamMembers.userId, w.owner)))
    const a = await w.pr(912)
    await w.idle()
    await pass(w.repoId, 2)
    expect(fake.dispatches).toEqual([])
    expect(await prRow(a)).toMatchObject({ mergeState: `queued`, mergeWait: `owner` })
    await db.update(teamMembers).set({ role: `owner` }).where(and(eq(teamMembers.teamId, w.teamId), eq(teamMembers.userId, w.owner)))
    await pass(w.repoId)
    expect(await prRow(a)).toMatchObject({ mergeState: `testing`, mergeWait: null })
  })

  it(`#EXP-2866: with another runner online, a train is given up only for the jobs that need an owner's`, async () => {
    const { setSecret } = await import(`@/lib/ci/secrets`)
    const w = await world()
    await db.update(repositories).set({ provider: `ecode`, ciConfig: { enabled: true, requiredChecks: [`build`], pullRequestSecrets: true } }).where(eq(repositories.id, w.repoId))
    await runner(w, new Date())
    await setSecret({ teamId: w.teamId, repositoryId: w.repoId, name: `KEY`, value: `v-1`, userId: w.owner })
    const a = await w.pr(913)
    await db.insert(pullRequestChecks).values({ teamId: w.teamId, pullRequestId: a, headSha: `head-913`, name: `build`, status: `completed`, conclusion: `success`, required: true })
    await w.idle()
    fake.judge = () => ({ checks: [{ name: `gate`, status: `completed`, conclusion: `success` }, { name: `build`, status: `queued`, conclusion: null }] })
    await pass(w.repoId)
    const trainId = (await prRow(a)).mergeTrainId!
    const [run] = await db
      .insert(ciRuns)
      .values({ teamId: w.teamId, repositoryId: w.repoId, number: 1, name: `ci`, sha: `train-${trainId.slice(0, 8)}`, trigger: `merge_train`, mergeTrainId: trainId })
      .returning({ id: ciRuns.id })
    // Marked while no runner at all was there; the member's is back since.
    const [job] = await db
      .insert(ciJobs)
      .values({ teamId: w.teamId, runId: run!.id, key: `build`, check: `build`, position: 0, heldReason: `offline`, spec: { env: {}, secrets: [], steps: [] } })
      .returning({ id: ciJobs.id })
    await db.update(teamMembers).set({ role: `member` }).where(and(eq(teamMembers.teamId, w.teamId), eq(teamMembers.userId, w.owner)))
    await pass(w.repoId, 2)
    expect((await prRow(a)).mergeState).toBe(`testing`)
    await db.update(ciJobs).set({ spec: { env: {}, secrets: [`KEY`], steps: [] } }).where(eq(ciJobs.id, job!.id))
    await pass(w.repoId)
    expect(await prRow(a)).toMatchObject({ mergeState: `queued`, mergeWait: `owner`, mergeAttempts: 0 })
  })

  it(`#EXP-2866: a train from before the repository's first secret is composed again`, async () => {
    const { setSecret } = await import(`@/lib/ci/secrets`)
    const w = await world()
    await db.update(repositories).set({ provider: `ecode` }).where(eq(repositories.id, w.repoId))
    await runner(w, new Date())
    const a = await w.pr(914)
    fake.judge = () => ({ checks: [{ name: `build`, status: `in_progress`, conclusion: null }] })
    await w.idle()
    await pass(w.repoId)
    const first = (await prRow(a)).mergeTrainId!
    for (const name of [`KEY`, `OTHER`]) {
      await setSecret({ teamId: w.teamId, repositoryId: w.repoId, name, value: `v-1`, userId: w.owner })
      await pass(w.repoId, 2)
      expect((await prRow(a)).mergeState).toBe(`testing`)
      const trains = await db.select({ id: mergeTrains.id, state: mergeTrains.state }).from(mergeTrains).where(eq(mergeTrains.repositoryId, w.repoId))
      expect(trains.find((train) => train.id === first)!.state).toBe(`cancelled`)
      // A second secret cancels nothing.
      expect(trains.filter((train) => train.state === `cancelled`).length).toBe(1)
    }
  })

  it(`#EXP-2866: protection switched on while a pass is under way counts in that pass, and a landing says when it was composed`, async () => {
    const w = await world()
    await db.update(repositories).set({ provider: `ecode` }).where(eq(repositories.id, w.repoId))
    await runner(w, new Date())
    const a = await w.pr(917)
    fake.hold = true
    await w.idle()
    await pass(w.repoId)
    const first = (await prRow(a)).mergeTrainId!
    fake.hold = false
    let switched = false
    setForgeForTests(() => {
      const forge = fake.forge()
      return {
        ...forge,
        requiredChecks: async (repo, base) => {
          if (!switched) await db.update(repositories).set({ ciConfig: { protectedDefaultBranch: true, protectedSince: new Date().toISOString() } }).where(eq(repositories.id, w.repoId))
          switched = true
          return forge.requiredChecks(repo, base)
        },
      }
    })
    await pass(w.repoId)
    expect(switched).toBe(true)
    const row = async (id: string) => (await db.select().from(mergeTrains).where(eq(mergeTrains.id, id)))[0]!
    expect((await row(first)).state).toBe(`cancelled`)
    expect(fake.composedAt).toEqual([])
    await pass(w.repoId, 3)
    const landed = (await db.select().from(mergeTrains).where(eq(mergeTrains.repositoryId, w.repoId))).find((train) => train.state !== `cancelled`)!
    expect((await prRow(a)).state).toBe(`merged`)
    expect(fake.composedAt).toEqual([landed.createdAt])
  })

  it(`#EXP-2866: a protected hosted repository trains on an owner's runner only, and a train from before is composed again`, async () => {
    const w = await world()
    await db.update(repositories).set({ provider: `ecode` }).where(eq(repositories.id, w.repoId))
    await runner(w, new Date())
    const a = await w.pr(915)
    fake.judge = () => ({ checks: [{ name: `build`, status: `in_progress`, conclusion: null }] })
    await w.idle()
    await pass(w.repoId)
    const first = (await prRow(a)).mergeTrainId!
    const protect = (since: Date) => db.update(repositories).set({ ciConfig: { protectedDefaultBranch: true, protectedSince: since.toISOString() } }).where(eq(repositories.id, w.repoId))
    const trains = () => db.select({ id: mergeTrains.id, state: mergeTrains.state }).from(mergeTrains).where(eq(mergeTrains.repositoryId, w.repoId))
    // One from after it was switched on goes on.
    await protect(new Date(Date.now() - 3_600_000))
    await pass(w.repoId, 2)
    expect((await prRow(a)).mergeTrainId).toBe(first)
    await protect(new Date())
    await pass(w.repoId, 2)
    expect((await prRow(a)).mergeState).toBe(`testing`)
    expect((await trains()).find((train) => train.id === first)!.state).toBe(`cancelled`)
    expect((await trains()).filter((train) => train.state === `cancelled`).length).toBe(1)

    await db.update(teamMembers).set({ role: `member` }).where(and(eq(teamMembers.teamId, w.teamId), eq(teamMembers.userId, w.owner)))
    const b = await w.pr(916)
    await w.idle()
    const before = fake.dispatches.length
    await db.update(pullRequests).set({ state: `closed`, mergeState: `checks`, mergeTrainId: null }).where(eq(pullRequests.id, a))
    await pass(w.repoId, 2)
    expect(fake.dispatches.length).toBe(before)
    expect(await prRow(b)).toMatchObject({ mergeState: `queued`, mergeWait: `owner` })
    // Its 24 hours stand still meanwhile.
    await db.update(pullRequests).set({ mergeQueuedSince: new Date(Date.now() - 48 * 3_600_000) }).where(eq(pullRequests.id, b))
    await pass(w.repoId, 2)
    expect(await prRow(b)).toMatchObject({ mergeState: `queued`, mergeWait: `owner` })
  })

  it(`a conflict the train never tested (a pre-train row) is tried by the train (#EXP-1711)`, async () => {
    const w = await world()
    const a = await w.pr(241)
    await w.idle()
    await db.update(pullRequests).set({ mergeState: `conflict`, mergeHeadSha: null }).where(eq(pullRequests.id, a))
    await pass(w.repoId)
    expect(fake.dispatches.map((d) => d.units.map((u) => u.prs.map((p) => p.number)))).toEqual([[[241]]])
    expect((await prRow(a)).mergeState).toBe(`testing`)
  })

  // #EXP-2631 (merge-train.json READINESS `pictures`): a UI diff waits for a
  // result picture per touched platform; one waking line per missing set;
  // the pictures release it.
  it(`#EXP-2631: a UI diff waits for its pictures, says so once, and the pictures release it`, async () => {
    const w = await world()
    fake.prFiles.set(2631, [`apps/web/src/components/nav.tsx`, `apps/ios/Exponential/UI/Nav.swift`, `apps/web/src/lib/nav.ts`])
    const a = await w.pr(2631)
    await w.idle()
    await pass(w.repoId)
    expect(fake.dispatches).toEqual([])
    expect(await prRow(a)).toMatchObject({ mergeState: `checks`, mergeWait: `pictures` })
    const child = w.children[2631]!
    const told = await lines(child)
    expect(told.map(outcomeOf)).toEqual([`pictures`])
    expect(told[0]!.card).toMatchObject({ missingPictures: [`web`, `ios`] })
    expect(told[0]!.body).toMatch(/changes UI on web, ios/)
    expect(told[0]!.consumedAt).toBeNull()
    expect((await worker.queueReport(a))?.missingPictures).toEqual([`web`, `ios`])
    // Its own turn end re-reads readiness: the same set is never said twice,
    // and a pass that changes nothing writes nothing (#ERR-40: every write
    // is a synced update of the row).
    const { updatedAt } = await prRow(a)
    await pass(w.repoId)
    expect((await prRow(a)).updatedAt).toEqual(updatedAt)
    expect((await lines(child)).map(outcomeOf)).toEqual([`pictures`])
    const [row] = await db.select({ id: sessions.id, rootId: sessions.rootId, teamId: sessions.teamId, shared: sessions.shared, userId: sessions.userId }).from(sessions).where(eq(sessions.id, child))
    const picture = (label: string) =>
      db.transaction((tx) =>
        insertMessage(tx, row!, {
          authorKind: `agent`,
          authorSessionId: child,
          body: ``,
          card: { kind: `surface`, surface: { version: `1.0`, root: { id: `s`, component: `Stack` } }, pictures: [{ label, attachmentId: crypto.randomUUID() }] } as never,
        })
      )
    await picture(`web-nav`)
    await pass(w.repoId)
    expect(await prRow(a)).toMatchObject({ mergeState: `checks`, mergeWait: `pictures` })
    expect((await lines(child)).at(-1)!.card).toMatchObject({ mergeOutcome: `pictures`, missingPictures: [`ios`] })
    await picture(`ios-nav`)
    await pass(w.repoId)
    expect(fake.dispatches.map((d) => d.units.flatMap((u) => u.prs.map((p) => p.number)))).toEqual([[2631]])
    expect((await prRow(a)).mergeState).toBe(`testing`)
  })

  it(`an approval team's ready PR waits on Needs approval; Hold holds it, Resume re-reads`, async () => {
    const w = await world()
    await db.update(teams).set({ mergeMode: `approval` }).where(eq(teams.id, w.teamId))
    const a = await w.pr(211)
    await w.idle()
    await pass(w.repoId)
    expect(await prRow(a)).toMatchObject({ mergeState: `checks`, mergeWait: `approval` })
    await worker.holdPullRequest(a)
    await worker.drainMergeTrainEdges()
    expect(await prRow(a)).toMatchObject({ mergeState: `held`, mergeHold: `person` })
    await pass(w.repoId)
    expect((await prRow(a)).mergeState).toBe(`held`)
    await worker.resumePullRequest(a)
    await worker.drainMergeTrainEdges()
    await pass(w.repoId)
    expect(await prRow(a)).toMatchObject({ mergeState: `checks`, mergeWait: `approval`, mergeHold: null })
    expect(fake.dispatches).toEqual([])
  })

  // #EXP-3000 (merge-train.json `approval`).
  describe(`an approval is for one commit`, () => {
    const push = async (id: string, number: number, sha: string) => {
      fake.prs.get(number)!.headSha = sha
      await db.update(pullRequestChecks).set({ headSha: sha, status: `completed`, conclusion: `success` }).where(eq(pullRequestChecks.pullRequestId, id))
    }
    const ask = async (mergeMode: `approval` | `auto` = `approval`) => {
      const w = await world()
      await db.update(teams).set({ mergeMode }).where(eq(teams.id, w.teamId))
      const a = await w.pr(212)
      await w.idle()
      return { ...w, a }
    }
    const waits = { mergeState: `checks`, mergeWait: `approval` }

    it(`the approved commit is tested; a push before that asks again, and a new approval goes on`, async () => {
      const w = await ask()
      await gateRunning(w.a)
      await worker.approvePullRequest(w.a)
      await worker.drainMergeTrainEdges()
      await push(w.a, 212, `pushed`)
      await pass(w.repoId)
      expect(fake.dispatches).toEqual([])
      expect(await prRow(w.a)).toMatchObject(waits)
      await worker.approvePullRequest(w.a)
      await worker.drainMergeTrainEdges()
      await pass(w.repoId)
      expect(fake.dispatches.flatMap((d) => d.units.flatMap((u) => u.prs.map((p) => p.head_sha)))).toEqual([`pushed`])
    })

    it(`a push while the train tests it asks again and never lands`, async () => {
      const w = await ask()
      await worker.approvePullRequest(w.a)
      await worker.drainMergeTrainEdges()
      expect(await prRow(w.a)).toMatchObject({ mergeState: `testing` })
      await push(w.a, 212, `pushed`)
      await worker.onPullRequestPush(w.a)
      await worker.drainMergeTrainEdges()
      await pass(w.repoId)
      expect(fake.dispatches).toHaveLength(1)
      expect(await prRow(w.a)).toMatchObject({ ...waits, state: `open` })
    })

    it(`a push between the pass's own reads is not composed`, async () => {
      const w = await ask()
      await worker.approvePullRequest(w.a)
      await worker.drainMergeTrainEdges()
      await db.update(pullRequests).set({ mergeState: `checks` }).where(eq(pullRequests.id, w.a))
      fake.dispatches.length = 0
      // Readiness sees the approved commit, the composing read the new one.
      const real = fake.prs.get(212)!
      let reads = 0
      fake.prs.set(212, new Proxy(real, { get: (pr, key) => (key === `headSha` ? (++reads > 1 ? `pushed` : pr.headSha) : pr[key as keyof typeof pr]) }))
      await db.update(pullRequests).set({ mergeState: `queued`, mergeTrainId: null }).where(eq(pullRequests.id, w.a))
      await db.delete(mergeTrains).where(eq(mergeTrains.repositoryId, w.repoId))
      await pass(w.repoId)
      expect(reads).toBeGreaterThan(1)
      expect(fake.dispatches).toEqual([])
      expect((await prRow(w.a)).mergeState).not.toBe(`testing`)
    })

    it(`the person may name the commit they saw; another newest one is refused`, async () => {
      const w = await ask()
      await push(w.a, 212, `pushed`)
      const onMoved = vi.fn(async () => {})
      await expect(worker.approvePullRequest(w.a, { headSha: `head-212`, onMoved })).rejects.toMatchObject({ code: `CONFLICT`, message: `#212 has new commits. Look at them, then approve again.` })
      expect(await prRow(w.a)).toMatchObject({ mergeApprovedAt: null, mergeApprovedHead: null })
      expect(onMoved).toHaveBeenCalledExactlyOnceWith(w.a, `pushed`)
      await worker.approvePullRequest(w.a, { headSha: `pushed`, onMoved })
      expect(onMoved).toHaveBeenCalledOnce()
      expect(await prRow(w.a)).toMatchObject({ mergeApprovedHead: `pushed` })
    })

    it(`a stack names the commit seen of every PR; one with another newest is refused, and nothing is approved`, async () => {
      const w = await ask()
      const top = await w.pr(213, { base: `exp/212` })
      await db.update(pullRequests).set({ basePullRequestId: w.a }).where(eq(pullRequests.id, top))
      await w.idle()
      await push(w.a, 212, `pushed`)
      await expect(worker.approvePullRequest(top, { stack: true, heads: { [w.a]: `head-212`, [top]: `head-213` } })).rejects.toMatchObject({
        code: `CONFLICT`,
        message: `#212 has new commits. Look at them, then approve again.`,
      })
      for (const id of [w.a, top]) expect(await prRow(id)).toMatchObject({ mergeApprovedAt: null, mergeWithStack: false })
      await worker.approvePullRequest(top, { stack: true, heads: { [w.a]: `pushed` } })
      expect(await prRow(w.a)).toMatchObject({ mergeApprovedHead: `pushed`, mergeWithStack: true })
      expect(await prRow(top)).toMatchObject({ mergeApprovedHead: `head-213`, mergeWithStack: true })
    })

    it(`a team that merges by itself compares nothing`, async () => {
      const w = await ask(`auto`)
      const top = await w.pr(213, { base: `exp/212` })
      await db.update(pullRequests).set({ basePullRequestId: w.a }).where(eq(pullRequests.id, top))
      await w.idle()
      await push(w.a, 212, `pushed`)
      await worker.approvePullRequest(w.a, { headSha: `head-212` })
      await worker.approvePullRequest(top, { stack: true, headSha: `other`, heads: { [w.a]: `head-212` } })
      expect(await prRow(top)).toMatchObject({ mergeWithStack: true })
    })

    it(`an agent's merge never approves, and goes on once a person did`, async () => {
      const w = await ask()
      expect(await worker.queuePullRequest(w.a)).toEqual([212])
      await worker.drainMergeTrainEdges()
      await pass(w.repoId)
      expect(await prRow(w.a)).toMatchObject({ ...waits, mergeApprovedAt: null })
      await worker.approvePullRequest(w.a)
      expect(await worker.queuePullRequest(w.a)).toEqual([])
      await push(w.a, 212, `pushed`)
      expect(await worker.queuePullRequest(w.a)).toEqual([212])
    })

    it(`a new base voids it; following a landed parent keeps it`, async () => {
      const w = await ask()
      const top = await w.pr(213, { base: `exp/212` })
      await db.update(pullRequests).set({ basePullRequestId: w.a }).where(eq(pullRequests.id, top))
      await w.idle()
      await worker.approvePullRequest(top)
      await worker.drainMergeTrainEdges()
      await applyPullRequestBase({ pullRequestId: top, base: `main` })
      expect(await prRow(top)).toMatchObject({ mergeApprovedAt: null, mergeApprovedHead: null })
      await pass(w.repoId, 2)
      expect(fake.dispatches).toEqual([])
      await applyPullRequestBase({ pullRequestId: top, base: `exp/212` })
      await worker.approvePullRequest(top)
      await db.update(pullRequests).set({ state: `merged`, mergeState: `merged`, mergedAt: new Date(), headSha: `head-212` }).where(eq(pullRequests.id, w.a))
      await applyPullRequestBase({ pullRequestId: top, base: `main` })
      expect(await prRow(top)).toMatchObject({ mergeApprovedHead: `head-213`, mergeApprovedParentHead: `head-212` })
    })

    it.each([
      [`the parent landed with another commit`, { state: `merged`, headSha: `other` }],
      [`the train composed another commit of the parent`, { state: `merged`, headSha: `head-212`, mergeHeadSha: `other` }],
      [`the parent landed on another base`, { state: `merged`, headSha: `head-212`, base: `dev` }],
      [`the parent was closed`, { state: `closed`, headSha: `head-212` }],
      [`nobody knows what the parent landed`, { state: `merged`, headSha: null }],
    ] as const)(`a new base voids it when %s, also after an older landing of that branch`, async (_name, parent) => {
      const w = await ask()
      const old = await w.pr(200)
      await db.update(pullRequests).set({ head: `exp/212`, state: `merged`, mergeState: `merged`, headSha: `head-212`, mergedAt: new Date() }).where(eq(pullRequests.id, old))
      const top = await w.pr(213, { base: `exp/212` })
      await db.update(pullRequests).set({ basePullRequestId: w.a }).where(eq(pullRequests.id, top))
      await w.idle()
      await worker.approvePullRequest(top)
      expect(await prRow(top)).toMatchObject({ mergeApprovedParentHead: `head-212` })
      await db.update(pullRequests).set(parent).where(eq(pullRequests.id, w.a))
      await applyPullRequestBase({ pullRequestId: top, base: `main` })
      expect(await prRow(top)).toMatchObject({ mergeApprovedAt: null, mergeApprovedHead: null, mergeApprovedParentHead: null })
    })

    it(`a parent merged outside the train, or landed before the approval, lets nothing follow`, async () => {
      const { applyPullRequestMerged } = await import(`@/lib/integrations/pr-sync`)
      const w = await ask()
      const top = await w.pr(213, { base: `exp/212` })
      const under = { base: `exp/212`, basePullRequestId: w.a }
      await db.update(pullRequests).set(under).where(eq(pullRequests.id, top))
      await w.idle()
      await worker.approvePullRequest(top)
      expect(await prRow(top)).toMatchObject({ mergeApprovedParentHead: `head-212` })
      // Composed once at that head, rewritten since, merged on the forge.
      await db.update(pullRequests).set({ mergeHeadSha: `head-212`, headSha: null }).where(eq(pullRequests.id, w.a))
      await applyPullRequestMerged({ pullRequestId: w.a })
      await applyPullRequestBase({ pullRequestId: top, base: `main` })
      expect(await prRow(top)).toMatchObject({ mergeApprovedAt: null, mergeApprovedHead: null })
      // Approved while it still sits on the landed branch.
      await db.update(pullRequests).set(under).where(eq(pullRequests.id, top))
      await db.update(pullRequests).set({ headSha: `head-212` }).where(eq(pullRequests.id, w.a))
      Object.assign(fake.prs.get(212)!, { state: `closed`, merged: true })
      await worker.approvePullRequest(top)
      expect(await prRow(top)).toMatchObject({ mergeApprovedHead: `head-213`, mergeApprovedParentHead: null })
      await applyPullRequestBase({ pullRequestId: top, base: `main` })
      expect(await prRow(top)).toMatchObject({ mergeApprovedAt: null, mergeApprovedHead: null })
    })

    it(`an API key never approves where a person has to; a signed-in app does`, async () => {
      const { pullRequestsRouter } = await import(`@/lib/trpc/pull-requests`)
      const w = await ask()
      const as = (token: string) =>
        pullRequestsRouter.createCaller({ session: { user: { id: w.owner }, session: { id: token, token } }, db, request: new Request(`http://x.test`) } as never)
      await expect(as(`expu_${id8()}`).merge({ pullRequestId: w.a })).rejects.toMatchObject({ code: `FORBIDDEN` })
      expect(await prRow(w.a)).toMatchObject({ mergeApprovedAt: null, mergeApprovedHead: null })
      await as(id8()).merge({ pullRequestId: w.a })
      expect(await prRow(w.a)).toMatchObject({ mergeApprovedHead: `head-212` })
      await db.update(teams).set({ mergeMode: `auto` }).where(eq(teams.id, w.teamId))
      await expect(as(`expu_${id8()}`).merge({ pullRequestId: w.a })).resolves.toMatchObject({ queued: true })
    })

    it(`a stack approved as a whole lands as a whole`, async () => {
      const w = await ask()
      const mid = await w.pr(213, { base: `exp/212` })
      const top = await w.pr(214, { base: `exp/213` })
      await db.update(pullRequests).set({ basePullRequestId: w.a }).where(eq(pullRequests.id, mid))
      await db.update(pullRequests).set({ basePullRequestId: mid }).where(eq(pullRequests.id, top))
      await w.idle()
      await worker.approvePullRequest(top, { stack: true })
      // The bottom lands first, then each one that moves onto its base.
      for (const [id, child] of [[w.a, mid], [mid, top]] as const) {
        const head = (await prRow(id)).mergeApprovedHead
        await db.update(pullRequests).set({ state: `merged`, mergeState: `merged`, mergeHeadSha: head, mergedAt: new Date() }).where(eq(pullRequests.id, id))
        await applyPullRequestBase({ pullRequestId: child, base: `main` })
        expect((await prRow(child)).mergeApprovedHead).toBeTruthy()
      }
    })

    it(`a Merge now is for the commit it was asked for, also when that could not be read`, async () => {
      const w = await ask()
      const pr = fake.prs.get(212)!
      await gateRunning(w.a)
      fake.prs.delete(212)
      await worker.mergeNowPullRequest(w.a, { by: w.owner })
      fake.prs.set(212, pr)
      await push(w.a, 212, `pushed`)
      await worker.drainMergeTrainEdges()
      await pass(w.repoId, 3)
      expect(fake.dispatches).toEqual([])
      expect(await prRow(w.a)).toMatchObject({ ...waits, mergeNow: false })
      // Asked for the commit that is there: it lands.
      await worker.mergeNowPullRequest(w.a, { by: w.owner })
      await worker.drainMergeTrainEdges()
      await pass(w.repoId, 2)
      expect((await prRow(w.a)).mergeState).toBe(`merged`)
    })

    it(`a team that asks for approvals from now on is asked for what is testing too`, async () => {
      const w = await ask(`auto`)
      await pass(w.repoId)
      expect((await prRow(w.a)).mergeState).toBe(`testing`)
      await db.update(teams).set({ mergeMode: `approval` }).where(eq(teams.id, w.teamId))
      await pass(w.repoId, 3)
      expect(await prRow(w.a)).toMatchObject({ ...waits, state: `open` })
      expect(fake.closed).toEqual([])
    })

    it(`a queued PR pushed since gives up its place while its opener still works`, async () => {
      const w = await ask()
      await worker.approvePullRequest(w.a)
      await worker.drainMergeTrainEdges()
      await db.update(pullRequests).set({ mergeState: `queued`, mergeTrainId: null }).where(eq(pullRequests.id, w.a))
      await db.delete(mergeTrains).where(eq(mergeTrains.repositoryId, w.repoId))
      fake.dispatches.length = 0
      await push(w.a, 212, `pushed`)
      await db.update(sessions).set({ status: `running`, busy: true }).where(eq(sessions.id, w.children[212]!))
      await pass(w.repoId)
      expect((await prRow(w.a)).mergeState).toBe(`checks`)
      expect(fake.dispatches).toEqual([])
    })

    it(`an unreadable commit is never approved, and an automatic team notices nothing`, async () => {
      const w = await ask()
      const pr = fake.prs.get(212)!
      fake.prs.delete(212)
      await expect(worker.approvePullRequest(w.a)).rejects.toMatchObject({ code: `BAD_GATEWAY` })
      fake.prs.set(212, pr)
      await db.update(teams).set({ mergeMode: `auto` }).where(eq(teams.id, w.teamId))
      await push(w.a, 212, `pushed`)
      await pass(w.repoId)
      expect(fake.dispatches).toHaveLength(1)
      expect(await prRow(w.a)).toMatchObject({ mergeState: `testing`, mergeApprovedHead: null })
    })
  })

  // merge-train.json HELD WAKE (Danny: PRs never need a person): a Hold is a
  // waking line for its agent; no card, nothing under Needs you.
  it(`a hold wakes its opener with the note and never posts a card`, async () => {
    const { reconcileHeldWakes } = await import(`@/lib/merge-train/held-wake`)
    const w = await world()
    const a = await w.pr(231)
    await w.idle()
    const reconcile = (at = new Date()) => reconcileHeldWakes(at, { teamIds: [w.teamId] })
    const child = w.children[231]!
    await worker.holdPullRequest(a, `waits for the eval`)
    await worker.drainMergeTrainEdges()
    expect(await heldQuestions(w.chat, a)).toEqual([])
    const told = await lines(child)
    expect(told.map(outcomeOf)).toEqual([`held`])
    expect(told[0]!.body).toMatch(/^#231 is on hold: waits for the eval\./)
    expect(told[0]!.consumedAt).toBeNull()
    const [row] = await db.select({ digest: sessions.digest, needsInput: sessions.needsInput }).from(sessions).where(eq(sessions.id, child))
    expect((row!.digest as { waits?: unknown[] } | null)?.waits ?? []).toEqual([])
    expect(row!.needsInput).toBe(false)
    // It is with a live agent: the minute adds nothing for a week.
    expect(await reconcile()).toBe(0)
    expect(await lines(child)).toHaveLength(1)
    // The opener ends: the root takes it, once.
    await db.update(sessions).set({ status: `ended`, endedAt: new Date() }).where(eq(sessions.id, child))
    expect(await reconcile()).toBe(1)
    expect((await lines(w.chat)).at(-1)!.body).toMatch(/^#231 is on hold\. /)
    expect(await reconcile()).toBe(0)
    expect(await heldQuestions(w.chat, a)).toEqual([])
  })

  it(`an #EXP-2765 card still waiting is withdrawn: its agent is woken, a merged PR's just goes`, async () => {
    const { reconcileHeldWakes } = await import(`@/lib/merge-train/held-wake`)
    const w = await world()
    const a = await w.pr(232)
    const b = await w.pr(233)
    await w.idle()
    await worker.holdPullRequest(a)
    await worker.drainMergeTrainEdges()
    const post = async (pr: string, number: number) => {
      const child = w.children[number]!
      const [row] = await db.select({ id: sessions.id, rootId: sessions.rootId, teamId: sessions.teamId, shared: sessions.shared, userId: sessions.userId }).from(sessions).where(eq(sessions.id, child))
      await db.transaction((tx) =>
        insertMessage(tx, row!, { authorKind: `agent`, body: ``, card: { kind: `question`, question: `Merge #${number}: Part?`, options: [`Resume auto-merge`], custom: true, pullRequestId: pr } as never })
      )
    }
    await post(a, 232)
    await post(b, 233)
    await db.update(pullRequests).set({ state: `merged`, mergeState: `merged`, updatedAt: new Date() }).where(eq(pullRequests.id, b))
    expect(await reconcileHeldWakes(new Date(), { teamIds: [w.teamId] })).toBe(1)
    for (const pr of [a, b]) {
      const [card] = await heldQuestions(w.chat, pr)
      expect(card, pr === a ? `held` : `merged`).toMatchObject({ card: { withdrawn: true }, answeredAt: expect.any(Date) })
    }
    expect((await lines(w.children[232]!)).map(outcomeOf)).toEqual([`held`, `held`])
    expect(await lines(w.children[233]!)).toEqual([])
    expect(await reconcileHeldWakes(new Date(), { teamIds: [w.teamId] })).toBe(0)
  })

  it(`an informational leg never holds a PR: only the required checks do (#EXP-1711)`, async () => {
    const w = await world()
    const a = await w.pr(221, { checks: false })
    await w.idle()
    const check = (name: string, status: `queued` | `completed` | `in_progress`, conclusion: `success` | null, required: boolean) => ({
      teamId: w.teamId,
      pullRequestId: a,
      headSha: `h221`,
      name,
      status,
      conclusion,
      required,
    })
    await db.insert(pullRequestChecks).values([check(`gate`, `in_progress`, null, true), check(`ios-core`, `queued`, null, false)])
    await db.update(pullRequests).set({ checksState: `pending` }).where(eq(pullRequests.id, a))
    await pass(w.repoId)
    expect(await prRow(a)).toMatchObject({ mergeState: `checks`, mergeWait: `checks` })
    await db.update(pullRequestChecks).set({ status: `completed`, conclusion: `success` }).where(and(eq(pullRequestChecks.pullRequestId, a), eq(pullRequestChecks.name, `gate`)))
    // checks_state still pending (ios-core has no runner): ready anyway,
    // so the same pass starts its run.
    await pass(w.repoId)
    expect(await prRow(a)).toMatchObject({ mergeState: `testing`, mergeWait: null })
  })

  it(`#FEED-348 option C: a root's PR waits only for a busy child that feeds its head`, async () => {
    const w = await world()
    const kid = (await sendSession({ userId: w.owner, input: { parentId: w.chat, text: `android` } })).sessionId
    const { pullRequest } = await recordPullRequestOpened({
      teamId: w.teamId,
      rootSessionId: w.chat,
      sessionId: w.chat,
      repositoryId: w.repoId,
      repoFullName: w.fullName,
      number: 348,
      url: `https://github.com/${w.fullName}/pull/348`,
      title: `Root part`,
      head: `exp/root`,
      base: `main`,
      issueIds: [],
      actorUserId: w.owner,
    })
    const a = pullRequest.id
    fake.prs.set(348, { headSha: `head-348`, title: `Root part`, state: `open`, draft: false })
    await db.insert(pullRequestChecks).values({ teamId: w.teamId, pullRequestId: a, headSha: `head-348`, name: `gate`, status: `completed`, conclusion: `success`, required: true })
    await db.update(sessions).set({ status: `idle`, busy: false }).where(eq(sessions.id, w.chat))
    // An older client's busy child (no recorded base): it holds, as before.
    await db.update(sessions).set({ status: `running`, busy: true, branch: `exp/EXP-2382-android`, baseBranch: null }).where(eq(sessions.id, kid))
    await pass(w.repoId)
    expect((await prRow(a)).mergeWait).toBe(`session`)
    expect((await worker.queueReport(a))?.waitingOn.map((s) => s.sessionId)).toEqual([kid])
    // Cut from the root's head: it feeds the PR and holds it.
    await db.update(sessions).set({ baseBranch: `exp/root` }).where(eq(sessions.id, kid))
    await pass(w.repoId)
    expect((await prRow(a)).mergeWait).toBe(`session`)
    // Cut from main on its own branch: the root's green PR goes.
    await db.update(sessions).set({ baseBranch: `main` }).where(eq(sessions.id, kid))
    expect((await worker.queueReport(a))?.waitingOn).toEqual([])
    await pass(w.repoId)
    expect((await prRow(a)).mergeWait).toBeNull()
    expect(fake.dispatches.map((d) => d.units.map((u) => u.prs.map((p) => p.number)))).toEqual([[[348]]])
  })

  it(`#EXP-3039: an opener with only background tasks left after its turn never holds its PR`, async () => {
    const w = await world()
    const a = await w.pr(349)
    const kid = w.children[349]!
    await w.idle()
    await db.update(sessions).set({ status: `running`, busy: true, background: false, branch: `exp/349`, baseBranch: `main` }).where(eq(sessions.id, kid))
    await pass(w.repoId)
    expect((await prRow(a)).mergeWait).toBe(`session`)
    expect((await worker.queueReport(a))?.waitingOn.map((s) => s.sessionId)).toEqual([kid])
    // Its turn ends and a watch keeps running: the device's report alone
    // (busy stays) passes the train, and the green PR goes.
    const { sessionsRouter } = await import(`@/lib/trpc/sessions`)
    const host = sessionsRouter.createCaller({ session: { user: { id: w.owner } }, db, request: new Request(`http://x.test`) } as never)
    await host.report({ sessionId: kid, background: true })
    await vi.waitFor(async () => expect((await prRow(a)).mergeWait).toBeNull(), { timeout: 10_000 })
    await worker.drainMergeTrainEdges()
    const [after] = await db.select({ busy: sessions.busy, background: sessions.background }).from(sessions).where(eq(sessions.id, kid))
    expect(after).toEqual({ busy: true, background: true })
    expect((await worker.queueReport(a))?.waitingOn).toEqual([])
    expect(fake.dispatches.map((d) => d.units.map((u) => u.prs.map((p) => p.number)))).toEqual([[[349]]])
  })

  it(`#FEED-388: an opener its own End parked on the open PR never holds it: no deadlock`, async () => {
    const w = await world()
    const a = await w.pr(388)
    const kid = w.children[388]!
    await w.idle()
    // The opener in its last turn: it holds the green PR, as any working opener.
    await db.update(sessions).set({ status: `running`, busy: true, branch: `exp/388`, baseBranch: `main` }).where(eq(sessions.id, kid))
    await pass(w.repoId)
    expect((await prRow(a)).mergeWait).toBe(`session`)
    expect((await worker.queueReport(a))?.waitingOn.map((s) => s.sessionId)).toEqual([kid])
    // It calls end: the open PR parks it (#EXP-2581), it does not end.
    const ended = await endSession({ userId: w.owner, sessionId: kid, summary: `Done`, endedBy: { kind: `session`, id: kid, title: null }, caller: kid })
    expect([ended.parked?.numbers, ended.endedIds]).toEqual([[388], []])
    // Still busy (or re-queued by a wake-up): it waits for the merge, so it holds nothing.
    expect((await worker.queueReport(a))?.waitingOn).toEqual([])
    await pass(w.repoId)
    expect((await prRow(a)).mergeWait).toBeNull()
    expect(fake.dispatches.map((d) => d.units.map((u) => u.prs.map((p) => p.number)))).toEqual([[[388]]])
    await db.update(sessions).set({ status: `queued`, busy: false }).where(eq(sessions.id, kid))
    expect((await worker.queueReport(a))?.waitingOn).toEqual([])
  })

  it(`waits for the opener's subtree, then batches ready PRs, lands them on green and tells each opener`, async () => {
    const w = await world()
    const a = await w.pr(101)
    const b = await w.pr(102)
    await pass(w.repoId)
    expect((await prRow(a)).mergeWait).toBe(`session`)
    // #FEED-348: the reply names the session it waits on.
    expect((await worker.queueReport(a))?.waitingOn.map((s) => [s.sessionId, s.status])).toEqual([[w.children[101], `queued`]])
    expect(fake.dispatches).toEqual([])
    await w.idle()
    expect((await worker.queueReport(a))?.waitingOn).toEqual([])
    await pass(w.repoId)
    expect(fake.dispatches).toHaveLength(1)
    const [d] = fake.dispatches
    expect(d!.inputs).toMatchObject({ base: `main`, base_sha: `base0`, mode: `test` })
    expect(d!.units.map((u) => u.prs.map((p) => [p.number, p.head_sha, p.title]))).toEqual([
      [[101, `head-101`, `Part 101`]],
      [[102, `head-102`, `Part 102`]],
    ])
    expect((await prRow(a)).mergeState).toBe(`testing`)
    // The next pass reads the green verdict and lands.
    await pass(w.repoId)
    const head = `train-${d!.inputs.train_id.slice(0, 8)}`
    expect(fake.branch.get(`main`)).toBe(head)
    for (const id of [a, b]) {
      const row = await prRow(id)
      expect([row.state, row.mergeState, row.mergeTrainId]).toEqual([`merged`, `merged`, null])
    }
    expect(fake.closed).toEqual([
      { number: 101, sha: head },
      { number: 102, sha: head },
    ])
    expect((await lines(w.children[101]!)).map((l) => l.body)).toEqual([`Merged #101 into main.`])
    const [run] = await db.select().from(mergeTrains).where(eq(mergeTrains.id, d!.inputs.train_id))
    expect(run!.state).toBe(`landed`)
  })

  // #EXP-2334: a GitHub train's `exp-train/<id>` branch outlived it (1,622
  // of them on Niach/exponential): every finished run drops its own ref,
  // landed, red, re-run or bisected; a live run's ref stays.
  it(`#EXP-2334: every finished run drops its exp-train ref; a live run keeps it`, async () => {
    const w = await world()
    await w.pr(2341)
    await w.pr(2342)
    await w.idle()
    fake.judge = (prs) => ({ red: prs.includes(2342) })
    await pass(w.repoId, 6)
    const runs = await db.select({ id: mergeTrains.id, state: mergeTrains.state }).from(mergeTrains).where(eq(mergeTrains.repositoryId, w.repoId))
    // The red batch, then its halves (#EXP-2787: never the same batch again).
    expect(runs.length).toBe(3)
    expect(runs.every((run) => run.state !== `testing` && run.state !== `dispatching`)).toBe(true)
    expect([...fake.released].sort()).toEqual(runs.map((run) => run.id).sort())

    const w2 = await world()
    fake.judge = () => ({})
    fake.hold = true
    await w2.pr(2343)
    await w2.idle()
    await pass(w2.repoId, 2)
    const [live] = await db.select({ id: mergeTrains.id, state: mergeTrains.state }).from(mergeTrains).where(eq(mergeTrains.repositoryId, w2.repoId))
    expect(live!.state).toBe(`testing`)
    expect(fake.released).not.toContain(live!.id)
    fake.hold = false
    await pass(w2.repoId)
    expect(fake.released).toContain(live!.id)
  })

  // #EXP-2534 (merge-train.json `pipeline.mirrorBridge`): a hosted train that
  // also ran on its GitHub mirror gates on our required checks AND the
  // mirror's (`gate`), read at the head through the mirror with its token.
  it(`#EXP-2534: a bridged train waits for the GitHub mirror's required gate, then lands`, async () => {
    const w = await world()
    const target = `gh/mirror-${id8()}`
    await db
      .update(repositories)
      .set({ provider: `ecode`, sync: { mode: `mirror`, url: `https://github.com/${target}.git` } })
      .where(eq(repositories.id, w.repoId))
    await db.insert(repositories).values({ teamId: w.teamId, fullName: target, providerConfig: { installationId: 1 } })
    const github = new Map<string, TrainCheck[]>()
    const githubTokens: Array<string | null | undefined> = []
    const mirror = partialForgeForTests({
      kind: `github`,
      requiredChecks: async (repo, base) => {
        githubTokens.push(repo.token)
        return base === `main` ? [`gate`] : []
      },
      checksAt: async (_repo, sha) => github.get(sha) ?? [],
    })
    setForgeForTests((repo) => (repo.fullName === target ? mirror : fake.forge()))
    fake.required = [`ecode typecheck`]
    fake.bridge = target
    const a = await w.pr(2534)
    // The PR's own required check (readiness never takes the mirror's names).
    await db.insert(pullRequestChecks).values({ teamId: w.teamId, pullRequestId: a, headSha: `head-2534`, name: `ecode typecheck`, status: `completed`, conclusion: `success`, required: true })
    await w.idle()
    await pass(w.repoId, 2)
    // A lone PR green on our checks is still no proof: the mirror's gate
    // never ran on its head, so the train never lands it as `proven`.
    expect(fake.dispatches[0]!.units[0]!.tested_sha).toBeUndefined()
    const head = `train-${fake.dispatches[0]!.inputs.train_id.slice(0, 8)}`
    // Our own CI is green, the mirror's gate has not reported: pending.
    await db.insert(commitChecks).values({ repositoryId: w.repoId, sha: head, name: `ecode typecheck`, status: `completed`, conclusion: `success` })
    await pass(w.repoId)
    expect(fake.branch.get(`main`)).toBe(`base0`)
    expect((await prRow(a)).mergeState).toBe(`testing`)
    github.set(head, [{ name: `gate`, status: `in_progress`, conclusion: null }])
    await pass(w.repoId)
    expect(fake.branch.get(`main`)).toBe(`base0`)
    // The gate goes green on GitHub: read through the mirror, written to OUR row, landed.
    github.set(head, [{ name: `gate`, status: `completed`, conclusion: `success` }])
    await pass(w.repoId)
    expect(fake.branch.get(`main`)).toBe(head)
    expect((await prRow(a)).state).toBe(`merged`)
    const rows = await db.select({ name: commitChecks.name, conclusion: commitChecks.conclusion }).from(commitChecks).where(eq(commitChecks.repositoryId, w.repoId))
    expect(rows.map((row) => `${row.name}:${row.conclusion}`).sort()).toEqual([`ecode typecheck:success`, `gate:success`])
    expect(githubTokens.every((token) => token === `ghs_bridge`)).toBe(true)
    expect(fake.released).toContain(fake.dispatches[0]!.inputs.train_id)
  })

  it(`#EXP-2534: a red gate on the GitHub mirror is a red run, our green CI notwithstanding`, async () => {
    const w = await world()
    const target = `gh/mirror-${id8()}`
    await db
      .update(repositories)
      .set({ provider: `ecode`, sync: { mode: `mirror`, url: `https://github.com/${target}` } })
      .where(eq(repositories.id, w.repoId))
    await db.insert(repositories).values({ teamId: w.teamId, fullName: target, providerConfig: { installationId: 1 } })
    const github = new Map<string, TrainCheck[]>()
    setForgeForTests((repo) =>
      repo.fullName === target
        ? partialForgeForTests({ kind: `github`, requiredChecks: async () => [`gate`], checksAt: async (_repo, sha) => github.get(sha) ?? [] })
        : fake.forge()
    )
    fake.required = [`ecode typecheck`]
    fake.bridge = target
    const a = await w.pr(2535)
    // The PR's own required check (readiness never takes the mirror's names).
    await db.insert(pullRequestChecks).values({ teamId: w.teamId, pullRequestId: a, headSha: `head-2535`, name: `ecode typecheck`, status: `completed`, conclusion: `success`, required: true })
    await w.idle()
    await pass(w.repoId, 2)
    const head = `train-${fake.dispatches[0]!.inputs.train_id.slice(0, 8)}`
    await db.insert(commitChecks).values({ repositoryId: w.repoId, sha: head, name: `ecode typecheck`, status: `completed`, conclusion: `success` })
    github.set(head, [{ name: `gate`, status: `completed`, conclusion: `failure` }])
    await pass(w.repoId)
    expect(fake.branch.get(`main`)).toBe(`base0`)
    const [run] = await db.select({ state: mergeTrains.state }).from(mergeTrains).where(eq(mergeTrains.id, fake.dispatches[0]!.inputs.train_id))
    expect(run!.state).toBe(`red`)
    expect((await prRow(a)).state).toBe(`open`)
  })

  // #FEED-340: a base naming no required check gates on every check of the
  // run, and (GitHub) only once every started check suite finished: a job
  // waiting on `needs` has no check run yet, so the runs alone read green.
  it(`#FEED-340: no required names: a red run check bounces, an unsettled suite waits, then it lands`, async () => {
    const w = await world()
    fake.required = []
    fake.judge = () => ({ red: true })
    const a = await w.pr(3401)
    await w.idle()
    await pass(w.repoId, 2)
    expect(fake.branch.get(`main`)).toBe(`base0`)
    expect((await prRow(a)).state).toBe(`open`)
    const [red] = await db.select().from(mergeTrains).where(eq(mergeTrains.id, fake.dispatches[0]!.inputs.train_id))
    expect(red!.state).toBe(`red`)

    const w2 = await world()
    fake.judge = () => ({})
    fake.settled = false
    const b = await w2.pr(3402)
    await w2.idle()
    await pass(w2.repoId, 2)
    expect(fake.branch.get(`main`)).toBe(`base0`)
    expect((await prRow(b)).mergeState).toBe(`testing`)
    fake.settled = true
    await pass(w2.repoId)
    const d = fake.dispatches.at(-1)!
    expect(fake.branch.get(`main`)).toBe(`train-${d.inputs.train_id.slice(0, 8)}`)
    expect((await prRow(b)).state).toBe(`merged`)
  })

  // #EXP-2580 (merge-train.json `pipeline.retry`): a red run retries its
  // failed jobs once on the same head before any re-run or bisect.
  it(`#EXP-2580: a red that passes on the same-head retry lands and counts a flake`, async () => {
    const w = await world()
    fake.judge = () => ({ red: true })
    retried.calls = []
    retried.then = (sha) => fake.checks.set(sha, [{ name: `gate`, status: `completed`, conclusion: `success` }])
    try {
      const a = await w.pr(2581)
      await w.idle()
      await pass(w.repoId, 3)
      const head = `train-${fake.dispatches[0]!.inputs.train_id.slice(0, 8)}`
      expect(fake.dispatches).toHaveLength(1)
      expect(retried.calls).toEqual([{ sha: head, names: [`gate`] }])
      expect(fake.branch.get(`main`)).toBe(head)
      expect((await prRow(a)).state).toBe(`merged`)
      const [flake] = await db.select().from(ciFlakes).where(eq(ciFlakes.repositoryId, w.repoId))
      expect(flake).toMatchObject({ name: `gate`, flakes: 1, lastSha: head })
    } finally {
      retried.then = null
    }
  })

  it(`#EXP-2580: red again after the retry settles bounces a lone PR at once: no recompose, no flake`, async () => {
    const w = await world()
    fake.judge = () => ({ red: true })
    retried.calls = []
    retried.then = () => {}
    try {
      const a = await w.pr(2582)
      await w.idle()
      await pass(w.repoId, 2)
      expect(retried.calls).toHaveLength(1)
      expect((await prRow(a)).mergeState).toBe(`testing`)
      await worker.runRepository(w.repoId, new Date(Date.now() + 3 * 60_000))
      expect(fake.dispatches).toHaveLength(1)
      expect(retried.calls).toHaveLength(1)
      expect(fake.branch.get(`main`)).toBe(`base0`)
      expect((await prRow(a)).mergeState).toBe(`failing`)
      expect(await db.select().from(ciFlakes).where(eq(ciFlakes.repositoryId, w.repoId))).toEqual([])
    } finally {
      retried.then = null
    }
  })

  // #EXP-2580 (merge-train.json `pipeline.drift`): red only on the eDE
  // goldens = drift between the units: no same-head retry, no batch re-run,
  // one unit per run; the drifted one bounces naming the PR that landed first.
  it(`#EXP-2580: a goldens-only red runs one unit per run and bounces naming the landed PR`, async () => {
    const w = await world()
    const repoConfig = (await import(`../../../../../.exponential/merge-train.json`, { with: { type: `json` } })).default
    fake.trainConfig = JSON.stringify(repoConfig)
    fake.prFiles.set(2601, [`shots/ede-settings/ede.webp`, `packages/exponential-ui/src/web/primitives/dialog.ts`])
    fake.prFiles.set(2603, [`apps/web/src/lib/sessions/send.ts`])
    retried.calls = []
    retried.then = () => {}
    try {
      const a = await w.pr(2601)
      const b = await w.pr(2602)
      const c = await w.pr(2603)
      await w.idle()
      const landed = new Set<number>()
      fake.judge = (prs) => {
        const drift = prs.includes(2602) && (prs.includes(2601) || landed.has(2601))
        for (const n of drift ? [] : prs) landed.add(n)
        return { drift }
      }
      await pass(w.repoId, 6)
      expect(retried.calls).toEqual([])
      expect(fake.dispatches.map((d) => d.units.flatMap((u) => u.prs.map((p) => p.number)))).toEqual([[2601, 2602, 2603], [2601], [2602], [2603]])
      expect((await prRow(a)).state).toBe(`merged`)
      expect((await prRow(c)).state).toBe(`merged`)
      expect((await prRow(b)).mergeState).toBe(`failing`)
      expect((await lines(w.children[2602]!)).map((l) => l.body)).toEqual([
        `Auto-merge of #2602 failed in the merge train on the eDE goldens only: drift with #2601, which landed first and changes them. Merge main, re-record them with \`bun run shots -- --platform ede --views ede-notification-center,ede-settings,ede-panel-menu --skip-seed\` and push: it re-queues by itself (bounce 1 of 3).`,
      ])
    } finally {
      retried.then = null
    }
  })

  // #EXP-2787 (merge-train.json `pipeline.failFast`): the #196 case. A
  // fixture PR breaks the desktop job; the train is red the moment that job
  // fails (Android still running, `gate` not reported), cancels the rest,
  // lands the PRs that cannot have broken it, then runs the suspect alone
  // and bounces it naming the job: never the same batch twice.
  it(`#EXP-2787: fail fast: a desktop red ends the run at once, the rest lands, the suspect alone bounces naming the job`, async () => {
    const w = await world()
    const repoConfig = (await import(`../../../../../.exponential/merge-train.json`, { with: { type: `json` } })).default
    fake.trainConfig = JSON.stringify(repoConfig)
    fake.prFiles.set(2794, [`apps/web/src/lib/sessions/send.ts`])
    fake.prFiles.set(2796, [`packages/domain-contract/fixtures/nav-badges.json`])
    fake.prFiles.set(2810, [`apps/ede/src/main.rs`])
    retried.calls = []
    retried.then = () => {}
    try {
      const a = await w.pr(2794)
      const b = await w.pr(2796)
      const c = await w.pr(2810)
      await w.idle()
      const running = (red: boolean): TrainCheck[] => [
        { name: `desktop`, status: `completed`, conclusion: red ? `failure` : `success` },
        { name: `android`, status: `in_progress`, conclusion: null },
        { name: `gate`, status: `queued`, conclusion: null },
      ]
      fake.judge = (prs) => (prs.includes(2796) ? { checks: running(true) } : {})
      await pass(w.repoId) // compose + dispatch the batch
      await pass(w.repoId) // desktop red: decided, cancelled, the rest dispatched
      const heads = fake.dispatches.map((d) => `train-${d.inputs.train_id.slice(0, 8)}`)
      expect(fake.dispatches.map((d) => d.units.flatMap((u) => u.prs.map((p) => p.number)))).toEqual([[2794, 2796, 2810], [2794, 2810]])
      expect(fake.cancelled).toEqual([heads[0]])
      // The split never retried its head.
      expect(retried.calls).toEqual([])
      await pass(w.repoId, 3)
      expect(fake.dispatches.map((d) => d.units.flatMap((u) => u.prs.map((p) => p.number)))).toEqual([[2794, 2796, 2810], [2794, 2810], [2796]])
      expect((await prRow(a)).state).toBe(`merged`)
      expect((await prRow(c)).state).toBe(`merged`)
      const culprit = await prRow(b)
      expect([culprit.mergeState, culprit.mergeAttempts]).toEqual([`failing`, 1])
      expect(retried.calls).toEqual([])
      expect((await lines(w.children[2796]!)).map((l) => l.body)).toEqual([
        `Auto-merge of #2796 failed in the merge train: desktop. Fix and push: it re-queues by itself (bounce 1 of 3).`,
      ])
      const runs = await db.select({ state: mergeTrains.state }).from(mergeTrains).where(eq(mergeTrains.repositoryId, w.repoId))
      expect(runs.map((r) => r.state).sort()).toEqual([`landed`, `red`, `red`])
    } finally {
      retried.then = null
    }
  })

  it(`#EXP-2787: fail fast: a lone unit's early red waits for its run to end, then retries once`, async () => {
    const w = await world()
    fake.trainConfig = JSON.stringify({ ci: { workflows: [`test.yml`] }, generated: [], failFast: { aggregates: [`gate`] } })
    retried.calls = []
    retried.then = (sha) => fake.checks.set(sha, [{ name: `desktop`, status: `completed`, conclusion: `success` }, { name: `gate`, status: `completed`, conclusion: `success` }])
    try {
      const a = await w.pr(2797)
      await w.idle()
      fake.judge = () => ({ checks: [{ name: `desktop`, status: `completed`, conclusion: `failure` }, { name: `gate`, status: `in_progress`, conclusion: null }] })
      await pass(w.repoId, 2)
      const head = `train-${fake.dispatches[0]!.inputs.train_id.slice(0, 8)}`
      // Red early, but a forge re-runs only a finished run: no cancel, no retry yet.
      expect(fake.cancelled).toEqual([])
      expect(retried.calls).toEqual([])
      expect((await prRow(a)).mergeState).toBe(`testing`)
      fake.checks.set(head, [{ name: `desktop`, status: `completed`, conclusion: `failure` }, { name: `gate`, status: `completed`, conclusion: `failure` }])
      await db.delete(commitChecks).where(eq(commitChecks.sha, head))
      await pass(w.repoId, 2)
      expect(retried.calls).toEqual([{ sha: head, names: [`gate`] }])
      expect(fake.dispatches).toHaveLength(1)
      expect((await prRow(a)).state).toBe(`merged`)
    } finally {
      retried.then = null
    }
  })

  it(`#EXP-2787: a bridged train's red retries on the GitHub mirror instead of recomposing`, async () => {
    const w = await world()
    const target = `gh/mirror-${id8()}`
    await db
      .update(repositories)
      .set({ provider: `ecode`, sync: { mode: `mirror`, url: `https://github.com/${target}` } })
      .where(eq(repositories.id, w.repoId))
    await db.insert(repositories).values({ teamId: w.teamId, fullName: target, providerConfig: { installationId: 1 } })
    const github = new Map<string, TrainCheck[]>()
    const mirrorRetries: string[] = []
    setForgeForTests((repo) =>
      repo.fullName === target
        ? partialForgeForTests({
            kind: `github`,
            requiredChecks: async () => [`gate`],
            checksAt: async (_repo, sha) => github.get(sha) ?? [],
            retryFailedRunsAt: async (_repo, sha) => {
              mirrorRetries.push(sha)
              github.set(sha, [{ name: `gate`, status: `completed`, conclusion: `success` }])
              return 1
            },
          })
        : fake.forge()
    )
    fake.required = [`ecode typecheck`]
    fake.bridge = target
    const a = await w.pr(2798)
    await db.insert(pullRequestChecks).values({ teamId: w.teamId, pullRequestId: a, headSha: `head-2798`, name: `ecode typecheck`, status: `completed`, conclusion: `success`, required: true })
    await w.idle()
    await pass(w.repoId, 2)
    const head = `train-${fake.dispatches[0]!.inputs.train_id.slice(0, 8)}`
    await db.insert(commitChecks).values({ repositoryId: w.repoId, sha: head, name: `ecode typecheck`, status: `completed`, conclusion: `success` })
    github.set(head, [{ name: `gate`, status: `completed`, conclusion: `failure` }])
    await pass(w.repoId)
    expect(mirrorRetries).toEqual([head])
    const [run] = await db.select({ retriedAt: mergeTrains.retriedAt, retryFailing: mergeTrains.retryFailing }).from(mergeTrains).where(eq(mergeTrains.id, fake.dispatches[0]!.inputs.train_id))
    expect(run!.retriedAt).not.toBeNull()
    expect(run!.retryFailing).toEqual([`gate`])
    await pass(w.repoId)
    expect(fake.dispatches).toHaveLength(1)
    expect((await prRow(a)).state).toBe(`merged`)
  })

  // #EXP-2595 (merge-train.json `pipeline.landGuard`): whatever the
  // pipeline claims, a base moves only onto a head with a green run.
  it(`#EXP-2595: a test run whose pipeline skipped CI, or a batch it calls proven, never lands`, async () => {
    const w = await world()
    fake.claim = `skipped`
    const a = await w.pr(2595)
    await w.idle()
    await pass(w.repoId, 2)
    expect(fake.branch.get(`main`)).toBe(`base0`)
    expect((await prRow(a)).state).toBe(`open`)
    const [skipped] = await db.select().from(mergeTrains).where(eq(mergeTrains.id, fake.dispatches[0]!.inputs.train_id))
    expect(skipped!.state).toBe(`error`)
    expect(skipped!.error).toBe(`not landed: a test run skipped CI`)

    worker.resetMergeTrainForTests()
    const w2 = await world()
    fake.claim = `proven`
    const b = await w2.pr(2596)
    const c = await w2.pr(2597)
    await w2.idle()
    await pass(w2.repoId, 2)
    expect(fake.branch.get(`main`)).toBe(`base0`)
    expect((await prRow(b)).state).toBe(`open`)
    expect((await prRow(c)).state).toBe(`open`)
    const [batch] = await db.select().from(mergeTrains).where(eq(mergeTrains.id, fake.dispatches.at(-1)!.inputs.train_id))
    expect(batch!.error).toMatch(/^not landed: the pipeline said proven, nothing proves train-/)
  })

  it(`#EXP-2595: a lone unit whose head the worker proves lands proven`, async () => {
    const w = await world()
    fake.claim = `proven`
    const a = await w.pr(2598)
    await w.idle()
    await pass(w.repoId, 2)
    expect(fake.dispatches[0]!.units[0]!.tested_sha).toBe(`head-2598`)
    expect(fake.branch.get(`main`)).toBe(`train-${fake.dispatches[0]!.inputs.train_id.slice(0, 8)}`)
    expect((await prRow(a)).state).toBe(`merged`)
  })

  it(`a pipeline error keeps its message and backs off: no re-run every pass (#EXP-1711)`, async () => {
    const w = await world()
    const a = await w.pr(231)
    await w.idle()
    fake.judge = () => ({ error: `git merge --squash: not our ref` })
    await pass(w.repoId)
    expect(fake.dispatches).toHaveLength(1)
    await pass(w.repoId, 3)
    const runs = await db.select().from(mergeTrains).where(eq(mergeTrains.repositoryId, w.repoId))
    expect(runs.map((r) => [r.state, r.error])).toEqual([[`error`, `git merge --squash: not our ref`]])
    expect(fake.dispatches).toHaveLength(1)
    expect(await prRow(a)).toMatchObject({ mergeState: `queued`, mergeAttempts: 0 })
    expect(await lines(w.children[231]!)).toEqual([])
  })

  it(`#EXP-2787: a red batch bisects without running the same units again: the innocent half lands, the culprit bounces as failing`, async () => {
    const w = await world()
    const a = await w.pr(201)
    const b = await w.pr(202)
    await w.idle()
    fake.judge = (prs) => ({ red: prs.includes(202) })
    await pass(w.repoId, 6)
    expect(fake.dispatches.map((d) => d.units.flatMap((u) => u.prs.map((p) => p.number)))).toEqual([[201, 202], [201], [202]])
    expect((await prRow(a)).mergeState).toBe(`merged`)
    const culprit = await prRow(b)
    expect([culprit.mergeState, culprit.mergeAttempts, culprit.mergeWait]).toEqual([`failing`, 1, null])
    expect((await lines(w.children[202]!)).map((l) => l.body)).toEqual([
      `Auto-merge of #202 failed in the merge train: gate. Fix and push: it re-queues by itself (bounce 1 of 3).`,
    ])
    // A bounced PR does not re-queue by itself until its head moves.
    await pass(w.repoId, 2)
    expect(fake.dispatches).toHaveLength(3)
    fake.prs.get(202)!.headSha = `head-202b`
    fake.judge = () => ({})
    await pass(w.repoId, 3)
    expect((await prRow(b)).mergeState).toBe(`merged`)
  })

  it(`a conflicting unit bounces with its files while the rest of the run lands`, async () => {
    const w = await world()
    const a = await w.pr(301)
    const b = await w.pr(302)
    await w.idle()
    fake.judge = () => ({ conflicts: [302] })
    await pass(w.repoId, 2)
    expect((await prRow(a)).mergeState).toBe(`merged`)
    expect((await prRow(b)).mergeState).toBe(`conflict`)
    expect((await lines(w.children[302]!))[0]!.body).toBe(
      `Auto-merge of #302 hit a conflict with main in src/a.ts. Rebase onto main, resolve and push: it re-queues by itself (bounce 1 of 3).`
    )
  })

  it(`a conflict only behind an unlanded sibling is no bounce: it re-queues and lands after (#EXP-1711)`, async () => {
    const w = await world()
    const a = await w.pr(351)
    const b = await w.pr(352)
    await w.idle()
    fake.judge = (prs) => (prs.includes(351) ? { siblings: [352] } : {})
    await pass(w.repoId)
    await pass(w.repoId)
    expect((await prRow(a)).state).toBe(`merged`)
    expect(await prRow(b)).toMatchObject({ mergeAttempts: 0 })
    expect(await lines(w.children[352]!)).toEqual([])
    await pass(w.repoId, 2)
    expect((await prRow(b)).state).toBe(`merged`)
  })

  it(`a new push resets the bounces: an agent rebasing against a busy master is never held for it (#EXP-1711)`, async () => {
    const w = await world()
    const a = await w.pr(401)
    await w.idle()
    fake.judge = () => ({ conflicts: [401] })
    for (let bounce = 1; bounce <= 4; bounce++) {
      if (bounce > 1) fake.prs.get(401)!.headSha = `head-401-${bounce}`
      await pass(w.repoId, 2)
      expect(await prRow(a)).toMatchObject({ mergeState: `conflict`, mergeAttempts: 1 })
    }
    expect(fake.dispatches).toHaveLength(4)
    expect((await lines(w.children[401]!)).map((l) => (l.card as { mergeOutcome?: string }).mergeOutcome)).toEqual([
      `conflict`,
      `conflict`,
      `conflict`,
      `conflict`,
    ])
    // No push: the bounce stays (an abandoned PR is held by the 24 h clock).
    await pass(w.repoId, 2)
    expect(fake.dispatches).toHaveLength(4)
  })

  it(`a moved base recomposes; a stack lands as one unit, bottom first`, async () => {
    const w = await world()
    const bottom = await w.pr(501)
    const top = await w.pr(502, { base: `exp/501` })
    await db.update(pullRequests).set({ basePullRequestId: bottom }).where(eq(pullRequests.id, top))
    await w.idle()
    await worker.queuePullRequest(bottom, { stack: true })
    await worker.drainMergeTrainEdges()
    expect(fake.dispatches[0]!.units.map((u) => u.prs.map((p) => p.number))).toEqual([[501, 502]])
    fake.branch.set(`main`, `someone-else`)
    // The landing finds the base moved: the same pass recomposes on it.
    await pass(w.repoId)
    expect(fake.dispatches).toHaveLength(2)
    expect(fake.dispatches[1]!.inputs.base_sha).toBe(`someone-else`)
    expect(fake.branch.get(`main`)).toBe(`someone-else`)
    await pass(w.repoId)
    expect((await prRow(bottom)).mergeState).toBe(`merged`)
    expect((await prRow(top)).mergeState).toBe(`merged`)
    expect(fake.closed.map((c) => c.number)).toEqual([501, 502])
  })

  it(`a tree-shaped stack lands its ready bottom while a branch above still waits (#EXP-1711)`, async () => {
    const w = await world()
    const bottom = await w.pr(511)
    const ready = await w.pr(512, { base: `exp/511` })
    const waiting = await w.pr(513, { base: `exp/511` })
    await db.update(pullRequests).set({ basePullRequestId: bottom }).where(inArray(pullRequests.id, [ready, waiting]))
    await gateRunning(waiting)
    await w.idle()
    await worker.queuePullRequest(bottom, { stack: true })
    await worker.drainMergeTrainEdges()
    expect(fake.dispatches[0]!.units.map((u) => u.prs.map((p) => p.number))).toEqual([[511, 512]])
    await pass(w.repoId)
    expect((await prRow(bottom)).mergeState).toBe(`merged`)
    expect((await prRow(ready)).mergeState).toBe(`merged`)
    expect((await prRow(waiting)).mergeState).toBe(`checks`)
    expect(fake.closed.map((c) => c.number)).toEqual([511, 512])
  })

  // #3389 landed with #3394 and #3397 (never asked for, their `gate` never run).
  for (const how of [`the train alone`, `a plain merge`, `an agent's force`] as const) {
    it(`#FEED-307: a base landing by ${how} never lands the PRs stacked on it`, async () => {
      const w = await world()
      fake.requiredOn.set(`exp/531`, [])
      fake.requiredOn.set(`exp/532`, [])
      const bottom = await w.pr(531)
      // A workflow on a PR into a feature branch: no `gate`, all green or none.
      const mid = await w.pr(532, { base: `exp/531`, checks: false })
      const top = await w.pr(533, { base: `exp/532`, checks: false })
      fake.prs.get(532)!.updatedAt = new Date(Date.now() - 60 * 60_000)
      fake.prs.get(533)!.updatedAt = new Date(Date.now() - 60 * 60_000)
      await db.insert(pullRequestChecks).values({ teamId: w.teamId, pullRequestId: mid, headSha: `head-532`, name: `lint`, status: `completed`, conclusion: `success`, required: false })
      await w.idle()
      if (how === `a plain merge`) await worker.queuePullRequest(bottom)
      if (how === `an agent's force`) await worker.mergeNowPullRequest(bottom, { keepPersonHolds: true, by: w.owner })
      await worker.drainMergeTrainEdges()
      await pass(w.repoId, 3)
      expect((await prRow(bottom)).mergeState).toBe(`merged`)
      expect(await prRow(mid)).toMatchObject({ state: `open`, mergeState: `checks`, mergeApprovedAt: null, mergeNow: false })
      expect(await prRow(top)).toMatchObject({ state: `open`, mergeState: `checks`, mergeWait: `stack`, mergeApprovedAt: null, mergeNow: false })
      expect(fake.dispatches.flatMap((d) => d.units.map((u) => u.prs.map((p) => p.number)))).toEqual([[531]])
      expect(fake.closed.map((c) => c.number)).toEqual([531])
    })
  }

  it(`#FEED-307: a retargeted PR waits for a required check that ran on its new base`, async () => {
    const w = await world()
    fake.requiredOn.set(`exp/541`, [])
    const bottom = await w.pr(541)
    const child = await w.pr(542, { base: `exp/541` })
    // Its `gate` ran into the feature branch, an hour ago.
    const hourAgo = new Date(Date.now() - 60 * 60_000)
    await db.update(pullRequestChecks).set({ startedAt: hourAgo }).where(eq(pullRequestChecks.pullRequestId, child))
    await w.idle()
    await pass(w.repoId, 2)
    expect((await prRow(bottom)).mergeState).toBe(`merged`)
    await applyPullRequestBase({ pullRequestId: child, base: `main` })
    fake.prs.get(542)!.updatedAt = new Date()
    await pass(w.repoId, 2)
    expect(await prRow(child)).toMatchObject({ mergeState: `checks`, mergeWait: `checks` })
    // Nothing runs: its agent is told once; the stale row never releases it.
    fake.prs.get(542)!.updatedAt = new Date(Date.now() - 6 * 60_000)
    await pass(w.repoId, 3)
    expect(await prRow(child)).toMatchObject({ mergeState: `held`, mergeHold: `no_checks` })
    expect(await lines(w.children[542]!)).toHaveLength(1)
    expect(fake.dispatches).toHaveLength(1)
    // The gate ran with the new base: now it rides.
    await db.update(pullRequestChecks).set({ startedAt: new Date(Date.now() + 1000) }).where(eq(pullRequestChecks.pullRequestId, child))
    await pass(w.repoId)
    expect((await prRow(child)).mergeState).toBe(`testing`)
  })

  it(`#FEED-415: a required check its paths skipped counts on the new base, though its row is older than the retarget`, async () => {
    const w = await world()
    fake.requiredOn.set(`exp/545`, [])
    await w.pr(545)
    const child = await w.pr(546, { base: `exp/545` })
    const hourAgo = new Date(Date.now() - 60 * 60_000)
    await db.update(pullRequestChecks).set({ createdAt: hourAgo, startedAt: hourAgo, completedAt: hourAgo }).where(eq(pullRequestChecks.pullRequestId, child))
    await w.idle()
    await pass(w.repoId, 2)
    await applyPullRequestBase({ pullRequestId: child, base: `main` })
    fake.prs.get(546)!.updatedAt = new Date()
    // Skipped before the retarget only: nothing ran on the new base.
    await db.update(pullRequestChecks).set({ startedAt: null, conclusion: `skipped` }).where(eq(pullRequestChecks.pullRequestId, child))
    await pass(w.repoId)
    expect(await prRow(child)).toMatchObject({ mergeState: `checks`, mergeWait: `checks` })
    // The re-run skips it again: the same row, settled now, never started.
    await db.update(pullRequestChecks).set({ completedAt: new Date(Date.now() + 1000) }).where(eq(pullRequestChecks.pullRequestId, child))
    await pass(w.repoId)
    expect((await prRow(child)).mergeState).toBe(`testing`)
  })

  it(`#FEED-307: an explicit stack lands whole: a person's line never takes the PRs above, a forced stack goes untested`, async () => {
    const w = await world()
    const a = await w.pr(551)
    const b = await w.pr(552, { base: `exp/551` })
    const c = await w.pr(553, { base: `exp/552` })
    await w.idle()
    expect((await worker.mergeNowPullRequest(b, { by: w.owner })).refused).toBe(
      `Can't merge #552 now: it is stacked on #551. Merge #551 first, or pass stack: true to land the whole stack.`
    )
    await worker.approvePullRequest(b, { stack: true })
    await worker.drainMergeTrainEdges()
    expect(fake.dispatches[0]!.units.map((u) => u.prs.map((p) => p.number))).toEqual([[551, 552]])
    await pass(w.repoId)
    expect([(await prRow(a)).mergeState, (await prRow(b)).mergeState, (await prRow(c)).state]).toEqual([`merged`, `merged`, `open`])
    expect(fake.closed.map((p) => p.number)).toEqual([551, 552])

    const d = await w.pr(561)
    await w.pr(562, { base: `exp/561` })
    await w.idle()
    expect((await worker.mergeNowPullRequest(d, { by: w.owner, stack: true })).refused).toBeNull()
    await worker.drainMergeTrainEdges()
    expect([fake.dispatches.at(-1)!.inputs.mode, fake.dispatches.at(-1)!.units.map((u) => u.prs.map((p) => p.number))]).toEqual([`untested`, [[561, 562]]])
  })

  it(`a PR still on a landed PR's branch rides no batch (#EXP-1711)`, async () => {
    const w = await world()
    const landed = await w.pr(521)
    await db.update(pullRequests).set({ state: `merged`, mergeState: `merged` }).where(eq(pullRequests.id, landed))
    const [row] = await db.select({ head: pullRequests.head }).from(pullRequests).where(eq(pullRequests.id, landed))
    const stranded = await w.pr(522, { base: row!.head })
    const free = await w.pr(523)
    await w.idle()
    await pass(w.repoId)
    expect(fake.dispatches.map((d) => d.units.map((u) => u.prs.map((p) => p.number)))).toEqual([[[523]]])
    expect((await prRow(stranded)).mergeState).toBe(`queued`)
    expect((await prRow(free)).mergeState).toBe(`testing`)
  })

  it(`#EXP-1862: our own CI's pending or red checks never hold a PR, whatever the base's protection answers`, async () => {
    const w = await world()
    const own = async (prId: string, number: number, jobs: Array<{ check: string; status: `queued` | `in_progress` | `completed`; conclusion?: `failure` | null }>) => {
      const [run] = await db
        .insert(ciRuns)
        .values({ teamId: w.teamId, repositoryId: w.repoId, number, name: `ci`, sha: `head-${number}`, trigger: `pull_request`, pullRequestId: prId })
        .returning({ id: ciRuns.id })
      for (const [i, job] of jobs.entries()) {
        await db.insert(ciJobs).values({ teamId: w.teamId, runId: run!.id, key: `j${i}`, check: job.check, position: i, status: job.status, conclusion: job.conclusion ?? null, spec: {} as never })
        await db.insert(pullRequestChecks).values({ teamId: w.teamId, pullRequestId: prId, headSha: `head-${number}`, name: job.check, status: job.status, conclusion: job.conclusion ?? null })
      }
    }
    // gate green, our typecheck queued and our merge-train red.
    const a = await w.pr(571)
    await own(a, 571, [{ check: `ecode typecheck`, status: `queued` }, { check: `ecode merge-train`, status: `completed`, conclusion: `failure` }])
    // No required names known (an unreadable read, a session branch) and no
    // row flagged: the forge's own checks decide, ours never do.
    fake.required = []
    const b = await w.pr(572, { checks: false })
    await db.update(pullRequestChecks).set({ required: false }).where(eq(pullRequestChecks.pullRequestId, a))
    await db.insert(pullRequestChecks).values({ teamId: w.teamId, pullRequestId: b, headSha: `head-572`, name: `web / unit`, status: `completed`, conclusion: `success` })
    await own(b, 572, [{ check: `ecode typecheck`, status: `in_progress` }, { check: `ecode rewrite-gaps`, status: `completed`, conclusion: `failure` }])
    fake.hold = true
    await w.idle()
    await pass(w.repoId)
    expect((await prRow(a)).mergeState).toBe(`testing`)
    expect((await prRow(b)).mergeState).toBe(`testing`)
  })

  it(`#EXP-1862: a repo that names its own check required is held by it`, async () => {
    const w = await world()
    await db.update(repositories).set({ ciConfig: { requiredChecks: [`ecode typecheck`] } }).where(eq(repositories.id, w.repoId))
    const a = await w.pr(581)
    const [run] = await db
      .insert(ciRuns)
      .values({ teamId: w.teamId, repositoryId: w.repoId, number: 1, name: `ci`, sha: `head-581`, trigger: `pull_request`, pullRequestId: a })
      .returning({ id: ciRuns.id })
    await db.insert(ciJobs).values({ teamId: w.teamId, runId: run!.id, key: `t`, check: `ecode typecheck`, position: 0, status: `queued`, spec: {} as never })
    await db.insert(pullRequestChecks).values({ teamId: w.teamId, pullRequestId: a, headSha: `head-581`, name: `ecode typecheck`, status: `queued` })
    await w.idle()
    await pass(w.repoId)
    expect((await prRow(a)).mergeState).toBe(`checks`)
  })

  it(`#EXP-2857: a red or running \`github …\` check never holds a PR on a repository without required names, nor reads red for Merge now`, async () => {
    const w = await world()
    fake.required = []
    const a = await w.pr(591, { checks: false })
    await db.insert(pullRequestChecks).values([
      { teamId: w.teamId, pullRequestId: a, headSha: `head-591`, name: `web / unit`, status: `completed`, conclusion: `success` },
      { teamId: w.teamId, pullRequestId: a, headSha: `head-591`, name: `github rust-compiles / desktop`, status: `completed`, conclusion: `failure` },
      { teamId: w.teamId, pullRequestId: a, headSha: `head-591`, name: `github rust-compiles / ede`, status: `in_progress` },
    ])
    await w.idle()
    await pass(w.repoId)
    expect((await prRow(a)).mergeState).toBe(`testing`)
    expect((await worker.mergeNowPullRequest(a, { by: w.owner })).red).toEqual([])
  })

  it(`#FEED-252: a PR opened on a branch AFTER that branch's PR landed keeps its base and lands there`, async () => {
    // #2832 (head exp/session-bc03b473) landed at 05:16; the session kept
    // working on its branch and its children opened #2855/#2859 on it hours
    // later: the train moved them onto master 4 s after their open.
    const w = await world()
    fake.branch.set(`exp/550`, `live0`)
    fake.history.add(`live0`)
    const parent = await w.pr(550)
    await db.update(pullRequests).set({ state: `merged`, mergeState: `merged`, mergedAt: new Date(Date.now() - 3_600_000) }).where(eq(pullRequests.id, parent))
    const child = await w.pr(551, { base: `exp/550` })
    await w.idle()
    await pass(w.repoId)
    expect(fake.dispatches.map((d) => d.inputs.base)).toEqual([`exp/550`])
    expect((await prRow(child)).mergeState).toBe(`testing`)
    await pass(w.repoId)
    expect(await prRow(child)).toMatchObject({ mergeState: `merged`, base: `exp/550` })
    expect(fake.branch.get(`exp/550`)).not.toBe(`live0`)
    // #EXP-2385: no live PR takes exp/550 to main: its line says the change is not on main.
    expect((await lines(w.children[551]!)).map((l) => l.body)).toEqual([
      `Merged #551 into exp/550. No open pull request takes exp/550 to main, so this change is not on main yet: open one, or retarget your next PR to main.`,
    ])
  })

  it(`#FEED-252: a PR opened BEFORE its base's PR landed is still stranded`, async () => {
    const w = await world()
    const child = await w.pr(561, { base: `exp/560` })
    const parent = await w.pr(560)
    await db.update(pullRequests).set({ state: `merged`, mergeState: `merged`, mergedAt: new Date() }).where(eq(pullRequests.id, parent))
    await w.idle()
    await pass(w.repoId)
    expect(fake.dispatches).toEqual([])
    expect((await prRow(child)).base).toBe(`exp/560`)
    expect((await prRow(child)).mergeState).toBe(`queued`)
  })

  it(`a run whose base landed meanwhile never fast-forwards it (#EXP-1711)`, async () => {
    const w = await world()
    fake.branch.set(`exp/530`, `dead0`)
    const child = await w.pr(531, { base: `exp/530` })
    await w.idle()
    await pass(w.repoId)
    expect(fake.dispatches[0]!.inputs.base).toBe(`exp/530`)
    const parent = await w.pr(530)
    await db.update(pullRequests).set({ state: `merged`, mergeState: `merged` }).where(eq(pullRequests.id, parent))
    await pass(w.repoId)
    expect(fake.branch.get(`exp/530`)).toBe(`dead0`)
    expect(fake.closed).toEqual([])
    expect((await prRow(child)).state).toBe(`open`)
    const [run] = await db.select().from(mergeTrains).where(eq(mergeTrains.id, fake.dispatches[0]!.inputs.train_id))
    expect(run).toMatchObject({ state: `cancelled`, error: `exp/530 already landed: nothing lands onto it` })
    expect(await lines(w.children[531]!)).toEqual([])
  })

  it(`#FEED-207: a repo without the pipeline never squash-merges onto a landed branch`, async () => {
    const w = await world()
    fake.branch.set(`exp/540`, `dead0`)
    const parent = await w.pr(540)
    await db.update(pullRequests).set({ state: `merged`, mergeState: `merged` }).where(eq(pullRequests.id, parent))
    const child = await w.pr(541, { base: `exp/540` })
    await w.idle()
    fake.missingPipeline = true
    const prs = await db.select().from(pullRequests).where(eq(pullRequests.id, child))
    await db.update(pullRequests).set({ mergeState: `queued`, mergeWait: null }).where(eq(pullRequests.id, child))
    const [run] = await db
      .insert(mergeTrains)
      .values({ teamId: w.teamId, repositoryId: w.repoId, base: `exp/540`, baseSha: `dead0`, units: [[child]], attempt: 0, pending: [], heads: { [child]: `head-541` } })
      .returning()
    await db.update(pullRequests).set({ mergeState: `testing`, mergeTrainId: run!.id }).where(eq(pullRequests.id, child))
    await worker.landDirectForTests(w.repoId, run!.id)
    expect(prs[0]!.base).toBe(`exp/540`)
    expect(fake.squashed).toEqual([])
    expect((await prRow(child)).state).toBe(`open`)
    expect((await prRow(child)).mergeState).toBe(`queued`)
    const [after] = await db.select().from(mergeTrains).where(eq(mergeTrains.id, run!.id))
    expect(after).toMatchObject({ state: `cancelled`, error: `exp/540 already landed: nothing lands onto it` })
  })

  it(`a push pulls a testing unit from its run; a repo without the pipeline lands directly`, async () => {
    const w = await world()
    const a = await w.pr(601)
    await w.idle()
    await pass(w.repoId)
    expect((await prRow(a)).mergeState).toBe(`testing`)
    // The push brings CI running on the new head.
    await gateRunning(a)
    await worker.onPullRequestPush(a)
    await worker.drainMergeTrainEdges()
    expect((await prRow(a)).mergeState).toBe(`checks`)
    const runs = await db.select().from(mergeTrains).where(eq(mergeTrains.repositoryId, w.repoId))
    expect(runs.map((r) => r.state).sort()).toContain(`cancelled`)

    const v = await world()
    const b = await v.pr(602)
    await v.idle()
    fake.missingPipeline = true
    await pass(v.repoId)
    expect(fake.squashed).toEqual([602])
    expect((await prRow(b)).mergeState).toBe(`merged`)
  })

  // #FEED-318 (siteviewer #594: release/s-224 → main landed as a squash).
  const MERGE_MAIN = JSON.stringify({ merge: [{ base: `main`, method: `merge` }] })

  it(`#FEED-318: without the pipeline a release PR into a merge-commit base lands as a merge commit`, async () => {
    const w = await world()
    fake.trainConfig = MERGE_MAIN
    fake.missingPipeline = true
    const a = await w.pr(594)
    await w.idle()
    await pass(w.repoId)
    expect([fake.merged, fake.squashed]).toEqual([[594], []])
    expect((await prRow(a)).mergeState).toBe(`merged`)
  })

  it(`#FEED-318: through the pipeline it is asked as a merge commit, alone, and lands`, async () => {
    const w = await world()
    fake.trainConfig = MERGE_MAIN
    const a = await w.pr(594)
    const b = await w.pr(595)
    await w.idle()
    await pass(w.repoId)
    expect(fake.dispatches.map((d) => d.units.map((u) => [u.method, u.prs.map((p) => p.number)]))).toEqual([[[`merge`, [594]]]])
    expect((await prRow(b)).mergeState).toBe(`queued`)
    await pass(w.repoId, 3)
    expect([(await prRow(a)).mergeState, (await prRow(b)).mergeState]).toEqual([`merged`, `merged`])
    expect(fake.dispatches.map((d) => d.units.length)).toEqual([1, 1])
  })

  it(`#FEED-318: an engine that squashed anyway never lands`, async () => {
    const w = await world()
    fake.trainConfig = MERGE_MAIN
    fake.oldEngine = true
    const a = await w.pr(594)
    await w.idle()
    await pass(w.repoId, 2)
    expect(fake.branch.get(`main`)).toBe(`base0`)
    expect((await prRow(a)).mergeState).toBe(`queued`)
    const [run] = await db.select().from(mergeTrains).where(eq(mergeTrains.repositoryId, w.repoId))
    expect(run).toMatchObject({ state: `error`, error: expect.stringContaining(`main takes a merge commit`) })
  })

  it.each([
    [`through the pipeline`, false],
    [`directly`, true],
  ])(`#FEED-318: a rule the worker does not know lands nothing, never a squash (%s)`, async (_name, missingPipeline) => {
    const w = await world()
    fake.trainConfig = JSON.stringify({ merge: [{ base: `main`, method: `rebase` }] })
    fake.missingPipeline = missingPipeline
    const a = await w.pr(594)
    await w.idle()
    await pass(w.repoId, 2)
    expect([fake.dispatches.length, fake.squashed, fake.merged]).toEqual([0, [], []])
    expect(await prRow(a)).toMatchObject({ mergeState: `queued`, mergeWait: `forge`, state: `open` })
    const [run] = await db.select().from(mergeTrains).where(eq(mergeTrains.repositoryId, w.repoId))
    expect(run).toMatchObject({ state: `error`, error: expect.stringContaining(`merge: {base, method: squash | merge}`) })
  })

  it(`a landed batch is ONE line in the starter's Assistant`, async () => {
    const w = await world()
    const [agent] = await db
      .insert(agents)
      .values({ teamId: w.teamId, name: `Assistant`, instructions: ``, defaults: { deviceId: w.deviceId, cli: null, account: null, model: null }, ownerId: w.owner, role: `assistant`, sortOrder: 0 })
      .returning({ id: agents.id })
    const [conversation] = await db
      .select({ id: sessions.id })
      .from(sessions)
      .where(eq(sessions.id, (await sendSession({ userId: w.owner, input: { agentId: agent!.id, text: `hi` } })).sessionId))
    const a = await w.pr(801)
    const b = await w.pr(802)
    await w.idle()
    await pass(w.repoId, 2)
    expect((await prRow(a)).mergeState).toBe(`merged`)
    expect((await prRow(b)).mergeState).toBe(`merged`)
    const root = (await db.select({ rootId: sessions.rootId }).from(sessions).where(eq(sessions.id, conversation!.id)))[0]!.rootId
    expect((await lines(root)).map((l) => l.body)).toEqual([`Merged #801, #802 into main.`])
  })

  it(`#FEED-221: a required name decides even when no row carries the flag`, async () => {
    const w = await world()
    const a = await w.pr(801, { checks: false })
    await w.idle()
    const row = (name: string, status: `completed` | `queued`, conclusion: `success` | null) => ({ teamId: w.teamId, pullRequestId: a, headSha: `head-801`, name, status, conclusion, required: false })
    await db.insert(pullRequestChecks).values([row(`gate`, `completed`, `success`), row(`ios-core / ios-core`, `queued`, null)])
    await pass(w.repoId)
    expect(await prRow(a)).toMatchObject({ mergeState: `testing`, mergeWait: null })
  })

  it(`#FEED-221: a head that conflicts with no CI is held at once and takes no slot; a push revives it`, async () => {
    const w = await world()
    const stuck = await w.pr(811, { checks: false })
    const green = await w.pr(812)
    fake.prs.get(811)!.mergeable = false
    await w.idle()
    await pass(w.repoId)
    expect(await prRow(stuck)).toMatchObject({ mergeState: `held`, mergeHold: `conflict`, mergePosition: null, mergeWait: null })
    expect((await lines(w.children[811]!)).map((l) => l.body)).toEqual([
      `Auto-merge of #811 is held: it conflicts with its base, so no CI ran. Rebase, resolve and push: it re-queues by itself.`,
    ])
    expect(fake.dispatches.map((d) => d.units.map((u) => u.prs.map((p) => p.number)))).toEqual([[[812]]])
    expect((await prRow(green)).mergeState).toBe(`testing`)
    // The agent rebased: the new head composes, its CI is on the way.
    fake.prs.get(811)!.mergeable = true
    await worker.onPullRequestPush(stuck)
    await worker.drainMergeTrainEdges()
    expect(await prRow(stuck)).toMatchObject({ mergeHold: null })
    expect((await prRow(stuck)).mergeState).not.toBe(`held`)
  })

  it(`#FEED-221: no CI waits out the grace as checks, then is held; check rows release it`, async () => {
    const w = await world()
    const a = await w.pr(821, { checks: false })
    fake.prs.get(821)!.mergeable = true
    await w.idle()
    await pass(w.repoId)
    expect(await prRow(a)).toMatchObject({ mergeState: `checks`, mergeWait: `checks`, mergeHold: null })
    expect(fake.dispatches).toHaveLength(0)
    fake.prs.get(821)!.updatedAt = new Date(Date.now() - 6 * 60_000)
    await pass(w.repoId)
    expect(await prRow(a)).toMatchObject({ mergeState: `held`, mergeHold: `no_checks` })
    expect(fake.dispatches).toHaveLength(0)
    await db.insert(pullRequestChecks).values({ teamId: w.teamId, pullRequestId: a, headSha: `head-821`, name: `gate`, status: `completed`, conclusion: `success`, required: true })
    await pass(w.repoId)
    expect(await prRow(a)).toMatchObject({ mergeState: `testing`, mergeHold: null })
  })

  it(`#FEED-221: a repo whose base requires nothing still lands a PR with no CI`, async () => {
    const w = await world()
    const a = await w.pr(831, { checks: false })
    fake.required = []
    await w.idle()
    await pass(w.repoId)
    expect((await prRow(a)).mergeState).toBe(`testing`)
  })

  it(`#FEED-282: a base requiring nothing still waits the grace for CI the repo reports, then lands`, async () => {
    const w = await world()
    fake.required = []
    await w.pr(841)
    const a = await w.pr(842, { checks: false })
    fake.prs.get(842)!.updatedAt = new Date()
    await w.idle()
    await pass(w.repoId)
    expect(await prRow(a)).toMatchObject({ mergeState: `checks`, mergeWait: `checks`, mergeHold: null })
    fake.prs.get(842)!.updatedAt = new Date(Date.now() - 6 * 60_000)
    await pass(w.repoId)
    expect((await prRow(a)).mergeState).not.toBe(`checks`)
    expect((await prRow(a)).mergeHold).toBeNull()
  })

  it(`#EXP-2090: a repo's FIRST PR with CI waits for the runs the forge shows at its head`, async () => {
    const w = await world()
    fake.required = []
    // No other PR of the repo ever reported a check: its CI is new.
    const a = await w.pr(843, { checks: false })
    fake.prs.get(843)!.updatedAt = new Date()
    fake.checks.set(`head-843`, [{ name: `ci`, status: `in_progress`, conclusion: null }])
    await w.idle()
    await pass(w.repoId)
    expect(await prRow(a)).toMatchObject({ mergeState: `checks`, mergeWait: `checks`, mergeHold: null })
    expect(fake.dispatches).toHaveLength(0)
    // Its rows arrive: the usual gate takes over (running = checks, green = rides).
    await db.insert(pullRequestChecks).values({ teamId: w.teamId, pullRequestId: a, headSha: `head-843`, name: `ci`, status: `in_progress`, conclusion: null, required: false })
    await pass(w.repoId)
    expect(await prRow(a)).toMatchObject({ mergeState: `checks`, mergeWait: `checks` })
    await db.update(pullRequestChecks).set({ status: `completed`, conclusion: `success` }).where(eq(pullRequestChecks.pullRequestId, a))
    await pass(w.repoId)
    expect((await prRow(a)).mergeState).toBe(`testing`)
  })

  it(`#EXP-2090: no runs at the head = lands at once, and a PR past the grace costs no forge read`, async () => {
    const w = await world()
    fake.required = []
    const a = await w.pr(844, { checks: false })
    const b = await w.pr(845, { checks: false })
    fake.prs.get(844)!.updatedAt = new Date()
    await db.update(pullRequests).set({ providerUpdatedAt: new Date(Date.now() - 6 * 60_000) }).where(eq(pullRequests.id, b))
    await w.idle()
    await pass(w.repoId)
    expect((await prRow(a)).mergeState).toBe(`testing`)
    expect((await prRow(b)).mergeState).toBe(`testing`)
    // Only #844 (fresh) asked the forge for its head's runs.
    expect(fake.checksReads).toBe(1)
  })

  it(`#FEED-282: a direct landing re-reads the checks: CI reported since readiness stops it`, async () => {
    const w = await world()
    fake.missingPipeline = true
    const a = await w.pr(851)
    await w.idle()
    const [run] = await db
      .insert(mergeTrains)
      .values({ teamId: w.teamId, repositoryId: w.repoId, base: `main`, baseSha: `b0`, units: [[a]], attempt: 0, pending: [], heads: { [a]: `head-851` } })
      .returning()
    await db.update(pullRequests).set({ mergeState: `testing`, mergeTrainId: run!.id }).where(eq(pullRequests.id, a))
    await gateRunning(a)
    await worker.landDirectForTests(w.repoId, run!.id)
    expect(fake.squashed).toEqual([])
    expect(await prRow(a)).toMatchObject({ state: `open`, mergeState: `checks` })
    // Green again: the next pass lands it.
    await db.update(pullRequestChecks).set({ status: `completed`, conclusion: `success` }).where(eq(pullRequestChecks.pullRequestId, a))
    fake.branch.set(`main`, `b0`)
    await pass(w.repoId)
    expect(fake.squashed).toEqual([851])
    expect((await prRow(a)).mergeState).toBe(`merged`)
  })

  // #FEED-314: matflow #2701 sat `queued · 1` for 40 min while GitHub
  // refused its direct merge every pass, silently, never counted.
  it(`#FEED-314: a refused direct merge says why, counts as an attempt and reaches held; a GitHub 5xx backs off`, async () => {
    const w = await world()
    fake.missingPipeline = true
    const a = await w.pr(861)
    await w.idle()
    fake.squashRefusal = { message: `GitHub returned 500: empty response body`, transient: true }
    await pass(w.repoId)
    // The pill says it (`GitHub error, retrying`), the reply says what.
    expect(await prRow(a)).toMatchObject({ mergeState: `queued`, mergeAttempts: 0, mergeWait: `forge` })
    expect(await worker.queueReport(a)).toMatchObject({ state: `queued`, error: `no pipeline: #861: GitHub returned 500: empty response body` })
    const runs = () => db.select().from(mergeTrains).where(eq(mergeTrains.repositoryId, w.repoId)).orderBy(asc(mergeTrains.createdAt))
    expect((await runs()).map((r) => r.state)).toEqual([`error`])
    // Backed off: the next pass composes nothing.
    await pass(w.repoId)
    expect(await runs()).toHaveLength(1)
    // A refusal that is no forge error counts, and the third one holds it.
    worker.resetMergeTrainForTests()
    fake.squashRefusal = { message: `GitHub returned 405: Base branch was modified. Review and try the merge again.`, transient: false }
    await pass(w.repoId)
    expect(await prRow(a)).toMatchObject({ mergeState: `queued`, mergeAttempts: 1, mergeWait: `forge` })
    for (let i = 0; i < 2; i++) await pass(w.repoId)
    expect(await prRow(a)).toMatchObject({ mergeState: `held`, mergeHold: `bounces`, mergeAttempts: 3, mergeWait: null })
    expect((await runs()).map((r) => r.state)).toEqual([`error`, `error`, `error`, `error`])
    expect(await worker.queueReport(a)).toMatchObject({ error: `no pipeline: #861: GitHub returned 405: Base branch was modified. Review and try the merge again.` })
    expect(fake.squashed).toEqual([])
  })

  it(`#FEED-314: a PR on a branch the repo is developed on is never stranded by that branch's promotion`, async () => {
    const w = await world()
    await db.insert(boards).values({ teamId: w.teamId, name: `Dev`, slug: `dev-${id8()}`, prefix: `DV`, repositoryId: w.repoId, defaultBranch: `develop` })
    fake.branch.set(`develop`, `dev0`)
    // develop → main landed earlier (a promotion PR, head develop).
    await db.insert(pullRequests).values({
      teamId: w.teamId,
      repositoryId: w.repoId,
      number: 870,
      url: `https://github.com/${w.fullName}/pull/870`,
      title: `Release`,
      head: `develop`,
      base: `main`,
      state: `merged`,
      // Unknown landing time = after every PR on develop was opened.
      mergedAt: null,
    })
    const a = await w.pr(871, { base: `develop` })
    await w.idle()
    await pass(w.repoId)
    expect(await prRow(a)).toMatchObject({ base: `develop`, mergeState: `testing` })
  })

  it(`#FEED-221: a queued PR keeps its place through its opener's wake`, async () => {
    process.env[worker.MERGE_TRAIN_BATCH_MAX_ENV] = `1`
    try {
      const w = await world()
      const first = await w.pr(841)
      const second = await w.pr(842)
      await w.idle()
      await pass(w.repoId)
      const before = await prRow(second)
      expect(before).toMatchObject({ mergeState: `queued`, mergePosition: 2 })
      expect((await prRow(first)).mergeState).toBe(`testing`)
      await db.update(sessions).set({ status: `running`, busy: true }).where(eq(sessions.id, w.children[842]!))
      fake.hold = true
      await pass(w.repoId)
      const after = await prRow(second)
      expect(after).toMatchObject({ mergeState: `queued`, mergeWait: null, mergePosition: 2 })
      expect(after.mergeReadyAt).toEqual(before.mergeReadyAt)
    } finally {
      delete process.env[worker.MERGE_TRAIN_BATCH_MAX_ENV]
    }
  })

  it(`#FEED-221: a re-queued batch pushes nobody back; several green PRs ride one batch`, async () => {
    process.env[worker.MERGE_TRAIN_BATCH_MAX_ENV] = `2`
    try {
      const w = await world()
      const a = await w.pr(851)
      const b = await w.pr(852)
      const c = await w.pr(853)
      await w.idle()
      fake.judge = () => ({ error: `boom` })
      await pass(w.repoId)
      expect(fake.dispatches[0]!.units.map((u) => u.prs.map((p) => p.number))).toEqual([[851], [852]])
      expect((await prRow(a)).mergeState).toBe(`testing`)
      expect((await prRow(b)).mergeState).toBe(`testing`)
      expect((await prRow(c)).mergePosition).toBe(3)
      // The pipeline errors: the batch re-queues ahead of the PR behind it,
      // and that PR's place does not move.
      await pass(w.repoId)
      expect(await prRow(a)).toMatchObject({ mergeState: `queued`, mergePosition: 1 })
      expect(await prRow(b)).toMatchObject({ mergeState: `queued`, mergePosition: 2 })
      expect((await prRow(c)).mergePosition).toBe(3)
    } finally {
      delete process.env[worker.MERGE_TRAIN_BATCH_MAX_ENV]
    }
  })

  it(`#FEED-221: a closed PR keeps no queue place`, async () => {
    const w = await world()
    const a = await w.pr(861)
    await db.update(pullRequests).set({ state: `closed`, mergePosition: 4 }).where(eq(pullRequests.id, a))
    await pass(w.repoId)
    expect((await prRow(a)).mergePosition).toBeNull()
  })

  it(`#FEED-222: a landing check that reads the old base first re-reads, and lands`, async () => {
    const w = await world()
    const a = await w.pr(871)
    await w.idle()
    fake.staleReads = 2
    await pass(w.repoId, 2)
    const head = `train-${fake.dispatches[0]!.inputs.train_id.slice(0, 8)}`
    expect(await prRow(a)).toMatchObject({ state: `merged`, mergeState: `merged`, mergeAttempts: 0 })
    expect(fake.closed).toEqual([{ number: 871, sha: head }])
    expect((await lines(w.children[871]!)).map((l) => l.body)).toEqual([`Merged #871 into main.`])
  })

  // Every landing check after the push: confirmLanding's reads.
  const confirmReads = () => 1 + confirmRetry.delaysMs.length

  it(`#FEED-222: a landing no read confirmed is Merged in the same pass once the base shows it; never stuck`, async () => {
    const w = await world()
    const [agent] = await db
      .insert(agents)
      .values({ teamId: w.teamId, name: `Assistant`, instructions: ``, defaults: { deviceId: w.deviceId, cli: null, account: null, model: null }, ownerId: w.owner, role: `assistant`, sortOrder: 0 })
      .returning({ id: agents.id })
    const conversation = (await sendSession({ userId: w.owner, input: { agentId: agent!.id, text: `hi` } })).sessionId
    const a = await w.pr(881)
    const b = await w.pr(882)
    await w.idle()
    await pass(w.repoId)
    // The run lands #881 + #882, but every confirmation read is stale.
    fake.staleReads = confirmReads()
    await pass(w.repoId)
    const landed = `train-${fake.dispatches[0]!.inputs.train_id.slice(0, 8)}`
    expect(fake.branch.get(`main`)).toBe(landed)
    expect(fake.dispatches).toHaveLength(1)
    for (const id of [a, b]) {
      expect(await prRow(id)).toMatchObject({ state: `merged`, mergeState: `merged`, mergeHold: null, mergeTrainId: null, mergeAttempts: 1 })
    }
    expect(fake.closed).toEqual([
      { number: 881, sha: landed },
      { number: 882, sha: landed },
    ])
    const outcomes = async (n: number) => (await lines(w.children[n]!)).map((l) => (l.card as { mergeOutcome?: string }).mergeOutcome)
    expect(await outcomes(881)).toEqual([`merged`])
    expect(await outcomes(882)).toEqual([`merged`])
    const root = (await db.select({ rootId: sessions.rootId }).from(sessions).where(eq(sessions.id, conversation)))[0]!.rootId
    expect((await lines(root)).map((l) => l.body)).toEqual([`Merged #881, #882 into main.`])
    await pass(w.repoId, 2)
    expect(fake.dispatches).toHaveLength(1)
  })

  it(`#FEED-222: a PR bounced as a conflict after an unconfirmed landing (re-squashed onto the moved base) is Merged`, async () => {
    const w = await world()
    const a = await w.pr(883)
    await w.idle()
    await pass(w.repoId)
    // Stale through the confirmation and the next two looks; the re-run conflicts.
    fake.staleReads = confirmReads() + 2
    fake.judge = () => ({ conflicts: [883] })
    await pass(w.repoId, 2)
    const landed = `train-${fake.dispatches[0]!.inputs.train_id.slice(0, 8)}`
    expect(fake.dispatches).toHaveLength(2)
    expect(await prRow(a)).toMatchObject({ state: `open`, mergeState: `conflict`, mergeAttempts: 2 })
    // The base reads true now: the next pass merges it from `conflict`.
    await pass(w.repoId)
    expect(await prRow(a)).toMatchObject({ state: `merged`, mergeState: `merged` })
    expect(fake.closed).toEqual([{ number: 883, sha: landed }])
    expect((await lines(w.children[883]!)).map((l) => (l.card as { mergeOutcome?: string }).mergeOutcome)).toEqual([`conflict`, `merged`])
    expect(fake.dispatches).toHaveLength(2)
  })

  it(`#FEED-222: a run that composes nothing lands what an earlier unconfirmed run landed`, async () => {
    const w = await world()
    const a = await w.pr(884)
    await w.idle()
    await pass(w.repoId)
    fake.staleReads = confirmReads() + 1
    fake.judge = () => ({ empty: true })
    await pass(w.repoId)
    const landed = `train-${fake.dispatches[0]!.inputs.train_id.slice(0, 8)}`
    expect(fake.dispatches[1]!.inputs.base_sha).toBe(landed)
    expect((await prRow(a)).mergeState).toBe(`testing`)
    await pass(w.repoId)
    expect(await prRow(a)).toMatchObject({ state: `merged`, mergeState: `merged` })
    expect(fake.closed).toEqual([{ number: 884, sha: landed }])
    const runs = await db.select({ state: mergeTrains.state }).from(mergeTrains).where(eq(mergeTrains.repositoryId, w.repoId)).orderBy(asc(mergeTrains.createdAt))
    expect(runs.map((r) => r.state)).toEqual([`error`, `landed`])
  })

  it(`#EXP-2438: a landing no read confirmed is Merged on the next pass while its re-run still tests it`, async () => {
    const w = await world()
    const a = await w.pr(888)
    const b = await w.pr(889)
    await w.idle()
    await pass(w.repoId)
    // The landing pass's confirmation and its own look miss; it composes the re-run.
    fake.staleReads = confirmReads() + 1
    await pass(w.repoId)
    const landed = `train-${fake.dispatches[0]!.inputs.train_id.slice(0, 8)}`
    expect(fake.branch.get(`main`)).toBe(landed)
    expect(fake.dispatches).toHaveLength(2)
    expect((await prRow(a)).mergeState).toBe(`testing`)
    // The re-run's pipeline takes its time (#3936: 20 minutes); the base reads true now.
    fake.hold = true
    await pass(w.repoId)
    for (const id of [a, b]) {
      expect(await prRow(id)).toMatchObject({ state: `merged`, mergeState: `merged`, mergeTrainId: null })
    }
    expect([...fake.closed].sort((x, y) => x.number - y.number)).toEqual([
      { number: 888, sha: landed },
      { number: 889, sha: landed },
    ])
    expect((await lines(w.children[888]!)).map(outcomeOf)).toEqual([`merged`])
    expect((await lines(w.children[889]!)).map(outcomeOf)).toEqual([`merged`])
    // The re-run lost its units: cancelled, nothing composes again.
    await pass(w.repoId, 2)
    expect(fake.dispatches).toHaveLength(2)
    const runs = await db.select({ state: mergeTrains.state }).from(mergeTrains).where(eq(mergeTrains.repositoryId, w.repoId)).orderBy(asc(mergeTrains.createdAt))
    expect(runs.map((r) => r.state)).toEqual([`error`, `cancelled`])
  })

  it(`#FEED-222: a head pushed since the unconfirmed landing never lands from it`, async () => {
    const w = await world()
    const a = await w.pr(885)
    await w.idle()
    await pass(w.repoId)
    fake.staleReads = confirmReads() + 1
    await pass(w.repoId)
    expect(await prRow(a)).toMatchObject({ state: `open`, mergeState: `testing`, mergeAttempts: 1 })
    fake.prs.get(885)!.headSha = `head-885-2`
    await worker.onPullRequestPush(a)
    await worker.drainMergeTrainEdges()
    await pass(w.repoId)
    // It lands only through a run that tested the new head.
    const landed = `train-${fake.dispatches[0]!.inputs.train_id.slice(0, 8)}`
    const last = fake.dispatches.at(-1)!
    expect(last.units[0]!.prs[0]!.head_sha).toBe(`head-885-2`)
    expect(fake.closed).not.toContainEqual({ number: 885, sha: landed })
    expect(fake.closed.every((c) => c.sha === `train-${last.inputs.train_id.slice(0, 8)}`)).toBe(true)
  })

  it(`#FEED-222: an empty compose after a landing that never reached the base still bounces`, async () => {
    const w = await world()
    const a = await w.pr(891)
    await w.idle()
    await pass(w.repoId)
    fake.staleReads = confirmReads() + 1
    fake.judge = () => ({ empty: true })
    await pass(w.repoId)
    // The base was put back: the earlier train commit is not on it.
    fake.branch.set(`main`, `base0`)
    fake.history = new Set([`base0`])
    await pass(w.repoId)
    expect(await prRow(a)).toMatchObject({ state: `open`, mergeAttempts: 2 })
    expect(fake.closed).toEqual([])
  })

  it(`#FEED-233: a Merge now restarts the 24 h clock: its bounce is a bounce, never an instant timeout`, async () => {
    const w = await world()
    const a = await w.pr(901)
    await w.idle()
    const old = new Date(Date.now() - 48 * 3_600_000)
    await db.update(pullRequests).set({ mergeQueuedSince: old }).where(eq(pullRequests.id, a))
    fake.hold = true
    await pass(w.repoId)
    expect(await prRow(a)).toMatchObject({ mergeState: `held`, mergeHold: `timeout` })
    fake.hold = false
    fake.judge = () => ({ conflicts: [901] })
    await worker.mergeNowPullRequest(a)
    await worker.drainMergeTrainEdges()
    await pass(w.repoId, 2)
    const row = await prRow(a)
    expect(row).toMatchObject({ mergeState: `conflict`, mergeHold: null, mergeNow: false })
    expect(row.mergeQueuedSince!.getTime()).toBeGreaterThan(old.getTime())
    expect((await lines(w.children[901]!)).map((l) => outcomeOf(l)).at(-1)).toBe(`conflict`)
  })

  it(`#FEED-233: a plain pr merge re-queues a PR held by the limits; a person's Hold stays`, async () => {
    const w = await world()
    const a = await w.pr(911)
    const b = await w.pr(912)
    await w.idle()
    await db.update(pullRequests).set({ mergeState: `held`, mergeHold: `timeout`, mergeQueuedSince: new Date(Date.now() - 48 * 3_600_000) }).where(eq(pullRequests.id, a))
    await db.update(pullRequests).set({ mergeState: `held`, mergeHold: `person` }).where(eq(pullRequests.id, b))
    await worker.queuePullRequest(a)
    await worker.queuePullRequest(b)
    await worker.drainMergeTrainEdges()
    await pass(w.repoId, 2)
    expect((await prRow(a)).mergeState).toBe(`merged`)
    expect(await prRow(b)).toMatchObject({ mergeState: `held`, mergeHold: `person` })
  })

  it(`#FEED-225: a PR's merged line supersedes its held line the agent never read`, async () => {
    const w = await world()
    const a = await w.pr(921)
    await w.idle()
    await db.update(pullRequests).set({ mergeQueuedSince: new Date(Date.now() - 48 * 3_600_000) }).where(eq(pullRequests.id, a))
    fake.hold = true
    await pass(w.repoId)
    expect(await prRow(a)).toMatchObject({ mergeState: `held`, mergeHold: `timeout` })
    const opener = w.children[921]!
    expect((await lines(opener)).map((l) => [outcomeOf(l), l.consumedAt])).toEqual([[`held`, null]])
    fake.hold = false
    await worker.resumePullRequest(a)
    await worker.drainMergeTrainEdges()
    await pass(w.repoId, 2)
    expect((await prRow(a)).mergeState).toBe(`merged`)
    const after = await lines(opener)
    expect(after.map((l) => outcomeOf(l))).toEqual([`held`, `merged`])
    expect(after[0]!.consumedAt).not.toBeNull()
    expect(after[1]!.consumedAt).toBeNull()
  })

  it(`#FEED-283: a person's Hold that lands while a direct landing is under way stops it`, async () => {
    const w = await world()
    fake.missingPipeline = true
    const a = await w.pr(961)
    await w.idle()
    const [run] = await db
      .insert(mergeTrains)
      .values({ teamId: w.teamId, repositoryId: w.repoId, base: `main`, baseSha: `base0`, units: [[a]], attempt: 0, pending: [], heads: { [a]: `head-961` } })
      .returning()
    await db.update(pullRequests).set({ mergeState: `testing`, mergeTrainId: run!.id }).where(eq(pullRequests.id, a))
    await worker.holdPullRequest(a)
    await worker.drainMergeTrainEdges()
    await worker.landDirectForTests(w.repoId, run!.id)
    expect(fake.squashed).toEqual([])
    expect(await prRow(a)).toMatchObject({ state: `open`, mergeState: `held`, mergeHold: `person` })
    await pass(w.repoId, 2)
    expect(fake.squashed).toEqual([])
    expect(await prRow(a)).toMatchObject({ state: `open`, mergeState: `held`, mergeHold: `person` })
  })

  it(`#FEED-284: a PR made a draft on the forge never lands directly, green or not`, async () => {
    const w = await world()
    fake.missingPipeline = true
    const a = await w.pr(962)
    await w.idle()
    const [run] = await db
      .insert(mergeTrains)
      .values({ teamId: w.teamId, repositoryId: w.repoId, base: `main`, baseSha: `base0`, units: [[a]], attempt: 0, pending: [], heads: { [a]: `head-962` } })
      .returning()
    await db.update(pullRequests).set({ mergeState: `testing`, mergeTrainId: run!.id }).where(eq(pullRequests.id, a))
    // GitHub says draft; our row has not heard yet (a delivery still on its way).
    fake.prs.get(962)!.draft = true
    await worker.landDirectForTests(w.repoId, run!.id)
    expect(fake.squashed).toEqual([])
    expect((await prRow(a)).state).toBe(`open`)
    expect((await prRow(a)).mergeState).not.toBe(`merged`)
  })

  it(`#FEED-401: a draft readied on the forge without its delivery leaves the draft wait on the next pass`, async () => {
    const w = await world()
    const a = await w.pr(965)
    await w.idle()
    // Queued as a draft: the forge and our row agree, the PR waits.
    await db.update(pullRequests).set({ state: `draft`, mergeState: `draft`, mergeWait: `draft` }).where(eq(pullRequests.id, a))
    fake.prs.get(965)!.draft = true
    await pass(w.repoId)
    expect(await prRow(a)).toMatchObject({ state: `draft`, mergeState: `draft`, mergeWait: `draft` })
    // Readied on GitHub; the `ready_for_review` delivery never reaches us.
    fake.prs.get(965)!.draft = false
    await worker.runRepository(w.repoId, new Date(Date.now() + 10 * 60_000))
    const row = await prRow(a)
    expect(row.state).toBe(`open`)
    expect(row.mergeWait).not.toBe(`draft`)
    expect(row.mergeState).not.toBe(`draft`)
  })

  it(`#FEED-283: a Hold arriving while the train reads a green verdict never fast-forwards it`, async () => {
    const w = await world()
    const a = await w.pr(963)
    await w.idle()
    await pass(w.repoId)
    expect((await prRow(a)).mergeState).toBe(`testing`)
    let held = false
    fake.onReadPipeline = async () => {
      if (held) return
      held = true
      await db.update(pullRequests).set({ mergeState: `held`, mergeHold: `person` }).where(eq(pullRequests.id, a))
    }
    await pass(w.repoId)
    expect(fake.branch.get(`main`)).toBe(`base0`)
    expect(fake.closed).toEqual([])
    expect(await prRow(a)).toMatchObject({ state: `open`, mergeState: `held`, mergeHold: `person` })
  })

  it(`#FEED-283: an agent's force (Merge now) keeps a person's Hold`, async () => {
    const w = await world()
    const a = await w.pr(964)
    await w.idle()
    await worker.holdPullRequest(a)
    await worker.drainMergeTrainEdges()
    await worker.mergeNowPullRequest(a, { keepPersonHolds: true })
    await worker.drainMergeTrainEdges()
    await pass(w.repoId, 2)
    expect(await prRow(a)).toMatchObject({ state: `open`, mergeState: `held`, mergeHold: `person`, mergeNow: false })
    expect(fake.dispatches).toEqual([])
  })

  it(`#EXP-2860: with a protected default branch a session's force needs every required check green; a person's does not`, async () => {
    const w = await world()
    await db.update(repositories).set({ provider: `ecode`, ciConfig: { protectedDefaultBranch: true, requiredChecks: [`build`] } }).where(eq(repositories.id, w.repoId))
    const a = await w.pr(9641)
    const head = `head-9641`
    await w.idle()
    fake.hold = true
    const force = () => worker.mergeNowPullRequest(a, { keepPersonHolds: true, by: w.owner })
    const notGreen = `Can't merge #9641 now: its required checks are not all green. It lands by itself once they are; only a person can merge it before that, in the app.`
    // `build` has no row yet, then is red, then green at an older commit.
    expect((await force()).refused).toBe(notGreen)
    const build = { teamId: w.teamId, pullRequestId: a, name: `build`, status: `completed` as const, required: true }
    await db.insert(pullRequestChecks).values({ ...build, headSha: head, conclusion: `failure` })
    expect((await force()).refused).toBe(notGreen)
    await db.update(pullRequestChecks).set({ conclusion: `success`, headSha: `old` }).where(eq(pullRequestChecks.name, `build`))
    expect((await force()).refused).toBe(notGreen)
    expect((await prRow(a)).mergeNow).toBe(false)
    await db.update(pullRequestChecks).set({ headSha: head }).where(eq(pullRequestChecks.name, `build`))
    // Next and alone, but tested.
    const queued = fake.dispatches.length
    expect(await force()).toMatchObject({ refused: null, tested: true })
    await worker.drainMergeTrainEdges()
    expect(fake.dispatches).toHaveLength(queued + 1)
    expect(fake.dispatches.at(-1)!.inputs.mode).toBe(`test`)
    expect(JSON.parse(fake.dispatches.at(-1)!.inputs.units)).toHaveLength(1)

    // A push between the force and the train: it rides like any other PR.
    const w2 = await world()
    await db.update(repositories).set({ provider: `ecode`, ciConfig: { protectedDefaultBranch: true } }).where(eq(repositories.id, w2.repoId))
    const b = await w2.pr(9642)
    await w2.idle()
    const before = fake.dispatches.length
    expect((await worker.mergeNowPullRequest(b, { keepPersonHolds: true, by: w2.owner })).refused).toBeNull()
    fake.prs.get(9642)!.headSha = `pushed`
    await worker.drainMergeTrainEdges()
    await pass(w2.repoId)
    expect(fake.dispatches.slice(before).map((d) => d.inputs.mode)).not.toContain(`untested`)
    expect(await prRow(b)).toMatchObject({ mergeNow: false, state: `open` })

    // An API key's is a session's.
    expect(await worker.mergeNowPullRequest(b, { viaKey: true, by: w2.owner })).toMatchObject({ tested: true, refused: expect.any(String) })

    // A person's Merge now in the app goes past it.
    const w3 = await world()
    await db.update(repositories).set({ provider: `ecode`, ciConfig: { protectedDefaultBranch: true } }).where(eq(repositories.id, w3.repoId))
    const c = await w3.pr(9643, { checks: false })
    await w3.idle()
    expect((await worker.mergeNowPullRequest(c, { by: w3.owner, stack: true })).refused).toBeNull()
    await worker.drainMergeTrainEdges()
    expect(fake.dispatches.at(-1)!.inputs.mode).toBe(`untested`)
  })

  it(`#EXP-2860: a session's stack is read against the base it lands on; with no required checks set the refusal says so; switching on drops a session's pending force`, async () => {
    const { setDefaultBranchProtection } = await import(`@/lib/ecode/protected-branch`)
    const w = await world()
    await db.update(repositories).set({ provider: `ecode`, ciConfig: { protectedDefaultBranch: true } }).where(eq(repositories.id, w.repoId))
    const bottom = await w.pr(9651)
    const top = await w.pr(9652, { base: `exp/9651` })
    await db.update(pullRequests).set({ basePullRequestId: bottom }).where(eq(pullRequests.id, top))
    await w.idle()
    fake.hold = true
    fake.requiredOn.set(`exp/9651`, [])
    expect((await worker.mergeNowPullRequest(top, { keepPersonHolds: true, by: w.owner, stack: true })).refused).toBeNull()
    fake.requiredOn.delete(`exp/9651`)

    const w2 = await world()
    await db.update(repositories).set({ provider: `ecode`, ciConfig: { protectedDefaultBranch: true } }).where(eq(repositories.id, w2.repoId))
    const a = await w2.pr(9653)
    await w2.idle()
    fake.requiredOn.set((await prRow(a)).base, [])
    expect((await worker.mergeNowPullRequest(a, { viaKey: true, by: w2.owner })).refused).toMatch(/no required checks set/)
    fake.requiredOn.delete((await prRow(a)).base)

    const w3 = await world()
    await db.update(repositories).set({ provider: `ecode`, ciConfig: {} }).where(eq(repositories.id, w3.repoId))
    const bySession = await w3.pr(9654)
    const byPerson = await w3.pr(9655)
    await w3.idle()
    await worker.mergeNowPullRequest(bySession, { keepPersonHolds: true, by: w3.owner })
    await worker.mergeNowPullRequest(byPerson, { by: w3.owner })
    // Not riding yet (the forces' pass may have picked them).
    await worker.drainMergeTrainEdges()
    await db.update(pullRequests).set({ mergeState: `queued` }).where(inArray(pullRequests.id, [bySession, byPerson]))
    const web = { db, session: { user: { id: w3.owner }, session: { id: `s`, token: `t` } }, request: new Request(`http://localhost/`, { headers: { cookie: `session=x` } }) }
    await setDefaultBranchProtection(web as never, { repositoryId: w3.repoId, protected: true })
    expect((await prRow(bySession)).mergeNow).toBe(false)
    expect((await prRow(byPerson)).mergeNow).toBe(true)
  })

  it(`#EXP-2860: a Merge now is for the head it was asked for: after a push the PR queues like any other`, async () => {
    for (const ciConfig of [{ protectedDefaultBranch: true }, {}]) {
      const w = await world()
      await db.update(repositories).set({ provider: `ecode`, ciConfig }).where(eq(repositories.id, w.repoId))
      const number = `protectedDefaultBranch` in ciConfig ? 9644 : 9645
      const a = await w.pr(number)
      await w.idle()
      fake.hold = true
      const before = fake.dispatches.length
      expect(await worker.mergeNowPullRequest(a, { by: w.owner, stack: true })).toMatchObject({ refused: null, tested: false })
      fake.prs.get(number)!.headSha = `pushed-${number}`
      await worker.drainMergeTrainEdges()
      await pass(w.repoId)
      expect(fake.dispatches.slice(before).map((d) => d.inputs.mode)).not.toContain(`untested`)
      expect((await prRow(a)).mergeNow).toBe(false)
    }
  })

  it(`#FEED-293: a Merge now past a red gate is next: a red batch's re-run yields to it; the force is recorded`, async () => {
    const w = await world()
    const b = await w.pr(972)
    const c = await w.pr(973)
    const a = await w.pr(971)
    await db.update(pullRequestChecks).set({ conclusion: `failure` }).where(eq(pullRequestChecks.pullRequestId, a))
    await w.idle()
    // The batch of #972 + #973 is under way and comes back red (a flake).
    fake.judge = (numbers) => ({ red: numbers.includes(972) && fake.dispatches.length === 1 })
    fake.hold = true
    await pass(w.repoId)
    expect((await prRow(b)).mergeState).toBe(`testing`)
    expect((await prRow(a)).mergeState).toBe(`failing`)
    const forced = await worker.mergeNowPullRequest(a, { keepPersonHolds: true, by: w.owner })
    expect(forced).toEqual({ refused: null, red: [`gate`], tested: false })
    await worker.drainMergeTrainEdges()
    // Its red gate is no wait: it waits only for the live run.
    expect(await worker.queueReport(a)).toMatchObject({ state: `queued`, wait: null, behind: [972, 973] })
    expect(await prRow(a)).toMatchObject({ mergeNow: true, mergeNowBy: w.owner, mergeNowRed: [`gate`] })
    fake.hold = false
    await pass(w.repoId)
    // The red batch's re-run yields: #971 rides next, alone, untested.
    expect(fake.dispatches.map((d) => [d.inputs.mode, d.units.flatMap((u) => u.prs.map((p) => p.number))])).toEqual([
      [`test`, [972, 973]],
      [`untested`, [971]],
    ])
    expect((await prRow(b)).mergeState).toBe(`queued`)
    await pass(w.repoId, 3)
    expect((await prRow(a)).mergeState).toBe(`merged`)
    expect(fake.closed[0]!.number).toBe(971)
    expect((await lines(w.children[971]!)).map((l) => l.body).at(-1)).toBe(`Merged #971 into main by Merge now (Tester), past red checks: gate.`)
    expect((await prRow(b)).mergeState).toBe(`merged`)
    expect((await prRow(c)).mergeState).toBe(`merged`)
  })

  // #EXP-2377: the 2026-12-16 case. Two PRs whose eDE goldens drift only
  // together; a Merge now arrives while their batch runs. The batch's
  // follow-up (one unit per run) yields to the Merge now and then goes on:
  // the queue never recomposes the same red batch.
  it(`#EXP-2377: a follow-up that yields to a Merge now goes on after it; the red pair is never recomposed`, async () => {
    const w = await world()
    const repoConfig = (await import(`../../../../../.exponential/merge-train.json`, { with: { type: `json` } })).default
    fake.trainConfig = JSON.stringify(repoConfig)
    retried.calls = []
    retried.then = () => {}
    try {
      const a = await w.pr(2611)
      const b = await w.pr(2612)
      const m = await w.pr(2614)
      await db.update(pullRequestChecks).set({ conclusion: `failure` }).where(eq(pullRequestChecks.pullRequestId, m))
      await w.idle()
      const landed = new Set<number>()
      fake.judge = (prs) => {
        if (prs.includes(2614)) return {}
        const drift = prs.includes(2612) && (prs.includes(2611) || landed.has(2611))
        for (const n of drift ? [] : prs) landed.add(n)
        return { drift }
      }
      fake.hold = true
      await pass(w.repoId)
      expect((await prRow(a)).mergeState).toBe(`testing`)
      await worker.mergeNowPullRequest(m, { keepPersonHolds: true, by: w.owner })
      await worker.drainMergeTrainEdges()
      fake.hold = false
      await pass(w.repoId, 8)
      expect(fake.dispatches.map((d) => [d.inputs.mode, d.units.flatMap((u) => u.prs.map((p) => p.number))])).toEqual([
        [`test`, [2611, 2612]],
        [`untested`, [2614]],
        [`test`, [2611]],
        [`test`, [2612]],
      ])
      expect((await prRow(m)).state).toBe(`merged`)
      expect((await prRow(a)).state).toBe(`merged`)
      expect((await prRow(b)).mergeState).toBe(`failing`)
    } finally {
      retried.then = null
    }
  })

  // #EXP-2377: the 2026-12-16 case: one bad PR in a batch of five. Once the
  // split has found it, the other four go on in ONE run; the bad one stays
  // out, and the base moves only to heads a green run tested.
  it(`#EXP-2377: the culprit found, the rest of the batch lands in one run and it never comes back`, async () => {
    const w = await world()
    const ids: Record<number, string> = {}
    for (const n of [2621, 2622, 2623, 2624, 2625]) ids[n] = await w.pr(n)
    await w.idle()
    fake.judge = (prs) => ({ red: prs.includes(2621) })
    await pass(w.repoId, 12)
    const runs = () => fake.dispatches.map((d) => [d.inputs.mode, d.units.flatMap((u) => u.prs.map((p) => p.number))])
    const expected = [
      [`test`, [2621, 2622, 2623, 2624, 2625]],
      [`test`, [2621, 2622, 2623]],
      [`test`, [2621, 2622]],
      [`test`, [2621]],
      [`test`, [2622, 2623, 2624, 2625]],
    ]
    expect(runs()).toEqual(expected)
    for (const n of [2622, 2623, 2624, 2625]) expect((await prRow(ids[n]!)).state).toBe(`merged`)
    expect(await prRow(ids[2621]!)).toMatchObject({ state: `open`, mergeState: `failing` })
    const trains = await db.select().from(mergeTrains).where(eq(mergeTrains.repositoryId, w.repoId))
    expect(trains.filter((t) => t.state === `landed`).map((t) => t.units.flat())).toEqual([[ids[2622], ids[2623], ids[2624], ids[2625]]])
    await pass(w.repoId, 4)
    expect(runs()).toEqual(expected)
  })

  it(`#FEED-293: a Merge now of a draft or a person's Hold is refused with its reason, nothing queues`, async () => {
    const w = await world()
    const a = await w.pr(974)
    const b = await w.pr(975)
    await w.idle()
    await db.update(pullRequests).set({ state: `draft`, mergeState: `draft` }).where(eq(pullRequests.id, a))
    fake.prs.get(974)!.draft = true
    await worker.holdPullRequest(b)
    await worker.drainMergeTrainEdges()
    expect(await worker.mergeNowPullRequest(a, { keepPersonHolds: true, by: w.owner })).toMatchObject({
      refused: `Can't merge #974 now: it is a draft. Mark it ready for review first.`,
    })
    expect(await worker.mergeNowPullRequest(b, { keepPersonHolds: true, by: w.owner })).toMatchObject({
      refused: `Can't merge #975 now: a person put it on hold. Only their Resume lifts it.`,
    })
    await pass(w.repoId, 2)
    expect(await prRow(a)).toMatchObject({ mergeState: `draft`, mergeNow: false, mergeNowBy: null })
    expect(await prRow(b)).toMatchObject({ mergeState: `held`, mergeHold: `person`, mergeNow: false })
    expect(fake.dispatches).toEqual([])
  })

  it(`#FEED-419: a draft is held, stays held once ready, and resumes to a draft while it is one`, async () => {
    const w = await world()
    const a = await w.pr(702)
    await w.idle()
    // Both sides agree: a draft here but ready on the forge heals to open (#FEED-401).
    const setDraft = async (draft: boolean) => {
      fake.prs.get(702)!.draft = draft
      await db.update(pullRequests).set({ state: draft ? `draft` : `open` }).where(eq(pullRequests.id, a))
    }
    await setDraft(true)
    await db.update(pullRequests).set({ mergeState: `draft` }).where(eq(pullRequests.id, a))
    expect(await worker.holdPullRequest(a)).toMatchObject({ state: `held`, holdReason: `person` })
    await worker.drainMergeTrainEdges()
    await setDraft(false)
    await pass(w.repoId)
    expect(await prRow(a)).toMatchObject({ mergeState: `held`, mergeHold: `person` })
    await setDraft(true)
    await worker.resumePullRequest(a)
    await worker.drainMergeTrainEdges()
    await pass(w.repoId)
    expect(await prRow(a)).toMatchObject({ mergeState: `draft`, mergeHold: null })
    expect(fake.squashed).not.toContain(702)
    expect(fake.dispatches).toEqual([])
  })

  it(`hold, resume and the queue report`, async () => {
    const w = await world()
    const a = await w.pr(701)
    await worker.holdPullRequest(a)
    await worker.drainMergeTrainEdges()
    expect((await prRow(a)).mergeHold).toBe(`person`)
    expect((await lines(w.children[701]!)).map((l) => l.body)).toEqual([
      heldText(701, `person`),
    ])
    await worker.resumePullRequest(a)
    await worker.drainMergeTrainEdges()
    expect((await worker.queueReport(a))).toMatchObject({ holdReason: null, attempts: 0 })
  })
})

// #EXP-2214 (ci-page.json MERGE QUEUE TAB): the worker writes the queue's
// history (`merge_train_events`) on every landing, bounce, hold, Merge now
// and Resume, and a CI run on a train ref names its train.
describe.skipIf(!ready.ok)(`#EXP-2214: the merge queue's history`, () => {
  const events = (repoId: string) =>
    db.select().from(mergeTrainEvents).where(eq(mergeTrainEvents.repositoryId, repoId)).orderBy(asc(mergeTrainEvents.createdAt), asc(mergeTrainEvents.id))

  it(`a landing records each PR with the commit it put on the base and its train`, async () => {
    const w = await world()
    const a = await w.pr(1101)
    const b = await w.pr(1102)
    await w.idle()
    await pass(w.repoId, 2)
    const [d] = fake.dispatches
    const head = `train-${d!.inputs.train_id.slice(0, 8)}`
    const rows = await events(w.repoId)
    expect(rows.map((e) => [e.pullRequestId, e.kind, e.sha, e.mergeTrainId, e.base, e.teamId])).toEqual([
      [a, `landed`, head, d!.inputs.train_id, `main`, w.teamId],
      [b, `landed`, head, d!.inputs.train_id, `main`, w.teamId],
    ])
  })

  it(`a red train sends the culprit back with its red check and the job that failed in OUR run of that train`, async () => {
    const w = await world()
    const a = await w.pr(1201)
    await w.idle()
    fake.judge = () => ({ red: true })
    await pass(w.repoId) // dispatch
    expect(fake.dispatches).toHaveLength(1)
    const rerun = fake.dispatches[0]!.inputs.train_id
    // Our CI's run of the train (as the pipeline would start it on exp-train/<id>).
    const [run] = await db
      .insert(ciRuns)
      .values({ teamId: w.teamId, repositoryId: w.repoId, number: 1, name: `gate`, sha: `train-${rerun.slice(0, 8)}`, ref: `exp-train/${rerun}`, trigger: `merge_train`, state: `failure`, mergeTrainId: rerun })
      .returning({ id: ciRuns.id })
    const [green] = await db
      .insert(ciJobs)
      .values({ teamId: w.teamId, runId: run!.id, key: `lint`, check: `lint`, position: 0, status: `completed`, conclusion: `success`, spec: {} as never })
      .returning({ id: ciJobs.id })
    const [red] = await db
      .insert(ciJobs)
      .values({ teamId: w.teamId, runId: run!.id, key: `gate`, check: `gate`, position: 1, status: `completed`, conclusion: `failure`, spec: {} as never })
      .returning({ id: ciJobs.id })
    expect(green).toBeDefined()
    // Red, nothing the forge can re-run: it decides at once (#EXP-2787: no recompose).
    await pass(w.repoId)
    expect(fake.dispatches).toHaveLength(1)
    expect(await prRow(a)).toMatchObject({ mergeState: `failing`, mergeAttempts: 1 })
    const rows = await events(w.repoId)
    expect(rows.map((e) => [e.kind, e.checks, e.attempt, e.ciJobId, e.jobUrl, e.mergeTrainId, e.files, e.sha])).toEqual([
      [`failing`, [`gate`], 1, red!.id, null, rerun, [], null],
    ])
  })

  it(`a conflict records its files and the bounce count`, async () => {
    const w = await world()
    const a = await w.pr(1301)
    const b = await w.pr(1302)
    await w.idle()
    fake.judge = () => ({ conflicts: [1302] })
    await pass(w.repoId, 2)
    const rows = await events(w.repoId)
    expect(rows.map((e) => [e.pullRequestId, e.kind, e.files, e.attempt])).toEqual([
      [b, `conflict`, [`src/a.ts`], 1],
      [a, `landed`, [], 0],
    ])
  })

  it(`a person's Hold, their Resume and a Merge now are recorded with who pressed it; readiness writes nothing`, async () => {
    const w = await world()
    const a = await w.pr(1401)
    await pass(w.repoId) // readiness only (the opener's session works): no row
    expect(await events(w.repoId)).toEqual([])
    await worker.holdPullRequest(a)
    await worker.resumePullRequest(a)
    await worker.mergeNowPullRequest(a, { by: w.owner })
    const rows = await events(w.repoId)
    expect(rows.map((e) => [e.kind, e.reason, e.byUserId])).toEqual([
      [`held`, `person`, null],
      [`resumed`, null, null],
      [`merge_now`, null, w.owner],
    ])
  })

  it(`a run on a train ref names its train; another repository's or a stale ref names none`, async () => {
    const { linkedTrainId, trainIdOfRef } = await import(`@/lib/merge-train/commit-checks`)
    const w = await world()
    const other = await world()
    const [train] = await db
      .insert(mergeTrains)
      .values({ teamId: w.teamId, repositoryId: w.repoId, base: `main`, units: [] })
      .returning({ id: mergeTrains.id })
    expect(trainIdOfRef(`exp-train/${train!.id}`)).toBe(train!.id)
    expect(trainIdOfRef(`exp/APP-1`)).toBeNull()
    expect(trainIdOfRef(`exp-train/not-a-uuid`)).toBeNull()
    expect(await linkedTrainId(w.repoId, `exp-train/${train!.id}`)).toBe(train!.id)
    expect(await linkedTrainId(other.repoId, `exp-train/${train!.id}`)).toBeNull()
    expect(await linkedTrainId(w.repoId, `exp-train/${crypto.randomUUID()}`)).toBeNull()
    expect(await linkedTrainId(w.repoId, `main`)).toBeNull()
  })
})
