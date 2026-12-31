// @vitest-environment node
import { afterAll, beforeAll, describe, expect, it, vi } from "vitest"
import { and, asc, eq, inArray, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import {
  ciJobs,
  ciRuns,
  commitChecks,
  deviceCommands,
  devices,
  events,
  mergeTrains,
  pullRequestChecks,
  pullRequests,
  repoRefs,
  repositories,
  teamMembers,
  teams,
  users,
} from "@/db/schema"
import { probeRealDb } from "@/test/real-db"
import { partialForgeForTests, setForgeForTests } from "@/lib/ecode/forge"

// The callers here have no sign-in row.
vi.mock(`@/lib/auth/sign-in-row`, async (original) => ({ ...(await original<object>()), assertCredentialStands: async () => {} }))

// #EXP-1617: eCode's own CI against the real migrated Postgres: planning a
// run from the pipeline file, dispatch as a `ci_job` command, the runner's
// claim/beat/finish with its one-time token, the spec's skip chain, the
// clock (timeouts, lost runners) and the check rows it all writes.

const ready = await probeRealDb(`SELECT to_regclass('public.ci_jobs') IS NOT NULL AS ok`)
if (!ready.ok) console.info(`[ci.real-db] skipped: ${ready.reason}`)

const runs = await import(`@/lib/ci/runs`)
const { takeJobSecrets, setSecret } = await import(`@/lib/ci/secrets`)

const madeTeams: string[] = []
const madeUsers: string[] = []
afterAll(async () => {
  setForgeForTests(null)
  if (!ready.ok) return
  for (const id of madeTeams) await db.delete(teams).where(eq(teams.id, id))
  for (const id of madeUsers) await db.delete(users).where(eq(users.id, id))
})

beforeAll(() => {
  process.env.BETTER_AUTH_SECRET ??= `ci-real-db-test-secret-0123456789abcdef`
  setForgeForTests(() =>
    partialForgeForTests({
      kind: `github`,
      requiredChecks: async () => [],
      reportStatus: async () => {},
      readFile: async () => null,
      listFiles: async () => null,
    })
  )
})

const PIPELINE = {
  version: 1,
  name: `ci`,
  on: { push: { branches: [`main`] }, pull_request: {} },
  secrets: [`TOKEN`],
  jobs: {
    build: { runsOn: [`linux`], steps: [{ name: `build`, run: `make` }] },
    test: { runsOn: [`linux`], needs: [`build`], timeoutMin: 5, steps: [{ name: `test`, run: `make test` }] },
    mac: { runsOn: [`mac`], steps: [{ name: `mac`, run: `true` }] },
  },
}

async function fixture() {
  const slug = `ci-${crypto.randomUUID().slice(0, 8)}`
  const [team] = await db.insert(teams).values({ name: slug, slug }).returning({ id: teams.id })
  madeTeams.push(team!.id)
  const userId = `u-${crypto.randomUUID()}`
  await db.insert(users).values({ id: userId, name: slug, email: `${slug}@example.com` })
  madeUsers.push(userId)
  await db.insert(teamMembers).values({ teamId: team!.id, userId, role: `owner` })
  const [repo] = await db
    .insert(repositories)
    .values({ teamId: team!.id, fullName: `org/${slug}`, ciConfig: { enabled: true } })
    .returning({ id: repositories.id })
  const deviceId = `dev-${slug}`
  const [device] = await db
    .insert(devices)
    .values({
      userId,
      deviceId,
      label: `mint`,
      kind: `server`,
      platform: `linux`,
      caps: [runs.CI_RUNNER_CAP],
      runner: { enabled: true, labels: [], slots: 1, timeoutMin: 60 },
      runnerTeamIds: [team!.id],
    })
    .returning({ id: devices.id })
  return { teamId: team!.id, userId, repositoryId: repo!.id, deviceId, deviceRowId: device!.id, slug }
}

async function jobsOf(runId: string) {
  return db.select().from(ciJobs).where(eq(ciJobs.runId, runId)).orderBy(asc(ciJobs.position))
}

describe.skipIf(!ready.ok)(`eCode CI`, { timeout: 30_000 }, () => {
  it(`plans nothing on a GitHub repo that did not opt in, nor without a runner device`, async () => {
    const f = await fixture()
    const plan = (sha: string) => runs.startRun({ repositoryId: f.repositoryId, sha, trigger: `push`, ref: `main`, file: PIPELINE })
    const runsOf = () => db.select({ id: ciRuns.id }).from(ciRuns).where(eq(ciRuns.repositoryId, f.repositoryId))
    // A GitHub repo is opt-in: unset = off.
    await db.update(repositories).set({ ciConfig: {} }).where(eq(repositories.id, f.repositoryId))
    expect(await plan(`b`.repeat(40))).toEqual({ started: false, reason: `disabled` })
    // An ecode repo is on unless switched off.
    await db.update(repositories).set({ provider: `ecode` }).where(eq(repositories.id, f.repositoryId))
    expect(runs.ciEnabled({ provider: `ecode`, ciConfig: {} })).toBe(true)
    expect(runs.ciEnabled({ provider: `ecode`, ciConfig: { enabled: false } })).toBe(false)
    // On, but no member's device runs CI: no queued rows nobody can take.
    await db.update(devices).set({ runner: { enabled: false, labels: [], slots: 1, timeoutMin: 60 }, runnerTeamIds: [] }).where(eq(devices.id, f.deviceRowId))
    expect(await plan(`c`.repeat(40))).toEqual({ started: false, reason: `no_runner` })
    expect(await runsOf()).toEqual([])
    await db.update(devices).set({ runner: { enabled: true, labels: [], slots: 1, timeoutMin: 60 }, runnerTeamIds: [f.teamId] }).where(eq(devices.id, f.deviceRowId))
    expect((await plan(`c`.repeat(40))).started).toBe(true)
  })

  // #EXP-2170: every daemon advertises `ecode-jobs`; only a device whose
  // owner turned its runner on gets a repository's jobs (code + a job token).
  it(`repository jobs go only to a runner its owner turned on`, async () => {
    const { pickJobDevice } = await import(`@/lib/ecode/jobs`)
    const f = await fixture()
    await db.update(devices).set({ caps: [runs.CI_RUNNER_CAP, `ecode-jobs`], lastSeenAt: new Date(Date.now() - 30_000) }).where(eq(devices.id, f.deviceRowId))
    // Another member's daemon, seen just now, set up for something else.
    const otherId = `u-${crypto.randomUUID()}`
    await db.insert(users).values({ id: otherId, name: `other`, email: `other-${f.slug}@example.com` })
    madeUsers.push(otherId)
    await db.insert(teamMembers).values({ teamId: f.teamId, userId: otherId, role: `member` })
    const [other] = await db
      .insert(devices)
      .values({ userId: otherId, deviceId: `dev-other-${f.slug}`, label: `lab`, kind: `server`, platform: `linux`, caps: [runs.CI_RUNNER_CAP, `ecode-jobs`], lastSeenAt: new Date() })
      .returning({ id: devices.id })
    expect((await pickJobDevice(f.teamId))?.rowId).toBe(f.deviceRowId)
    // Its runner off too: no device at all, never the lab box.
    await db.update(devices).set({ runner: { enabled: false, labels: [], slots: 1, timeoutMin: 60 }, runnerTeamIds: [] }).where(eq(devices.id, f.deviceRowId))
    expect(await pickJobDevice(f.teamId)).toBeNull()
    // The lab box's owner turns its runner on: now it may run them.
    await db.update(devices).set({ runner: { enabled: true, labels: [], slots: 1, timeoutMin: 60 }, runnerTeamIds: [f.teamId] }).where(eq(devices.id, other!.id))
    expect((await pickJobDevice(f.teamId))?.rowId).toBe(other!.id)
  })

  // #EXP-2304: a job carries its runner's limits (memory cap, pause when
  // busy) like a CI job; an older row's missing fields read as the defaults.
  it(`a repository job carries the runner's limits`, async () => {
    const { pickJobDevice, queueJob } = await import(`@/lib/ecode/jobs`)
    const f = await fixture()
    await db
      .update(devices)
      .set({ caps: [runs.CI_RUNNER_CAP, `ecode-jobs`], lastSeenAt: new Date(), runner: { enabled: true, labels: [], slots: 1, timeoutMin: 60, memoryMaxMb: 4096, pauseWhenBusy: true }, runnerTeamIds: [f.teamId] })
      .where(eq(devices.id, f.deviceRowId))
    const device = (await pickJobDevice(f.teamId))!
    const id = await queueJob({ id: f.repositoryId, teamId: f.teamId }, device, { op: `repack` })
    const [row] = await db.select({ payload: deviceCommands.payload }).from(deviceCommands).where(eq(deviceCommands.id, id))
    expect(row!.payload).toMatchObject({ repositoryId: f.repositoryId, op: `repack`, memoryMaxMb: 4096, pauseWhenBusy: true })
  })

  it(`two triggers for the same PR commit at once start one run`, async () => {
    const f = await fixture()
    const [pr] = await db
      .insert(pullRequests)
      .values({ teamId: f.teamId, repositoryId: f.repositoryId, number: 8, url: `https://github.com/org/${f.slug}/pull/8`, title: `t`, head: `feat`, base: `main` })
      .returning({ id: pullRequests.id })
    const start = () =>
      runs.startRun({ repositoryId: f.repositoryId, sha: `f`.repeat(40), trigger: `pull_request`, ref: `feat`, base: `main`, pullRequestId: pr!.id, fork: false, file: PIPELINE })
    const results = await Promise.all([start(), start(), start()])
    expect(results.filter((r) => r.started)).toHaveLength(1)
    expect(results.filter((r) => !r.started && r.reason === `exists`)).toHaveLength(2)
    expect(await db.select({ id: ciRuns.id }).from(ciRuns).where(eq(ciRuns.pullRequestId, pr!.id))).toHaveLength(1)
  })

  it(`a push to a PR cancels the older head's unfinished run`, async () => {
    const f = await fixture()
    const [pr] = await db
      .insert(pullRequests)
      .values({ teamId: f.teamId, repositoryId: f.repositoryId, number: 7, url: `https://github.com/org/${f.slug}/pull/7`, title: `t`, head: `feat`, base: `main` })
      .returning({ id: pullRequests.id })
    const plan = (sha: string) =>
      runs.startRun({ repositoryId: f.repositoryId, sha, trigger: `pull_request`, ref: `feat`, base: `main`, pullRequestId: pr!.id, fork: false, file: PIPELINE })
    const first = (await plan(`d`.repeat(40))) as { runId: string }
    const second = (await plan(`e`.repeat(40))) as { runId: string }
    const state = async (id: string) => (await db.select({ state: ciRuns.state }).from(ciRuns).where(eq(ciRuns.id, id)))[0]!.state
    const conclusion = async (id: string) => (await db.select({ conclusion: ciRuns.conclusion }).from(ciRuns).where(eq(ciRuns.id, id)))[0]!.conclusion
    // The old run is over (its jobs cancelled); the new one waits for a runner.
    expect(await state(first.runId)).not.toBe(`pending`)
    expect(new Set((await jobsOf(first.runId)).map((job) => job.conclusion))).toEqual(new Set([`cancelled`]))
    // #EXP-2724: stored, so the lists need no jobs to say cancelled.
    expect(await conclusion(first.runId)).toBe(`cancelled`)
    expect(await state(second.runId)).toBe(`pending`)
    expect(await conclusion(second.runId)).toBeNull()
    // The old head's rows are gone, never left red; the new head's are the PR's.
    const prRows = await db.select({ sha: pullRequestChecks.headSha }).from(pullRequestChecks).where(eq(pullRequestChecks.pullRequestId, pr!.id))
    expect(prRows.length).toBeGreaterThan(0)
    expect(new Set(prRows.map((row) => row.sha))).toEqual(new Set([`e`.repeat(40)]))
    const oldCommitRows = await db
      .select({ id: commitChecks.id })
      .from(commitChecks)
      .where(and(eq(commitChecks.repositoryId, f.repositoryId), eq(commitChecks.sha, `d`.repeat(40))))
    expect(oldCommitRows).toEqual([])
  })

  it(`#EXP-2377: a push to a PR also cancels the queued jobs of an older head's run that is already red`, async () => {
    const f = await fixture()
    const [pr] = await db
      .insert(pullRequests)
      .values({ teamId: f.teamId, repositoryId: f.repositoryId, number: 8, url: `https://github.com/org/${f.slug}/pull/8`, title: `t`, head: `feat`, base: `main` })
      .returning({ id: pullRequests.id })
    const plan = (sha: string) =>
      runs.startRun({ repositoryId: f.repositoryId, sha, trigger: `pull_request`, ref: `feat`, base: `main`, pullRequestId: pr!.id, fork: false, file: PIPELINE })
    const first = (await plan(`f1`.repeat(20))) as { runId: string }
    // One job failed, so the run rolled up red, while `mac` still waits for a runner.
    const [build] = await jobsOf(first.runId)
    const claimed = await runs.claimJob({ userId: f.userId, deviceId: f.deviceId, jobId: build.id })
    await runs.finishJob({ jobId: build.id, token: claimed!.token, conclusion: `failure` })
    expect((await db.select({ state: ciRuns.state }).from(ciRuns).where(eq(ciRuns.id, first.runId)))[0]!.state).toBe(`failure`)
    expect((await jobsOf(first.runId)).find((job) => job.check === `mac`)!.status).toBe(`queued`)
    await plan(`f2`.repeat(20))
    expect((await jobsOf(first.runId)).every((job) => job.status === `completed`)).toBe(true)
  })

  // #EXP-2787: a PR run's jobs see the paths the PR changes (the runner
  // fetches only the tested commit); a push run's do not (unknown).
  it(`a pull_request run's jobs get the PR's changed paths; a push run's none`, async () => {
    const f = await fixture()
    const [pr] = await db
      .insert(pullRequests)
      .values({ teamId: f.teamId, repositoryId: f.repositoryId, number: 9, url: `https://github.com/org/${f.slug}/pull/9`, title: `t`, head: `feat`, base: `main` })
      .returning({ id: pullRequests.id })
    const file = (path: string, previousPath: string | null = null) => ({ path, previousPath, change: `modified` as const, additions: 1, deletions: 0, patch: null })
    setForgeForTests(() =>
      partialForgeForTests({
        kind: `github`,
        requiredChecks: async () => [],
        reportStatus: async () => {},
        readFile: async () => null,
        listFiles: async () => null,
        files: async (_repo, number) => (number === 9 ? [file(`apps/desktop/crates/epilot/src/lib.rs`), file(`b.md`, `a.md`)] : []),
      })
    )
    try {
      const prRun = (await runs.startRun({ repositoryId: f.repositoryId, sha: `9`.repeat(40), trigger: `pull_request`, ref: `feat`, base: `main`, pullRequestId: pr!.id, fork: false, file: PIPELINE })) as { runId: string }
      const prJobs = await jobsOf(prRun.runId)
      expect(prJobs.length).toBeGreaterThan(0)
      for (const job of prJobs) expect(job.spec.env.EXP_CI_CHANGED_FILES).toBe(`a.md\napps/desktop/crates/epilot/src/lib.rs\nb.md`)
      const pushRun = (await runs.startRun({ repositoryId: f.repositoryId, sha: `8`.repeat(40), trigger: `push`, ref: `main`, file: PIPELINE })) as { runId: string }
      for (const job of await jobsOf(pushRun.runId)) expect(job.spec.env).not.toHaveProperty(`EXP_CI_CHANGED_FILES`)
    } finally {
      setForgeForTests(() =>
        partialForgeForTests({
          kind: `github`,
          requiredChecks: async () => [],
          reportStatus: async () => {},
          readFile: async () => null,
          listFiles: async () => null,
        })
      )
    }
  })

  // #EXP-2826: the planner gets the changed paths, so `paths` skips a job.
  it(`a job whose paths the PR or the train does not touch is skipped; an unknown or possibly cut-off list runs everything`, async () => {
    const f = await fixture()
    const [pr] = await db
      .insert(pullRequests)
      .values({ teamId: f.teamId, repositoryId: f.repositoryId, number: 11, url: `https://github.com/org/${f.slug}/pull/11`, title: `t`, head: `site`, base: `main` })
      .returning({ id: pullRequests.id })
    const file = (path: string) => ({ path, previousPath: null, change: `modified` as const, additions: 1, deletions: 0, patch: null })
    let prFiles = [file(`web/site/index.html`)]
    let trainFiles: ReturnType<typeof file>[] | null = [file(`web/site/a.css`), file(`docs/x.md`)]
    const base = { kind: `github` as const, requiredChecks: async () => [], reportStatus: async () => {}, readFile: async () => null, listFiles: async () => null }
    setForgeForTests(() =>
      partialForgeForTests({ ...base, files: async () => prFiles, defaultBranch: async () => `main`, branchFiles: async () => trainFiles })
    )
    const pipeline = {
      ...PIPELINE,
      on: { ...PIPELINE.on, merge_train: {} },
      jobs: {
        site: { runsOn: [`linux`], paths: [`web/**`], steps: [{ name: `site`, run: `true` }] },
        firmware: { runsOn: [`linux`], paths: [`main/**`, `components/**`], steps: [{ name: `fw`, run: `true` }] },
        always: { runsOn: [`linux`], steps: [{ name: `all`, run: `true` }] },
      },
    }
    const outcome = async (runId: string) =>
      Object.fromEntries((await jobsOf(runId)).map((job) => [job.check, job.status === `completed` ? job.conclusion : job.status]))
    const prRun = (sha: string) =>
      runs.startRun({ repositoryId: f.repositoryId, sha, trigger: `pull_request`, ref: `site`, base: `main`, pullRequestId: pr!.id, fork: false, file: pipeline }) as Promise<{ runId: string }>
    try {
      const first = await prRun(`a1`.repeat(20))
      expect(await outcome(first.runId)).toEqual({ site: `queued`, firmware: `skipped`, always: `queued` })
      // A re-run (failed only or all) keeps the skipped job skipped.
      for (const failedOnly of [true, false]) {
        const again = await runs.rerunRun({ runId: first.runId, failedOnly, userId: f.userId })
        expect(await outcome(again)).toEqual({ site: `queued`, firmware: `skipped`, always: `queued` })
      }
      // A whole page from GitHub may be cut off: nothing is skipped.
      prFiles = Array.from({ length: 100 }, (_, i) => file(`web/site/${i}.html`))
      expect(await outcome((await prRun(`a2`.repeat(20))).runId)).toEqual({ site: `queued`, firmware: `queued`, always: `queued` })
      // A train: its PRs together against the default branch.
      const train = (sha: string) => runs.startRun({ repositoryId: f.repositoryId, sha, trigger: `merge_train`, ref: `exp-train/t-${sha.slice(0, 4)}`, file: pipeline }) as Promise<{ runId: string }>
      expect(await outcome((await train(`b1`.repeat(20))).runId)).toEqual({ site: `queued`, firmware: `skipped`, always: `queued` })
      trainFiles = null
      expect(await outcome((await train(`b2`.repeat(20))).runId)).toEqual({ site: `queued`, firmware: `queued`, always: `queued` })
      // A push knows no list: everything runs.
      const push = (await runs.startRun({ repositoryId: f.repositoryId, sha: `c1`.repeat(20), trigger: `push`, ref: `main`, file: pipeline })) as { runId: string }
      expect(await outcome(push.runId)).toEqual({ site: `queued`, firmware: `queued`, always: `queued` })
    } finally {
      setForgeForTests(() => partialForgeForTests(base))
    }
  })

  it(`#EXP-3033: closing a PR stops all its runs, and a run at the same commit keeps its checks; reopened, it runs again`, async () => {
    const f = await fixture()
    await db.update(repositories).set({ ciConfig: { enabled: true, requiredChecks: [`build`] } }).where(eq(repositories.id, f.repositoryId))
    const sha = `c8`.repeat(20)
    const openPr = async (number: number) => {
      const [pr] = await db
        .insert(pullRequests)
        .values({ teamId: f.teamId, repositoryId: f.repositoryId, number, url: `https://github.com/org/${f.slug}/pull/${number}`, title: `t`, head: `feat`, base: `main` })
        .returning({ id: pullRequests.id })
      return pr!.id
    }
    const start = (pullRequestId: string, more: object = {}) =>
      runs.startRun({ repositoryId: f.repositoryId, sha, trigger: `pull_request`, ref: `feat`, base: `main`, pullRequestId, fork: false, file: PIPELINE, ...more })
    const open = async (runId: string) => (await jobsOf(runId)).filter((job) => job.status !== `completed`).map((job) => job.check).sort()
    const [oldPr, newPr] = [await openPr(20), await openPr(21)]
    const keeps = (await start(newPr)) as { runId: string }
    const stops = (await start(oldPr)) as { runId: string }
    // One of the closed PR's jobs already runs: it stops at its next beat.
    const build = (await jobsOf(stops.runId)).find((job) => job.check === `build`)!
    await db.update(devices).set({ lastSeenAt: new Date(), runner: { enabled: true, labels: [], slots: 2, timeoutMin: 60 } }).where(eq(devices.id, f.deviceRowId))
    const claimed = await runs.claimJob({ userId: f.userId, deviceId: f.deviceId, jobId: build.id })
    expect(claimed).not.toBeNull()

    const { applyPullRequestClosed } = await import(`@/lib/integrations/pr-sync`)
    expect((await applyPullRequestClosed({ pullRequestId: oldPr })).applied).toBe(true)
    expect(await open(stops.runId)).toEqual([])
    expect(await runs.beatJob({ jobId: build.id, token: claimed!.token })).toEqual({ cancel: true })
    expect(await open(keeps.runId)).toEqual([`build`, `mac`, `test`])
    const names = async (pullRequestId: string) =>
      (await db.select({ name: pullRequestChecks.name }).from(pullRequestChecks).where(eq(pullRequestChecks.pullRequestId, pullRequestId))).map((row) => row.name).sort()
    expect([await names(oldPr), await names(newPr)]).toEqual([[], [`build`, `mac`, `test`]])
    const stateOf = async (id: string) => (await db.select({ state: pullRequests.checksState }).from(pullRequests).where(eq(pullRequests.id, id)))[0]!.state
    expect([await stateOf(oldPr), await stateOf(newPr)]).toEqual([`none`, `pending`])
    const commit = await db.select({ name: commitChecks.name, status: commitChecks.status }).from(commitChecks).where(and(eq(commitChecks.repositoryId, f.repositoryId), eq(commitChecks.sha, sha)))
    expect(commit.map((row) => `${row.name} ${row.status}`).sort()).toEqual([`build queued`, `mac queued`, `test queued`])

    // Another delivery of the same commit starts nothing; opening the PR again does.
    await db.update(pullRequests).set({ state: `open` }).where(eq(pullRequests.id, oldPr))
    expect(await start(oldPr)).toEqual({ started: false, reason: `exists` })
    const again = (await start(oldPr, { reopened: true })) as { started: boolean; runId: string }
    expect(again.started).toBe(true)
    expect(await start(oldPr, { reopened: true })).toEqual({ started: false, reason: `exists` })
  })

  it(`#EXP-3033: a run whose commit the same PR runs again gives way, required checks too`, async () => {
    const f = await fixture()
    await db.update(repositories).set({ ciConfig: { enabled: true, requiredChecks: [`build`] } }).where(eq(repositories.id, f.repositoryId))
    const [pr] = await db
      .insert(pullRequests)
      .values({ teamId: f.teamId, repositoryId: f.repositoryId, number: 22, url: `https://github.com/org/${f.slug}/pull/22`, title: `t`, head: `feat`, base: `main` })
      .returning({ id: pullRequests.id })
    const start = (more: object = {}) =>
      runs.startRun({ repositoryId: f.repositoryId, sha: `d8`.repeat(20), trigger: `pull_request`, ref: `feat`, base: `main`, pullRequestId: pr!.id, fork: false, file: PIPELINE, ...more }) as Promise<{ runId: string }>
    const open = async (runId: string) => (await jobsOf(runId)).filter((job) => job.status !== `completed`).map((job) => job.check).sort()
    const first = await start()
    // The newer run has two of the three checks: the third one's job stays.
    const second = await start({ rerunOf: first.runId, file: { ...PIPELINE, jobs: { build: PIPELINE.jobs.build, test: PIPELINE.jobs.test } } })
    await runs.cancelStaleJobs(new Date(), { teamId: f.teamId })
    expect(await open(first.runId)).toEqual([`mac`])
    expect(await open(second.runId)).toEqual([`build`, `test`])
    const rows = await db.select({ name: pullRequestChecks.name, status: pullRequestChecks.status }).from(pullRequestChecks).where(eq(pullRequestChecks.pullRequestId, pr!.id))
    expect(rows.map((row) => `${row.name} ${row.status}`).sort()).toEqual([`build queued`, `mac queued`, `test queued`])
  })

  // #FEED-307 follow-up: a retarget voids the green runs before it; the PR
  // gets its run again on the new base instead of waiting `checks` for ever.
  it(`a retargeted PR plans its pull_request run again, once`, async () => {
    const f = await fixture()
    const [pr] = await db
      .insert(pullRequests)
      .values({ teamId: f.teamId, repositoryId: f.repositoryId, number: 8, url: `https://github.com/org/${f.slug}/pull/8`, title: `t`, head: `feat`, base: `parent` })
      .returning({ id: pullRequests.id })
    const sha = `f`.repeat(40)
    const first = (await runs.startRun({ repositoryId: f.repositoryId, sha, trigger: `pull_request`, ref: `feat`, base: `parent`, pullRequestId: pr!.id, fork: false, file: PIPELINE })) as { runId: string }
    setForgeForTests(() =>
      partialForgeForTests({
        kind: `github`,
        requiredChecks: async () => [],
        reportStatus: async () => {},
        readFile: async () => JSON.stringify(PIPELINE),
        listFiles: async () => null,
      })
    )
    try {
      const { applyPullRequestBase } = await import(`@/lib/integrations/pr-sync`)
      const { drainCiTriggers } = await import(`@/lib/ci/triggers`)
      await applyPullRequestBase({ pullRequestId: pr!.id, base: `main` })
      await drainCiTriggers()
      const prRuns = async () =>
        db.select({ id: ciRuns.id, sha: ciRuns.sha, rerunOf: ciRuns.rerunOf }).from(ciRuns).where(eq(ciRuns.pullRequestId, pr!.id)).orderBy(asc(ciRuns.createdAt))
      const after = await prRuns()
      expect(after).toHaveLength(2)
      expect(after[1]).toMatchObject({ sha, rerunOf: first.runId })
      // A second write of the same base changes nothing; a run since the change is enough.
      await applyPullRequestBase({ pullRequestId: pr!.id, base: `main` })
      const { onPullRequestRetargeted } = await import(`@/lib/ci/triggers`)
      onPullRequestRetargeted({ pullRequestId: pr!.id })
      await drainCiTriggers()
      expect(await prRuns()).toHaveLength(2)
    } finally {
      setForgeForTests(() =>
        partialForgeForTests({
          kind: `github`,
          requiredChecks: async () => [],
          reportStatus: async () => {},
          readFile: async () => null,
          listFiles: async () => null,
        })
      )
    }
  })

  // #EXP-2192: a landed train's fast-forward pushes the very commit its
  // `merge_train` run tested: one run per landing, not two.
  it(`a push of a sha the train's run tested (green or running) plans no second run`, async () => {
    const f = await fixture()
    const file = { ...PIPELINE, on: { ...PIPELINE.on, merge_train: {} } }
    const push = (sha: string, pipeline: object = file) => runs.startRun({ repositoryId: f.repositoryId, sha, trigger: `push`, ref: `main`, file: pipeline })
    const train = (sha: string) => runs.startRun({ repositoryId: f.repositoryId, sha, trigger: `merge_train`, ref: `exp-train/t-${sha.slice(0, 4)}`, file })
    const tested = `a1`.repeat(20)
    expect((await train(tested)).started).toBe(true)
    // Still running: the push waits on it, no run of its own.
    expect(await push(tested)).toEqual({ started: false, reason: `exists` })
    const red = `b2`.repeat(20)
    const redRun = (await train(red)) as { runId: string }
    await db.update(ciRuns).set({ state: `failure` }).where(eq(ciRuns.id, redRun.runId))
    // A red train run proves nothing: the push runs.
    expect((await push(red)).started).toBe(true)
    // A push-only job (a deploy) the train never ran: the push runs.
    const deploy = `c3`.repeat(20)
    expect((await train(deploy)).started).toBe(true)
    const withDeploy = { ...file, jobs: { ...file.jobs, deploy: { runsOn: [`linux`], steps: [{ name: `deploy`, run: `true` }] } } }
    expect((await push(deploy, withDeploy)).started).toBe(true)
    const pushes = await db.select({ sha: ciRuns.sha }).from(ciRuns).where(and(eq(ciRuns.repositoryId, f.repositoryId), eq(ciRuns.trigger, `push`)))
    expect(pushes.map((row) => row.sha).sort()).toEqual([red, deploy].sort())
    // #EXP-2861: a job with secrets runs again after the landing where only the push gets them.
    const protect = (pullRequestSecrets: boolean) =>
      db.update(repositories).set({ provider: `ecode`, defaultBranch: `main`, ciConfig: { enabled: true, protectedDefaultBranch: true, pullRequestSecrets } }).where(eq(repositories.id, f.repositoryId))
    const plain = { ...file, jobs: { quick: { runsOn: [`linux`], steps: [{ name: `quick`, run: `true` }] } } } as Record<string, unknown>
    delete plain.secrets
    const landed = async (sha: string, pipeline: object) => {
      await runs.startRun({ repositoryId: f.repositoryId, sha, trigger: `merge_train`, ref: `exp-train/t-${sha.slice(0, 4)}`, file: pipeline })
      return (await push(sha, pipeline)).started
    }
    await protect(false)
    expect(await landed(`d4`.repeat(20), file)).toBe(true)
    expect(await landed(`e5`.repeat(20), plain)).toBe(false)
    await protect(true)
    expect(await landed(`f6`.repeat(20), file)).toBe(false)
  })

  it(`#EXP-2512: a runner's decline holds the queued job until a claim`, async () => {
    const f = await fixture()
    const started = await runs.startRun({ repositoryId: f.repositoryId, sha: `d`.repeat(40), trigger: `push`, ref: `main`, file: PIPELINE })
    const [build, test] = await jobsOf((started as { runId: string }).runId)
    const decline = (jobId: string, ok: boolean, message: string) =>
      runs.recordJobDecline({ deviceRowId: f.deviceRowId, payload: { jobId }, ok, message })
    // Not a decline, or a job not dispatched to this device: nothing held.
    expect(await decline(build.id, true, `Another runner has this job.`)).toBe(false)
    expect(await decline(test.id, true, `Paused: a game is running.`)).toBe(false)
    // An old build's text maps to its kind; the device's label rides along.
    expect(await decline(build.id, true, `Paused: a game is running.`)).toBe(true)
    const [held] = await db.select().from(ciJobs).where(eq(ciJobs.id, build.id))
    expect([held.heldReason, held.heldDeviceId, typeof held.heldBy]).toEqual([`game`, f.deviceRowId, `string`])
    // The claim clears it.
    expect(await runs.claimJob({ userId: f.userId, deviceId: f.deviceId, jobId: build.id })).not.toBeNull()
    const [claimed] = await db.select().from(ciJobs).where(eq(ciJobs.id, build.id))
    expect([claimed.heldReason, claimed.heldBy, claimed.heldDeviceId]).toEqual([null, null, null])
    // A claimed job is no longer queued: a late decline holds nothing.
    expect(await decline(build.id, true, `An update is waiting: this runner takes no new jobs.`)).toBe(false)
  })

  it(`plans, dispatches, claims, runs the chain and writes check rows`, async () => {
    const f = await fixture()
    const started = await runs.startRun({ repositoryId: f.repositoryId, sha: `a`.repeat(40), trigger: `push`, ref: `main`, file: PIPELINE })
    expect(started.started).toBe(true)
    const runId = (started as { runId: string }).runId
    const [build, test, mac] = await jobsOf(runId)
    expect([build.check, test.check, mac.check]).toEqual([`build`, `test`, `mac`])
    expect(test.needs).toEqual([build.id])

    // Only `build` is ready and labelled for the linux runner (one slot).
    const commands = await db.select().from(deviceCommands).where(eq(deviceCommands.deviceRowId, f.deviceRowId))
    expect(commands.map((c) => [c.kind, c.payload.jobId])).toEqual([[runs.CI_JOB_COMMAND, build.id]])
    // #EXP-2193: the runner's limits ride the payload (defaults for an older row).
    expect(commands[0].payload).toEqual({ jobId: build.id, memoryMaxMb: 8192, pauseWhenBusy: true })
    expect(JSON.stringify(commands[0].payload)).not.toContain(`TOKEN`)

    // A job not dispatched-and-ready cannot be claimed.
    expect(await runs.claimJob({ userId: f.userId, deviceId: f.deviceId, jobId: test.id })).toBeNull()
    const claimed = await runs.claimJob({ userId: f.userId, deviceId: f.deviceId, jobId: build.id })
    expect(claimed?.job.sha).toBe(`a`.repeat(40))
    expect(claimed?.job.secrets).toEqual([`TOKEN`])
    // CAS: a second claim loses.
    expect(await runs.claimJob({ userId: f.userId, deviceId: f.deviceId, jobId: build.id })).toBeNull()

    // Secrets: once, with the token, never again (a run of the protected default branch).
    const [before] = await db.select({ provider: repositories.provider, defaultBranch: repositories.defaultBranch }).from(repositories).where(eq(repositories.id, f.repositoryId))
    await db
      .update(repositories)
      .set({ provider: `ecode`, defaultBranch: `main`, ciConfig: { enabled: true, protectedDefaultBranch: true } })
      .where(eq(repositories.id, f.repositoryId))
    await setSecret({ teamId: f.teamId, repositoryId: f.repositoryId, name: `TOKEN`, value: `s3cret`, userId: f.userId })
    // The event names the device that runs the job, whichever it was offered to.
    await db.update(ciJobs).set({ dispatchedDeviceId: null }).where(eq(ciJobs.id, build.id))
    expect(await takeJobSecrets({ jobId: build.id, token: `expci_wrong-token-value`, repositoryId: f.repositoryId })).toBeNull()
    expect(await takeJobSecrets({ jobId: build.id, token: claimed!.token, repositoryId: f.repositoryId })).toEqual({
      values: { TOKEN: `s3cret` },
      withheld: [],
      notice: null,
    })
    expect(await takeJobSecrets({ jobId: build.id, token: claimed!.token, repositoryId: f.repositoryId })).toBeNull()
    // #EXP-2861: one event per fetch (a replay writes none), names and ids only.
    const taken = await db.select().from(events).where(and(eq(events.teamId, f.teamId), eq(events.name, `ci.secrets_taken`)))
    expect(taken.map((e) => e.payload)).toEqual([
      { repositoryId: f.repositoryId, runId, jobId: build.id, deviceId: f.deviceRowId, trigger: `push`, names: [`TOKEN`] },
    ])
    expect(JSON.stringify(taken)).not.toContain(`s3cret`)
    await db.update(repositories).set({ ...before!, ciConfig: { enabled: true } }).where(eq(repositories.id, f.repositoryId))

    expect(await runs.beatJob({ jobId: build.id, token: claimed!.token })).toEqual({ cancel: false })
    let [check] = await db
      .select()
      .from(commitChecks)
      .where(and(eq(commitChecks.repositoryId, f.repositoryId), eq(commitChecks.name, `build`)))
    expect(check.status).toBe(`in_progress`)
    expect(check.detailsUrl).toContain(`/t/${f.slug}/ci/${runId}`)

    expect(await runs.finishJob({ jobId: build.id, token: claimed!.token, conclusion: `success` })).toEqual({ ok: true })
    ;[check] = await db
      .select()
      .from(commitChecks)
      .where(and(eq(commitChecks.repositoryId, f.repositoryId), eq(commitChecks.name, `build`)))
    expect([check.status, check.conclusion]).toEqual([`completed`, `success`])
    // The finish freed the slot: `test` is dispatched next.
    const next = await db.select().from(deviceCommands).where(eq(deviceCommands.deviceRowId, f.deviceRowId))
    expect(next.map((c) => c.payload.jobId)).toContain(test.id)

    // A failed `test` fails the run; `mac` (no runner) stays queued → pending.
    const claimedTest = await runs.claimJob({ userId: f.userId, deviceId: f.deviceId, jobId: test.id })
    await runs.finishJob({ jobId: test.id, token: claimedTest!.token, conclusion: `failure` })
    const [run] = await db.select().from(ciRuns).where(eq(ciRuns.id, runId))
    expect(run.state).toBe(`failure`)
    expect(run.conclusion).toBe(`failure`)

    // Cancel completes the rest.
    await runs.cancelRun(runId)
    const after = await jobsOf(runId)
    expect(after.map((j) => [j.check, j.conclusion])).toEqual([
      [`build`, `success`],
      [`test`, `failure`],
      [`mac`, `cancelled`],
    ])
    // #EXP-2724: a real failure stays `failure` beside a cancelled job; the
    // on-demand reads answer from the database, not the synced shape.
    const [done] = await db.select().from(ciRuns).where(eq(ciRuns.id, runId))
    expect(done.conclusion).toBe(`failure`)
    const { runJobs, repoCheckNames } = await import(`@/lib/ci/run-reads`)
    const read = await runJobs(runId)
    expect(read.map((job) => [job.check, job.conclusion])).toEqual([
      [`build`, `success`],
      [`test`, `failure`],
      [`mac`, `cancelled`],
    ])
    expect(read[0]).not.toHaveProperty(`spec`)
    expect(typeof read[0]!.queuedAt).toBe(`string`)
    expect(await repoCheckNames(done.repositoryId)).toEqual([`build`, `mac`, `test`])
  })

  it(`a killed runner's job is re-queued once, then fails (runner_lost); a hung one times out`, async () => {
    const f = await fixture()
    const started = await runs.startRun({ repositoryId: f.repositoryId, sha: `b`.repeat(40), trigger: `push`, ref: `main`, file: PIPELINE })
    const runId = (started as { runId: string }).runId
    const [build] = await jobsOf(runId)
    const claimed = await runs.claimJob({ userId: f.userId, deviceId: f.deviceId, jobId: build.id })
    expect(claimed).not.toBeNull()
    // The runner goes silent: no device heartbeat, no job beat.
    const past = new Date(Date.now() - 10 * 60_000)
    await db.update(devices).set({ lastSeenAt: past }).where(eq(devices.id, f.deviceRowId))
    await db.update(ciJobs).set({ lastBeatAt: past }).where(eq(ciJobs.id, build.id))
    await runs.ciTick(new Date(), { teamId: f.teamId })
    // #EXP-2193: the first loss hands it back: queued, no runner, a dead token.
    const [requeued] = await db.select().from(ciJobs).where(eq(ciJobs.id, build.id))
    expect([requeued.status, requeued.runnerDeviceId, requeued.jobTokenHash, requeued.logKey]).toEqual([`queued`, null, null, null])
    expect(requeued.requeuedAt).not.toBeNull()
    expect(await runs.beatJob({ jobId: build.id, token: claimed!.token })).toEqual({ cancel: true })
    // The runner comes back and claims it afresh (a new token); then it is lost again.
    await db.update(devices).set({ lastSeenAt: new Date() }).where(eq(devices.id, f.deviceRowId))
    const again = await runs.claimJob({ userId: f.userId, deviceId: f.deviceId, jobId: build.id })
    expect(again).not.toBeNull()
    expect(again!.token).not.toBe(claimed!.token)
    await db.update(devices).set({ lastSeenAt: past }).where(eq(devices.id, f.deviceRowId))
    await db.update(ciJobs).set({ lastBeatAt: past }).where(eq(ciJobs.id, build.id))
    await runs.ciTick(new Date(), { teamId: f.teamId })
    const [lost] = await db.select().from(ciJobs).where(eq(ciJobs.id, build.id))
    expect([lost.status, lost.conclusion, lost.reason]).toEqual([`completed`, `failure`, `runner_lost`])
    // Its dependent is skipped by the chain; the run is red.
    const [, test] = await jobsOf(runId)
    expect([test.conclusion, test.reason]).toEqual([`skipped`, `needs`])
    expect(await runs.beatJob({ jobId: build.id, token: again!.token })).toEqual({ cancel: true })

    // A second run: a job past its timeout is killed as timed_out.
    await db.update(devices).set({ lastSeenAt: new Date() }).where(eq(devices.id, f.deviceRowId))
    const second = await runs.startRun({ repositoryId: f.repositoryId, sha: `c`.repeat(40), trigger: `push`, ref: `main`, file: PIPELINE })
    const [build2] = await jobsOf((second as { runId: string }).runId)
    await runs.claimJob({ userId: f.userId, deviceId: f.deviceId, jobId: build2.id })
    // The clock checks timeouts before lost runners: timed_out wins.
    await runs.ciTick(new Date(Date.now() + 61 * 60_000), { teamId: f.teamId })
    const [timedOut] = await db.select().from(ciJobs).where(eq(ciJobs.id, build2.id))
    expect([timedOut.conclusion, timedOut.reason]).toEqual([`timed_out`, null])
  })

  it(`#EXP-2377: a job its restarted runner no longer runs is re-queued, though the device is online`, async () => {
    const f = await fixture()
    const started = await runs.startRun({ repositoryId: f.repositoryId, sha: `5a`.repeat(20), trigger: `push`, ref: `main`, file: PIPELINE })
    const [build] = await jobsOf((started as { runId: string }).runId)
    expect(await runs.claimJob({ userId: f.userId, deviceId: f.deviceId, jobId: build.id })).not.toBeNull()
    // A live job that prints nothing for 15 minutes (a cargo link): its runner
    // still beats it every 15 s (the step loop polls `cancelled()` every 250 ms,
    // output or not), so it stays running.
    await db.update(devices).set({ lastSeenAt: new Date() }).where(eq(devices.id, f.deviceRowId))
    await db.update(ciJobs).set({ startedAt: new Date(Date.now() - 15 * 60_000), lastBeatAt: new Date(Date.now() - 15_000) }).where(eq(ciJobs.id, build.id))
    await runs.ciTick(new Date(), { teamId: f.teamId })
    const [live] = await db.select().from(ciJobs).where(eq(ciJobs.id, build.id))
    expect([live.status, live.logBytes]).toEqual([`in_progress`, 0])
    // The daemon died mid-job and came back: the device is seen, the job never beats again.
    await db.update(ciJobs).set({ lastBeatAt: new Date(Date.now() - runs.JOB_SILENT_MS + 60_000) }).where(eq(ciJobs.id, build.id))
    await runs.ciTick(new Date(), { teamId: f.teamId })
    expect((await db.select().from(ciJobs).where(eq(ciJobs.id, build.id)))[0]!.status).toBe(`in_progress`)
    await db.update(ciJobs).set({ lastBeatAt: new Date(Date.now() - runs.JOB_SILENT_MS - 60_000) }).where(eq(ciJobs.id, build.id))
    await runs.ciTick(new Date(), { teamId: f.teamId })
    const [requeued] = await db.select().from(ciJobs).where(eq(ciJobs.id, build.id))
    expect([requeued.status, requeued.runnerDeviceId, requeued.requeuedAt !== null]).toEqual([`queued`, null, true])
    // A second silence fails it, with its real runner kept.
    expect(await runs.claimJob({ userId: f.userId, deviceId: f.deviceId, jobId: build.id })).not.toBeNull()
    await db.update(ciJobs).set({ lastBeatAt: new Date(Date.now() - runs.JOB_SILENT_MS - 60_000) }).where(eq(ciJobs.id, build.id))
    await runs.ciTick(new Date(), { teamId: f.teamId })
    const [lost] = await db.select().from(ciJobs).where(eq(ciJobs.id, build.id))
    expect([lost.status, lost.reason, lost.runnerDeviceId]).toEqual([`completed`, `runner_lost`, f.deviceRowId])
  })

  it(`ci.release: a quitting runner hands its job back at once, every time (#EXP-2193, #EXP-2377)`, async () => {
    const f = await fixture()
    const started = await runs.startRun({ repositoryId: f.repositoryId, sha: `9`.repeat(40), trigger: `push`, ref: `main`, file: PIPELINE })
    const [build] = await jobsOf((started as { runId: string }).runId)
    const first = await runs.claimJob({ userId: f.userId, deviceId: f.deviceId, jobId: build.id })
    expect(await runs.releaseJob({ jobId: build.id, token: `expci_wrong-token-value` })).toEqual({ requeued: false })
    expect(await runs.releaseJob({ jobId: build.id, token: first!.token })).toEqual({ requeued: true })
    const [back] = await db.select().from(ciJobs).where(eq(ciJobs.id, build.id))
    expect([back.status, back.runnerDeviceId, back.conclusion]).toEqual([`queued`, null, null])
    // The old token is dead; the job is dispatched again right away.
    expect(await runs.releaseJob({ jobId: build.id, token: first!.token })).toEqual({ requeued: false })
    const dispatched = await db.select().from(deviceCommands).where(eq(deviceCommands.deviceRowId, f.deviceRowId))
    expect(dispatched.filter((c) => c.payload.jobId === build.id).length).toBeGreaterThan(0)
    const second = await runs.claimJob({ userId: f.userId, deviceId: f.deviceId, jobId: build.id })
    expect(second).not.toBeNull()
    // #EXP-2377: the app closed a second time loses nothing either.
    expect(await runs.releaseJob({ jobId: build.id, token: second!.token })).toEqual({ requeued: true })
    const [again] = await db.select().from(ciJobs).where(eq(ciJobs.id, build.id))
    expect([again.status, again.runnerDeviceId, again.conclusion]).toEqual([`queued`, null, null])
  })

  it(`#EXP-2377: a repository's maxRunning caps its jobs over every runner`, async () => {
    const f = await fixture()
    await db.update(devices).set({ lastSeenAt: new Date(), runner: { enabled: true, labels: [], slots: 2, timeoutMin: 60 } }).where(eq(devices.id, f.deviceRowId))
    await db.update(repositories).set({ ciConfig: { enabled: true, maxRunning: 1 } }).where(eq(repositories.id, f.repositoryId))
    const one = { ...PIPELINE, jobs: { build: PIPELINE.jobs.build } }
    const a = await runs.startRun({ repositoryId: f.repositoryId, sha: `e1`.repeat(20), trigger: `push`, ref: `main`, file: one })
    const b = await runs.startRun({ repositoryId: f.repositoryId, sha: `e2`.repeat(20), trigger: `push`, ref: `main`, file: one })
    const [jobA] = await jobsOf((a as { runId: string }).runId)
    const [jobB] = await jobsOf((b as { runId: string }).runId)
    // Two free slots, one place: only one job is dispatched.
    const dispatchedTo = async () =>
      (await db.select().from(ciJobs).where(inArray(ciJobs.id, [jobA.id, jobB.id]))).filter((job) => job.dispatchedDeviceId !== null).length
    await runs.dispatchQueued({ teamId: f.teamId })
    expect(await dispatchedTo()).toBe(1)
    // A claim past the cap is refused, whichever job it names.
    expect(await runs.claimJob({ userId: f.userId, deviceId: f.deviceId, jobId: jobA.id })).not.toBeNull()
    expect(await runs.claimJob({ userId: f.userId, deviceId: f.deviceId, jobId: jobB.id })).toBeNull()
    // No cap: the second job runs beside the first.
    await db.update(repositories).set({ ciConfig: { enabled: true } }).where(eq(repositories.id, f.repositoryId))
    expect(await runs.claimJob({ userId: f.userId, deviceId: f.deviceId, jobId: jobB.id })).not.toBeNull()
    expect([runs.repoMaxRunning({ maxRunning: 0 }), runs.repoMaxRunning({ maxRunning: 2 }), runs.repoMaxRunning({})]).toEqual([null, 2, null])
  })

  it(`#EXP-2377: two slots keep one free of long optional jobs; a train's jobs go first`, async () => {
    const f = await fixture()
    await db.update(devices).set({ lastSeenAt: new Date(), runner: { enabled: true, labels: [], slots: 2, timeoutMin: 120 } }).where(eq(devices.id, f.deviceRowId))
    await db.update(repositories).set({ ciConfig: { enabled: true, requiredChecks: [`required-long`] } }).where(eq(repositories.id, f.repositoryId))
    const job = (timeoutMin: number) => ({ runsOn: [`linux`], timeoutMin, steps: [{ name: `s`, run: `true` }] })
    const file = { ...PIPELINE, on: { ...PIPELINE.on, merge_train: {} }, jobs: { desktop: job(90), quick: job(5) } }
    const push = (sha: string, pipeline: object = file) => runs.startRun({ repositoryId: f.repositoryId, sha, trigger: `push`, ref: `main`, file: pipeline }) as Promise<{ runId: string }>
    const dispatchedChecks = async () =>
      (await db.select({ check: ciJobs.check, runId: ciJobs.runId }).from(ciJobs).innerJoin(ciRuns, eq(ciRuns.id, ciJobs.runId)).where(and(eq(ciRuns.repositoryId, f.repositoryId), sql`${ciJobs.dispatchedDeviceId} IS NOT NULL`)))
    // Two runs, each with a 90-minute optional job and a short one: one long job and one short.
    const a = await push(`a7`.repeat(20))
    const b = await push(`b7`.repeat(20))
    await runs.dispatchQueued({ teamId: f.teamId })
    const first = await dispatchedChecks()
    expect(first.length).toBe(2)
    expect(first.filter((row) => row.check === `desktop`).length).toBe(1)
    // A long optional job already runs: the other waits, a required long job is never held back.
    await db.update(ciJobs).set({ dispatchedDeviceId: null, dispatchedAt: null }).where(inArray(ciJobs.runId, [a.runId, b.runId]))
    await db.update(ciJobs).set({ status: `completed`, conclusion: `success`, completedAt: new Date() }).where(and(inArray(ciJobs.runId, [a.runId, b.runId]), eq(ciJobs.check, `quick`)))
    const required = { ...file, jobs: { 'required-long': job(90) } }
    await push(`c7`.repeat(20), required)
    await runs.dispatchQueued({ teamId: f.teamId })
    const second = await dispatchedChecks()
    expect(second.map((row) => row.check).sort()).toEqual([`desktop`, `required-long`])
    // A train's job is handed out before an older single run's.
    await db.update(ciJobs).set({ status: `completed`, conclusion: `success`, completedAt: new Date(), dispatchedDeviceId: null }).where(sql`${ciJobs.runId} IN (SELECT id FROM ci_runs WHERE repository_id = ${f.repositoryId})`)
    const older = await push(`d7`.repeat(20), { ...file, jobs: { quick: job(5) } })
    const train = (await runs.startRun({ repositoryId: f.repositoryId, sha: `e7`.repeat(20), trigger: `merge_train`, ref: `exp-train/t-e7`, file: { ...file, jobs: { slow: job(9) } } })) as { runId: string }
    await db.update(devices).set({ runner: { enabled: true, labels: [], slots: 1, timeoutMin: 120 } }).where(eq(devices.id, f.deviceRowId))
    await db.update(ciJobs).set({ dispatchedDeviceId: null, dispatchedAt: null }).where(inArray(ciJobs.runId, [older.runId, train.runId]))
    await runs.dispatchQueued({ teamId: f.teamId })
    const third = (await dispatchedChecks()).filter((row) => row.runId === older.runId || row.runId === train.runId)
    expect(third.map((row) => row.runId)).toEqual([train.runId])
  })

  it(`a light slot takes only short named checks, beside the full slots, and the claim counts the same`, async () => {
    const f = await fixture()
    const setRunner = (lightSlots?: number) =>
      db.update(devices).set({ lastSeenAt: new Date(), runner: { enabled: true, labels: [], slots: 1, timeoutMin: 120, memoryMaxMb: 8192, ...(lightSlots ? { lightSlots } : {}) } }).where(eq(devices.id, f.deviceRowId))
    await setRunner()
    await db.update(repositories).set({ ciConfig: { enabled: true, requiredChecks: [`build`], lightChecks: [`drift`, `grown`] } }).where(eq(repositories.id, f.repositoryId))
    const job = (timeoutMin: number) => ({ runsOn: [`linux`], timeoutMin, steps: [{ name: `s`, run: `true` }] })
    const push = (sha: string, checks: string[]) =>
      runs.startRun({ repositoryId: f.repositoryId, sha, trigger: `push`, ref: `main`, file: { ...PIPELINE, jobs: Object.fromEntries(checks.map((check) => [check, job(20)])) } }) as Promise<{ runId: string }>
    // History: `drift` and `short` ran 6 s, `grown` once took 3 min.
    const past = await push(`a9`.repeat(20), [`drift`, `short`, `grown`])
    const at = new Date(Date.now() - 60_000)
    for (const [check, ms] of [[`drift`, 6_000], [`short`, 6_000], [`grown`, 180_000]] as const) {
      await db.update(ciJobs).set({ status: `completed`, conclusion: `success`, startedAt: new Date(at.getTime() - ms), completedAt: at, dispatchedDeviceId: null, dispatchedAt: null }).where(and(eq(ciJobs.runId, past.runId), eq(ciJobs.check, check)))
    }
    const live = await push(`b9`.repeat(20), [`build`, `drift`, `short`, `grown`])
    const jobs = Object.fromEntries((await jobsOf(live.runId)).map((row) => [row.check, row.id]))
    const handed = async () => (await jobsOf(live.runId)).filter((row) => row.dispatchedDeviceId && row.status !== `completed`).map((row) => row.check).sort()
    const claim = (check: string) => runs.claimJob({ userId: f.userId, deviceId: f.deviceId, jobId: jobs[check]! })
    // One slot, no light one: the required job alone.
    await runs.dispatchQueued({ teamId: f.teamId })
    expect(await handed()).toEqual([`build`])
    expect(await claim(`build`)).not.toBeNull()
    expect(await claim(`drift`)).toBeNull()
    // A light slot: only the named check that is short joins it, with the smaller cap.
    await setRunner(1)
    await runs.dispatchQueued({ teamId: f.teamId })
    expect(await handed()).toEqual([`build`, `drift`])
    const caps = await db.select({ payload: deviceCommands.payload }).from(deviceCommands).where(eq(deviceCommands.deviceRowId, f.deviceRowId))
    const capOf = (check: string) => caps.map((row) => row.payload as { jobId?: string; memoryMaxMb?: number }).find((row) => row.jobId === jobs[check])?.memoryMaxMb
    expect([capOf(`build`), capOf(`drift`)]).toEqual([8192, 4096])
    expect(await claim(`short`)).toBeNull()
    expect(await claim(`grown`)).toBeNull()
    expect(await claim(`drift`)).not.toBeNull()
    // Both places taken: nothing more. The full slot free again: it takes a job that is not light.
    await runs.dispatchQueued({ teamId: f.teamId })
    expect(await handed()).toEqual([`build`, `drift`])
    await db.update(ciJobs).set({ status: `completed`, conclusion: `success`, completedAt: new Date() }).where(eq(ciJobs.id, jobs.build!))
    await runs.dispatchQueued({ teamId: f.teamId })
    expect((await handed()).length).toBe(2)
    expect(await handed()).toContain(`drift`)
  })

  it(`#EXP-2824: a finished train's unfinished jobs stop; a merged PR's optional ones do, its required ones not`, async () => {
    const f = await fixture()
    await db.update(repositories).set({ ciConfig: { enabled: true, requiredChecks: [`build`] } }).where(eq(repositories.id, f.repositoryId))
    const file = { ...PIPELINE, on: { ...PIPELINE.on, merge_train: {} } }
    const [train] = await db
      .insert(mergeTrains)
      .values({ teamId: f.teamId, repositoryId: f.repositoryId, base: `main`, units: [], state: `testing` })
      .returning({ id: mergeTrains.id })
    const trainRun = (await runs.startRun({ repositoryId: f.repositoryId, sha: `a8`.repeat(20), trigger: `merge_train`, ref: `exp-train/${train!.id}`, file })) as { runId: string }
    const [pr] = await db
      .insert(pullRequests)
      .values({ teamId: f.teamId, repositoryId: f.repositoryId, number: 9, url: `https://github.com/org/${f.slug}/pull/9`, title: `t`, head: `feat`, base: `main` })
      .returning({ id: pullRequests.id })
    const prRun = (await runs.startRun({ repositoryId: f.repositoryId, sha: `b8`.repeat(20), trigger: `pull_request`, ref: `feat`, base: `main`, pullRequestId: pr!.id, fork: false, file })) as { runId: string }
    const open = async (runId: string) => (await jobsOf(runId)).filter((job) => job.status !== `completed`).map((job) => job.check).sort()
    // A live train and an open PR: nothing stops. (The sweep is global, so
    // the test reads its own runs, never the count: other files run beside it.)
    await runs.cancelStaleJobs(new Date(), { teamId: f.teamId })
    expect(await open(trainRun.runId)).toEqual([`build`, `mac`, `test`])
    expect(await open(prRun.runId)).toEqual([`build`, `mac`, `test`])
    // The train finished: all of its run's jobs stop, required or not.
    await db.update(mergeTrains).set({ state: `landed`, finishedAt: new Date() }).where(eq(mergeTrains.id, train!.id))
    await runs.cancelStaleJobs(new Date(), { teamId: f.teamId })
    expect(await open(trainRun.runId)).toEqual([])
    expect(await open(prRun.runId)).toEqual([`build`, `mac`, `test`])
    // The PR merged: its optional jobs stop, the required `build` stays; their check rows go.
    await db.update(pullRequests).set({ state: `merged` }).where(eq(pullRequests.id, pr!.id))
    await runs.cancelStaleJobs(new Date(), { teamId: f.teamId })
    expect(await open(prRun.runId)).toEqual([`build`])
    const rows = await db.select({ name: pullRequestChecks.name }).from(pullRequestChecks).where(eq(pullRequestChecks.pullRequestId, pr!.id))
    expect(rows.map((row) => row.name).sort()).toEqual([`build`])
  })

  it(`#EXP-2377: one quick run never makes a long optional job short; a train's optional job waits for every required one`, async () => {
    const f = await fixture()
    await db.update(devices).set({ lastSeenAt: new Date(), runner: { enabled: true, labels: [], slots: 2, timeoutMin: 120 } }).where(eq(devices.id, f.deviceRowId))
    await db.update(repositories).set({ ciConfig: { enabled: true, requiredChecks: [`gate`] } }).where(eq(repositories.id, f.repositoryId))
    const job = (timeoutMin: number) => ({ runsOn: [`linux`], timeoutMin, steps: [{ name: `s`, run: `true` }] })
    const file = { ...PIPELINE, on: { ...PIPELINE.on, merge_train: {} }, jobs: { touched: job(90) } }
    const start = (sha: string, trigger: `push` | `merge_train` = `push`, pipeline: object = file) =>
      runs.startRun({ repositoryId: f.repositoryId, sha, trigger, ref: trigger === `push` ? `main` : `exp-train/t-${sha.slice(0, 4)}`, file: pipeline }) as Promise<{ runId: string }>
    const finish = async (runId: string, ms: number, at: Date) =>
      db.update(ciJobs).set({ status: `completed`, conclusion: `success`, startedAt: new Date(at.getTime() - ms), completedAt: at, dispatchedDeviceId: null }).where(eq(ciJobs.runId, runId))
    // History: a 30-minute run, then a 5-second one (no crate touched).
    const long = await start(`a8`.repeat(20))
    await finish(long.runId, 30 * 60_000, new Date(Date.now() - 120_000))
    const quick = await start(`b8`.repeat(20))
    await finish(quick.runId, 5_000, new Date(Date.now() - 60_000))
    // Two queued `touched` jobs on a two-slot runner: still only one runs.
    const c = await start(`c8`.repeat(20))
    const d = await start(`d8`.repeat(20), `merge_train`)
    await runs.dispatchQueued({ teamId: f.teamId })
    const handed = async (runIds: string[]) =>
      (await db.select({ check: ciJobs.check, runId: ciJobs.runId }).from(ciJobs).where(and(inArray(ciJobs.runId, runIds), sql`${ciJobs.dispatchedDeviceId} IS NOT NULL`)))
    expect((await handed([c.runId, d.runId])).length).toBe(1)
    // One slot: a single PR's required job goes before a train's optional one.
    await db.update(ciJobs).set({ dispatchedDeviceId: null, dispatchedAt: null }).where(inArray(ciJobs.runId, [c.runId, d.runId]))
    await db.update(ciJobs).set({ status: `completed`, conclusion: `cancelled`, completedAt: new Date() }).where(eq(ciJobs.runId, c.runId))
    await db.update(devices).set({ runner: { enabled: true, labels: [], slots: 1, timeoutMin: 120 } }).where(eq(devices.id, f.deviceRowId))
    const pr = await start(`e8`.repeat(20), `push`, { ...file, jobs: { gate: job(30) } })
    await runs.dispatchQueued({ teamId: f.teamId })
    expect((await handed([d.runId, pr.runId])).map((row) => row.check)).toEqual([`gate`])
    expect([runs.claimRank(true, true), runs.claimRank(true, false), runs.claimRank(false, true), runs.claimRank(false, false)]).toEqual([0, 1, 2, 3])
  })

  it(`#EXP-2377: a run's required job goes before another run's, though its own optional one is shorter`, async () => {
    const f = await fixture()
    await db.update(repositories).set({ ciConfig: { enabled: true, requiredChecks: [`gate`, `other`] } }).where(eq(repositories.id, f.repositoryId))
    const job = (timeoutMin: number) => ({ runsOn: [`linux`], timeoutMin, steps: [{ name: `s`, run: `true` }] })
    const start = (sha: string, jobs: object) =>
      runs.startRun({ repositoryId: f.repositoryId, sha, trigger: `push`, ref: `main`, file: { ...PIPELINE, jobs } }) as Promise<{ runId: string }>
    const first = await start(`a9`.repeat(20), { quick: job(5), gate: job(20) })
    await db.update(ciJobs).set({ dispatchedDeviceId: null, dispatchedAt: null }).where(eq(ciJobs.runId, first.runId))
    // Longer than `gate`: it only won while `quick` stood in line for its run.
    const second = await start(`b9`.repeat(20), { other: job(30) })
    await db.update(ciJobs).set({ dispatchedDeviceId: null, dispatchedAt: null }).where(inArray(ciJobs.runId, [first.runId, second.runId]))
    await db.update(devices).set({ lastSeenAt: new Date(), runner: { enabled: true, labels: [], slots: 1, timeoutMin: 120 } }).where(eq(devices.id, f.deviceRowId))
    await runs.dispatchQueued({ teamId: f.teamId })
    const handed = await db.select({ check: ciJobs.check }).from(ciJobs).where(and(inArray(ciJobs.runId, [first.runId, second.runId]), sql`${ciJobs.dispatchedDeviceId} IS NOT NULL`))
    expect(handed.map((row) => row.check)).toEqual([`gate`])
  })

  it(`#EXP-2994: a pull request an owner put first gets the next free slot, before merge trains, until its checks passed`, async () => {
    const f = await fixture()
    const { setChecksFirst, checksFirst } = await import(`@/lib/ci/first`)
    await db.update(devices).set({ lastSeenAt: new Date(), runner: { enabled: true, labels: [], slots: 1, timeoutMin: 120 } }).where(eq(devices.id, f.deviceRowId))
    await db.update(repositories).set({ ciConfig: { enabled: true, requiredChecks: [`gate`] } }).where(eq(repositories.id, f.repositoryId))
    const [pr] = await db
      .insert(pullRequests)
      .values({ teamId: f.teamId, repositoryId: f.repositoryId, number: 727, url: `https://github.com/org/${f.slug}/pull/727`, title: `t`, head: `feat`, base: `main` })
      .returning({ id: pullRequests.id })
    const job = (timeoutMin: number) => ({ runsOn: [`linux`], timeoutMin, steps: [{ name: `s`, run: `true` }] })
    const file = { ...PIPELINE, on: { ...PIPELINE.on, merge_train: {}, pull_request: {} } }
    const start = async (sha: string, trigger: `push` | `merge_train` | `pull_request`, jobs: object) =>
      ((await runs.startRun({
        repositoryId: f.repositoryId,
        sha: sha.repeat(20),
        trigger,
        ref: trigger === `merge_train` ? `exp-train/${sha}` : `main`,
        file: { ...file, jobs },
        ...(trigger === `pull_request` ? { pullRequestId: pr!.id, base: `main` } : {}),
      })) as { runId: string }).runId
    const all: string[] = []
    const holds = async () =>
      db.select({ id: ciJobs.id, runId: ciJobs.runId, check: ciJobs.check }).from(ciJobs).where(and(inArray(ciJobs.runId, all), eq(ciJobs.status, `queued`), sql`${ciJobs.dispatchedDeviceId} IS NOT NULL`))
    /** The job that holds the slot runs and ends, as its runner reports it. */
    const end = async (conclusion = `success`) => {
      const [held] = await holds()
      const claimed = await runs.claimJob({ userId: f.userId, deviceId: f.deviceId, jobId: held!.id })
      await runs.finishJob({ jobId: held!.id, token: claimed!.token, conclusion })
    }
    const busy = await start(`a1`, `push`, { gate: job(5) })
    all.push(busy)
    const train = await start(`b1`, `merge_train`, { gate: job(5) })
    // A long optional one: last of all, were it not put first.
    const mine = await start(`c1`, `pull_request`, { slow: job(90), slower: job(100) })
    all.push(train, mine)
    expect(await setChecksFirst(pr!.id, true, f.userId)).toEqual({ refused: null })
    expect(await checksFirst(pr!.id)).toMatchObject({ by: f.slug })
    // What holds the slot is left alone; the next one is the pull request's.
    expect((await holds()).map((row) => row.runId)).toEqual([busy])
    await end()
    expect(await holds()).toMatchObject([{ runId: mine, check: `slow` }])
    // A red check and a push keep its place.
    await end(`failure`)
    expect(await holds()).toMatchObject([{ runId: mine, check: `slower` }])
    const pushed = await start(`d1`, `pull_request`, { slow: job(90) })
    all.push(pushed)
    if ((await holds())[0]?.runId === mine) await end()
    expect(await checksFirst(pr!.id)).not.toBeNull()
    expect(await holds()).toMatchObject([{ runId: pushed }])
    // Passed: it stops going first and the train is next.
    await end()
    expect(await checksFirst(pr!.id)).toBeNull()
    expect(await holds()).toMatchObject([{ runId: train }])
    // Nothing of a merged one waits.
    await db.update(pullRequests).set({ state: `merged` }).where(eq(pullRequests.id, pr!.id))
    expect((await setChecksFirst(pr!.id, true, f.userId)).refused).toContain(`#727 is not open`)
    expect(runs.claimRank(false, false, false, Date.now())).toBeLessThan(0)
    expect(runs.claimRank(false, false, false, 1)).toBeLessThan(runs.claimRank(false, false, false, 2))
  })

  it(`#EXP-2994: two long optional jobs run at once when one is put first`, async () => {
    const f = await fixture()
    const { setChecksFirst } = await import(`@/lib/ci/first`)
    await db.update(devices).set({ lastSeenAt: new Date(), runner: { enabled: true, labels: [], slots: 2, timeoutMin: 120 } }).where(eq(devices.id, f.deviceRowId))
    await db.update(repositories).set({ ciConfig: { enabled: true, requiredChecks: [`gate`] } }).where(eq(repositories.id, f.repositoryId))
    const [pr] = await db
      .insert(pullRequests)
      .values({ teamId: f.teamId, repositoryId: f.repositoryId, number: 1, url: `https://github.com/org/${f.slug}/pull/1`, title: `t`, head: `feat`, base: `main` })
      .returning({ id: pullRequests.id })
    const jobs = { touched: { runsOn: [`linux`], timeoutMin: 90, steps: [{ name: `s`, run: `true` }] } }
    const file = { ...PIPELINE, on: { ...PIPELINE.on, pull_request: {} }, jobs }
    const other = (await runs.startRun({ repositoryId: f.repositoryId, sha: `a2`.repeat(20), trigger: `push`, ref: `main`, file })) as { runId: string }
    const mine = (await runs.startRun({ repositoryId: f.repositoryId, sha: `b2`.repeat(20), trigger: `pull_request`, ref: `feat`, base: `main`, pullRequestId: pr!.id, file })) as { runId: string }
    const handed = async () => (await db.select({ runId: ciJobs.runId }).from(ciJobs).where(and(inArray(ciJobs.runId, [other.runId, mine.runId]), sql`${ciJobs.dispatchedDeviceId} IS NOT NULL`))).map((row) => row.runId)
    expect(await handed()).toEqual([other.runId])
    await setChecksFirst(pr!.id, true, f.userId)
    expect((await handed()).sort()).toEqual([other.runId, mine.runId].sort())
  })

  it(`#EXP-2994: a stopped run reads cancelled, its pull request's checks wait, and a re-run brings every job back`, async () => {
    const f = await fixture()
    const [pr] = await db
      .insert(pullRequests)
      .values({ teamId: f.teamId, repositoryId: f.repositoryId, number: 2, url: `https://github.com/org/${f.slug}/pull/2`, title: `t`, head: `feat`, base: `main` })
      .returning({ id: pullRequests.id })
    const job = (needs: string[] = []) => ({ runsOn: [`linux`], needs, steps: [{ name: `s`, run: `true` }] })
    const file = { ...PIPELINE, on: { ...PIPELINE.on, pull_request: {} }, jobs: { build: job(), test: job([`build`]) } }
    const { runId } = (await runs.startRun({ repositoryId: f.repositoryId, sha: `c2`.repeat(20), trigger: `pull_request`, ref: `feat`, base: `main`, pullRequestId: pr!.id, file })) as { runId: string }
    await runs.cancelRun(runId)
    const [run] = await db.select({ conclusion: ciRuns.conclusion }).from(ciRuns).where(eq(ciRuns.id, runId))
    expect(run!.conclusion).toBe(`cancelled`)
    const [state] = await db.select({ checks: pullRequests.checksState }).from(pullRequests).where(eq(pullRequests.id, pr!.id))
    expect(state!.checks).toBe(`pending`)
    const again = await runs.rerunRun({ runId, failedOnly: true, userId: f.userId })
    expect((await jobsOf(again)).map((row) => [row.check, row.status])).toEqual([[`build`, `queued`], [`test`, `queued`]])
    // One skipped because the job it needs failed comes back with it.
    await db.update(ciJobs).set({ status: `completed`, conclusion: `failure`, completedAt: new Date() }).where(and(eq(ciJobs.runId, again), eq(ciJobs.check, `build`)))
    await db.update(ciJobs).set({ status: `completed`, conclusion: `skipped`, reason: `needs`, completedAt: new Date() }).where(and(eq(ciJobs.runId, again), eq(ciJobs.check, `test`)))
    const third = await runs.rerunRun({ runId: again, failedOnly: true, userId: f.userId })
    expect((await jobsOf(third)).map((row) => row.status)).toEqual([`queued`, `queued`])
  })

  it(`#EXP-2979: no job starves: a repository without required checks, and an optional job after 30 minutes`, async () => {
    const f = await fixture()
    await db.update(devices).set({ lastSeenAt: new Date(), runner: { enabled: true, labels: [], slots: 1, timeoutMin: 120 } }).where(eq(devices.id, f.deviceRowId))
    await db.update(repositories).set({ ciConfig: { enabled: true, requiredChecks: [`gate`] } }).where(eq(repositories.id, f.repositoryId))
    const [plain] = await db.insert(repositories).values({ teamId: f.teamId, fullName: `org/${f.slug}-plain`, provider: `github`, defaultBranch: `main`, ciConfig: { enabled: true } }).returning({ id: repositories.id })
    const job = (timeoutMin: number) => ({ runsOn: [`linux`], timeoutMin, steps: [{ name: `s`, run: `true` }] })
    const start = async (sha: string, jobs: object, repositoryId = f.repositoryId, trigger: `push` | `merge_train` = `push`) =>
      ((await runs.startRun({ repositoryId, sha: sha.repeat(20), trigger, ref: trigger === `push` ? `main` : `exp-train/t-${sha}`, file: { ...PIPELINE, on: { ...PIPELINE.on, merge_train: {} }, jobs } })) as { runId: string }).runId
    const ago = (minutes: number) => new Date(Date.now() - minutes * 60_000)
    /** Which of these runs' jobs the free slot goes to; the others wait again. */
    const next = async (runIds: string[]) => {
      await db.update(ciJobs).set({ dispatchedDeviceId: null, dispatchedAt: null }).where(inArray(ciJobs.runId, runIds))
      await runs.dispatchQueued({ teamId: f.teamId })
      const rows = await db.select({ check: ciJobs.check }).from(ciJobs).where(and(inArray(ciJobs.runId, runIds), sql`${ciJobs.dispatchedDeviceId} IS NOT NULL`))
      return rows.map((row) => row.check)
    }
    const done = (runId: string, at: Date) =>
      db.update(ciJobs).set({ status: `completed`, conclusion: `success`, dispatchedDeviceId: f.deviceRowId, dispatchedAt: at, startedAt: at, completedAt: at }).where(eq(ciJobs.runId, runId))

    // The other repository names no required check: its shorter job is not optional.
    const gate = await start(`a1`, { gate: job(20) })
    const rust = await start(`b1`, { rust: job(5) }, plain!.id)
    expect(await next([gate, rust])).toEqual([`rust`])
    await done(rust, new Date())

    // An optional job waits behind a required one, until it has waited 30 minutes.
    const extra = await start(`c1`, { extra: job(5) })
    expect(await next([gate, extra])).toEqual([`gate`])
    await db.update(ciJobs).set({ queuedAt: ago(31) }).where(eq(ciJobs.runId, extra))
    expect(await next([gate, extra])).toEqual([`extra`])
    // A merge train's required job still goes first.
    const train = await start(`d1`, { gate: job(20) }, f.repositoryId, `merge_train`)
    expect(await next([gate, extra, train])).toEqual([`gate`])
    expect((await jobsOf(train))[0]!.dispatchedDeviceId).toBe(f.deviceRowId)
    await done(train, new Date())
    // One turn per 30 minutes: an optional job that just ended keeps the next one waiting.
    const before = await start(`e1`, { extra: job(5) })
    await done(before, ago(5))
    expect(await next([gate, extra])).toEqual([`gate`])
    await done(before, ago(31))
    expect(await next([gate, extra])).toEqual([`extra`])
    expect([runs.claimRank(false, false, true), runs.claimRank(true, false, true)]).toEqual([0.5, 1])
  })

  it(`teams that share a runner take turns: a team with a long queue never keeps the slot from another`, async () => {
    const busy = await fixture()
    const other = await fixture()
    // One slot, one device for both teams; the other team's own device is off.
    await db.update(devices).set({ runnerTeamIds: [] }).where(eq(devices.id, other.deviceRowId))
    await db
      .update(devices)
      .set({ lastSeenAt: new Date(), runnerTeamIds: [busy.teamId, other.teamId], runner: { enabled: true, labels: [], slots: 1, timeoutMin: 120 } })
      .where(eq(devices.id, busy.deviceRowId))
    for (const f of [busy, other]) await db.update(repositories).set({ ciConfig: { enabled: true, requiredChecks: [`gate`] } }).where(eq(repositories.id, f.repositoryId))
    const job = { runsOn: [`linux`], timeoutMin: 5, steps: [{ name: `s`, run: `true` }] }
    const start = async (f: typeof busy, sha: string, check = `gate`) =>
      ((await runs.startRun({ repositoryId: f.repositoryId, sha: sha.repeat(20), trigger: `push`, ref: `main`, file: { ...PIPELINE, jobs: { [check]: job } } })) as { runId: string }).runId
    const teamIds = [busy.teamId, other.teamId]
    /** Whose job holds the slot, and which check. */
    const holds = async () =>
      (await db.select({ id: ciJobs.id, teamId: ciJobs.teamId, check: ciJobs.check }).from(ciJobs).where(and(inArray(ciJobs.teamId, teamIds), eq(ciJobs.status, `queued`), sql`${ciJobs.dispatchedDeviceId} IS NOT NULL`)))
    const names = async () => (await holds()).map((row) => [row.teamId === busy.teamId ? `busy` : `other`, row.check])
    /** The job that holds the slot ends; its own team asks for the next one, as a finished job does. */
    const end = async () => {
      const [held] = await holds()
      await db.update(ciJobs).set({ status: `completed`, conclusion: `success`, completedAt: new Date() }).where(eq(ciJobs.id, held!.id))
      await runs.dispatchQueued({ teamId: held!.teamId })
    }

    await start(busy, `a2`)
    await start(busy, `b2`)
    await start(busy, `c2`)
    await start(other, `d2`)
    await start(other, `e2`, `extra`)
    expect(await names()).toEqual([[`busy`, `gate`]])
    await end()
    expect(await names()).toEqual([[`other`, `gate`]])
    // The other team has only an optional job left: every required one goes first.
    await end()
    expect(await names()).toEqual([[`busy`, `gate`]])
    await end()
    expect(await names()).toEqual([[`busy`, `gate`]])
    await end()
    expect(await names()).toEqual([[`other`, `extra`]])
  })

  it(`secrets reach only the protected default branch; pull request and merge-train runs on an owner's word in the web app (#EXP-2861)`, async () => {
    const { ciRouter } = await import(`@/lib/trpc/ci`)
    const f = await fixture()
    await db.update(repositories).set({ defaultBranch: `main` }).where(eq(repositories.id, f.repositoryId))
    await setSecret({ teamId: f.teamId, repositoryId: f.repositoryId, name: `TOKEN`, value: `s3cret`, userId: f.userId })
    let n = 0
    const take = async (trigger: `push` | `pull_request` | `tag` | `merge_train` | `manual`, ref: string) => {
      const sha = `${++n}`.padStart(40, `f`)
      const file = { ...PIPELINE, on: { push: {}, pull_request: {}, tag: {}, merge_train: {}, manual: {} } }
      const started = await runs.startRun({ repositoryId: f.repositoryId, sha, trigger, ref, file })
      expect(started.started).toBe(true)
      const [build] = await jobsOf((started as { runId: string }).runId)
      const claimed = await runs.claimJob({ userId: f.userId, deviceId: f.deviceId, jobId: build.id })
      expect(claimed).not.toBeNull()
      const secrets = await takeJobSecrets({ jobId: build.id, token: claimed!.token, repositoryId: f.repositoryId })
      await runs.finishJob({ jobId: build.id, token: claimed!.token, conclusion: `success` })
      return secrets
    }
    const pr = await take(`pull_request`, `feat/x`)
    expect(pr?.values).toEqual({})
    expect(pr?.withheld).toEqual([`TOKEN`])
    expect(pr?.notice).toContain(`TOKEN`)
    expect(pr?.notice).not.toContain(`s3cret`)
    expect((await take(`push`, `feat/x`))?.values).toEqual({})
    expect((await take(`manual`, `feat/x`))?.values).toEqual({})
    expect((await take(`manual`, `main`))?.values).toEqual({})
    expect((await take(`tag`, `v1.0`))?.values).toEqual({})
    // The default branch: only while it is protected (a hosted repository).
    expect((await take(`push`, `main`))?.values).toEqual({})
    await db.update(repositories).set({ provider: `github`, ciConfig: { enabled: true, protectedDefaultBranch: true } }).where(eq(repositories.id, f.repositoryId))
    expect((await take(`push`, `main`))?.values).toEqual({})
    await db.update(repositories).set({ provider: `ecode` }).where(eq(repositories.id, f.repositoryId))
    expect((await take(`push`, `main`))?.values).toEqual({ TOKEN: `s3cret` })
    expect((await take(`manual`, `main`))?.values).toEqual({})
    // A merge-train run is code that has not landed: nothing by default.
    const [trainRow] = await db
      .insert(mergeTrains)
      .values({ teamId: f.teamId, repositoryId: f.repositoryId, base: `main`, units: [] })
      .returning({ id: mergeTrains.id })
    expect((await take(`merge_train`, `exp-train/${trainRow!.id}`))?.values).toEqual({})
    // A re-run of a push: only while its commit is the branch's head.
    const [pushed] = await db.select().from(ciRuns).where(and(eq(ciRuns.repositoryId, f.repositoryId), eq(ciRuns.trigger, `push`), eq(ciRuns.ref, `main`))).orderBy(sql`${ciRuns.number} DESC`).limit(1)
    const again = async () => {
      const runId = await runs.rerunRun({ runId: pushed!.id, failedOnly: false, userId: f.userId })
      const [build] = await jobsOf(runId)
      const claimed = await runs.claimJob({ userId: f.userId, deviceId: f.deviceId, jobId: build.id })
      const secrets = await takeJobSecrets({ jobId: build.id, token: claimed!.token, repositoryId: f.repositoryId })
      await runs.finishJob({ jobId: build.id, token: claimed!.token, conclusion: `success` })
      return secrets?.values
    }
    await db.insert(repoRefs).values({ repositoryId: f.repositoryId, ref: `refs/heads/main`, sha: `0`.repeat(40) })
    expect(await again()).toEqual({})
    await db.update(repoRefs).set({ sha: pushed!.sha }).where(eq(repoRefs.repositoryId, f.repositoryId))
    expect(await again()).toEqual({ TOKEN: `s3cret` })

    // A plain member cannot allow pull requests; the owner can, in the web app only (an audit event).
    const mateId = `u-${crypto.randomUUID()}`
    await db.insert(users).values({ id: mateId, name: `mate`, email: `mate-${f.slug}@example.com` })
    madeUsers.push(mateId)
    await db.insert(teamMembers).values({ teamId: f.teamId, userId: mateId, role: `member` })
    const caller = (userId: string, headers: Record<string, string> = { cookie: `session=x` }) =>
      ciRouter.createCaller({ session: { user: { id: userId }, session: { id: `s`, token: `t` } }, db, request: new Request(`http://x.test`, { headers }) } as never)
    await expect(caller(mateId).setRepoConfig({ repositoryId: f.repositoryId, pullRequestSecrets: true })).rejects.toThrow(/owner/)
    const aways: Record<string, string>[] = [{}, { cookie: `session=x`, authorization: `Bearer x` }, { cookie: `session=x`, "x-api-key": `expu_x` }]
    for (const away of aways) {
      await expect(caller(f.userId, away).setRepoConfig({ repositoryId: f.repositoryId, pullRequestSecrets: true })).rejects.toMatchObject({ code: `FORBIDDEN` })
    }
    expect((await take(`pull_request`, `feat/y`))?.values).toEqual({})
    await caller(f.userId).setRepoConfig({ repositoryId: f.repositoryId, pullRequestSecrets: true })
    expect((await take(`pull_request`, `feat/y`))?.values).toEqual({ TOKEN: `s3cret` })
    // The same switch covers this repository's trains; a pushed look-alike or another repository's train gets nothing.
    expect((await take(`merge_train`, `exp-train/${trainRow!.id}`))?.values).toEqual({ TOKEN: `s3cret` })
    const other = await fixture()
    const [foreign] = await db.insert(mergeTrains).values({ teamId: other.teamId, repositoryId: other.repositoryId, base: `main`, units: [] }).returning({ id: mergeTrains.id })
    for (const id of [foreign!.id, crypto.randomUUID(), `evil`]) expect((await take(`merge_train`, `exp-train/${id}`))?.values).toEqual({})

    // Every secret change and the opt-in are in the team's stream, names only.
    await caller(f.userId).deleteSecret({ repositoryId: f.repositoryId, name: `TOKEN` })
    const audit = await db.select().from(events).where(eq(events.teamId, f.teamId)).orderBy(asc(events.createdAt))
    const fetches = (e: { name: string }) => e.name === `ci.secrets_taken` || e.name === `ci.secrets_withheld`
    expect(audit.filter((e) => !fetches(e)).map((e) => [e.name, e.userId])).toEqual([
      [`ci.secret_set`, f.userId],
      [`ci.pull_request_secrets`, f.userId],
      [`ci.secret_deleted`, f.userId],
    ])
    // #EXP-2861: every fetch is an event (names and ids, by the server), taken or withheld.
    const fetched = audit.filter(fetches)
    expect(fetched.map((e) => [e.payload.trigger, e.name === `ci.secrets_taken`])).toEqual([
      [`pull_request`, false],
      [`push`, false],
      [`manual`, false],
      [`manual`, false],
      [`tag`, false],
      [`push`, false],
      [`push`, false],
      [`push`, true],
      [`manual`, false],
      [`merge_train`, false],
      [`push`, false],
      [`push`, true],
      [`pull_request`, false],
      [`pull_request`, true],
      [`merge_train`, true],
      ...Array.from({ length: 3 }, () => [`merge_train`, false]),
    ])
    expect(fetched.every((e) => e.userId === null && Array.isArray(e.payload.names) && typeof e.payload.jobId === `string`)).toBe(true)
    expect(JSON.stringify(audit.map((e) => e.payload))).not.toContain(`s3cret`)
  })

  it(`#EXP-2857: a hosted repository cannot require a \`github …\` check; a GitHub one can`, async () => {
    const { ciRouter } = await import(`@/lib/trpc/ci`)
    const f = await fixture()
    const caller = ciRouter.createCaller({ session: { user: { id: f.userId } }, db, request: new Request(`http://x.test`) } as never)
    await caller.setRepoConfig({ repositoryId: f.repositoryId, requiredChecks: [`github rust-compiles / desktop`] })
    await db.update(repositories).set({ provider: `ecode`, ciConfig: {} }).where(eq(repositories.id, f.repositoryId))
    await expect(
      caller.setRepoConfig({ repositoryId: f.repositoryId, requiredChecks: [`ecode typecheck`, `github rust-compiles / desktop`] })
    ).rejects.toThrow(/github rust-compiles \/ desktop: checks from the GitHub mirror are warnings only/)
    expect((await caller.setRepoConfig({ repositoryId: f.repositoryId, requiredChecks: [`ecode typecheck`] })).config.requiredChecks).toEqual([`ecode typecheck`])
  })

  it(`runner settings: memory and pause are stored, a Mac desktop app cannot turn its runner on (#EXP-2193)`, async () => {
    const { ciRouter } = await import(`@/lib/trpc/ci`)
    const f = await fixture()
    const caller = ciRouter.createCaller({ session: { user: { id: f.userId } }, db, request: new Request(`http://x.test`) } as never)
    const base = { deviceId: f.deviceId, enabled: true, labels: [], slots: 1, timeoutMin: 60 }
    expect((await caller.setRunner({ ...base, memoryMaxMb: 16384, pauseWhenBusy: false })).runner).toMatchObject({ memoryMaxMb: 16384, pauseWhenBusy: false })
    // An older client omits them: kept.
    expect((await caller.setRunner(base)).runner).toMatchObject({ memoryMaxMb: 16384, pauseWhenBusy: false })
    await expect(caller.setRunner({ ...base, memoryMaxMb: 1500 })).rejects.toThrow()
    // A server daemon on a Mac keeps its runner; the desktop app there does not.
    await db.update(devices).set({ platform: `macos` }).where(eq(devices.id, f.deviceRowId))
    expect((await caller.setRunner(base)).runner.enabled).toBe(true)
    await db.update(devices).set({ kind: `desktop` }).where(eq(devices.id, f.deviceRowId))
    // #EXP-2305: one already serving teams keeps them (its settings still
    // save); once off, it cannot come back on.
    expect((await caller.setRunner(base)).runner.enabled).toBe(true)
    expect((await caller.setRunner({ ...base, enabled: false })).runner.enabled).toBe(false)
    await expect(caller.setRunner(base)).rejects.toThrow()
  })

  it(`a one-slot runner takes the job expected to finish first, across runs (#EXP-1862)`, async () => {
    const f = await fixture()
    const SLOW_FIRST = {
      version: 1,
      name: `ci`,
      on: { push: { branches: [`main`] } },
      jobs: {
        typecheck: { runsOn: [`linux`], steps: [{ name: `tsc`, run: `tsc` }] },
        contract: { runsOn: [`linux`], steps: [{ name: `replay`, run: `true` }] },
      },
    }
    const plan = async (sha: string) =>
      ((await runs.startRun({ repositoryId: f.repositoryId, sha, trigger: `push`, ref: `main`, file: SLOW_FIRST })) as { runId: string }).runId
    const dispatchedTo = async () =>
      (await db.select().from(deviceCommands).where(eq(deviceCommands.deviceRowId, f.deviceRowId))).map((c) => c.payload.jobId as string)
    const run = async (jobId: string, at: Date, minutes: number) => {
      const claimed = await runs.claimJob({ userId: f.userId, deviceId: f.deviceId, jobId, now: at })
      expect(claimed).not.toBeNull()
      await runs.finishJob({ jobId, token: claimed!.token, conclusion: `success`, now: new Date(at.getTime() + minutes * 60_000) })
    }

    // No history: equal timeouts, queue order.
    const [typecheck1, contract1] = await jobsOf(await plan(`1`.repeat(40)))
    expect(await dispatchedTo()).toEqual([typecheck1.id])
    const t0 = new Date()
    await run(typecheck1.id, t0, 30)
    expect(await dispatchedTo()).toContain(contract1.id)
    await run(contract1.id, t0, 0.1)

    // With history: the 6-second check goes before the 30-minute one.
    const [typecheck2, contract2] = await jobsOf(await plan(`2`.repeat(40)))
    expect(await dispatchedTo()).toContain(contract2.id)
    expect(await dispatchedTo()).not.toContain(typecheck2.id)
    // A newer run's cheap job beats the older run's typecheck.
    const [typecheck3, contract3] = await jobsOf(await plan(`3`.repeat(40)))
    await run(contract2.id, new Date(), 0.1)
    const after = await dispatchedTo()
    expect(after).toContain(contract3.id)
    expect(after).not.toContain(typecheck2.id)
    expect(after).not.toContain(typecheck3.id)
  })

  type Tx = Parameters<Parameters<typeof db.transaction>[0]>[0]
  const holdJobs = (ids: string[]) => (tx: Tx) => tx.select({ id: ciJobs.id }).from(ciJobs).where(inArray(ciJobs.id, ids)).for(`update`)

  /** Starts `calls` one after the other while this holds the rows of `hold`,
   *  each once the one before waits in Postgres (or is done), then lets go:
   *  they overlap in this order for certain, not by luck. */
  async function overlapping<T>(hold: (tx: Tx) => Promise<unknown>, calls: Array<() => Promise<T>>, before?: () => Promise<unknown>): Promise<T[]> {
    const started: Promise<T>[] = []
    let done = 0
    await db.transaction(async (tx) => {
      await hold(tx)
      const me = Number((await tx.execute(sql`SELECT pg_backend_pid() AS pid`)).rows[0]!.pid)
      await before?.()
      for (const call of calls) {
        const running = call()
        started.push(running)
        running.catch(() => {}).finally(() => done++)
        // Waiting for this transaction, or for one that waits for it.
        await vi.waitFor(
          async () => {
            const { rows } = await db.execute(sql`
              WITH waits AS MATERIALIZED (
                SELECT pid, pg_blocking_pids(pid) AS by FROM pg_stat_activity
                WHERE datname = current_database() AND wait_event_type = 'Lock'
              )
              SELECT count(*)::int AS n FROM waits w
              WHERE ${me} = ANY(w.by) OR EXISTS (SELECT 1 FROM waits o WHERE o.pid = ANY(w.by) AND ${me} = ANY(o.by))`)
            expect(Number(rows[0]!.n) + done).toBeGreaterThanOrEqual(started.length)
          },
          { timeout: 15_000, interval: 20 }
        )
      }
    })
    return Promise.all(started)
  }

  const TWO_JOBS = {
    version: 1,
    name: `ci`,
    on: { push: { branches: [`main`] } },
    jobs: {
      typecheck: { runsOn: [`linux`], steps: [{ name: `tsc`, run: `tsc` }] },
      contract: { runsOn: [`linux`], steps: [{ name: `replay`, run: `true` }] },
    },
  }

  it(`overlapping dispatches hand a one-slot runner one job, the one expected to finish first (#EXP-2953)`, async () => {
    const f = await fixture()
    const plan = async (sha: string) =>
      jobsOf(((await runs.startRun({ repositoryId: f.repositoryId, sha, trigger: `push`, ref: `main`, file: TWO_JOBS })) as { runId: string }).runId)
    const t0 = Date.now()
    for (const [job, minutes] of (await plan(`1`.repeat(40))).map((job) => [job, job.check === `typecheck` ? 30 : 0.1] as const)) {
      const claimed = await runs.claimJob({ userId: f.userId, deviceId: f.deviceId, jobId: job.id, now: new Date(t0) })
      await runs.finishJob({ jobId: job.id, token: claimed!.token, conclusion: `success`, now: new Date(t0 + minutes * 60_000) })
    }
    // Planned while the runner is away, so both jobs wait for the first dispatch.
    const seen = (at: Date) => db.update(devices).set({ lastSeenAt: at }).where(eq(devices.id, f.deviceRowId))
    await seen(new Date(t0 - 60 * 60_000))
    const [typecheck, contract] = await plan(`2`.repeat(40))
    // Another copy of the module = another server process: in one, a team's
    // dispatches take turns before they reach Postgres.
    vi.resetModules()
    const other = await import(`@/lib/ci/runs`)
    await overlapping(holdJobs([typecheck!.id, contract!.id]), [runs, other].map((server) => () => server.dispatchQueued({ teamId: f.teamId })), () => seen(new Date()))
    const handed = (await db.select().from(deviceCommands).where(eq(deviceCommands.deviceRowId, f.deviceRowId))).map((c) => c.payload.jobId)
    expect(handed).toContain(contract!.id)
    expect(handed).not.toContain(typecheck!.id)
  })

  // #EXP-2963: a delete that cascades to a run's jobs and a change of that run
  // took the same rows in different orders, and Postgres ended one of them.
  describe(`deleting a team or repository while its CI runs change (#EXP-2963)`, () => {
    /** A run whose jobs come last to first in the indexes a cascade reads. */
    const world = async () => {
      const f = await fixture()
      const job = { runsOn: [`linux`], steps: [{ name: `s`, run: `true` }] }
      const file = { version: 1, name: `ci`, on: { push: { branches: [`main`] } }, jobs: { a: job, b: job, c: job } }
      const push = (sha: string) => runs.startRun({ repositoryId: f.repositoryId, sha: sha.repeat(40), trigger: `push`, ref: `main`, file })
      const { runId } = (await push(`1`)) as { runId: string }
      const jobs = (await jobsOf(runId)).map((row) => row.id)
      // Queued long enough that the clock flags all three.
      const queuedAt = new Date(Date.now() - 2 * 3_600_000)
      for (const id of [...jobs].reverse()) for (const status of [`in_progress`, `queued`] as const) await db.update(ciJobs).set({ status, queuedAt }).where(eq(ciJobs.id, id))
      const remove = {
        team: () => db.delete(teams).where(eq(teams.id, f.teamId)).then(() => null),
        repository: () => db.delete(repositories).where(eq(repositories.id, f.repositoryId)).then(() => null),
      }
      return { ...f, runId, jobs, push, remove, tick: () => runs.ciTick(new Date(), { teamId: f.teamId }).then(() => null) }
    }

    it.each([`team`, `repository`] as const)(`the clock's change of a run, then the %s's delete`, async (what) => {
      const w = await world()
      await overlapping(holdJobs([w.jobs[1]!]), [w.tick, w.remove[what]])
      expect(await jobsOf(w.runId)).toEqual([])
    })

    it(`a repository's delete, then a runner's claim: there is no job any more`, async () => {
      const w = await world()
      const claims = await overlapping(
        (tx) => tx.select({ id: ciRuns.id }).from(ciRuns).where(eq(ciRuns.id, w.runId)).for(`update`),
        [w.remove.repository, () => runs.claimJob({ userId: w.userId, deviceId: w.deviceId, jobId: w.jobs[0]! })]
      )
      expect(claims).toEqual([null, null])
    })

    it(`the clock's change of a run, then a push that marks the team's jobs as waiting`, async () => {
      const w = await world()
      const away = () => db.update(devices).set({ lastSeenAt: new Date(Date.now() - 3_600_000) }).where(eq(devices.id, w.deviceRowId))
      const [, started] = await overlapping<unknown>(holdJobs([w.jobs[1]!]), [w.tick, async () => (await away(), w.push(`2`))])
      expect(started).toMatchObject({ started: true })
    })
  })

  it(`a burst of dispatches for one team shares its turns and never fills the connection pool (#EXP-2953)`, async () => {
    const f = await fixture()
    const { pool } = await import(`@/db/connection`)
    await runs.startRun({ repositoryId: f.repositoryId, sha: `1`.repeat(40), trigger: `push`, ref: `main`, file: TWO_JOBS })
    let waiting = 0
    const watch = setInterval(() => (waiting = Math.max(waiting, pool.waitingCount)), 1)
    await Promise.all(Array.from({ length: 50 }, () => runs.dispatchQueued({ teamId: f.teamId })))
    clearInterval(watch)
    expect(waiting).toBe(0)
    expect(await db.select().from(deviceCommands).where(eq(deviceCommands.deviceRowId, f.deviceRowId))).toHaveLength(1)
  })

  it(`overlapping claims of two runs' jobs never fill a one-slot runner twice (#EXP-2953)`, async () => {
    const f = await fixture()
    const jobs = []
    for (const sha of [`1`, `2`]) {
      const { runId } = (await runs.startRun({ repositoryId: f.repositoryId, sha: sha.repeat(40), trigger: `push`, ref: `main`, file: TWO_JOBS })) as { runId: string }
      jobs.push((await jobsOf(runId))[0]!.id)
    }
    const claims = await overlapping(holdJobs(jobs), jobs.map((jobId) => () => runs.claimJob({ userId: f.userId, deviceId: f.deviceId, jobId })))
    expect(claims.filter((claim) => claim !== null)).toHaveLength(1)
  })

  it(`a job no runner claims within queuedLimitMinutes ends timed_out (unclaimed) on its check row (#EXP-1862)`, async () => {
    const f = await fixture()
    const runId = ((await runs.startRun({ repositoryId: f.repositoryId, sha: `f`.repeat(40), trigger: `push`, ref: `main`, file: PIPELINE })) as { runId: string }).runId
    const mac = (await jobsOf(runId)).find((job) => job.check === `mac`)!
    const macCheck = async () =>
      (await db.select().from(commitChecks).where(and(eq(commitChecks.repositoryId, f.repositoryId), eq(commitChecks.name, `mac`))))[0]!
    expect((await macCheck()).status).toBe(`queued`)
    // Its own row ages, never the tick's clock: that one ends every other
    // file's queued jobs in the shared database too.
    const queued = (minutes: number) => db.update(ciJobs).set({ queuedAt: new Date(Date.now() - minutes * 60_000) }).where(eq(ciJobs.id, mac.id))
    await queued(7 * 24 * 60 - 120)
    await runs.ciTick(new Date(), { teamId: f.teamId })
    expect((await db.select().from(ciJobs).where(eq(ciJobs.id, mac.id)))[0]!.status).toBe(`queued`)
    await queued(7 * 24 * 60 + 1)
    await runs.ciTick(new Date(), { teamId: f.teamId })
    const [done] = await db.select().from(ciJobs).where(eq(ciJobs.id, mac.id))
    expect([done.status, done.conclusion, done.reason]).toEqual([`completed`, `timed_out`, `unclaimed`])
    const check = await macCheck()
    expect([check.status, check.conclusion]).toEqual([`completed`, `timed_out`])
  })

  it(`a fork PR never runs, and its checks land on the PR`, async () => {
    const f = await fixture()
    const [pr] = await db
      .insert(pullRequests)
      .values({ teamId: f.teamId, repositoryId: f.repositoryId, number: 7, url: `https://x/7`, head: `fork:feat`, base: `main` })
      .returning({ id: pullRequests.id })
    const started = await runs.startRun({
      repositoryId: f.repositoryId,
      sha: `d`.repeat(40),
      trigger: `pull_request`,
      base: `main`,
      pullRequestId: pr!.id,
      fork: true,
      file: PIPELINE,
    })
    const runId = (started as { runId: string }).runId
    const jobs = await jobsOf(runId)
    expect(jobs.every((j) => j.status === `completed` && j.reason === `fork`)).toBe(true)
    expect(await db.select().from(deviceCommands).where(eq(deviceCommands.deviceRowId, f.deviceRowId))).toEqual([])
    const checks = await db.select().from(pullRequestChecks).where(eq(pullRequestChecks.pullRequestId, pr!.id))
    expect(checks.map((c) => c.name).sort()).toEqual([`build`, `mac`, `test`])
  })

  it(`an invalid pipeline file is a failed run with a pipeline check`, async () => {
    const f = await fixture()
    const started = await runs.startRun({
      repositoryId: f.repositoryId,
      sha: `e`.repeat(40),
      trigger: `push`,
      ref: `main`,
      file: { version: 1, on: { push: {} }, jobs: { Bad: { steps: [] } } },
    })
    const runId = (started as { runId: string }).runId
    const [run] = await db.select().from(ciRuns).where(eq(ciRuns.id, runId))
    expect(run.state).toBe(`failure`)
    expect(run.error).toContain(`/jobs/Bad`)
    const [check] = await db
      .select()
      .from(commitChecks)
      .where(and(eq(commitChecks.repositoryId, f.repositoryId), eq(commitChecks.sha, `e`.repeat(40))))
    expect([check.name, check.conclusion]).toEqual([`pipeline`, `failure`])
  })

  it(`an ecode repo push plans through a device read_file job and dispatches the run`, async () => {
    // The real ecode forge (no GitHub): the pipeline is read by a device job.
    setForgeForTests(null)
    try {
      const f = await fixture()
      await db.update(repositories).set({ provider: `ecode` }).where(eq(repositories.id, f.repositoryId))
      // The device runs eCode's git jobs too.
      await db
        .update(devices)
        .set({ caps: [runs.CI_RUNNER_CAP, `ecode-jobs`] })
        .where(eq(devices.id, f.deviceRowId))
      const sha = `f`.repeat(40)
      await db.insert(repoRefs).values({ repositoryId: f.repositoryId, ref: `refs/heads/main`, sha })

      // The daemon's side of the read_file job: answer it from "the repo".
      let asked: Record<string, unknown> | null = null
      const device = (async () => {
        for (let i = 0; i < 100; i++) {
          const [job] = await db
            .select()
            .from(deviceCommands)
            .where(and(eq(deviceCommands.deviceRowId, f.deviceRowId), eq(deviceCommands.kind, `ecode_job`), eq(deviceCommands.status, `pending`)))
            .limit(1)
          if (job) {
            asked = JSON.parse(String(job.payload.args)) as Record<string, unknown>
            await db
              .update(deviceCommands)
              .set({ status: `done`, completedAt: new Date(), result: JSON.stringify({ ok: true, result: { text: JSON.stringify(PIPELINE) } }) })
              .where(eq(deviceCommands.id, job.id))
            return
          }
          await new Promise((resolve) => setTimeout(resolve, 100))
        }
      })()

      const { pgEcodeHost } = await import(`@/lib/ecode/ecode-host`)
      const { drainCiTriggers } = await import(`@/lib/ci/triggers`)
      const repo = { id: f.repositoryId, fullName: `org/${f.slug}`, provider: `ecode` as const }
      await pgEcodeHost.publish(repo, [{ kind: `pushed`, branch: `main`, sha }])
      await device
      await drainCiTriggers()

      expect(asked).toEqual({ op: `read_file`, sha, path: `.exponential/ci.json` })
      const [run] = await db.select().from(ciRuns).where(eq(ciRuns.repositoryId, f.repositoryId))
      expect([run.trigger, run.sha, run.ref, run.state]).toEqual([`push`, sha, `main`, `pending`])
      const [build] = await jobsOf(run.id)
      const dispatched = await db
        .select()
        .from(deviceCommands)
        .where(and(eq(deviceCommands.deviceRowId, f.deviceRowId), eq(deviceCommands.kind, runs.CI_JOB_COMMAND)))
      expect(dispatched.map((c) => c.payload.jobId)).toEqual([build.id])
    } finally {
      setForgeForTests(() =>
        partialForgeForTests({ kind: `github`, requiredChecks: async () => [], reportStatus: async () => {}, readFile: async () => null, listFiles: async () => null })
      )
    }
  })

  // #EXP-1807: a push whose pipeline cannot be read is a FAILED run with a
  // `pipeline` check (the session hears it), never a silent no-op.
  it(`a pipeline read that fails is a failed run with a pipeline check`, async () => {
    const f = await fixture()
    setForgeForTests(() =>
      partialForgeForTests({
        kind: `github`,
        requiredChecks: async () => [],
        reportStatus: async () => {},
        readFile: async () => {
          throw new Error(`No team device with eCode jobs is online to run read_file`)
        },
      })
    )
    try {
      const sha = `9`.repeat(40)
      const started = await runs.startRun({ repositoryId: f.repositoryId, sha, trigger: `push`, ref: `main` })
      expect(started.started).toBe(true)
      const [run] = await db.select().from(ciRuns).where(eq(ciRuns.id, (started as { runId: string }).runId))
      expect(run.state).toBe(`failure`)
      expect(run.error).toContain(`Could not read the pipeline: No team device`)
      const [check] = await db
        .select()
        .from(commitChecks)
        .where(and(eq(commitChecks.repositoryId, f.repositoryId), eq(commitChecks.sha, sha)))
      expect([check.name, check.conclusion]).toEqual([`pipeline`, `failure`])
    } finally {
      setForgeForTests(() =>
        partialForgeForTests({ kind: `github`, requiredChecks: async () => [], reportStatus: async () => {}, readFile: async () => null, listFiles: async () => null })
      )
    }
  })

  // The #EXP-2175 staging walk: the starter-CI PR landed directly (the base
  // had no pipeline yet) and main never got a run.
  it(`an ecode squash landing plans a push run on the base`, async () => {
    const f = await fixture()
    await db.update(repositories).set({ provider: `ecode` }).where(eq(repositories.id, f.repositoryId))
    setForgeForTests(() =>
      partialForgeForTests({ kind: `github`, requiredChecks: async () => [], reportStatus: async () => {}, readFile: async () => JSON.stringify(PIPELINE) })
    )
    try {
      const [pr] = await db
        .insert(pullRequests)
        .values({ teamId: f.teamId, repositoryId: f.repositoryId, number: 9, url: `https://x/9`, head: `starter-ci`, base: `main` })
        .returning({ id: pullRequests.id })
      const sha = `7`.repeat(40)
      const { pgEcodeHost } = await import(`@/lib/ecode/ecode-host`)
      const { drainCiTriggers } = await import(`@/lib/ci/triggers`)
      await pgEcodeHost.publish({ id: f.repositoryId, fullName: `org/${f.slug}`, provider: `ecode` }, [{ kind: `pr_merged`, number: 9, sha }])
      await drainCiTriggers()
      const [row] = await db.select({ state: pullRequests.state }).from(pullRequests).where(eq(pullRequests.id, pr!.id))
      expect(row!.state).toBe(`merged`)
      const pushed = await db.select().from(ciRuns).where(and(eq(ciRuns.repositoryId, f.repositoryId), eq(ciRuns.trigger, `push`)))
      expect(pushed.map((run) => [run.sha, run.ref])).toEqual([[sha, `main`]])
    } finally {
      setForgeForTests(() =>
        partialForgeForTests({ kind: `github`, requiredChecks: async () => [], reportStatus: async () => {}, readFile: async () => null, listFiles: async () => null })
      )
    }
  })

  // The #EXP-2175 staging walk: the PR's first run could not read the
  // pipeline (no runner online); its green re-run must not leave the PR
  // failing on that run's `pipeline` check.
  it(`a re-run that plans clears the failed read's pipeline check on the PR`, async () => {
    const f = await fixture()
    const [pr] = await db
      .insert(pullRequests)
      .values({ teamId: f.teamId, repositoryId: f.repositoryId, number: 8, url: `https://x/8`, head: `starter-ci`, base: `main` })
      .returning({ id: pullRequests.id })
    const sha = `8`.repeat(40)
    let readable = false
    setForgeForTests(() =>
      partialForgeForTests({
        kind: `github`,
        requiredChecks: async () => [],
        reportStatus: async () => {},
        readFile: async () => {
          if (!readable) throw new Error(`No CI runner of the team is online to run read_file`)
          return JSON.stringify(PIPELINE)
        },
        // #EXP-2866: a re-run asks whether it is a fork's.
        readPullRequest: async () => ({ fork: false }) as never,
      })
    )
    try {
      const started = await runs.startRun({ repositoryId: f.repositoryId, sha, trigger: `pull_request`, base: `main`, pullRequestId: pr!.id })
      const failed = (started as { runId: string }).runId
      const before = await db.select().from(pullRequestChecks).where(eq(pullRequestChecks.pullRequestId, pr!.id))
      expect(before.map((c) => [c.name, c.conclusion])).toEqual([[`pipeline`, `failure`]])

      readable = true
      await runs.rerunRun({ runId: failed, failedOnly: true, userId: f.userId })
      const after = await db.select().from(pullRequestChecks).where(eq(pullRequestChecks.pullRequestId, pr!.id))
      expect(after.map((c) => c.name).sort()).toEqual([`build`, `mac`, `test`])
      const [row] = await db.select({ checksState: pullRequests.checksState }).from(pullRequests).where(eq(pullRequests.id, pr!.id))
      expect(row!.checksState).not.toBe(`failure`)
      const commit = await db
        .select()
        .from(commitChecks)
        .where(and(eq(commitChecks.repositoryId, f.repositoryId), eq(commitChecks.sha, sha), eq(commitChecks.name, `pipeline`)))
      expect(commit).toEqual([])
    } finally {
      setForgeForTests(() =>
        partialForgeForTests({ kind: `github`, requiredChecks: async () => [], reportStatus: async () => {}, readFile: async () => null, listFiles: async () => null })
      )
    }
  })

  it(`an ecode repo without ci.json plans one run per GitHub workflow`, async () => {
    const f = await fixture()
    await db.update(repositories).set({ provider: `ecode` }).where(eq(repositories.id, f.repositoryId))
    const files: Record<string, string> = {
      ".github/workflows/ci.yml": `name: CI\non:\n  push:\n    branches: [main]\njobs:\n  build:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@v4\n      - run: make\n`,
      ".github/workflows/nightly.yaml": `on:\n  schedule:\n    - cron: "0 0 * * *"\njobs:\n  x:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo ok\n`,
    }
    setForgeForTests(() =>
      partialForgeForTests({
        kind: `ecode`,
        requiredChecks: async () => [],
        reportStatus: async () => {},
        readFile: async (_repo, path) => files[path] ?? null,
        listFiles: async (_repo, dir) => (dir === `.github/workflows` ? [`ci.yml`, `nightly.yaml`, `README.md`] : null),
      })
    )
    try {
      const sha = `8`.repeat(40)
      const started = await runs.startRun({ repositoryId: f.repositoryId, sha, trigger: `push`, ref: `main` })
      expect(started.started).toBe(true)
      const planned = await db.select().from(ciRuns).where(and(eq(ciRuns.repositoryId, f.repositoryId), eq(ciRuns.sha, sha)))
      expect(planned.map((r) => [r.name, r.state]).sort()).toEqual([
        [`CI`, `pending`],
        [`nightly`, `failure`],
      ])
      const nightly = planned.find((r) => r.name === `nightly`)!
      expect(nightly.error).toBe(`.github/workflows/nightly.yaml/on/schedule: unsupported_event`)
      const ci = planned.find((r) => r.name === `CI`)!
      expect((await jobsOf(ci.id)).map((j) => [j.check, j.runsOn])).toEqual([[`build`, [`linux`]]])
      const checks = await db
        .select({ name: commitChecks.name, conclusion: commitChecks.conclusion })
        .from(commitChecks)
        .where(and(eq(commitChecks.repositoryId, f.repositoryId), eq(commitChecks.sha, sha)))
      expect(checks.map((c) => c.name).sort()).toEqual([`build`, `pipeline (nightly)`])
      // A second delivery of the same push plans nothing new.
      expect((await runs.startRun({ repositoryId: f.repositoryId, sha, trigger: `push`, ref: `main` })).started).toBe(false)
    } finally {
      setForgeForTests(() =>
        partialForgeForTests({ kind: `github`, requiredChecks: async () => [], reportStatus: async () => {}, readFile: async () => null, listFiles: async () => null })
      )
    }
  })

  // Q6: runner devices also serve GitHub Actions for opted-in repos.
  it(`a GitHub repo with our CI on plans its workflows too, as "ecode <job>" checks (#EXP-2078)`, async () => {
    const f = await fixture()
    const files: Record<string, string> = {
      ".github/workflows/ci.yml": `name: ci\non: [push, pull_request]\njobs:\n  build:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@v4\n      - uses: actions/setup-node@v4\n      - run: npm test\n  lint:\n    runs-on: ubuntu-latest\n    needs: build\n    steps:\n      - run: npm run lint\n`,
    }
    setForgeForTests(() =>
      partialForgeForTests({
        kind: `github`,
        requiredChecks: async () => [],
        reportStatus: async () => {},
        readFile: async (_repo, path) => files[path] ?? null,
        listFiles: async (_repo, dir) => (dir === `.github/workflows` ? [`ci.yml`] : null),
      })
    )
    try {
      const sha = `7`.repeat(40)
      const started = await runs.startRun({ repositoryId: f.repositoryId, sha, trigger: `push`, ref: `main` })
      expect(started.started).toBe(true)
      const [run] = await db.select().from(ciRuns).where(and(eq(ciRuns.repositoryId, f.repositoryId), eq(ciRuns.sha, sha)))
      expect([run.name, run.state]).toEqual([`ci`, `pending`])
      const jobs = await jobsOf(run.id)
      expect(jobs.map((j) => j.check)).toEqual([`ecode build`, `ecode lint`])
      expect(jobs[1].needs).toEqual([jobs[0].id])
      expect(jobs[0].spec?.steps.map((step) => step.name)).toEqual([`actions/setup-node`, `npm test`])
      const checks = await db
        .select({ name: commitChecks.name })
        .from(commitChecks)
        .where(and(eq(commitChecks.repositoryId, f.repositoryId), eq(commitChecks.sha, sha)))
      expect(checks.map((c) => c.name).sort()).toEqual([`ecode build`, `ecode lint`])
      // `.exponential/ci.json` still wins: the workflows are not read then.
      files[`.exponential/ci.json`] = JSON.stringify(PIPELINE)
      const other = `6`.repeat(40)
      expect((await runs.startRun({ repositoryId: f.repositoryId, sha: other, trigger: `push`, ref: `main` })).started).toBe(true)
      const [own] = await db.select().from(ciRuns).where(and(eq(ciRuns.repositoryId, f.repositoryId), eq(ciRuns.sha, other)))
      expect((await jobsOf(own.id)).map((j) => j.check)).not.toContain(`ecode build`)
    } finally {
      setForgeForTests(() =>
        partialForgeForTests({ kind: `github`, requiredChecks: async () => [], reportStatus: async () => {}, readFile: async () => null, listFiles: async () => null })
      )
    }
  })

  it(`an opted-in repo gets an Actions runner on every enabled runner device`, async () => {
    const f = await fixture()
    const ar = await import(`@/lib/ci/actions-runners`)
    await db
      .update(devices)
      .set({ caps: [runs.CI_RUNNER_CAP, ar.ACTIONS_RUNNER_CAP], label: `Danny's Mint`, runner: { enabled: true, labels: [`exp-linux`], slots: 2, timeoutMin: 60 }, runnerTeamIds: [f.teamId] })
      .where(eq(devices.id, f.deviceRowId))
    // Not opted in yet: nothing to serve, and no registration token.
    expect(await ar.actionsRunnerTargets(f.userId, f.deviceId)).toEqual([])
    await db.update(repositories).set({ ciConfig: { enabled: true, actionsRunners: true } }).where(eq(repositories.id, f.repositoryId))
    const targets = await ar.actionsRunnerTargets(f.userId, f.deviceId)
    expect(targets).toEqual([
      {
        repositoryId: f.repositoryId,
        fullName: `org/${f.slug}`,
        url: `https://github.com/org/${f.slug}`,
        // #FEED-380: `exp-actions-runner` on every device's runner.
        labels: [`self-hosted`, `exp-actions-runner`, `linux`, `exp-linux`],
        name: `danny-s-mint-${f.slug}`,
        // #FEED-378: the device's cap and pause ride along (defaults for an older row); Docker hidden.
        memoryMaxMb: 8192,
        pauseWhenBusy: true,
        docker: false,
      },
    ])
    // #FEED-378: the owner opts the Docker socket in (kept when a client omits it).
    const { ciRouter } = await import(`@/lib/trpc/ci`)
    const caller = ciRouter.createCaller({ session: { user: { id: f.userId } }, db, request: new Request(`http://x.test`) } as never)
    const settings = { deviceId: f.deviceId, enabled: true, labels: [`exp-linux`], slots: 2, timeoutMin: 60, memoryMaxMb: 4096, pauseWhenBusy: false }
    expect((await caller.setRunner({ ...settings, actionsDocker: true })).runner).toMatchObject({ actionsDocker: true })
    expect((await caller.setRunner(settings)).runner).toMatchObject({ actionsDocker: true })
    expect(await ar.actionsRunnerTargets(f.userId, f.deviceId)).toMatchObject([{ memoryMaxMb: 4096, pauseWhenBusy: false, docker: true }])
    expect((await caller.setRunner({ ...settings, actionsDocker: false })).runner.actionsDocker).toBeUndefined()
    const minted: string[] = []
    ar.setRunnerTokenSourceForTests({
      mint: async (repo, kind) => {
        minted.push(`${kind}:${repo.fullName}`)
        return { token: `T-${kind}`, expiresAt: null }
      },
    })
    try {
      expect(await ar.actionsRunnerToken({ userId: f.userId, deviceId: f.deviceId, repositoryId: f.repositoryId, kind: `registration` })).toEqual({
        token: `T-registration`,
        expiresAt: null,
      })
      // Switched off: no new registration, but the device may still deregister.
      await db.update(repositories).set({ ciConfig: { enabled: true } }).where(eq(repositories.id, f.repositoryId))
      await expect(
        ar.actionsRunnerToken({ userId: f.userId, deviceId: f.deviceId, repositoryId: f.repositoryId, kind: `registration` })
      ).rejects.toThrow(/does not serve GitHub Actions/)
      expect((await ar.actionsRunnerToken({ userId: f.userId, deviceId: f.deviceId, repositoryId: f.repositoryId, kind: `remove` })).token).toBe(`T-remove`)
      expect(minted).toEqual([`registration:org/${f.slug}`, `remove:org/${f.slug}`])
    } finally {
      ar.setRunnerTokenSourceForTests(null)
    }
  })
})

