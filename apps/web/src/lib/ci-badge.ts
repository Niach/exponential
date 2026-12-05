import { ciRunKind, type CiPageRepo, type CiPageRun } from "@exp/domain-contract/ci-page"

// #EXP-2423: the sidebar's CI badge (ci-page.json `ciBadge` = the Needs you
// rows) reads only the runs that DECIDE a row: per open pull request of the
// viewer's, the newest run per pipeline name; per release pipeline
// (repository + name), its newest release run. Every other run (superseded,
// someone else's PR, a branch push) and its jobs can never change the
// count, so the badge never syncs or maps them.

/** Run triggers a release run can have (`ciRunKind`): the live query's
 *  narrowing; `push` still needs the repository's default branch. */
export const RELEASE_TRIGGERS = [`tag`, `manual`, `schedule`, `push`] as const

const msOf = (value: string | null | undefined): number => {
  if (!value) return 0
  const ms = Date.parse(value)
  return Number.isNaN(ms) ? 0 : ms
}
const runAt = (run: Pick<CiPageRun, `startedAt` | `createdAt`>) => msOf(run.startedAt) || msOf(run.createdAt)

/** The runs `ciNeedsYou` decides on, from `runs` (any superset of the
 *  viewer's PR runs and the release runs): `ciBadge` over these and their
 *  jobs equals `ciBadge` over everything. */
export function ciBadgeDecidingRuns(
  runs: readonly CiPageRun[],
  pullRequestIds: ReadonlySet<string>,
  repos: readonly CiPageRepo[]
): CiPageRun[] {
  // Newest first, ties by id (ci-page.ts `newestFirst`).
  const ordered = [...runs].sort((a, b) => runAt(b) - runAt(a) || (a.id < b.id ? -1 : a.id > b.id ? 1 : 0))
  const seen = new Set<string>()
  const out: CiPageRun[] = []
  for (const run of ordered) {
    let key: string | null = null
    if (run.pullRequestId !== null && pullRequestIds.has(run.pullRequestId)) key = `pr\u0000${run.pullRequestId}\u0000${run.name}`
    else if (ciRunKind(run, repos) === `release`) key = `release\u0000${run.repositoryId}\u0000${run.name}`
    if (key === null || seen.has(key)) continue
    seen.add(key)
    out.push(run)
  }
  return out
}
