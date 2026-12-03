/**
 * One-off (#EXP-2334): delete the `exp-train/<train id>` branches finished
 * merge trains left on a GitHub repository (the worker drops each run's own
 * from now on). DRY RUN by default: it lists what would go and why the rest
 * stays; only --apply deletes, at most --limit per run, oldest first.
 *
 * Never a running train's: the live runs of the database named by
 * DATABASE_URL (if set) stay, as does any id in --keep, and no ref younger
 * than --min-age-hours (default 24 = 4× a run's 6 h timeout; at least 12),
 * which also covers trains another instance (staging) runs on the same repo.
 *
 * Usage (from apps/web; GITHUB_TOKEN = a token that may delete branches):
 *   bun scripts/sweep-train-refs.ts --repo Niach/exponential            # dry run
 *   bun scripts/sweep-train-refs.ts --repo Niach/exponential --apply --limit 200
 *   [--min-age-hours 24] [--keep <train id>,<train id>] [--list]
 */
import {
  planTrainRefSweep,
  SWEEP_DEFAULT_LIMIT,
  SWEEP_MIN_AGE_MS,
  type TrainRefEntry,
} from "@/lib/merge-train/sweep-train-refs"

function flag(name: string): string | null {
  const at = process.argv.indexOf(name)
  return at >= 0 ? (process.argv[at + 1] ?? null) : null
}

const API = `https://api.github.com`

function headers(token: string): Record<string, string> {
  return { Authorization: `Bearer ${token}`, Accept: `application/vnd.github+json`, "X-GitHub-Api-Version": `2022-11-28` }
}

/** Every `exp-train/*` branch with its head's commit date (GraphQL, 100 a page). */
async function listTrainRefs(repo: string, token: string): Promise<TrainRefEntry[]> {
  const [owner, name] = repo.split(`/`)
  const query = `query($owner: String!, $name: String!, $after: String) {
    repository(owner: $owner, name: $name) {
      refs(refPrefix: "refs/heads/exp-train/", first: 100, after: $after) {
        pageInfo { hasNextPage endCursor }
        nodes { name target { ... on Commit { committedDate } } }
      }
    }
  }`
  const out: TrainRefEntry[] = []
  let after: string | null = null
  for (;;) {
    const res = await fetch(`${API}/graphql`, {
      method: `POST`,
      headers: headers(token),
      body: JSON.stringify({ query, variables: { owner, name, after } }),
    })
    if (!res.ok) throw new Error(`GitHub GraphQL returned ${res.status}: ${await res.text()}`)
    const body = (await res.json()) as {
      errors?: unknown
      data?: { repository?: { refs: { pageInfo: { hasNextPage: boolean; endCursor: string | null }; nodes: Array<{ name: string; target?: { committedDate?: string } }> } } }
    }
    const refs = body.data?.repository?.refs
    if (body.errors || !refs) throw new Error(`GitHub GraphQL: ${JSON.stringify(body.errors ?? body)}`)
    for (const node of refs.nodes) {
      out.push({ name: `exp-train/${node.name}`, committedAt: node.target?.committedDate ? new Date(node.target.committedDate) : null })
    }
    if (!refs.pageInfo.hasNextPage) return out
    after = refs.pageInfo.endCursor
  }
}

/** The target database's live trains on `repo` (none without DATABASE_URL). */
async function liveTrainIds(repo: string): Promise<Set<string> | null> {
  if (!process.env.DATABASE_URL) return null
  const { and, eq, inArray } = await import(`drizzle-orm`)
  const { db } = await import(`@/db/connection`)
  const { mergeTrains, repositories } = await import(`@/db/schema`)
  const rows = await db
    .select({ id: mergeTrains.id })
    .from(mergeTrains)
    .innerJoin(repositories, eq(repositories.id, mergeTrains.repositoryId))
    .where(and(eq(repositories.fullName, repo), inArray(mergeTrains.state, [`dispatching`, `testing`])))
  return new Set(rows.map((row) => row.id))
}

async function deleteRef(repo: string, branch: string, token: string): Promise<`deleted` | `gone`> {
  const ref = branch.split(`/`).map(encodeURIComponent).join(`/`)
  const res = await fetch(`${API}/repos/${repo}/git/refs/heads/${ref}`, { method: `DELETE`, headers: headers(token) })
  if (res.ok) return `deleted`
  if (res.status === 404 || res.status === 422) return `gone`
  throw new Error(`GitHub returned ${res.status} deleting ${branch}: ${await res.text()}`)
}

async function main() {
  const repo = flag(`--repo`)
  if (!repo || !/^[\w.-]+\/[\w.-]+$/.test(repo)) throw new Error(`--repo owner/name is required`)
  const token = process.env.GITHUB_TOKEN
  if (!token) throw new Error(`GITHUB_TOKEN is not set`)
  const apply = process.argv.includes(`--apply`)
  const limit = Number(flag(`--limit`) ?? SWEEP_DEFAULT_LIMIT)
  const minAgeMs = flag(`--min-age-hours`) ? Number(flag(`--min-age-hours`)) * 3_600_000 : SWEEP_MIN_AGE_MS
  const keep = (flag(`--keep`) ?? ``).split(`,`).map((id) => id.trim()).filter(Boolean)

  const fromDb = await liveTrainIds(repo)
  const live = new Set([...(fromDb ?? []), ...keep])
  const refs = await listTrainRefs(repo, token)
  const now = new Date()
  const plan = planTrainRefSweep(refs, { now, live, minAgeMs, limit })
  const mode = apply ? `APPLY` : `dry run`
  console.log(
    `[sweep] ${repo}: ${refs.length} exp-train ref(s); ${plan.remove.length} to delete, ${plan.more} more after this run, ${plan.kept.length} kept (${mode})`
  )
  console.log(`[sweep] guards: ${fromDb ? `${fromDb.size} live train(s) from the database` : `no DATABASE_URL: age guard only`}, ${keep.length} kept by --keep, younger than ${minAgeMs / 3_600_000} h kept`)
  for (const { ref, reason } of plan.kept) console.log(`keep\t${reason}\t${ref.name}\t${ref.committedAt?.toISOString() ?? `?`}`)
  if (!apply) {
    const oldest = plan.remove[0]?.committedAt?.toISOString() ?? `-`
    const newest = plan.remove.at(-1)?.committedAt?.toISOString() ?? `-`
    console.log(`[sweep] would delete ${plan.remove.length}: ${oldest} … ${newest}`)
    if (process.argv.includes(`--list`)) {
      for (const ref of plan.remove) console.log(`delete\t${ref.name}\t${ref.committedAt!.toISOString()}`)
      for (const ref of plan.later) console.log(`later\t${ref.name}\t${ref.committedAt!.toISOString()}`)
    }
    return
  }
  let deleted = 0
  let gone = 0
  let failed = 0
  for (const ref of plan.remove) {
    try {
      if ((await deleteRef(repo, ref.name, token)) === `deleted`) deleted++
      else gone++
    } catch (error) {
      failed++
      console.error(`[sweep] ${ref.name}: ${error instanceof Error ? error.message : String(error)}`)
    }
  }
  console.log(`[sweep] deleted ${deleted}, already gone ${gone}, failed ${failed}; ${plan.more} left for the next run`)
}

main().then(
  () => process.exit(0),
  (error: unknown) => {
    console.error(error instanceof Error ? error.message : error)
    process.exit(1)
  }
)
