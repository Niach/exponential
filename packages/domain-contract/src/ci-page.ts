import fixture from "../fixtures-runtime/ci-page.json" with { type: "json" }
import { ciRunStatus, type CiRunStatus } from "./ci-run"
import { checksFirstText, formatCheckDuration, type CheckGlyph } from "./pr-checks"
import { MERGE_TRAIN_LIMITS } from "./merge-train"
import { REPO_CI_COPY } from "./repo-ci"
export { CI_KIND_FILTERS, CI_RUNS_STATUSES } from "./ci-page-search"

// #EXP-2172 (fixtures/ci-page.json): THE CI page (one root row after Devices,
// across every member team) and its badge. #EXP-2665 (Danny 2026-12-09, "just
// like in github"): ONE runs list (`ciRuns`) under four pickers, the badge =
// the running jobs (`ciRunningJobs`); the run page's context (`ciRunContext`).
// The TS reference; the desktop (domain::ci_page), iOS (ExpCore CiPage) and
// Android (domain/CiPage.kt) replay the same fixture.

export const CI_PAGE_COPY = fixture.copy
export const CI_PAGE_LIMITS = fixture.limits
export const CI_PAGE_TEST_IDS = fixture.testIds

export type CiSource = `exponential` | `github`
/** #EXP-2665: the Event picker (`all` = every kind). */
export type CiKindFilter = `all` | CiRunKind
/** #EXP-2214: what a run is for (`ciRunKind`). */
export type CiRunKind = `train` | `pull_request` | `release` | `branch`

export interface CiPageRun {
  id: string
  repositoryId: string
  number: number
  name: string
  sha: string
  ref: string | null
  trigger: string
  state: string
  /** #EXP-2724: the stored outcome (`ci_runs.conclusion`; null while
   *  pending or unknown): a finished run needs no jobs. */
  conclusion?: string | null
  pullRequestId: string | null
  createdByUserId: string | null
  provider: string
  startedAt: string | null
  completedAt: string | null
  createdAt: string
  /** #EXP-2172 redesign: what the run is about (`ci_runs.title`). */
  title: string | null
  /** #EXP-2214: the merge queue run it tests (`ci_runs.merge_train_id`). */
  mergeTrainId: string | null
}

export interface CiPageJob {
  /** #EXP-2214: the Sent back row's Open log names a job. */
  id: string
  runId: string
  check: string
  status: string
  conclusion: string | null
  runsOn: string[]
  runnerDeviceId: string | null
  provider: string
}

export interface CiPageRepo {
  id: string
  fullName: string
  /** #EXP-2214: a push to it is a release run (null = `main`). */
  defaultBranch: string | null
}

export interface CiPagePr {
  id: string
  number: number
  title: string
  repositoryId: string
  rootSessionId: string | null
  base: string
  /** #EXP-2214: open | draft | merged | closed (Open vs Merged or closed). */
  state: string
  mergeState: string | null
  /** What a `checks` PR waits for (merge-train.json `mergeWait`). */
  mergeWait: string | null
  /** person | bounces | timeout | no_checks | conflict. */
  mergeHold: string | null
  mergeNow: boolean
  /** #EXP-2994: its checks go first; `by` = the user who chose it. */
  first?: { by: string | null } | null
  mergeAttempts: number
  mergePosition: number | null
  mergeTrainId: string | null
}

/** #EXP-2214: one merge queue run (`merge_trains`, the synced columns). */
export interface CiPageTrain {
  id: string
  repositoryId: string
  base: string
  baseSha: string | null
  /** PR ids per unit (a stack bottom first). */
  units: string[][]
  state: string
  attempt: number
  bisectOf: string | null
  /** The bisect halves still to test after it. */
  pending: string[][][]
  untested: boolean
  testedSha: string | null
  createdAt: string
  finishedAt: string | null
}

/** #EXP-2214: one row of the queue's history (`merge_train_events`). */
export interface CiPageTrainEvent {
  id: string
  repositoryId: string
  pullRequestId: string
  mergeTrainId: string | null
  /** landed | failing | conflict | held | merge_now | resumed. */
  kind: string
  base: string
  attempt: number
  reason: string | null
  checks: string[]
  ciJobId: string | null
  jobUrl: string | null
  files: string[]
  sha: string | null
  byUserId: string | null
  createdAt: string
}

export interface CiPageInput {
  runs: CiPageRun[]
  jobs: CiPageJob[]
  repos: CiPageRepo[]
  pullRequests: CiPagePr[]
  /** The people a run names (its author), from the users shape. */
  users: CiPageUser[]
  /** #EXP-2214: the merge queue's runs and history. */
  trains: CiPageTrain[]
  trainEvents: CiPageTrainEvent[]
  now: string
}

export interface CiPageUser {
  id: string
  name: string
  image: string | null
}

const msOf = (value: string | null | undefined): number | null => {
  if (!value) return null
  const ms = Date.parse(value)
  return Number.isNaN(ms) ? null : ms
}

/** The one status table (ci-page.json `statusTones`): running is the only
 *  blue, moving mark; queued and cancelled stay neutral. */
export type CiStatusTone = `neutral` | `info` | `success` | `danger`
export const CI_STATUS_TONES = fixture.statusTones as Record<CiRunStatus, { glyph: CheckGlyph; tone: CiStatusTone }>

/** A run's source; anything but `github` is ours. */
export function ciSource(provider: string): CiSource {
  return provider === `github` ? `github` : `exponential`
}

/** When a run counts as started for the order (its start, else its row). */
function runAt(run: Pick<CiPageRun, `startedAt` | `createdAt`>): number {
  return msOf(run.startedAt) ?? msOf(run.createdAt) ?? 0
}

function statusOf(run: CiPageRun, jobs: readonly CiPageJob[]): CiRunStatus {
  return ciRunStatus(
    run.state,
    jobs.filter((job) => job.runId === run.id),
    run.conclusion
  ).status
}

/** #EXP-2214 (ci-page.json `kindCases`): what a run is for. A merge queue
 *  run (its trigger, its train, an `exp-train/` ref); a pull request's (its
 *  PR, or the pull_request trigger); a RELEASE run (a tag, a manual or
 *  scheduled run, a push to the repository's default branch, `main` when
 *  unknown); anything else is a BRANCH run (a push to another branch). */
export function ciRunKind(
  run: Pick<CiPageRun, `trigger` | `mergeTrainId` | `ref` | `pullRequestId` | `repositoryId`>,
  repos: readonly CiPageRepo[]
): CiRunKind {
  if (run.trigger === `merge_train` || run.mergeTrainId || (run.ref ?? ``).startsWith(`exp-train/`)) return `train`
  if (run.pullRequestId || run.trigger === `pull_request`) return `pull_request`
  if (run.trigger === `tag` || run.trigger === `manual` || run.trigger === `schedule`) return `release`
  const branch = repos.find((repo) => repo.id === run.repositoryId)?.defaultBranch ?? `main`
  return run.trigger === `push` && run.ref === branch ? `release` : `branch`
}

export interface CiRunListRow {
  id: string
  status: CiRunStatus
  statusLabel: string
  glyph: CheckGlyph
  tone: CiStatusTone
  /** The commit / PR line (`title`), else the merge train batch, else the
   *  pipeline's name. */
  title: string
  /** `name #n`. */
  workflow: string
  repositoryId: string
  repository: string
  /** The repository's own name (after the owner). */
  repo: string
  ref: string
  sha: string
  trigger: string
  source: CiSource
  sourceLabel: string
  sourceIcon: `github` | `brand-exponential`
  /** null before it started. */
  duration: string | null
  /** When it started, else when it was queued (the age, relative). */
  at: string
  author: CiPageUser | null
  /** #EXP-2247: what it is for (`ciRunKind`). */
  kind: CiRunKind
  /** Its pull request's `#n`, else null. */
  identifier: string | null
  /** #EXP-2247 wide: `#n · repo · kind · workflow` (`#n` only for a known
   *  PR; the kind is copy.kindWords[kind], a branch run's own ref). */
  subtitle: string
  /** #EXP-2247 phones: `#n · repo · duration` (else copy.waitingForRunner);
   *  phones draw no trailing meta. */
  phoneSubtitle: string
}


function triggerText(run: CiPageRun, pullRequests: readonly CiPagePr[]): string {
  if (run.trigger === `pull_request` && run.pullRequestId) {
    const pr = pullRequests.find((p) => p.id === run.pullRequestId)
    if (pr) return CI_PAGE_COPY.pullRequest.replace(`{number}`, String(pr.number))
  }
  return (CI_PAGE_COPY.triggers as Record<string, string>)[run.trigger] ?? run.trigger
}

export function repoName(repos: readonly CiPageRepo[], id: string): string {
  return repos.find((repo) => repo.id === id)?.fullName ?? CI_PAGE_COPY.unknownRepository
}

/** A merge queue run is its batch: `Testing #a, #b together` (#EXP-2214:
 *  its train's units, else, running, the repo's testing PRs). */
function batchTitle(run: CiPageRun, input: Pick<CiPageInput, `pullRequests` | `trains`>): string | null {
  const pullRequests = input.pullRequests
  const train = run.mergeTrainId ? input.trains.find((t) => t.id === run.mergeTrainId) : undefined
  if (train) {
    const numbers = train.units.flat().flatMap((id) => {
      const pr = pullRequests.find((p) => p.id === id)
      return pr ? [pr.number] : []
    })
    if (numbers.length === 1) return CI_PAGE_COPY.batchOne.replace(`{number}`, `#${numbers[0]}`)
    if (numbers.length > 1) return CI_PAGE_COPY.batchTitle.replace(`{numbers}`, numbers.map((n) => `#${n}`).join(`, `))
  }
  if (run.trigger !== `merge_train` || run.state !== `pending`) return null
  const members = pullRequests
    .filter((pr) => pr.repositoryId === run.repositoryId && pr.mergeState === `testing`)
    .map((pr) => pr.number)
    .sort((a, b) => a - b)
  if (members.length === 0) return null
  return CI_PAGE_COPY.batchTitle.replace(`{numbers}`, members.map((n) => `#${n}`).join(`, `))
}

/** #EXP-2247: a finished merge queue run's title, `Merge queue: #a, #b`
 *  over its train's PRs; null for an unknown train. */
function queueRunTitle(run: CiPageRun, input: Pick<CiPageInput, `pullRequests` | `trains`>): string | null {
  const train = run.mergeTrainId ? input.trains.find((t) => t.id === run.mergeTrainId) : undefined
  if (!train) return null
  const numbers = train.units.flat().flatMap((id) => {
    const pr = input.pullRequests.find((p) => p.id === id)
    return pr ? [`#${pr.number}`] : []
  })
  return numbers.length > 0 ? CI_PAGE_COPY.queueRun.replace(`{numbers}`, numbers.join(`, `)) : null
}

/** One row of the list (both form factors' strings). */
export function ciRunRow(run: CiPageRun, input: CiPageInput, known: CiRunStatus | null = null): CiRunListRow {
  const at = msOf(input.now) ?? 0
  // #EXP-2665: a caller that already knows the status (from its own jobs
  // index) skips the scan over every job.
  const status = known ?? statusOf(run, input.jobs)
  const source = ciSource(run.provider)
  const started = msOf(run.startedAt)
  const repository = repoName(input.repos, run.repositoryId)
  const repo = repository.split(`/`).pop() ?? repository
  const ref = run.ref ?? REPO_CI_COPY.runs.noRef
  const sha = run.sha.slice(0, 7)
  const workflow = `${run.name} #${run.number}`
  const trigger = triggerText(run, input.pullRequests)
  const pr = run.pullRequestId ? input.pullRequests.find((p) => p.id === run.pullRequestId) : undefined
  const duration = started === null ? null : formatCheckDuration((msOf(run.completedAt) ?? at) - started)
  const kind = ciRunKind(run, input.repos)
  const live = status === `running` || status === `queued`
  const identifier = pr ? `#${pr.number}` : null
  const kindWord = kind === `branch` ? ref : (CI_PAGE_COPY.kindWords as Record<CiRunKind, string>)[kind]
  return {
    id: run.id,
    status,
    statusLabel: REPO_CI_COPY.status[status],
    ...CI_STATUS_TONES[status],
    // #EXP-2214: a tag run reads as its tag (`ios-v0.14.150`); #EXP-2247: a
    // FINISHED merge queue run reads `Merge queue: #a, #b` (copy.queueRun).
    title: (run.trigger === `tag` && run.ref ? run.ref : null) ?? run.title ?? (live ? batchTitle(run, input) : queueRunTitle(run, input)) ?? pr?.title ?? run.name,
    workflow,
    repositoryId: run.repositoryId,
    repository,
    repo,
    ref,
    sha,
    trigger,
    source,
    sourceLabel: CI_PAGE_COPY.sources[source],
    sourceIcon: source === `github` ? `github` : `brand-exponential`,
    duration,
    at: run.startedAt ?? run.createdAt,
    author: run.createdByUserId ? (input.users.find((user) => user.id === run.createdByUserId) ?? null) : null,
    kind,
    identifier,
    subtitle: [identifier, repo, kindWord, workflow].filter((part) => part !== null).join(` · `),
    phoneSubtitle: [identifier, repo, duration ?? (live ? CI_PAGE_COPY.waitingForRunner : REPO_CI_COPY.status[status])].filter((part) => part !== null).join(` · `),
  }
}

// ── #EXP-2214 THE RUN PAGE'S CONTEXT ─────────────────────────────────────

const listOf = (items: string[], max: number): string =>
  items.length <= max ? items.join(`, `) : `${items.slice(0, max).join(`, `)} +${items.length - max}`

export interface CiRunOutcome {
  pullRequestId: string
  identifier: string
  title: string
  text: string
  glyph: string
  tone: CiStatusTone | `warning`
  /** A failing PR's red job IN THIS RUN (Open log selects it). */
  jobId: string | null
}

export interface CiRunContext {
  kind: CiRunKind
  /** copy.kinds[kind]; a pull request run `Pull request #n`. */
  badge: string
  /** A merge queue run's batch title (`Testing #a, #b together`), else null
   *  (the run keeps its own title). */
  title: string | null
  /** A merge queue run: copy.queue.base over its train (`main @ 3db841e`). */
  caption: string | null
  /** A merge queue run: what happened to each PR of its train, in unit
   *  order (none for other kinds or an unknown train). */
  outcome: CiRunOutcome[]
}

/** `runContextCases`: what the run page says about WHY the run exists. A
 *  merge queue run lists its train's PRs: the PR's latest landed / failing /
 *  conflict event of that train decides (landed = copy.queue.outcome.landed
 *  over the sha, an untested train copy.queue.outcome.untested; failing =
 *  .failing over the checks and tries, Open log when its job is one of this
 *  run's; conflict = .conflict over the files), else still testing in it =
 *  .testing, else .requeued (an innocent unit of a red batch, a cancelled
 *  run). */
export function ciRunContext(
  run: CiPageRun,
  input: Pick<CiPageInput, `repos` | `pullRequests` | `trains` | `trainEvents` | `jobs` | `runs`>
): CiRunContext {
  const kind = ciRunKind(run, input.repos)
  const kinds = CI_PAGE_COPY.kinds as Record<CiRunKind, string>
  const pr = run.pullRequestId ? input.pullRequests.find((p) => p.id === run.pullRequestId) : undefined
  const badge = kind === `pull_request` && pr ? CI_PAGE_COPY.pullRequest.replace(`{number}`, String(pr.number)) : kinds[kind]
  const train = run.mergeTrainId ? input.trains.find((t) => t.id === run.mergeTrainId) : undefined
  if (kind !== `train` || !train) return { kind, badge, title: kind === `train` ? batchTitle(run, input) : null, caption: null, outcome: [] }
  const copy = CI_PAGE_COPY.queue
  const out = copy.outcome
  const tries = (n: number) => copy.tries.replace(`{n}`, String(n)).replace(`{max}`, String(MERGE_TRAIN_LIMITS.bounces))
  const outcome = train.units.flat().flatMap((id): CiRunOutcome[] => {
    const member = input.pullRequests.find((p) => p.id === id)
    if (!member) return []
    const event = input.trainEvents
      .filter((e) => e.pullRequestId === id && e.mergeTrainId === train.id && (e.kind === `landed` || e.kind === `failing` || e.kind === `conflict`))
      .sort((a, b) => (msOf(b.createdAt) ?? 0) - (msOf(a.createdAt) ?? 0))[0]
    const base = { pullRequestId: id, identifier: `#${member.number}`, title: member.title }
    if (event?.kind === `landed`) {
      return [{ ...base, text: train.untested ? out.untested : out.landed.replace(`{sha}`, (event.sha ?? ``).slice(0, 7)), glyph: train.untested ? `zap` : `ci-passed`, tone: train.untested ? `warning` : `success`, jobId: null }]
    }
    if (event?.kind === `failing`) {
      const job = event.ciJobId ? input.jobs.find((j) => j.id === event.ciJobId && j.runId === run.id) : undefined
      return [{ ...base, text: out.failing.replace(`{checks}`, listOf(event.checks, 2)).replace(`{tries}`, tries(event.attempt)), glyph: `ci-failed`, tone: `danger`, jobId: job?.id ?? null }]
    }
    if (event?.kind === `conflict`) {
      return [{ ...base, text: out.conflict.replace(`{files}`, listOf(event.files.map((f) => f.split(`/`).pop() ?? f), 2)).replace(`{tries}`, tries(event.attempt)), glyph: `pr-conflict`, tone: `danger`, jobId: null }]
    }
    if (member.mergeState === `testing` && member.mergeTrainId === train.id) return [{ ...base, text: out.testing, glyph: `ci-running`, tone: `info`, jobId: null }]
    return [{ ...base, text: out.requeued, glyph: `ci-queued`, tone: `neutral`, jobId: null }]
  })
  return {
    kind,
    badge,
    title: batchTitle(run, input),
    caption: train.baseSha ? copy.base.replace(`{base}`, train.base).replace(`{sha}`, train.baseSha.slice(0, 7)) : train.base,
    outcome,
  }
}

// ── #EXP-2665 THE RUNS LIST (GitHub Actions style) ────────────────────────
// Danny 2026-12-09: "i just wanna see what runs currently is queded has run
// and detail view. just like in github". ONE list: running, then queued,
// then finished newest first; filters for status, repository, branch and
// event; nothing asks the viewer to act. The badge counts running jobs.

export type CiRunsStatus = `all` | `running` | `queued` | `passed` | `failed` | `cancelled`

export interface CiRunsFilter {
  status: CiRunsStatus
  repositoryId: string | null
  /** A run's ref. */
  branch: string | null
  /** `ciRunKind` (the old Merge queue tab is `train`). */
  event: CiKindFilter
}

export const CI_RUNS_ALL: CiRunsFilter = { status: `all`, repositoryId: null, branch: null, event: `all` }

export interface CiRunsRow extends CiRunListRow {
  /** Wide subtitle: `repo · ref · trigger · workflow`. */
  detail: string
  /** Phones: `repo · ref` (the age follows, drawn relative). */
  phoneDetail: string
  /** The duration, else its status label. */
  meta: string
}

/** The jobs of each run, read once (a status per run never rescans every
 *  job). */
function jobsByRun(jobs: readonly CiPageJob[]): Map<string, CiPageJob[]> {
  const out = new Map<string, CiPageJob[]>()
  for (const job of jobs) {
    const list = out.get(job.runId)
    if (list) list.push(job)
    else out.set(job.runId, [job])
  }
  return out
}

const RUNS_LIVE_RANK: Record<CiRunStatus, number> = { running: 0, queued: 1, passed: 2, failed: 2, cancelled: 2 }

/** The runs of the window (live always; finished within `recentDays`), each
 *  with its status, in list order: running, queued (a pull request that goes
 *  first leads, #EXP-2994), then finished, newest first within each, ties by
 *  id. */
function runsInWindow(input: Pick<CiPageInput, `runs` | `jobs` | `now`>, isFirst: (run: CiPageRun) => boolean = () => false): Array<{ run: CiPageRun; status: CiRunStatus }> {
  const now = msOf(input.now) ?? 0
  const since = now - CI_PAGE_LIMITS.recentDays * 86_400_000
  const byRun = jobsByRun(input.jobs)
  const out: Array<{ run: CiPageRun; status: CiRunStatus; at: number; first: boolean }> = []
  for (const run of input.runs) {
    const status = ciRunStatus(run.state, byRun.get(run.id) ?? [], run.conclusion).status
    const at = runAt(run)
    if (RUNS_LIVE_RANK[status] === 2 && at < since) continue
    out.push({ run, status, at, first: status === `queued` && isFirst(run) })
  }
  out.sort((a, b) => RUNS_LIVE_RANK[a.status] - RUNS_LIVE_RANK[b.status] || Number(b.first) - Number(a.first) || b.at - a.at || (a.run.id < b.run.id ? -1 : a.run.id > b.run.id ? 1 : 0))
  return out
}

/** THE runs list (ci-page.json `runsCases`). */
export function ciRuns(input: CiPageInput, filter: CiRunsFilter): CiRunsRow[] {
  const rows: CiRunsRow[] = []
  const firstOf = (run: CiPageRun) =>
    run.pullRequestId && ciSource(run.provider) !== `github` ? (input.pullRequests.find((pr) => pr.id === run.pullRequestId)?.first ?? null) : null
  for (const { run, status } of runsInWindow(input, (run) => firstOf(run) !== null)) {
    if (filter.status !== `all` && status !== filter.status) continue
    if (filter.repositoryId && run.repositoryId !== filter.repositoryId) continue
    if (filter.branch && run.ref !== filter.branch) continue
    if (filter.event !== `all` && ciRunKind(run, input.repos) !== filter.event) continue
    const row = ciRunRow(run, input, status)
    // #EXP-2994: a waiting run whose pull request goes first says so.
    const first = status === `queued` ? firstOf(run) : null
    const meta = row.duration ?? (first ? checksFirstText(input.users.find((user) => user.id === first.by)?.name ?? null) : row.statusLabel)
    rows.push({
      ...row,
      detail: [row.repo, row.ref, row.trigger, row.workflow].join(` · `),
      phoneDetail: [row.repo, row.ref].join(` · `),
      meta,
    })
    if (rows.length >= CI_PAGE_LIMITS.runsList) break
  }
  return rows
}

/** The repository picker: All repositories, then every repository with a
 *  run in the window, by name. */
export function ciRunsRepoOptions(input: Pick<CiPageInput, `runs` | `jobs` | `repos` | `now`>): Array<{ label: string; value: string }> {
  const ids = [...new Set(runsInWindow(input).map(({ run }) => run.repositoryId))]
  const named = ids.map((id) => ({ label: repoName(input.repos, id), value: id }))
  named.sort((a, b) => (a.label < b.label ? -1 : a.label > b.label ? 1 : a.value < b.value ? -1 : 1))
  return [{ label: CI_PAGE_COPY.runs.repositories.all, value: `all` }, ...named]
}

/** The branch picker (ci-page.json `branchCases`): All branches, then the
 *  distinct refs of the window's runs (of `repositoryId` when given) by
 *  their newest run; merge queue refs and tag runs left out. */
export function ciRunsBranchOptions(
  input: Pick<CiPageInput, `runs` | `jobs` | `now`>,
  repositoryId: string | null
): Array<{ label: string; value: string }> {
  const newest = new Map<string, number>()
  for (const run of input.runs) {
    if (repositoryId && run.repositoryId !== repositoryId) continue
    if (!run.ref || run.trigger === `tag` || run.ref.startsWith(`exp-train/`)) continue
    const at = runAt(run)
    if (at > (newest.get(run.ref) ?? -Infinity)) newest.set(run.ref, at)
  }
  const inWindow = new Set(runsInWindow(input).map(({ run }) => run.ref))
  const refs = [...newest.entries()]
    .filter(([ref]) => inWindow.has(ref))
    .sort((a, b) => b[1] - a[1] || (a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : 0))
    .slice(0, CI_PAGE_LIMITS.branchOptions)
    .map(([ref]) => ({ label: ref, value: ref }))
  return [{ label: CI_PAGE_COPY.runs.branches.all, value: `all` }, ...refs]
}

/** THE CI badge (#EXP-2665, nav-badges.json destination `ci`,
 *  `runningJobsCases`): the jobs in progress of the runs still pending,
 *  `muted`; 0 = no badge. */
export function ciRunningJobs(input: {
  runs: readonly Pick<CiPageRun, `id` | `state`>[]
  jobs: readonly Pick<CiPageJob, `runId` | `status`>[]
}): { count: number; tone: `muted` } {
  const pending = new Set<string>()
  for (const run of input.runs) if (run.state === `pending`) pending.add(run.id)
  let count = 0
  for (const job of input.jobs) if (job.status === `in_progress` && pending.has(job.runId)) count++
  return { count, tone: `muted` }
}
