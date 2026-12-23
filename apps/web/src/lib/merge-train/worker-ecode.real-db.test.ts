// @vitest-environment node
import { afterAll, beforeEach, describe, expect, it, vi } from "vitest"
import { and, eq, sql } from "drizzle-orm"
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { execFileSync } from "node:child_process"
import fixture from "@exp/domain-contract/fixtures/merge-train.json"
import { db } from "@/db/connection"
import { boards, ciRuns, commitChecks, deviceCommands, devices, mergeTrains, pullRequestChecks, pullRequests, repositories, sessions, teamMembers, teams } from "@/db/schema"
import { probeRealDb, retryingConflict } from "@/test/real-db"

// #EXP-2170 (Phase 0 dogfood): the merge train over a HOSTED repository
// (provider `ecode`) with the REAL eCode forge and host against the migrated
// Postgres; only the device job layer is faked. On prod the first hosted PR
// (feedback/dogfood #1) sat at "Queued · 1st" with no merge_trains row ever.

const jobs = vi.hoisted(() => ({ calls: [] as Array<{ op: string }>, ciJson: ``, composeDir: null as string | null }))
vi.mock(`@/lib/ecode/jobs`, async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/ecode/jobs")>()),
  runJob: async (_repo: unknown, job: { op: string }) => {
    jobs.calls.push(job)
    if (job.op === `read_file`) return { ok: true, result: { text: jobs.ciJson } }
    if (job.op === `is_ancestor`) return { ok: true, result: { yes: false } }
    // #FEED-340: a device with a clone of the throwaway repo runs the train
    // engine (the pipeline's CLI, the contract the device's Rust port replays).
    if (job.op === `compose` && jobs.composeDir) {
      const c = job as unknown as { train_id: string; base_sha: string; mode: string; units: unknown[] }
      const { execFileSync } = await import(`node:child_process`)
      const { readFileSync } = await import(`node:fs`)
      const { join } = await import(`node:path`)
      const out = join(jobs.composeDir, `..`, `${c.train_id}.json`)
      const cli = new URL(`../../../../../scripts/merge-train/cli.ts`, import.meta.url).pathname
      const env = { ...process.env, TRAIN_ID: c.train_id, BASE_SHA: c.base_sha, TRAIN_DIR: jobs.composeDir, MODE: c.mode, UNITS: JSON.stringify(c.units), OUTCOME: out }
      const stdout = execFileSync(`bun`, [cli], { env, encoding: `utf8` })
      const dispatch = (/^dispatch=(.*)$/m.exec(stdout)?.[1] ?? ``).split(`,`).filter(Boolean)
      return { ok: true, result: { outcome: JSON.parse(readFileSync(out, `utf8`)), dispatch } }
    }
    // compose: the device never answers in this test.
    return { ok: false, reason: `runner`, message: `no device in the test` }
  },
  queueMaintenance: async () => null,
}))
vi.mock(`@/lib/integrations/notifications`, () => ({
  fireAndForgetSessionMessageNotify: () => {},
  fireAndForgetPrNotify: () => {},
  notifySessionBlocked: async () => {},
}))
vi.mock(`@/lib/pull-requests`, async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/pull-requests")>()),
  syncPullRequestBodies: async () => {},
}))
vi.mock(`@/lib/steer`, async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/steer")>()),
  relayPostNudge: async () => ({ delivered: false }),
  relayPostKill: async () => ({ delivered: false }),
  relayPostInterrupt: async () => ({ delivered: false }),
}))
vi.mock(`@/lib/integrations/github-client`, async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/integrations/github-client")>()),
  githubFetch: async () => new Response(`{}`, { status: 404 }),
}))

const ready = await probeRealDb(`
  SELECT (EXISTS (SELECT 1 FROM pg_proc WHERE proname = 'populate_message_session_mirrors')
    AND to_regclass('public.repo_refs') IS NOT NULL AND to_regclass('public.merge_trains') IS NOT NULL) AS ok
`)
if (!ready.ok) console.info(`[merge-train worker-ecode.real-db] skipped: ${ready.reason}`)

const { sendSession } = await import(`@/lib/sessions/send`)
const { recordPullRequestOpened, retargetChildrenOfMergedPr } = await import(`@/lib/integrations/pr-sync`)
const { compareAndSwapRefs, listRefs } = await import(`@/lib/ecode/git-store`)
const worker = await import(`@/lib/merge-train/worker`)

const id8 = () => crypto.randomUUID().slice(0, 8)
const made = { teams: [] as string[], users: [] as string[] }
afterAll(async () => {
  if (!ready.ok) return
  if (made.teams.length) await retryingConflict(() => db.execute(sql`DELETE FROM teams WHERE id IN ${sql.raw(`('${made.teams.join(`','`)}')`)}`))
  if (made.users.length) await retryingConflict(() => db.execute(sql`DELETE FROM users WHERE id IN ${sql.raw(`('${made.users.join(`','`)}')`)}`))
})
beforeEach(() => {
  jobs.calls.length = 0
  jobs.composeDir = null
  jobs.ciJson = JSON.stringify({ version: 1, on: { pull_request: { branches: [`main`] }, merge_train: {} }, jobs: { test: { name: `test`, runsOn: [`linux`], steps: [{ name: `Unit`, run: `true` }] } }, required: [`test`] })
  worker.resetMergeTrainForTests()
})

const MAIN = `38a7a3cc6f355b432c849d83a60cde1554aef526`
const HEAD = `f1df2ddfe3955ebcfd2cbdc49ed3a6591c48fa42`

async function hostedWorld() {
  const owner = `mte-${id8()}`
  await db.execute(sql`
    INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
    VALUES (${owner}, 'Tester', ${`${owner}@mt.test`}, true, false, now(), now())
  `)
  made.users.push(owner)
  const slug = `mte-${id8()}`
  const [team] = await db.insert(teams).values({ name: `MTE`, slug }).returning({ id: teams.id })
  const teamId = team!.id
  made.teams.push(teamId)
  await db.insert(teamMembers).values({ teamId, userId: owner, role: `owner` })
  const deviceId = `dev-${id8()}`
  await db.insert(devices).values({ userId: owner, deviceId, label: `box`, kind: `server` })
  const fullName = `${slug}/dogfood`
  const [repo] = await db
    .insert(repositories)
    .values({ teamId, provider: `ecode`, fullName, remoteUrl: `exp://${fullName}`, defaultBranch: `main`, private: true, providerConfig: {}, ciConfig: { enabled: true } })
    .returning({ id: repositories.id })
  await db.insert(boards).values({ teamId, name: `Dog`, slug: `dog-${id8()}`, prefix: `DOG`, repositoryId: repo!.id })
  expect(
    await compareAndSwapRefs(repo!.id, [
      { ref: `refs/heads/main`, old: null, new: MAIN },
      { ref: `refs/heads/exp/DOG-1`, old: null, new: HEAD },
    ])
  ).toBe(true)
  const chat = (await sendSession({ userId: owner, input: { teamId, deviceId, text: `work` } })).sessionId
  const { pullRequest } = await recordPullRequestOpened({
    teamId,
    rootSessionId: chat,
    sessionId: chat,
    repositoryId: repo!.id,
    repoFullName: fullName,
    number: 1,
    url: `https://exp.example/t/${slug}/repos/dogfood/pulls/1`,
    title: `DOG-1: sum.sh rejects non-integer arguments`,
    head: `exp/DOG-1`,
    base: `main`,
    issueIds: [],
    actorUserId: owner,
  })
  await db.update(pullRequests).set({ headSha: HEAD }).where(eq(pullRequests.id, pullRequest.id))
  // Our CI's green `test` at the head (what the run writes for a hosted PR).
  await db.insert(pullRequestChecks).values({ teamId, pullRequestId: pullRequest.id, headSha: HEAD, name: `test`, status: `completed`, conclusion: `success`, required: false })
  await db.update(pullRequests).set({ checksState: `success` }).where(eq(pullRequests.id, pullRequest.id))
  await db.update(sessions).set({ status: `idle`, busy: false }).where(eq(sessions.rootId, chat))
  return { repoId: repo!.id, prId: pullRequest.id, teamId, chat, owner, fullName, slug }
}

describe.skipIf(!ready.ok)(`#EXP-2170: the merge train on a hosted repository`, () => {
  it(`a green, queued PR on an ecode repo starts a train run on eCode's forge`, async () => {
    const w = await hostedWorld()
    await worker.runRepository(w.repoId)
    await worker.drainMergeTrainEdges()
    const runs = await db.select().from(mergeTrains).where(eq(mergeTrains.repositoryId, w.repoId))
    // Before the fix the worker handed GitHub's forge a hosted repo: every
    // PR read 404'd, startRun re-queued silently and no run was ever made.
    expect(runs).toHaveLength(1)
    expect(runs[0]).toMatchObject({ base: `main`, baseSha: MAIN, heads: { [w.prId]: HEAD } })
    const pr = (await db.select().from(pullRequests).where(eq(pullRequests.id, w.prId)))[0]!
    expect(pr).toMatchObject({ mergeState: `testing`, mergeTrainId: runs[0]!.id, mergeHeadSha: HEAD })
    // The dispatch read the pipeline file on a device (eCode's own train).
    expect(jobs.calls.map((c) => c.op)).toContain(`read_file`)
  })

  // #EXP-2795: a web restart took the compose promise along; the train sat on
  // `ecode:composing` for 30 min.
  it(`a compose lost with its process goes on from its device job; without one the batch is requeued at once`, async () => {
    const w = await hostedWorld()
    const COMPOSED = `c`.repeat(40)
    const [device] = await db.select({ id: devices.id }).from(devices).where(eq(devices.userId, w.owner))
    const lose = async (job: boolean) => {
      const [run] = await db
        .insert(mergeTrains)
        .values({ teamId: w.teamId, repositoryId: w.repoId, base: `main`, baseSha: MAIN, units: [[w.prId]], heads: { [w.prId]: HEAD }, state: `testing`, runRef: `ecode:composing:${Date.now() - 3 * 60_000}` })
        .returning({ id: mergeTrains.id })
      await db.update(pullRequests).set({ mergeState: `testing`, mergeTrainId: run!.id }).where(eq(pullRequests.id, w.prId))
      if (job) {
        const units = [{ prs: [{ number: 1, head_sha: HEAD, title: `t` }] }]
        const outcome = { train: run!.id, base_sha: MAIN, head: COMPOSED, checks: `none`, units: [{ prs: [1], outcome: `composed`, files: [], resolved: [] }], error: null }
        await db.insert(deviceCommands).values({
          deviceRowId: device!.id,
          userId: w.owner,
          kind: `ecode_job`,
          status: `done`,
          payload: { repositoryId: w.repoId, op: `compose`, args: JSON.stringify({ op: `compose`, train_id: run!.id, base_sha: MAIN, mode: `test`, units }), token: `t` },
          result: JSON.stringify({ ok: true, result: { outcome, dispatch: [] } }),
        })
      }
      return run!.id
    }
    const row = async (id: string) => (await db.select().from(mergeTrains).where(eq(mergeTrains.id, id)))[0]!

    const kept = await lose(true)
    await worker.runRepository(w.repoId)
    await vi.waitFor(async () => expect((await row(kept)).runRef).toContain(COMPOSED), { timeout: 10_000 })
    expect((await listRefs(w.repoId))[`refs/heads/exp-train/${kept}`]).toBe(COMPOSED)
    expect(jobs.calls.filter((c) => c.op === `compose`)).toHaveLength(0)
    await db.update(mergeTrains).set({ state: `cancelled`, finishedAt: new Date() }).where(eq(mergeTrains.id, kept))

    const gone = await lose(false)
    await worker.runRepository(w.repoId)
    expect(await row(gone)).toMatchObject({ state: `error`, error: `the compose was lost with its server process` })
    // Requeued and composed again in the same pass.
    const live = await db.select().from(mergeTrains).where(and(eq(mergeTrains.repositoryId, w.repoId), eq(mergeTrains.state, `testing`)))
    expect(live).toHaveLength(1)
  })

  // #EXP-2192: every landing left `exp-train/<id>` on the hosted repo.
  it(`a finished train's ref is deleted on the next pass; the live train's stays`, async () => {
    const w = await hostedWorld()
    const train = (state: string) => ({ teamId: w.teamId, repositoryId: w.repoId, base: `main`, baseSha: MAIN, units: [], heads: {}, state, ...(state === `landed` ? { finishedAt: new Date() } : {}) })
    const [done] = await db.insert(mergeTrains).values(train(`landed`)).returning({ id: mergeTrains.id })
    // Still testing (its pipeline has not reported): the pass polls it and stays busy.
    const [live] = await db.insert(mergeTrains).values(train(`testing`)).returning({ id: mergeTrains.id })
    expect(
      await compareAndSwapRefs(w.repoId, [
        { ref: `refs/heads/exp-train/${done!.id}`, old: null, new: HEAD },
        { ref: `refs/heads/exp-train/${live!.id}`, old: null, new: HEAD },
      ])
    ).toBe(true)
    await worker.runRepository(w.repoId)
    await worker.drainMergeTrainEdges()
    const refs = Object.keys(await listRefs(w.repoId))
    expect(refs).not.toContain(`refs/heads/exp-train/${done!.id}`)
    expect(refs).toContain(`refs/heads/exp-train/${live!.id}`)
    expect(refs).toContain(`refs/heads/main`)
  })

  // #EXP-2199: a stacked PR whose base landed moves onto main; before, the
  // hosted repo's forge had no token and every child was silently kept.
  it(`a landed PR's stacked child moves onto main on a hosted repo`, async () => {
    const w = await hostedWorld()
    const CHILD = `a`.repeat(40)
    expect(await compareAndSwapRefs(w.repoId, [{ ref: `refs/heads/exp/DOG-2`, old: null, new: CHILD }])).toBe(true)
    const { pullRequest: child } = await recordPullRequestOpened({
      teamId: w.teamId,
      rootSessionId: w.chat,
      sessionId: w.chat,
      repositoryId: w.repoId,
      repoFullName: w.fullName,
      number: 2,
      url: `https://exp.example/t/${w.slug}/repos/dogfood/pulls/2`,
      title: `DOG-2: on top of DOG-1`,
      head: `exp/DOG-2`,
      base: `exp/DOG-1`,
      issueIds: [],
      actorUserId: w.owner,
    })
    await db.update(pullRequests).set({ state: `merged`, mergedAt: new Date(), mergedSha: MAIN }).where(eq(pullRequests.id, w.prId))
    await retargetChildrenOfMergedPr(w.prId, { trainLanding: true })
    const moved = (await db.select().from(pullRequests).where(eq(pullRequests.id, child.id)))[0]!
    expect(moved.base).toBe(`main`)
    expect(Object.keys(await listRefs(w.repoId))).toContain(`refs/heads/exp/DOG-2`)
  })

  // #FEED-340 (erechnung/erechner #4): the base names no required check and
  // the repo's CI settings none either; the train's `merge_train` run had
  // `test` red and `desktop` queued at the composed head, and the train
  // landed it anyway ("no required checks = green"). Main was broken.
  describe(`#FEED-340: a run's checks gate the landing when nothing is named required`, () => {
    const TRAIN = `5ca1ab1e`.repeat(5)
    async function composedRun(checks: Array<{ name: string; status: `queued` | `in_progress` | `completed`; conclusion: `success` | `failure` | null }>) {
      const w = await hostedWorld()
      await worker.runRepository(w.repoId)
      await worker.drainMergeTrainEdges()
      const [run] = await db.select().from(mergeTrains).where(eq(mergeTrains.repositoryId, w.repoId))
      expect(run).toBeDefined()
      // The device's compose answered: one unit composed at TRAIN, our CI
      // dispatched on it (what lib/ci/train.ts records on the row).
      const outcome = { train: run!.id, base_sha: MAIN, head: TRAIN, checks: `dispatched`, units: [{ prs: [1], outcome: `composed`, files: [], resolved: [] }], error: null }
      await db.update(mergeTrains).set({ runRef: `ecode:${JSON.stringify(outcome)}`, state: `testing` }).where(eq(mergeTrains.id, run!.id))
      expect(await compareAndSwapRefs(w.repoId, [{ ref: `refs/heads/exp-train/${run!.id}`, old: null, new: TRAIN }])).toBe(true)
      for (const c of checks) await db.insert(commitChecks).values({ repositoryId: w.repoId, sha: TRAIN, ...c })
      worker.resetMergeTrainForTests()
      await worker.runRepository(w.repoId)
      await worker.drainMergeTrainEdges()
      const after = (await db.select().from(mergeTrains).where(eq(mergeTrains.id, run!.id)))[0]!
      const pr = (await db.select().from(pullRequests).where(eq(pullRequests.id, w.prId)))[0]!
      const main = (await listRefs(w.repoId))[`refs/heads/main`]
      return { w, run: after, pr, main }
    }

    it(`a red check of the run never lands: main stays, the PR stays open`, async () => {
      const { run, pr, main } = await composedRun([
        { name: `test`, status: `completed`, conclusion: `failure` },
        { name: `desktop`, status: `queued`, conclusion: null },
      ])
      expect(main).toBe(MAIN)
      expect(pr.state).toBe(`open`)
      expect(pr.mergedSha).toBeNull()
      expect(run.state).toBe(`red`)
    })

    it(`a check of the run still queued waits: main stays, the run keeps testing`, async () => {
      const { run, pr, main } = await composedRun([
        { name: `test`, status: `completed`, conclusion: `success` },
        { name: `desktop`, status: `queued`, conclusion: null },
      ])
      expect(main).toBe(MAIN)
      expect(pr.state).toBe(`open`)
      expect([run.state, pr.mergeState]).toEqual([`testing`, `testing`])
    })

    it(`every check of the run green lands exactly the tested tree`, async () => {
      const { run, pr, main } = await composedRun([
        { name: `test`, status: `completed`, conclusion: `success` },
        { name: `desktop`, status: `completed`, conclusion: `success` },
      ])
      expect(main).toBe(TRAIN)
      expect(run.state).toBe(`landed`)
      expect(pr.state).toBe(`merged`)
      expect(pr.mergedSha).toBe(TRAIN)
    })
  })

  // #FEED-340, the whole path on a throwaway HOSTED repository: erechner's
  // #3 and #4 each added the workspace crate einvoice-bigint. The train
  // composes them on a device (the real engine on a real git clone), our CI
  // plans its `merge_train` run at the composed head, and the worker gates
  // on that run although the base names no required check. #4's Cargo.lock
  // merges CLEANLY into two einvoice-bigint entries: it bounces on
  // Cargo.lock instead of composing a tree cargo cannot read.
  it(`#FEED-340: two PRs adding the same crate: the lock bounces, the run gates, main never breaks`, async () => {
    const lock = fixture.pipeline.lockfileDuplicates[0] as { base: string; ours: string; theirs: string }
    const root = mkdtempSync(join(tmpdir(), `feed340-`))
    const dir = join(root, `clone`)
    try {
      execFileSync(`mkdir`, [dir])
      const git = (...args: string[]) => execFileSync(`git`, args, { cwd: dir, encoding: `utf8` }).trim()
      git(`init`, `--quiet`, `-b`, `main`)
      git(`config`, `user.email`, `t@example.com`)
      git(`config`, `user.name`, `t`)
      git(`config`, `commit.gpgsign`, `false`)
      const commit = (text: string, from: string | null) => {
        if (from) git(`checkout`, `--quiet`, `--detach`, from)
        writeFileSync(join(dir, `Cargo.lock`), text)
        git(`add`, `-A`)
        git(`commit`, `--quiet`, `-m`, `wip`)
        return git(`rev-parse`, `HEAD`)
      }
      // The repo's train policy: our CI runs on every composed batch.
      mkdirSync(join(dir, `.exponential`))
      writeFileSync(join(dir, `.exponential/merge-train.json`), JSON.stringify({ ci: { workflows: [`.exponential/ci.json`] } }))
      const main = commit(lock.base, null)
      const p3 = commit(lock.ours, main)
      const p4 = commit(lock.theirs, main)
      jobs.composeDir = dir

      const w = await hostedWorld()
      // The world's own PR #1 is not part of this story.
      await db.update(pullRequests).set({ state: `closed` }).where(eq(pullRequests.id, w.prId))
      // The team's device runs CI (our `merge_train` run gets planned).
      await db.update(devices).set({ runner: { enabled: true, labels: [`linux`], slots: 1, timeoutMin: 60 }, runnerTeamIds: [w.teamId], caps: [`ci-runner`] }).where(eq(devices.userId, w.owner))
      const [mainRef] = Object.entries(await listRefs(w.repoId)).filter(([ref]) => ref === `refs/heads/main`).map(([, sha]) => sha)
      expect(
        await compareAndSwapRefs(w.repoId, [
          { ref: `refs/heads/main`, old: mainRef!, new: main },
          { ref: `refs/heads/exp/DOG-3`, old: null, new: p3 },
          { ref: `refs/heads/exp/DOG-4`, old: null, new: p4 },
        ])
      ).toBe(true)
      const ids: Record<number, string> = {}
      for (const [number, head] of [[3, p3], [4, p4]] as const) {
        const { pullRequest } = await recordPullRequestOpened({
          teamId: w.teamId,
          rootSessionId: w.chat,
          sessionId: w.chat,
          repositoryId: w.repoId,
          repoFullName: w.fullName,
          number,
          url: `https://exp.example/t/${w.slug}/repos/dogfood/pulls/${number}`,
          title: `DOG-${number}: einvoice-bigint`,
          head: `exp/DOG-${number}`,
          base: `main`,
          issueIds: [],
          actorUserId: w.owner,
        })
        ids[number] = pullRequest.id
        await db.update(pullRequests).set({ headSha: head, checksState: `success` }).where(eq(pullRequests.id, pullRequest.id))
        await db.insert(pullRequestChecks).values({ teamId: w.teamId, pullRequestId: pullRequest.id, headSha: head, name: `test`, status: `completed`, conclusion: `success`, required: false })
      }
      await db.update(sessions).set({ status: `idle`, busy: false }).where(eq(sessions.rootId, w.chat))

      const composed = async () => {
        for (let i = 0; i < 100; i++) {
          const runs = await db.select().from(mergeTrains).where(eq(mergeTrains.repositoryId, w.repoId))
          const live = runs.find((r) => r.state === `testing` || r.state === `dispatching`)
          if (live?.runRef?.startsWith(`ecode:{`)) return live
          await new Promise((resolve) => setTimeout(resolve, 100))
        }
        throw new Error(`the compose never recorded`)
      }
      const pass = async () => {
        worker.resetMergeTrainForTests()
        await worker.runRepository(w.repoId)
        await worker.drainMergeTrainEdges()
      }
      const mainNow = async () => (await listRefs(w.repoId))[`refs/heads/main`]

      // 1. One batch: #3 composes, #4 waits behind it (a sibling in the way).
      await pass()
      const first = await composed()
      const outcome = JSON.parse(first.runRef!.slice(`ecode:`.length))
      expect(outcome.units.map((u: { prs: number[]; outcome: string; files: string[]; against?: string }) => [u.prs, u.outcome, u.files, u.against ?? null])).toEqual([
        [[3], `composed`, [], null],
        [[4], `conflict`, [`Cargo.lock`], `batch`],
      ])
      expect(outcome.checks).toBe(`dispatched`)
      // Our CI planned the merge_train run at the composed head: `test` queued.
      const [ciRun] = await db.select().from(ciRuns).where(and(eq(ciRuns.repositoryId, w.repoId), eq(ciRuns.trigger, `merge_train`)))
      expect(ciRun!.sha).toBe(outcome.head)
      const atHead = () => db.select().from(commitChecks).where(and(eq(commitChecks.repositoryId, w.repoId), eq(commitChecks.sha, outcome.head)))
      expect((await atHead()).map((c) => [c.name, c.status])).toEqual([[`test`, `queued`]])

      // 2. Nothing named required, the run's `test` still queued: no landing.
      await pass()
      expect(await mainNow()).toBe(main)
      expect((await db.select().from(pullRequests).where(eq(pullRequests.id, ids[3]!)))[0]!.state).toBe(`open`)

      // 3. The run's `test` green: exactly the tested tree lands, #3 merged.
      await db.update(commitChecks).set({ status: `completed`, conclusion: `success` }).where(and(eq(commitChecks.repositoryId, w.repoId), eq(commitChecks.sha, outcome.head)))
      await pass()
      expect(await mainNow()).toBe(outcome.head)
      expect((await db.select().from(pullRequests).where(eq(pullRequests.id, ids[3]!)))[0]!.state).toBe(`merged`)

      // 4. #4 alone onto the new main: Cargo.lock bounces, main stays readable.
      const prFour = async () => (await db.select().from(pullRequests).where(eq(pullRequests.id, ids[4]!)))[0]!
      for (let i = 0; i < 50 && (await prFour()).mergeState !== `conflict`; i++) {
        await pass()
        await new Promise((resolve) => setTimeout(resolve, 100))
      }
      const runs = await db.select().from(mergeTrains).where(eq(mergeTrains.repositoryId, w.repoId))
      const second = runs.find((r) => r.id !== first.id && r.state === `conflict`)
      expect(JSON.parse(second!.runRef!.slice(`ecode:`.length)).units).toEqual([{ prs: [4], outcome: `conflict`, files: [`Cargo.lock`], resolved: [] }])
      const four = await prFour()
      expect([four.state, four.mergeState]).toEqual([`open`, `conflict`])
      expect(await mainNow()).toBe(outcome.head)
      expect(git(`show`, `${outcome.head}:Cargo.lock`).split(`name = "einvoice-bigint"`).length - 1).toBe(1)
    } finally {
      rmSync(root, { recursive: true, force: true })
    }
  }, 60_000)
})
