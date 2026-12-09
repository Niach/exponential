import fixture from "../fixtures-runtime/ci-page.json" with { type: "json" }
import { ciRunStatus, runnerOsLabel, type CiRunStatus } from "./ci-run"
import { formatCheckDuration, isFailingCheck, type CheckGlyph } from "./pr-checks"
import { MERGE_TRAIN_LIMITS, ordinal } from "./merge-train"
import { REPO_CI_COPY } from "./repo-ci"

// #EXP-2172 (fixtures/ci-page.json): THE CI page (one root row after Devices,
// across every member team) and its badge. #EXP-2214 (Danny 2026-11-28, "the
// ci page makes no sense"): four tabs, one meaning each: the MERGE QUEUE
// (what is being tested, what is next, what was sent back, what landed),
// PULL REQUESTS (one row per PR, its runs folded under it), RELEASES (tags,
// manual, scheduled and default-branch runs) and RUNNERS. The TS reference;
// the desktop (domain::ci_page), iOS (ExpCore CiPage) and Android
// (domain/CiPage.kt) replay the same fixture. #EXP-2247 (Danny 2026-12-01,
// "looks very sloppy"): THREE tabs, OVERVIEW (Needs you, Running now, then
// every finished run by day under ONE filter bar with a Kind picker; the
// Pull requests and Releases tabs are that picker now), MERGE QUEUE (no stat
// tiles: one caption per repository; quiet repositories fold into one
// section) and RUNNERS; the CI badge = the Needs you rows.

export const CI_PAGE_COPY = fixture.copy
export const CI_PAGE_LIMITS = fixture.limits
export const CI_PAGE_TEST_IDS = fixture.testIds

export type CiSource = `exponential` | `github`
export type CiFilter = `all` | `running` | `failed` | `mine`
export type CiTab = `overview` | `train` | `runners`
/** The tab order (#EXP-2247: the overview opens first). */
export const CI_TABS: readonly CiTab[] = [`overview`, `train`, `runners`]
/** #EXP-2247: the overview's Kind picker (`all` = every kind). */
export type CiKindFilter = `all` | CiRunKind
export const CI_KIND_FILTERS: readonly CiKindFilter[] = [`all`, `pull_request`, `train`, `release`, `branch`]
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

/** A session row: its starter (`userId`). */
export interface CiPageSession {
  id: string
  userId: string
}

export interface CiPageRunner {
  id: string
  label: string
  platform: string | null
  labels: string[]
  slots: number
  lastSeenAt: string | null
}

export interface CiPageInput {
  runs: CiPageRun[]
  jobs: CiPageJob[]
  repos: CiPageRepo[]
  pullRequests: CiPagePr[]
  sessions: CiPageSession[]
  runners: CiPageRunner[]
  /** The people a run names (its author), from the users shape. */
  users: CiPageUser[]
  /** #EXP-2214: the merge queue's runs and history. */
  trains: CiPageTrain[]
  trainEvents: CiPageTrainEvent[]
  viewerId: string
  now: string
  /** The viewer's clock offset from UTC in minutes (Today / Yesterday). */
  utcOffsetMinutes: number
  /** #EXP-2580: the flake registry (`ci_flakes`, read on open; absent = none). */
  flakes?: CiPageFlake[]
}

/** #EXP-2580: one registry row: a train check that passed on its retry. */
export interface CiPageFlake {
  repositoryId: string
  name: string
  flakes: number
  lastSeenAt: string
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

/** Newest first; ties by id so every platform orders alike. */
function newestFirst<T extends Pick<CiPageRun, `id` | `startedAt` | `createdAt`>>(runs: readonly T[]): T[] {
  return [...runs].sort((a, b) => runAt(b) - runAt(a) || (a.id < b.id ? -1 : a.id > b.id ? 1 : 0))
}

function statusOf(run: CiPageRun, jobs: readonly CiPageJob[]): CiRunStatus {
  return ciRunStatus(
    run.state,
    jobs.filter((job) => job.runId === run.id)
  ).status
}

/** `mine`: the viewer started the run (a push, a re-run, a GitHub actor
 *  linked to the viewer), or its pull request's chat is the viewer's. */
export function ciIsMine(
  run: Pick<CiPageRun, `createdByUserId` | `pullRequestId`>,
  viewerId: string,
  pullRequests: readonly CiPagePr[],
  sessions: readonly CiPageSession[]
): boolean {
  if (run.createdByUserId === viewerId) return true
  if (!run.pullRequestId) return false
  const pr = pullRequests.find((p) => p.id === run.pullRequestId)
  if (!pr?.rootSessionId) return false
  return sessions.some((s) => s.id === pr.rootSessionId && s.userId === viewerId)
}

export interface CiRunFilter {
  status: CiFilter
  repositoryId: string | null
  source: CiSource | null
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

export interface CiRunGroup {
  /** `in-progress`, else the local day `yyyy-mm-dd`. */
  id: string
  title: string
  rows: CiRunListRow[]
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
    phoneSubtitle: [identifier, repo, duration ?? CI_PAGE_COPY.waitingForRunner].filter((part) => part !== null).join(` · `),
  }
}

/** The runs of the filter (#EXP-2214: of `kinds` when given), newest first,
 *  at most `limits.runs`. */
export function ciRunList(input: CiPageInput, filter: CiRunFilter, kinds: readonly CiRunKind[] | null = null): CiRunListRow[] {
  const rows: CiRunListRow[] = []
  for (const run of newestFirst(input.runs)) {
    if (kinds && !kinds.includes(ciRunKind(run, input.repos))) continue
    const status = statusOf(run, input.jobs)
    const source = ciSource(run.provider)
    if (filter.repositoryId && run.repositoryId !== filter.repositoryId) continue
    if (filter.source && source !== filter.source) continue
    if (filter.status === `running` && status !== `running` && status !== `queued`) continue
    if (filter.status === `failed` && status !== `failed`) continue
    if (filter.status === `mine` && !ciIsMine(run, input.viewerId, input.pullRequests, input.sessions)) continue
    rows.push(ciRunRow(run, input))
    if (rows.length >= CI_PAGE_LIMITS.runs) break
  }
  return rows
}

const MONTHS = fixture.copy.months

/** The local day of an instant, `yyyy-mm-dd`, at the viewer's offset. */
function localDay(ms: number, offsetMinutes: number): string {
  return new Date(ms + offsetMinutes * 60_000).toISOString().slice(0, 10)
}

/** A day's section title: Today, Yesterday, else `27 Nov` (+ the year
 *  when it is not this year's). */
export function ciDayTitle(day: string, now: string, offsetMinutes: number): string {
  const nowMs = msOf(now) ?? 0
  const today = localDay(nowMs, offsetMinutes)
  if (day === today) return CI_PAGE_COPY.today
  if (day === localDay(nowMs - 86_400_000, offsetMinutes)) return CI_PAGE_COPY.yesterday
  const [y, m, d] = day.split(`-`)
  const label = `${Number(d)} ${MONTHS[Number(m) - 1]}`
  return y === today.slice(0, 4) ? label : `${label} ${y}`
}

/** #EXP-2247: the overview's history: the FINISHED runs of the filter (the
 *  live ones are Running now), one section per local day, newest first. */
export function ciRunGroups(input: CiPageInput, filter: CiRunFilter, kinds: readonly CiRunKind[] | null = null): CiRunGroup[] {
  const rows = ciRunList(input, filter, kinds)
  const groups: CiRunGroup[] = []
  for (const row of rows) {
    if (row.status === `running` || row.status === `queued`) continue
    const day = localDay(msOf(row.at) ?? 0, input.utcOffsetMinutes)
    const last = groups[groups.length - 1]
    if (last && last.id === day) last.rows.push(row)
    else groups.push({ id: day, title: ciDayTitle(day, input.now, input.utcOffsetMinutes), rows: [row] })
  }
  return groups
}

/** The repository pick: `All repositories`, then every repository that has
 *  a run, by name. */
export function ciRepoOptions(input: Pick<CiPageInput, `runs` | `repos`>): Array<{ label: string; value: string }> {
  const ids = [...new Set(input.runs.map((run) => run.repositoryId))]
  const named = ids.map((id) => ({ label: repoName(input.repos, id), value: id }))
  named.sort((a, b) => (a.label < b.label ? -1 : a.label > b.label ? 1 : a.value < b.value ? -1 : 1))
  return [{ label: CI_PAGE_COPY.repositories.all, value: `all` }, ...named]
}

/** A runner is online while its last beat is younger than this. */
export const RUNNER_ONLINE_MS: number = fixture.limits.runnerOnlineMs

function online(runner: CiPageRunner, now: number): boolean {
  const seen = msOf(runner.lastSeenAt)
  return seen !== null && now - seen < RUNNER_ONLINE_MS
}

/** The toolbar's runner chip (it opens the Runners tab): `{online} of
 *  {total} runners`, a green dot while one is online. Null without runners. */
export function ciRunnerChip(input: Pick<CiPageInput, `runners` | `now`>): { label: string; online: boolean } | null {
  if (input.runners.length === 0) return null
  const at = msOf(input.now) ?? 0
  const count = input.runners.filter((runner) => online(runner, at)).length
  return {
    label: CI_PAGE_COPY.runnerChip.replace(`{online}`, String(count)).replace(`{total}`, String(input.runners.length)),
    online: count > 0,
  }
}

// ── #EXP-2247 OVERVIEW: NEEDS YOU + RUNNING NOW ─────────────────────────

const STATUS_RANK: CiRunStatus[] = [`failed`, `running`, `queued`, `passed`, `cancelled`]

/** One Needs you row: a thing waiting on the viewer, with its one action. */
export interface CiNeedsRow {
  /** `pr.<id>` | `run.<id>`. */
  id: string
  pullRequestId: string | null
  /** The run a press opens; null = the press opens the PR. */
  runId: string | null
  title: string
  /** Wide: `#n · repo · what happened`. */
  subtitle: string
  /** Phones: `#n · what happened`. */
  phoneSubtitle: string
  glyph: string
  tone: CiStatusTone | `warning`
  /** Open log (a red job of ours or a forge's page) or Resume. */
  action: CiQueueAction
  jobId: string | null
  url: string | null
  /** When it happened (the order). */
  at: string
}

/** A run's red checks (its failing jobs, in job order). */
function failedJobs(run: CiPageRun, jobs: readonly CiPageJob[]): CiPageJob[] {
  return jobs.filter((job) => job.runId === run.id && isFailingCheck(job))
}

/** NEEDS YOU (ci-page.json `needsCases`): what waits on the viewer, newest
 *  first (ties by id). Per OPEN (or draft) pull request of the viewer's
 *  (its root session is theirs), the first that applies: sent back with a
 *  CONFLICT (copy.queue.conflictIn over its latest conflict event's files,
 *  else copy.queue.waits.conflict); HELD by the limits (copy.queue.holds,
 *  Resume; a person's Hold is theirs to lift, not listed); FAILING: the
 *  merge queue's `failing` (its latest failing event: copy.queue.failedIn
 *  over its checks, Open log = its job, else its URL), else its checks red
 *  (the newest run per pipeline name rolls up to failed: copy.queue.failedIn
 *  over that run's red jobs, Open log = the first). A PR in the queue
 *  (queued / testing) is the queue's business, never listed. Then per
 *  RELEASE pipeline (repository + name of `release` runs, anyone's): its
 *  newest run failed (the next green one clears it), title = its run row's,
 *  `repo · copy.kindWords.release · failed in`. */
export function ciNeedsYou(
  input: Pick<CiPageInput, `runs` | `jobs` | `pullRequests` | `sessions` | `viewerId` | `repos` | `trainEvents`>
): CiNeedsRow[] {
  const copy = CI_PAGE_COPY.queue
  const rows: CiNeedsRow[] = []
  const short = (id: string) => repoName(input.repos, id).split(`/`).pop() ?? repoName(input.repos, id)
  const failedIn = (checks: string[]) => copy.failedIn.replace(`{checks}`, listOf(checks, 2))
  const line = (parts: Array<string | null>) => parts.filter((part): part is string => part !== null && part !== ``).join(` · `)
  const runs = newestFirst(input.runs)
  for (const pr of input.pullRequests) {
    if (pr.state !== `open` && pr.state !== `draft`) continue
    if (pr.mergeState === `queued` || pr.mergeState === `testing`) continue
    const mine = pr.rootSessionId !== null && input.sessions.some((s) => s.id === pr.rootSessionId && s.userId === input.viewerId)
    if (!mine) continue
    const ident = `#${pr.number}`
    const repo = short(pr.repositoryId)
    const events = input.trainEvents
      .filter((e) => e.pullRequestId === pr.id)
      .sort((a, b) => (msOf(b.createdAt) ?? 0) - (msOf(a.createdAt) ?? 0) || (a.id < b.id ? -1 : 1))
    const base = { id: `pr.${pr.id}`, pullRequestId: pr.id, title: pr.title }
    const push = (what: string, rest: Omit<CiNeedsRow, `id` | `pullRequestId` | `title` | `subtitle` | `phoneSubtitle`>) =>
      rows.push({ ...base, subtitle: line([ident, repo, what]), phoneSubtitle: line([ident, what]), ...rest })
    if (pr.mergeState === `conflict`) {
      const event = events.find((e) => e.kind === `conflict`)
      const what = event && event.files.length > 0 ? copy.conflictIn.replace(`{files}`, listOf(event.files.map((f) => f.split(`/`).pop() ?? f), 2)) : copy.waits.conflict
      push(what, { runId: null, glyph: `pr-conflict`, tone: `danger`, action: null, jobId: null, url: null, at: event?.createdAt ?? `` })
      continue
    }
    if (pr.mergeState === `held` && pr.mergeHold !== null && pr.mergeHold !== `person`) {
      const holds = copy.holds as Record<string, string>
      const event = events.find((e) => e.kind === `held`)
      push(holds[pr.mergeHold] ?? holds.person!, { runId: null, glyph: `pr-hold`, tone: `warning`, action: `resume`, jobId: null, url: null, at: event?.createdAt ?? `` })
      continue
    }
    if (pr.mergeState === `failing`) {
      const event = events.find((e) => e.kind === `failing`)
      if (event) {
        const job = event.ciJobId ? input.jobs.find((j) => j.id === event.ciJobId) : undefined
        const log = job || event.jobUrl ? (`open-log` as const) : null
        push(event.checks.length > 0 ? failedIn(event.checks) : copy.waits.failing, {
          runId: job?.runId ?? null,
          glyph: `ci-failed`,
          tone: `danger`,
          action: log,
          jobId: job?.id ?? null,
          url: log && !job ? event.jobUrl : null,
          at: event.createdAt,
        })
        continue
      }
    }
    const newestPerName = new Map<string, CiPageRun>()
    for (const run of runs) if (run.pullRequestId === pr.id && !newestPerName.has(run.name)) newestPerName.set(run.name, run)
    const red = [...newestPerName.values()].find((run) => statusOf(run, input.jobs) === `failed`)
    if (!red) continue
    const jobs = failedJobs(red, input.jobs)
    push(jobs.length > 0 ? failedIn(jobs.map((j) => j.check)) : REPO_CI_COPY.status.failed, {
      runId: red.id,
      glyph: `ci-failed`,
      tone: `danger`,
      action: jobs.length > 0 ? `open-log` : null,
      jobId: jobs[0]?.id ?? null,
      url: null,
      at: red.completedAt ?? red.startedAt ?? red.createdAt,
    })
  }
  const seen = new Set<string>()
  for (const run of runs) {
    if (ciRunKind(run, input.repos) !== `release`) continue
    const key = `${run.repositoryId}\u0000${run.name}`
    if (seen.has(key)) continue
    seen.add(key)
    if (statusOf(run, input.jobs) !== `failed`) continue
    const jobs = failedJobs(run, input.jobs)
    const what = jobs.length > 0 ? failedIn(jobs.map((j) => j.check)) : REPO_CI_COPY.status.failed
    const repo = short(run.repositoryId)
    rows.push({
      id: `run.${run.id}`,
      pullRequestId: null,
      runId: run.id,
      title: (run.trigger === `tag` && run.ref ? run.ref : null) ?? run.title ?? run.name,
      subtitle: line([repo, CI_PAGE_COPY.kindWords.release, what]),
      phoneSubtitle: line([repo, what]),
      glyph: `ci-failed`,
      tone: `danger`,
      action: jobs.length > 0 ? `open-log` : null,
      jobId: jobs[0]?.id ?? null,
      url: null,
      at: run.completedAt ?? run.startedAt ?? run.createdAt,
    })
  }
  return rows.sort((a, b) => (msOf(b.at) ?? 0) - (msOf(a.at) ?? 0) || (a.id < b.id ? -1 : a.id > b.id ? 1 : 0))
}

/** nav-badges.json destination `ci` (#EXP-2247): the Needs you rows,
 *  `attention`; none = no badge (live runs never badge). */
export function ciBadge(
  input: Pick<CiPageInput, `runs` | `jobs` | `pullRequests` | `sessions` | `viewerId` | `repos` | `trainEvents`>
): { count: number; tone: `attention` } {
  return { count: ciNeedsYou(input).length, tone: `attention` }
}

/** One Running now row: a live merge queue run, or a live run of any other
 *  kind. */
export interface CiLiveRow {
  /** `train.<id>` | `run.<id>`. */
  id: string
  title: string
  subtitle: string
  phoneSubtitle: string
  glyph: CheckGlyph
  tone: CiStatusTone
  /** Wide trailing: the ETA, else the elapsed time (a train), the duration,
   *  else copy.waitingForRunner (a run). */
  meta: string
  /** 0–99 against the typical run (a train with history), else null. */
  progress: number | null
  /** The run a press opens; null = nothing to open yet. */
  runId: string | null
}

/** RUNNING NOW (ci-page.json `runningCases`): the live merge queue runs
 *  (`ciQueue`'s Testing, per repository by name, oldest first): title = the
 *  batch, subtitle `repo · copy.kindWords.train · base @ sha…`, phones `repo
 *  · eta | elapsed`; then the running and queued runs that are not the
 *  queue's, newest first (their run rows). `repositoryId` limits both. */
export function ciRunningNow(input: CiPageInput, repositoryId: string | null = null): CiLiveRow[] {
  const rows: CiLiveRow[] = []
  for (const repo of ciQueue(input)) {
    if (repositoryId !== null && repo.repositoryId !== repositoryId) continue
    const name = repo.title.split(`/`).pop() ?? repo.title
    for (const now of repo.testing) {
      const tones = CI_STATUS_TONES[now.status]
      rows.push({
        id: `train.${now.trainId}`,
        title: now.title,
        subtitle: [name, CI_PAGE_COPY.kindWords.train, now.subtitle].join(` · `),
        phoneSubtitle: [name, now.eta ?? now.elapsed].join(` · `),
        ...tones,
        meta: now.eta ?? now.elapsed,
        progress: now.progress,
        runId: now.runId,
      })
    }
  }
  const live: CiRunFilter = { status: `running`, repositoryId, source: null }
  for (const row of ciRunList(input, live, [`pull_request`, `release`, `branch`])) {
    rows.push({
      id: `run.${row.id}`,
      title: row.title,
      subtitle: row.subtitle,
      phoneSubtitle: row.phoneSubtitle,
      glyph: row.glyph,
      tone: row.tone,
      meta: row.duration ?? CI_PAGE_COPY.waitingForRunner,
      progress: null,
      runId: row.id,
    })
  }
  return rows
}

// ── #EXP-2214 MERGE QUEUE TAB ────────────────────────────────────────────

const LIVE_TRAIN = new Set([`dispatching`, `composing`, `testing`, `green`])

export interface CiQueueMember {
  pullRequestId: string
  identifier: string
  title: string
  author: CiPageUser | null
}

/** The run testing now (one Card). */
export interface CiQueueNow {
  trainId: string
  /** The PR's title, else `Testing #a, #b together`. */
  title: string
  /** `main @ 3db841e` (+ ` · re-run`, ` · split: 2 more to test`, ` · Merge
   *  now, untested`). */
  subtitle: string
  members: CiQueueMember[]
  status: CiRunStatus
  /** The run Open run opens (the deciding CI run of the train); null before
   *  one exists. */
  runId: string | null
  /** `Running for 2m 40s`, else copy.waitingForRunner. */
  elapsed: string
  /** `about 3 min left` | copy.queue.almostDone; null without history. */
  eta: string | null
  /** 0–99 against the typical run; null without history. */
  progress: number | null
}

export type CiQueueAction = `open-log` | `resume` | null

export interface CiQueueRow {
  id: string
  pullRequestId: string
  identifier: string
  title: string
  /** #EXP-2247: `#n · what` (the wait of a Not ready yet row; no pills). */
  subtitle: string
  glyph: string
  tone: CiStatusTone | `warning`
  /** History rows: when it happened (drawn relative). */
  at: string | null
  /** The row's button: Open log (a red check's job or the forge's page) or
   *  Resume (held after the tries). */
  action: CiQueueAction
  runId: string | null
  jobId: string | null
  url: string | null
  /** Up next: the ⋯ menu (Merge now, Hold). */
  menu: boolean
}

export interface CiQueueRepo {
  repositoryId: string
  title: string
  /** #EXP-2247 (the stat tiles are gone): `into main · 2 landed today ·
   *  typical run 7m 0s` (the last two only when there are any). */
  caption: string
  /** Phones: `main · 2 landed today`. */
  phoneCaption: string
  /** The PRs testing + up next (the tab's count). */
  inQueue: number
  /** Nothing testing, up next, not ready or sent back: folded into Quiet as
   *  one row, `copy.queue.quiet` (+ ` · {n} landed today`). */
  quiet: boolean
  quietCaption: string
  testing: CiQueueNow[]
  upNext: CiQueueRow[]
  waiting: CiQueueRow[]
  sentBack: CiQueueRow[]
  landed: CiQueueRow[]
}

/** The finished green merge queue runs of a repository: per train, the
 *  span of its CI runs (first start → last completion), newest first, at
 *  most `limits.etaSamples * 2`. */
function trainDurations(input: Pick<CiPageInput, `runs` | `jobs`>, repositoryId: string): number[] {
  const byTrain = new Map<string, CiPageRun[]>()
  for (const run of input.runs) {
    if (run.repositoryId !== repositoryId || !run.mergeTrainId) continue
    byTrain.set(run.mergeTrainId, [...(byTrain.get(run.mergeTrainId) ?? []), run])
  }
  const spans: Array<{ end: number; ms: number }> = []
  for (const runs of byTrain.values()) {
    if (!runs.every((run) => statusOf(run, input.jobs) === `passed`)) continue
    const starts = runs.map((run) => msOf(run.startedAt))
    const ends = runs.map((run) => msOf(run.completedAt))
    if (starts.some((v) => v === null) || ends.some((v) => v === null)) continue
    const start = Math.min(...(starts as number[]))
    const end = Math.max(...(ends as number[]))
    spans.push({ end, ms: end - start })
  }
  return spans
    .sort((a, b) => b.end - a.end)
    .slice(0, CI_PAGE_LIMITS.etaSamples * 2)
    .map((s) => s.ms)
}

/** The median of the repository's finished green merge queue runs (the last
 *  `limits.etaSamples * 2`), null with fewer than `limits.etaSamples`. */
export function ciTypicalTrainMs(input: Pick<CiPageInput, `runs` | `jobs`>, repositoryId: string): number | null {
  const spans = trainDurations(input, repositoryId).sort((a, b) => a - b)
  if (spans.length < CI_PAGE_LIMITS.etaSamples) return null
  const mid = Math.floor(spans.length / 2)
  return spans.length % 2 === 1 ? spans[mid]! : Math.round((spans[mid - 1]! + spans[mid]!) / 2)
}

/** `trainEta` (ci-page.json `etaCases`): what is left of a run that has
 *  been going `elapsedMs` against the typical run: `about {n} min left`
 *  (n = whole minutes, rounded up) while more than a minute is left, else
 *  copy.queue.almostDone; progress = elapsed / typical in percent, 0–99. */
export function ciTrainEta(typicalMs: number | null, elapsedMs: number): { eta: string; progress: number } | null {
  if (typicalMs === null || typicalMs <= 0) return null
  const left = typicalMs - elapsedMs
  const copy = CI_PAGE_COPY.queue
  return {
    eta: left > 60_000 ? copy.left.replace(`{n}`, String(Math.ceil(left / 60_000))) : copy.almostDone,
    progress: Math.max(0, Math.min(99, Math.floor((elapsedMs / typicalMs) * 100))),
  }
}

function authorOf(pr: CiPagePr, input: Pick<CiPageInput, `sessions` | `users`>): CiPageUser | null {
  const starter = pr.rootSessionId ? input.sessions.find((s) => s.id === pr.rootSessionId)?.userId : undefined
  return starter ? (input.users.find((user) => user.id === starter) ?? null) : null
}

const listOf = (items: string[], max: number): string =>
  items.length <= max ? items.join(`, `) : `${items.slice(0, max).join(`, `)} +${items.length - max}`

/** THE MERGE QUEUE TAB (ci-page.json `queueCases`), per repository by name
 *  (#EXP-2247: every row's subtitle starts with its `#n`; no pills, the
 *  Not ready yet wait is the subtitle, its glyph ci-running for running
 *  checks, pr-hold `warning` held, ci-failed danger, else ci-queued)
 *  (one with nothing live and no history in `limits.historyHours` is left
 *  out):
 *  TESTING = its live trains (dispatching | composing | testing | green, not
 *  finished), oldest first: the members (units in order), the subtitle, the
 *  status of its CI runs (none yet = queued), Open run = the newest failing,
 *  else running, else newest run of the train; elapsed from the first run's
 *  start; the ETA against `ciTypicalTrainMs`.
 *  UP NEXT = its `queued` open PRs by position (then number): a Merge now
 *  reads copy.queue.mergeNow, else the position (`2nd in line`); the ⋯ menu.
 *  NOT READY YET = its open PRs in checks | held | conflict | failing by
 *  number, the pill = the wait (copy.queue.waits[merge_wait], held: the
 *  hold reason's copy.queue.holds, conflict / failing: copy.queue.waits);
 *  Resume on a PR held by the limits (not a person's Hold).
 *  SENT BACK = its failing and conflict events in `limits.historyHours`,
 *  newest first, at most `limits.history`: failing = copy.queue.failedIn
 *  over the checks (two, then +N) and the tries; Open log = the event's job
 *  (its run from the jobs), else its job URL, else none; conflict =
 *  copy.queue.conflictIn over the files' names (two, then +N). A conflict
 *  or failing PR with a Sent back row is not listed again in Not ready yet.
 *  LANDED = its landed events in the window, newest first, at most
 *  `limits.history`: `with #a, #b · sha7` (the train's other landed PRs),
 *  an untested train copy.queue.mergedNow.
 *  STATS: in the queue = testing members + up next; landed / sent back
 *  today (failing + conflict) by the viewer's local day; the typical run. */
export function ciQueue(input: CiPageInput): CiQueueRepo[] {
  const copy = CI_PAGE_COPY.queue
  const now = msOf(input.now) ?? 0
  const since = now - CI_PAGE_LIMITS.historyHours * 3_600_000
  const todayKey = localDay(now, input.utcOffsetMinutes)
  const prOf = (id: string) => input.pullRequests.find((pr) => pr.id === id)
  const repoIds = new Set<string>()
  for (const t of input.trains) if (LIVE_TRAIN.has(t.state) && !t.finishedAt) repoIds.add(t.repositoryId)
  for (const pr of input.pullRequests) if (pr.state === `open` && pr.mergeState && [`queued`, `testing`, `held`, `conflict`, `failing`].includes(pr.mergeState)) repoIds.add(pr.repositoryId)
  for (const e of input.trainEvents) if ((msOf(e.createdAt) ?? 0) >= since) repoIds.add(e.repositoryId)
  const out: CiQueueRepo[] = []
  for (const repositoryId of repoIds) {
    const typical = ciTypicalTrainMs(input, repositoryId)
    const testing: CiQueueNow[] = input.trains
      .filter((t) => t.repositoryId === repositoryId && LIVE_TRAIN.has(t.state) && !t.finishedAt)
      .sort((a, b) => (msOf(a.createdAt) ?? 0) - (msOf(b.createdAt) ?? 0) || (a.id < b.id ? -1 : 1))
      .map((train) => {
        const members = train.units.flat().flatMap((id) => {
          const pr = prOf(id)
          return pr ? [{ pullRequestId: pr.id, identifier: `#${pr.number}`, title: pr.title, author: authorOf(pr, input) }] : []
        })
        const runs = newestFirst(input.runs.filter((run) => run.mergeTrainId === train.id))
        const statuses = runs.map((run) => ({ run, status: statusOf(run, input.jobs) }))
        const status = STATUS_RANK.find((s) => statuses.some((r) => r.status === s)) ?? `queued`
        const deciding = statuses.find((r) => r.status === status)?.run ?? null
        const starts = runs.flatMap((run) => (msOf(run.startedAt) === null ? [] : [msOf(run.startedAt)!]))
        const started = starts.length > 0 ? Math.min(...starts) : null
        const eta = started === null ? null : ciTrainEta(typical, now - started)
        const parts = [train.baseSha ? copy.base.replace(`{base}`, train.base).replace(`{sha}`, train.baseSha.slice(0, 7)) : train.base]
        if (train.attempt > 0) parts.push(copy.rerun)
        if (train.bisectOf && train.pending.length > 0) parts.push(copy.split.replace(`{count}`, String(train.pending.length)))
        if (train.untested) parts.push(copy.untested)
        return {
          trainId: train.id,
          title:
            members.length === 1
              ? members[0]!.title
              : CI_PAGE_COPY.batchTitle.replace(`{numbers}`, members.map((m) => m.identifier).join(`, `)),
          subtitle: parts.join(` · `),
          members,
          status,
          runId: deciding?.id ?? null,
          elapsed: started === null ? CI_PAGE_COPY.waitingForRunner : copy.runningFor.replace(`{duration}`, formatCheckDuration(now - started)),
          eta: eta?.eta ?? null,
          progress: eta?.progress ?? null,
        }
      })
    const open = input.pullRequests.filter((pr) => pr.repositoryId === repositoryId && pr.state === `open`)
    const upNext: CiQueueRow[] = open
      .filter((pr) => pr.mergeState === `queued`)
      .sort((a, b) => (a.mergePosition ?? Number.MAX_SAFE_INTEGER) - (b.mergePosition ?? Number.MAX_SAFE_INTEGER) || a.number - b.number)
      .map((pr) => ({
        id: pr.id,
        pullRequestId: pr.id,
        identifier: `#${pr.number}`,
        title: pr.title,
        subtitle: [`#${pr.number}`, ...(pr.mergeNow ? [copy.mergeNow] : pr.mergePosition ? [copy.position.replace(`{ordinal}`, ordinal(pr.mergePosition))] : [])].join(` · `),
        glyph: pr.mergeNow ? `zap` : `ci-queued`,
        tone: pr.mergeNow ? `warning` : `neutral`,
        at: null,
        action: null,
        runId: null,
        jobId: null,
        url: null,
        menu: true,
      }))
    const waits = copy.waits as Record<string, string>
    const holds = copy.holds as Record<string, string>
    const waiting: CiQueueRow[] = open
      .filter((pr) => pr.mergeState === `checks` || pr.mergeState === `held` || pr.mergeState === `conflict` || pr.mergeState === `failing`)
      .sort((a, b) => a.number - b.number)
      .map((pr) => {
        const held = pr.mergeState === `held`
        const text = held ? (holds[pr.mergeHold ?? `person`] ?? holds.person!) : pr.mergeState === `checks` ? (waits[pr.mergeWait ?? `checks`] ?? waits.checks!) : waits[pr.mergeState!]!
        const tone: CiStatusTone = pr.mergeState === `conflict` || pr.mergeState === `failing` || (pr.mergeState === `checks` && pr.mergeWait === `failing`) ? `danger` : pr.mergeState === `checks` && (pr.mergeWait ?? `checks`) === `checks` ? `info` : `neutral`
        return {
          id: pr.id,
          pullRequestId: pr.id,
          identifier: `#${pr.number}`,
          title: pr.title,
          subtitle: `#${pr.number} · ${text}`,
          glyph: held ? `pr-hold` : tone === `danger` ? `ci-failed` : tone === `info` ? `ci-running` : `ci-queued`,
          tone: held ? (`warning` as const) : tone,
          at: null,
          action: held && pr.mergeHold !== null && pr.mergeHold !== `person` ? (`resume` as const) : null,
          runId: null,
          jobId: null,
          url: null,
          menu: false,
        }
      })
    const events = input.trainEvents
      .filter((e) => e.repositoryId === repositoryId && (msOf(e.createdAt) ?? 0) >= since)
      .sort((a, b) => (msOf(b.createdAt) ?? 0) - (msOf(a.createdAt) ?? 0) || (a.id < b.id ? -1 : 1))
    const tries = (n: number) => copy.tries.replace(`{n}`, String(n)).replace(`{max}`, String(MERGE_TRAIN_LIMITS.bounces))
    const sentBack: CiQueueRow[] = events
      .filter((e) => e.kind === `failing` || e.kind === `conflict`)
      .slice(0, CI_PAGE_LIMITS.history)
      .flatMap((e) => {
        const pr = prOf(e.pullRequestId)
        if (!pr) return []
        const job = e.ciJobId ? input.jobs.find((j) => j.id === e.ciJobId) : undefined
        const subtitle =
          e.kind === `failing`
            ? `#${pr.number} · ${copy.failedIn.replace(`{checks}`, listOf(e.checks, 2))} · ${tries(e.attempt)}`
            : `#${pr.number} · ${copy.conflictIn.replace(`{files}`, listOf(e.files.map((f) => f.split(`/`).pop() ?? f), 2))} · ${tries(e.attempt)}`
        const action: CiQueueAction = e.kind === `failing` && (job || e.jobUrl) ? `open-log` : null
        return [
          {
            id: e.id,
            pullRequestId: pr.id,
            identifier: `#${pr.number}`,
            title: pr.title,
            subtitle,
            glyph: e.kind === `conflict` ? `pr-conflict` : `ci-failed`,
            tone: `danger` as const,
            at: e.createdAt,
            action,
            runId: action === `open-log` ? (job?.runId ?? null) : null,
            jobId: action === `open-log` ? (job?.id ?? null) : null,
            url: action === `open-log` && !job ? e.jobUrl : null,
            menu: false,
          },
        ]
      })
    // A PR sent back in the window is listed there, not again here.
    const sentBackPrs = new Set(sentBack.map((row) => row.pullRequestId))
    const notReady = waiting.filter((row) => {
      const pr = prOf(row.pullRequestId)!
      return !((pr.mergeState === `conflict` || pr.mergeState === `failing`) && sentBackPrs.has(pr.id))
    })
    const landedEvents = events.filter((e) => e.kind === `landed`)
    const landed: CiQueueRow[] = landedEvents.slice(0, CI_PAGE_LIMITS.history).flatMap((e) => {
      const pr = prOf(e.pullRequestId)
      if (!pr) return []
      const train = e.mergeTrainId ? input.trains.find((t) => t.id === e.mergeTrainId) : undefined
      const sha = e.sha ? e.sha.slice(0, 7) : null
      const others = landedEvents
        .filter((o) => o.mergeTrainId && o.mergeTrainId === e.mergeTrainId && o.pullRequestId !== e.pullRequestId)
        .flatMap((o) => {
          const p = prOf(o.pullRequestId)
          return p ? [p.number] : []
        })
        .sort((a, b) => a - b)
      const parts = [`#${pr.number}`, ...(train?.untested ? [copy.mergedNow] : others.length > 0 ? [copy.landedWith.replace(`{numbers}`, others.map((n) => `#${n}`).join(`, `))] : [])]
      if (sha) parts.push(sha)
      return [
        {
          id: e.id,
          pullRequestId: pr.id,
          identifier: `#${pr.number}`,
          title: pr.title,
          subtitle: parts.join(` · `),
          glyph: train?.untested ? `zap` : `ci-passed`,
          tone: train?.untested ? (`warning` as const) : (`success` as const),
          at: e.createdAt,
          action: null,
          runId: null,
          jobId: null,
          url: null,
          menu: false,
        },
      ]
    })
    const isToday = (e: CiPageTrainEvent) => localDay(msOf(e.createdAt) ?? 0, input.utcOffsetMinutes) === todayKey
    const base = testing.length > 0 ? input.trains.find((t) => t.id === testing[0]!.trainId)!.base : (open.find((pr) => pr.mergeState === `queued`)?.base ?? events[0]?.base ?? open[0]?.base ?? `main`)
    const landedToday = landedEvents.filter(isToday).length
    const today = landedToday > 0 ? copy.landedToday.replace(`{n}`, String(landedToday)) : null
    const typicalRun = typical === null ? null : copy.typicalRun.replace(`{duration}`, formatCheckDuration(typical))
    const join = (parts: Array<string | null>) => parts.filter((part): part is string => part !== null).join(` · `)
    out.push({
      repositoryId,
      title: repoName(input.repos, repositoryId),
      caption: join([copy.into.replace(`{base}`, base), today, typicalRun]),
      phoneCaption: join([base, today]),
      inQueue: testing.reduce((sum, t) => sum + t.members.length, 0) + upNext.length,
      quiet: testing.length === 0 && upNext.length === 0 && notReady.length === 0 && sentBack.length === 0,
      quietCaption: join([copy.quiet, today]),
      testing,
      upNext,
      waiting: notReady,
      sentBack,
      landed,
    })
  }
  return out.sort((a, b) => (a.title < b.title ? -1 : a.title > b.title ? 1 : a.repositoryId < b.repositoryId ? -1 : 1))
}


export interface CiRunnerRow {
  id: string
  title: string
  /** The labels it takes jobs for, OS first. */
  subtitle: string
  online: boolean
  /** `{busy} of {slots} busy` online; null offline (the meta is then
   *  copy.runners.offlineSince over `offlineSince`). */
  busy: string | null
  /** Queued jobs of ours this runner could take; null when none. */
  queue: string | null
  /** The last beat of an offline runner (ISO); null online or never seen. */
  offlineSince: string | null
}

/** A runner's labels: its OS (runner-settings.json `runnerOsLabel`), then
 *  its own, lower-cased (the dispatcher's rule). */
export function ciRunnerLabels(runner: Pick<CiPageRunner, `platform` | `labels`>): string[] {
  const os = runnerOsLabel(runner.platform)
  return [...new Set([...(os ? [os] : []), ...runner.labels.map((label) => label.toLowerCase())])]
}

/** The Runners tab: every runner device of the viewer's teams, online ones
 *  first, then by name. Busy = our jobs running on it; queue = our queued
 *  jobs whose `runsOn` it covers (no lanes: slots only). */
export function ciRunnerRows(input: Pick<CiPageInput, `runners` | `jobs` | `now`>): CiRunnerRow[] {
  const at = msOf(input.now) ?? 0
  const copy = CI_PAGE_COPY.runners
  const rows = input.runners.map((runner): CiRunnerRow => {
    const labels = ciRunnerLabels(runner)
    const isOnline = online(runner, at)
    const busy = input.jobs.filter((job) => job.status === `in_progress` && job.runnerDeviceId === runner.id).length
    const queued = input.jobs.filter(
      (job) =>
        ciSource(job.provider) === `exponential` &&
        job.status === `queued` &&
        job.runnerDeviceId === null &&
        job.runsOn.every((label) => labels.includes(label.toLowerCase()))
    ).length
    return {
      id: runner.id,
      title: runner.label,
      subtitle: labels.length > 0 ? labels.join(`, `) : copy.noLabels,
      online: isOnline,
      busy: isOnline ? copy.busy.replace(`{busy}`, String(busy)).replace(`{slots}`, String(runner.slots)) : null,
      queue: queued > 0 ? copy.queue.replace(`{count}`, String(queued)) : null,
      offlineSince: isOnline ? null : runner.lastSeenAt,
    }
  })
  return rows.sort((a, b) => Number(b.online) - Number(a.online) || (a.title < b.title ? -1 : a.title > b.title ? 1 : a.id < b.id ? -1 : 1))
}

/** #EXP-2580 (ci-page.json FLAKY CHECKS): a registry row of the merge queue tab. */
export interface CiFlakeRow {
  id: string
  title: string
  /** The repository's last segment; null on the repo page (one repository). */
  repo: string | null
  /** copy.flakes.one | copy.flakes.other with {count}. */
  badge: string
  lastSeenAt: string
}

/** #EXP-2580: the flaky checks, most flakes first (then the newest, then by
 *  name), at most `limits.flakes`; one repository's on the repo page. */
export function ciFlakeRows(input: Pick<CiPageInput, `flakes` | `repos`>, repositoryId: string | null = null): CiFlakeRow[] {
  const copy = CI_PAGE_COPY.flakes
  return (input.flakes ?? [])
    .filter((flake) => repositoryId === null || flake.repositoryId === repositoryId)
    .sort((a, b) => b.flakes - a.flakes || (a.lastSeenAt < b.lastSeenAt ? 1 : a.lastSeenAt > b.lastSeenAt ? -1 : 0) || (a.name < b.name ? -1 : a.name > b.name ? 1 : 0))
    .slice(0, CI_PAGE_LIMITS.flakes)
    .map((flake) => {
      const full = repoName(input.repos, flake.repositoryId)
      return {
        id: `${flake.repositoryId}:${flake.name}`,
        title: flake.name,
        repo: repositoryId === null ? (full.split(`/`).pop() ?? full) : null,
        badge: flake.flakes === 1 ? copy.one : copy.other.replace(`{count}`, String(flake.flakes)),
        lastSeenAt: flake.lastSeenAt,
      }
    })
}

/** #EXP-2247 tab counts (after each label, muted; 0 = none): the Needs you
 *  rows, the merge queue's PRs (testing + up next), the runners. */
export function ciTabCounts(input: CiPageInput): Record<CiTab, number> {
  return {
    overview: ciNeedsYou(input).length,
    train: ciQueue(input).reduce((sum, repo) => sum + repo.inQueue, 0),
    runners: input.runners.length,
  }
}

// ── #EXP-2214 THE RUN PAGE'S CONTEXT ─────────────────────────────────────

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
export const CI_RUNS_STATUSES: readonly CiRunsStatus[] = [`all`, `running`, `queued`, `passed`, `failed`, `cancelled`]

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
  /** The duration, else copy.runs.queued. */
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
 *  with its status, in list order: running, queued, then finished, newest
 *  first within each, ties by id. */
function runsInWindow(input: Pick<CiPageInput, `runs` | `jobs` | `now`>): Array<{ run: CiPageRun; status: CiRunStatus }> {
  const now = msOf(input.now) ?? 0
  const since = now - CI_PAGE_LIMITS.recentDays * 86_400_000
  const byRun = jobsByRun(input.jobs)
  const out: Array<{ run: CiPageRun; status: CiRunStatus; at: number }> = []
  for (const run of input.runs) {
    const status = ciRunStatus(run.state, byRun.get(run.id) ?? []).status
    const at = runAt(run)
    if (RUNS_LIVE_RANK[status] === 2 && at < since) continue
    out.push({ run, status, at })
  }
  out.sort((a, b) => RUNS_LIVE_RANK[a.status] - RUNS_LIVE_RANK[b.status] || b.at - a.at || (a.run.id < b.run.id ? -1 : a.run.id > b.run.id ? 1 : 0))
  return out
}

/** THE runs list (ci-page.json `runsCases`). */
export function ciRuns(input: CiPageInput, filter: CiRunsFilter): CiRunsRow[] {
  const rows: CiRunsRow[] = []
  for (const { run, status } of runsInWindow(input)) {
    if (filter.status !== `all` && status !== filter.status) continue
    if (filter.repositoryId && run.repositoryId !== filter.repositoryId) continue
    if (filter.branch && run.ref !== filter.branch) continue
    if (filter.event !== `all` && ciRunKind(run, input.repos) !== filter.event) continue
    const row = ciRunRow(run, input, status)
    const meta = row.duration ?? CI_PAGE_COPY.runs.queued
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
