// #EXP-2172: write fixtures/ci-page.json's cases from the TS reference
// (src/ci-page.ts). Run after a deliberate rule change and REVIEW the diff:
//   bun packages/domain-contract/scripts/bless-ci-page.ts
// #EXP-2214: the scenario (the demo team: runs of every kind, the merge
// queue's trains and history) is authored IN the fixture (`scenario`); this
// writes only the expectations.
import { readFileSync, writeFileSync } from "node:fs"
import { join } from "node:path"
import {
  ciBadge,
  ciDayTitle,
  ciNeedsYou,
  ciQueue,
  ciRepoOptions,
  ciRunGroups,
  ciRunContext,
  ciRunKind,
  ciRunningNow,
  ciRunnerChip,
  ciRunnerRows,
  ciTabCounts,
  ciTrainEta,
  ciTypicalTrainMs,
  type CiPageInput,
  type CiPageJob,
  type CiPagePr,
  type CiPageRun,
  type CiRunFilter,
} from "../src/ci-page"

const path = join(import.meta.dir, `../fixtures/ci-page.json`)
const fixture = JSON.parse(readFileSync(path, `utf8`))

const NOW = `2026-11-27T10:30:00.000Z`
const ME = `u-me`
const run = (r: Partial<CiPageRun> & Pick<CiPageRun, `id` | `repositoryId` | `number` | `name` | `state`>): CiPageRun => ({
  sha: ((r.number * 2654435761) >>> 0).toString(16).padStart(8, `0`).repeat(5),
  ref: `main`,
  trigger: `push`,
  pullRequestId: null,
  createdByUserId: null,
  provider: `exponential`,
  startedAt: null,
  completedAt: null,
  createdAt: r.startedAt ?? NOW,
  title: null,
  mergeTrainId: null,
  ...r,
})
const job = (runId: string, status: string, conclusion: string | null, extra: Partial<CiPageJob> = {}): CiPageJob => ({
  id: `${runId}-${status}-${conclusion ?? `none`}`,
  runId,
  check: `gate`,
  status,
  conclusion,
  runsOn: [],
  runnerDeviceId: null,
  provider: `exponential`,
  ...extra,
})

export const SCENARIO: CiPageInput = fixture.scenario

// #EXP-2247: the overview's history (finished runs only), by filter and Kind.
const filters = [
  { name: `all`, filter: { status: `all`, repositoryId: null, source: null }, kinds: null },
  { name: `running: the live runs are Running now, none here`, filter: { status: `running`, repositoryId: null, source: null }, kinds: null },
  { name: `failed`, filter: { status: `failed`, repositoryId: null, source: null }, kinds: null },
  { name: `mine: started by me or my PR's chat`, filter: { status: `mine`, repositoryId: null, source: null }, kinds: null },
  { name: `one repository`, filter: { status: `all`, repositoryId: `repo-mobile`, source: null }, kinds: null },
  { name: `GitHub Actions only`, filter: { status: `all`, repositoryId: null, source: `github` }, kinds: null },
  { name: `kind: pull requests`, filter: { status: `all`, repositoryId: null, source: null }, kinds: [`pull_request`] },
  { name: `kind: merge queue`, filter: { status: `all`, repositoryId: null, source: null }, kinds: [`train`] },
  { name: `kind: releases`, filter: { status: `all`, repositoryId: null, source: null }, kinds: [`release`] },
  { name: `kind: branches, failed`, filter: { status: `failed`, repositoryId: null, source: null }, kinds: [`branch`] },
] as const

fixture.runGroupsCases = filters.map((c) => ({ name: c.name, filter: c.filter, kinds: c.kinds, expected: ciRunGroups(SCENARIO, c.filter, c.kinds) }))
fixture.runningCases = [
  { name: `the scenario: the merge queue's batch, then the live runs`, repositoryId: null },
  { name: `one repository`, repositoryId: `repo-mobile` },
].map((c) => ({ ...c, expected: ciRunningNow(SCENARIO, c.repositoryId) }))
fixture.dayTitleCases = [
  { day: `2026-11-27`, now: NOW, utcOffsetMinutes: 60 },
  { day: `2026-11-26`, now: NOW, utcOffsetMinutes: 60 },
  { day: `2026-11-20`, now: NOW, utcOffsetMinutes: 60 },
  { day: `2025-12-31`, now: NOW, utcOffsetMinutes: 60 },
  { day: `2026-11-28`, now: `2026-11-27T23:30:00.000Z`, utcOffsetMinutes: 60 },
].map((c) => ({ ...c, expected: ciDayTitle(c.day, c.now, c.utcOffsetMinutes) }))
fixture.repoOptions = ciRepoOptions(SCENARIO)
fixture.runnerChip = ciRunnerChip(SCENARIO)
fixture.tabCounts = ciTabCounts(SCENARIO)
delete fixture.trainCases
// #EXP-2214: what every scenario run is for, plus the edges.
const kindRepos = [{ id: `repo-x`, fullName: `acme/x`, defaultBranch: `master` }]
const kindRun = (r: Partial<CiPageRun>) => ({ trigger: `push`, mergeTrainId: null, ref: `master`, pullRequestId: null, repositoryId: `repo-x`, ...r })
fixture.kindCases = [
  ...SCENARIO.runs.map((r) => ({ name: `scenario ${r.id}`, run: { trigger: r.trigger, mergeTrainId: r.mergeTrainId, ref: r.ref, pullRequestId: r.pullRequestId, repositoryId: r.repositoryId }, repos: SCENARIO.repos })),
  { name: `a push to the default branch (master) is a release`, run: kindRun({}), repos: kindRepos },
  { name: `a push to main where master is the default is a branch run`, run: kindRun({ ref: `main` }), repos: kindRepos },
  { name: `an unknown repository's default is main`, run: kindRun({ ref: `main`, repositoryId: `repo-gone` }), repos: kindRepos },
  { name: `a push to an exp-train ref is the merge queue's (GitHub)`, run: kindRun({ ref: `exp-train/0b6c2a1e-5f1d-4d55-9d43-1b1b1b1b1b1b` }), repos: kindRepos },
  { name: `a manual run on a branch is a release run`, run: kindRun({ trigger: `manual`, ref: `exp/APP-9` }), repos: kindRepos },
  { name: `a push with a pull request is the PR's`, run: kindRun({ ref: `exp/APP-9`, pullRequestId: `pr-1` }), repos: kindRepos },
  { name: `a bare commit (no ref) push is a branch run`, run: kindRun({ ref: null }), repos: kindRepos },
].map((c) => ({ ...c, expected: ciRunKind(c.run as CiPageRun, c.repos) }))
delete fixture.releaseGroupsCases
delete fixture.prGroupsCases
fixture.queueCases = [
  { name: `the scenario`, input: null as null | Partial<CiPageInput> },
  { name: `an hour later: the window drops nothing yet, the run is long overdue`, input: { now: `2026-11-27T11:30:00.000Z` } },
  { name: `three days later: only the live queue is left`, input: { now: `2026-11-30T10:30:00.000Z` } },
  { name: `nothing at all`, input: { trains: [], trainEvents: [], pullRequests: [] } },
].map((c) => ({ ...c, expected: ciQueue({ ...SCENARIO, ...(c.input ?? {}) }) }))
fixture.runContextCases = [`r91`, `r90`, `r87`, `r483`, `g1207`, `r479`, `g1206`].map((id) => ({
  run: id,
  expected: ciRunContext(SCENARIO.runs.find((r) => r.id === id)!, SCENARIO),
}))
fixture.typicalTrainMs = { "repo-engine": ciTypicalTrainMs(SCENARIO, `repo-engine`), "repo-mobile": ciTypicalTrainMs(SCENARIO, `repo-mobile`) }
fixture.etaCases = [
  { typicalMs: null, elapsedMs: 60_000 },
  { typicalMs: 420_000, elapsedMs: 100_000 },
  { typicalMs: 420_000, elapsedMs: 360_000 },
  { typicalMs: 420_000, elapsedMs: 400_000 },
  { typicalMs: 420_000, elapsedMs: 900_000 },
  { typicalMs: 0, elapsedMs: 10 },
].map((c) => ({ ...c, expected: ciTrainEta(c.typicalMs, c.elapsedMs) }))
fixture.runners = ciRunnerRows(SCENARIO)

// #EXP-2247: Needs you (and the badge = its count), over the scenario and
// small worlds of its own: my PR `pr-1` (my chat `s-mine`) on repo-engine.
const myPr = (extra: Partial<CiPagePr> = {}): CiPagePr => ({
  id: `pr-1`,
  number: 1,
  title: `My change`,
  repositoryId: `repo-engine`,
  rootSessionId: `s-mine`,
  base: `main`,
  state: `open`,
  mergeState: `checks`,
  mergeWait: `checks`,
  mergeHold: null,
  mergeNow: false,
  mergeAttempts: 0,
  mergePosition: null,
  mergeTrainId: null,
  ...extra,
})
const prRun = (id: string, state: string, at: string, extra: Partial<CiPageRun> = {}) =>
  run({ id, repositoryId: `repo-engine`, number: Number(id.replace(/\D/g, ``)) || 1, name: `gate`, state, ref: `exp/APP-1`, trigger: `pull_request`, pullRequestId: `pr-1`, startedAt: at, completedAt: at, ...extra })
const world = (pullRequests: CiPagePr[], runs: CiPageRun[], jobs: CiPageJob[] = [], trainEvents: CiPageInput[`trainEvents`] = []) => ({
  runs,
  jobs,
  pullRequests,
  sessions: SCENARIO.sessions,
  viewerId: ME,
  repos: SCENARIO.repos,
  trainEvents,
})
const red = (runId: string, check = `gate`) => job(runId, `completed`, `failure`, { check })
const needsCases = [
  { name: `the scenario: #210 sent back (Open log), the red android tag build`, input: world(SCENARIO.pullRequests, SCENARIO.runs, SCENARIO.jobs, SCENARIO.trainEvents) },
  { name: `my open PR, red checks: Open log to the first red job`, input: world([myPr()], [prRun(`r1`, `failure`, `2026-11-27T09:00:00.000Z`)], [red(`r1`, `unit (linux)`)]) },
  { name: `someone else's PR: none`, input: world([myPr({ rootSessionId: `s-other` })], [prRun(`r1`, `failure`, `2026-11-27T09:00:00.000Z`)], [red(`r1`)]) },
  { name: `a green re-run clears it`, input: world([myPr()], [prRun(`r1`, `failure`, `2026-11-27T09:00:00.000Z`), prRun(`r2`, `success`, `2026-11-27T10:00:00.000Z`)], [red(`r1`)]) },
  { name: `a red re-run in progress: not yet`, input: world([myPr()], [prRun(`r1`, `failure`, `2026-11-27T09:00:00.000Z`), prRun(`r2`, `pending`, `2026-11-27T10:00:00.000Z`)], [red(`r1`), job(`r2`, `in_progress`, null)]) },
  { name: `the 53: a merged or closed PR's red run never counts`, input: world([myPr({ state: `merged`, mergeState: `merged` }), myPr({ id: `pr-2`, number: 2, state: `closed`, mergeState: null })], [prRun(`r1`, `failure`, `2026-11-27T09:00:00.000Z`), prRun(`r2`, `failure`, `2026-11-27T09:00:00.000Z`, { pullRequestId: `pr-2` })], [red(`r1`), red(`r2`)]) },
  { name: `a red branch push of mine (no PR) is no release: none`, input: world([], [run({ id: `b1`, repositoryId: `repo-engine`, number: 1, name: `gate`, state: `failure`, ref: `exp/spike`, createdByUserId: ME, startedAt: `2026-11-27T09:00:00.000Z` })], [red(`b1`)]) },
  { name: `in the merge queue it is the queue's business`, input: world([myPr({ mergeState: `queued`, mergePosition: 1 })], [prRun(`r1`, `failure`, `2026-11-27T09:00:00.000Z`)], [red(`r1`)]) },
  { name: `held after 3 tries: Resume`, input: world([myPr({ mergeState: `held`, mergeHold: `bounces` })], []) },
  { name: `held by a person: theirs to lift, none`, input: world([myPr({ mergeState: `held`, mergeHold: `person` })], []) },
  {
    name: `sent back with a conflict: its files`,
    input: world([myPr({ mergeState: `conflict` })], [], [], [
      { id: `e1`, repositoryId: `repo-engine`, pullRequestId: `pr-1`, mergeTrainId: null, kind: `conflict`, base: `main`, attempt: 1, reason: null, checks: [], ciJobId: null, jobUrl: null, files: [`apps/web/src/lib/changelog.ts`], sha: null, byUserId: null, createdAt: `2026-11-27T09:00:00.000Z` },
    ]),
  },
  {
    name: `a red default-branch push (anyone's) until the next green one`,
    input: world([], [
      run({ id: `m1`, repositoryId: `repo-engine`, number: 1, name: `gate`, state: `failure`, startedAt: `2026-11-27T08:00:00.000Z`, completedAt: `2026-11-27T08:05:00.000Z` }),
      run({ id: `m2`, repositoryId: `repo-engine`, number: 2, name: `deploy`, state: `failure`, startedAt: `2026-11-27T07:00:00.000Z` }),
      run({ id: `m3`, repositoryId: `repo-engine`, number: 3, name: `deploy`, state: `success`, startedAt: `2026-11-27T09:00:00.000Z` }),
    ], [red(`m1`, `test (linux)`), red(`m2`)]),
  },
  { name: `a cancelled run is no failure`, input: world([myPr()], [prRun(`r1`, `failure`, `2026-11-27T09:00:00.000Z`)], [job(`r1`, `completed`, `cancelled`)]) },
]
fixture.needsCases = needsCases.map((c) => ({ ...c, expected: ciNeedsYou(c.input) }))
fixture.badgeCases = needsCases.map((c) => ({ name: c.name, input: c.input, expected: ciBadge(c.input) }))

writeFileSync(path, `${JSON.stringify(fixture, null, 2)}\n`)
console.log(`wrote ${path}`)
