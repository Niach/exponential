// @vitest-environment node
import { createHmac } from "node:crypto"
import { afterAll, afterEach, beforeEach, describe, expect, it, vi } from "vitest"
import { eq, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { boards, branchPushes, ciRuns, commitChecks, issues, pullRequestChecks, pullRequests, repositories, teamMembers, teams } from "@/db/schema"
import { probeRealDb, retryingConflict } from "@/test/real-db"

// #EXP-2863: the rows a GitHub delivery is about, against the migrated
// Postgres and through the route itself: the connected GitHub rows of the
// sending installation, and the hosted repositories mirroring there whose
// own team connected it. A shared `owner/name` is never enough.

const planned: Array<{ repositoryId: string; trigger: string }> = []
vi.mock(`@/lib/ci/runs`, async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/ci/runs")>()),
  startRun: async (args: { repositoryId: string; trigger: string }) => {
    planned.push({ repositoryId: args.repositoryId, trigger: args.trigger })
    return null
  },
}))
const edges: string[] = []
vi.mock(`@/lib/merge-train/worker`, async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/merge-train/worker")>()),
  mergeTrainEdge: (scope: { repositoryId?: string }) => void edges.push(scope.repositoryId ?? ``),
  // Its own pass over the repository would read the forge.
  onPullRequestPush: async () => null,
}))
const asked: string[] = []
vi.mock(`@/lib/integrations/github-app`, async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/integrations/github-app")>()),
  resolveRepoInstallationToken: async (fullName: string) => {
    asked.push(fullName)
    return null
  },
  resolveRepoInstallationTokenInfo: async () => null,
  installationActionsAccess: async () => null,
}))

const ready = await probeRealDb(`SELECT to_regclass('public.commit_checks') IS NOT NULL AS ok`)
if (!ready.ok) console.info(`[github webhook.real-db] skipped: ${ready.reason}`)

const { Route } = await import(`@/routes/api/webhooks/github`)
const { drainCiTriggers } = await import(`@/lib/ci/triggers`)
const post = (Route.options as unknown as { server: { handlers: { POST: (ctx: { request: Request }) => Promise<Response> } } }).server.handlers.POST

const SECRET = `test-webhook-secret`
// Its own ids: an installation's events change every row bound to it.
const HERE = 1_000_000_000 + Math.floor(Math.random() * 1_000_000_000)
const ELSEWHERE = HERE + 1
/** Every request the code tried to send: none belongs here. */
const requested: string[] = []
const id8 = () => crypto.randomUUID().slice(0, 8)
const made = { teams: [] as string[], users: [] as string[] }
const list = (ids: string[]) => sql.raw(`('${ids.join(`','`)}')`)
afterAll(async () => {
  if (!ready.ok) return
  if (made.teams.length) await retryingConflict(() => db.execute(sql`DELETE FROM teams WHERE id IN ${list(made.teams)}`))
  if (made.users.length) await retryingConflict(() => db.execute(sql`DELETE FROM users WHERE id IN ${list(made.users)}`))
})
beforeEach(() => {
  process.env.GITHUB_WEBHOOK_SECRET = SECRET
  planned.length = 0
  edges.length = 0
  requested.length = 0
  vi.stubGlobal(`fetch`, async (input: unknown) => {
    requested.push(String(input instanceof Request ? input.url : input))
    throw new Error(`no network in this suite`)
  })
})
afterEach(() => {
  vi.unstubAllGlobals()
  expect(requested).toEqual([])
})

async function deliver(event: string, payload: Record<string, unknown>): Promise<void> {
  const body = JSON.stringify(payload)
  const res = await post({
    request: new Request(`http://localhost/api/webhooks/github`, {
      method: `POST`,
      headers: { "x-github-event": event, "x-hub-signature-256": `sha256=${createHmac(`sha256`, SECRET).update(body).digest(`hex`)}` },
      body,
    }),
  })
  expect(res.status).toBe(200)
  await drainCiTriggers()
}

async function team() {
  const owner = `gwh-${id8()}`
  await db.execute(sql`
    INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
    VALUES (${owner}, 'Tester', ${`${owner}@gwh.test`}, true, false, now(), now())
  `)
  made.users.push(owner)
  const slug = `gwh-${id8()}`
  const [row] = await db.insert(teams).values({ name: slug, slug }).returning({ id: teams.id })
  made.teams.push(row!.id)
  await db.insert(teamMembers).values({ teamId: row!.id, userId: owner, role: `owner` })
  return { id: row!.id, owner }
}

async function repo(teamId: string, fullName: string, over: Partial<typeof repositories.$inferInsert>) {
  const [row] = await db.insert(repositories).values({ teamId, fullName, defaultBranch: `main`, ...over }).returning({ id: repositories.id })
  return row!.id
}

const github = (installationId: number | null) => ({ provider: `github` as const, ...(installationId ? { providerConfig: { installationId } } : {}) })
const mirror = (target: string) => ({ provider: `ecode` as const, sync: { mode: `mirror` as const, url: `https://github.com/${target}.git` } })

async function pull(teamId: string, repositoryId: string, url: string, head: string) {
  const [row] = await db
    .insert(pullRequests)
    .values({ teamId, repositoryId, number: 7, url, title: `T`, head, base: `main`, state: `open`, headSha: `old` })
    .returning({ id: pullRequests.id })
  return row!.id
}

/** A hosted repository and another team's GitHub repository of the same
 *  `owner/name`, each with an open PR #7 on the same branch. */
async function sameName() {
  const fullName = `same-${id8()}/app`
  const hosts = await team()
  const other = await team()
  const prefix = `GWHR`
  const [board] = await db.insert(boards).values({ teamId: hosts.id, name: `Core`, slug: `core-${id8()}`, prefix }).returning({ id: boards.id })
  const [issue] = await db
    .insert(issues)
    .values({ teamId: hosts.id, boardId: board!.id, title: `Hosted`, creatorId: hosts.owner } as typeof issues.$inferInsert)
    .returning({ id: issues.id, identifier: issues.identifier })
  // The same installation id on both: the provider alone tells them apart.
  const hosted = await repo(hosts.id, fullName, { provider: `ecode`, private: true, providerConfig: { installationId: HERE } })
  const foreign = await repo(other.id, fullName, { ...github(HERE), private: true })
  const head = `exp/part-${id8()}`
  return {
    fullName,
    head,
    issue: issue!,
    hosted,
    foreign,
    hostedPr: await pull(hosts.id, hosted, `https://app.test/t/${fullName.replace(`/`, `/repos/`)}/pulls/7`, head),
    foreignPr: await pull(other.id, foreign, `https://github.com/${fullName}/pull/7`, head),
  }
}
type World = Awaited<ReturnType<typeof sameName>>

/** Every delivery kind a repository's events arrive as. */
async function everything(w: World, installationId: number | null): Promise<void> {
  const common = { repository: { full_name: w.fullName, name: `app`, private: false }, ...(installationId ? { installation: { id: installationId } } : {}) }
  const run = { name: `gate`, status: `completed`, conclusion: `success`, head_sha: `new`, started_at: `2026-12-01T10:00:00Z`, completed_at: `2026-12-01T10:01:00Z` }
  const pr = (over: Record<string, unknown>) => ({
    html_url: `https://github.com/${w.fullName}/pull/7`,
    number: 7,
    title: `${w.issue.identifier}: T`,
    head: { ref: w.head, sha: `new`, repo: { full_name: w.fullName } },
    base: { ref: `main`, repo: { full_name: w.fullName } },
    ...over,
  })
  await deliver(`pull_request`, { ...common, action: `synchronize`, pull_request: pr({}) })
  await deliver(`check_run`, { ...common, action: `completed`, check_run: { ...run, pull_requests: [{ number: 7, head: { sha: `new` } }], check_suite: { head_branch: w.head } } })
  await deliver(`check_run`, { ...common, action: `completed`, check_run: { ...run, head_sha: `train`, pull_requests: [], check_suite: { head_branch: `exp-train/x` } } })
  await deliver(`status`, { ...common, sha: `train`, context: `legacy`, state: `success`, branches: [{ name: `exp-train/x` }] })
  await deliver(`workflow_run`, { ...common, action: `requested`, workflow_run: { id: 1, name: `CI`, event: `push`, status: `queued`, head_branch: w.head, head_sha: `new` } })
  await deliver(`push`, { ...common, ref: `refs/heads/${w.head}`, after: `abc`, head_commit: { timestamp: `2026-12-01T10:00:00Z` } })
  // A PR without a row: only the delivery's own repositories may adopt it.
  await deliver(`pull_request`, { ...common, action: `opened`, pull_request: pr({ html_url: `https://github.com/${w.fullName}/pull/8`, number: 8 }) })
  await deliver(`pull_request`, { ...common, action: `closed`, pull_request: pr({ merged: true, merged_at: `2026-12-01T10:05:00Z` }) })
}

async function recorded(repositoryId: string, pullRequestId: string) {
  const [pr] = await db.select().from(pullRequests).where(eq(pullRequests.id, pullRequestId))
  const count = async (rows: Promise<unknown[]>) => (await rows).length
  return {
    head: pr!.headSha,
    state: pr!.state,
    pulls: await count(db.select({ id: pullRequests.id }).from(pullRequests).where(eq(pullRequests.repositoryId, repositoryId))),
    prChecks: await count(db.select({ id: pullRequestChecks.id }).from(pullRequestChecks).where(eq(pullRequestChecks.pullRequestId, pullRequestId))),
    commitChecks: await count(db.select({ id: commitChecks.id }).from(commitChecks).where(eq(commitChecks.repositoryId, repositoryId))),
    runs: await count(db.select({ id: ciRuns.id }).from(ciRuns).where(eq(ciRuns.repositoryId, repositoryId))),
    pushes: await count(db.select({ branch: branchPushes.branch }).from(branchPushes).where(eq(branchPushes.repositoryId, repositoryId))),
    planned: planned.filter((run) => run.repositoryId === repositoryId).length,
    edges: edges.filter((id) => id === repositoryId).length,
  }
}
const UNTOUCHED = { head: `old`, state: `open`, pulls: 1, prChecks: 0, commitChecks: 0, runs: 0, pushes: 0, planned: 0, edges: 0 }

// A PR without a row makes a CI trigger wait for it (`PR_ROW_WAIT_MS`).
describe.skipIf(!ready.ok)(`#EXP-2863: the rows a GitHub delivery is about`, { timeout: 30_000 }, () => {
  it(`a GitHub repository's events reach its own row and nothing of a hosted one with the same name`, async () => {
    const w = await sameName()
    await everything(w, HERE)
    expect(await recorded(w.hosted, w.hostedPr)).toEqual(UNTOUCHED)
    const own = await recorded(w.foreign, w.foreignPr)
    expect(own).toMatchObject({ head: `new`, state: `merged`, pulls: 1, prChecks: 1, commitChecks: 2, runs: 1, pushes: 1 })
    expect(own.planned).toBeGreaterThan(0)
    expect(own.edges).toBeGreaterThan(0)
  })

  it(`another installation's events, or one that names none, reach no row`, async () => {
    const w = await sameName()
    for (const installationId of [ELSEWHERE, null]) {
      await everything(w, installationId)
      expect(await recorded(w.hosted, w.hostedPr)).toEqual(UNTOUCHED)
      expect(await recorded(w.foreign, w.foreignPr)).toEqual(UNTOUCHED)
    }
    // A row no installation is stored for yet waits for its own.
    await db.update(repositories).set({ providerConfig: {} }).where(eq(repositories.id, w.foreign))
    await everything(w, HERE)
    expect(await recorded(w.foreign, w.foreignPr)).toEqual(UNTOUCHED)
  })

  it(`access, visibility and rename events change the installation's own GitHub rows only`, async () => {
    const w = await sameName()
    const row = async (id: string) => (await db.select().from(repositories).where(eq(repositories.id, id)))[0]!
    const before = await row(w.hosted)
    const events: Array<{ event: string; payload: Record<string, unknown>; changed: (now: typeof repositories.$inferSelect) => void }> = [
      {
        event: `installation_repositories`,
        payload: { action: `added`, repositories_added: [{ full_name: w.fullName, private: false }] },
        changed: (now) => expect(now.private).toBe(false),
      },
      {
        event: `installation_repositories`,
        payload: { action: `removed`, repositories_removed: [{ full_name: w.fullName }] },
        changed: (now) => expect(now.inaccessibleAt).not.toBeNull(),
      },
      { event: `installation`, payload: { action: `deleted` }, changed: (now) => expect(now.inaccessibleAt).not.toBeNull() },
      {
        event: `repository`,
        payload: {
          action: `renamed`,
          repository: { name: `app2`, full_name: w.fullName.replace(`/app`, `/app2`), private: true },
          changes: { repository: { name: { from: `app` } } },
        },
        changed: (now) => expect(now.fullName).toBe(w.fullName.replace(`/app`, `/app2`)),
      },
    ]
    for (const { event, payload, changed } of events) {
      await db.update(repositories).set({ inaccessibleAt: null }).where(eq(repositories.id, w.foreign))
      const own = await row(w.foreign)
      await deliver(event, { ...payload, installation: { id: ELSEWHERE } })
      expect(await row(w.foreign), `${event} ${String(payload.action)}`).toEqual(own)
      await deliver(event, { ...payload, installation: { id: HERE } })
      changed(await row(w.foreign))
      expect(await row(w.hosted), `${event} ${String(payload.action)}`).toEqual(before)
    }
  })

  it(`the reconciler reads the state of GitHub repositories' pull requests only`, async () => {
    const w = await sameName()
    const { reconcileStaleLivePullRequests } = await import(`@/lib/integrations/pr-reconcile`)
    asked.length = 0
    await reconcileStaleLivePullRequests(new Date(Date.now() + 24 * 60 * 60_000))
    expect(asked.filter((name) => name === w.fullName)).toHaveLength(1)
  })

  it(`a mirror's check reaches the hosted repository that mirrors there, when its own team connected it through the sender`, async () => {
    const target = `Org/Mirror-${id8()}`
    const head = `exp/part-${id8()}`
    const checksOf = async (id: string) => (await db.select({ name: commitChecks.name }).from(commitChecks).where(eq(commitChecks.repositoryId, id))).length
    const [own, unconnected, elsewhere, unbound] = [await team(), await team(), await team(), await team()]
    const entry = await repo(own.id, target, github(HERE))
    await repo(elsewhere.id, target, github(ELSEWHERE))
    await repo(unbound.id, target, github(null))
    /** A hosted repository with an open PR on the mirrored branch. */
    const host = async (teamId: string, name: string, over: Partial<typeof repositories.$inferInsert>) => {
      const id = await repo(teamId, `hosted-${id8()}/${name}`, over)
      return { id, pr: await pull(teamId, id, `https://app.test/${id}/pulls/7`, head) }
    }
    const hosted = await host(own.id, `app`, mirror(target.toLowerCase()))
    const others = [
      await host(own.id, `off`, { provider: `ecode`, sync: { mode: `none`, url: `https://github.com/${target}.git` } }),
      await host(own.id, `long`, mirror(`${target}-2`)),
    ]
    for (const t of [unconnected, elsewhere, unbound]) others.push(await host(t.id, `app`, mirror(target)))

    const check = (name: string, branch: string) =>
      deliver(`check_run`, {
        action: `completed`,
        check_run: { name, status: `completed`, conclusion: `success`, head_sha: `old`, pull_requests: [], check_suite: { head_branch: branch } },
        repository: { full_name: target },
        installation: { id: HERE },
      })
    await check(`github compiles`, head)
    expect(await recorded(hosted.id, hosted.pr)).toMatchObject({ commitChecks: 1, prChecks: 1, edges: 1 })
    for (const other of others) expect(await recorded(other.id, other.pr)).toEqual(UNTOUCHED)
    // A train ref's check is the GitHub entry's; the hosted train reads its own.
    await check(`gate`, `exp-train/x`)
    expect(await checksOf(entry)).toBe(1)
    expect(await checksOf(hosted.id)).toBe(1)

    // The connection ends: the hosted repository gets none.
    await db.update(repositories).set({ inaccessibleAt: new Date() }).where(eq(repositories.id, entry))
    await db.delete(commitChecks).where(eq(commitChecks.repositoryId, hosted.id))
    await check(`github compiles`, head)
    expect(await checksOf(hosted.id)).toBe(0)
  })
})
