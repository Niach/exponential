// #EXP-2866: the server checks the commit a device reports for a landing
// before the base moves to it. The device builds the commit and uploads its
// objects; the server reads them (hash-checked, `object-reader.ts`) and
// decides whether the commit is the pull request on its base:
// - the commit exists in the repository's packs;
// - its parents are exact: squash `[base]`, merge `[base, head]`;
// - its message is the one the job asked for;
// - its tree: where `base` is an ancestor of `head` (the PR is up to date),
//   exactly `head`'s tree; otherwise per path, by (mode, oid): a path only
//   the PR changes equals the head's, a path only the base changed equals
//   the base's (never a revert of landed work), and a path both changed is
//   accepted and reported (`both`) for the log.
// The merge-base walk is git's: both sides at once, newest first, capped in
// total. Past the cap, no common history or more than one best merge-base
// (a criss-cross) is a failure, never a pass. A check runs within a time
// budget (`withinBudget`): logged, it never holds a landing up; enforced, a
// check that runs out of time refuses.
import { COMMIT_PATHS_MAX, diffTrees } from "@/lib/ecode/code/commit-walk"
import { entryAt, readCommit, type ObjectReader } from "@/lib/ecode/code/object-reader"

/** Commits an ancestor walk reads at most. */
export const LANDING_WALK_MAX = 5_000

export type LandingMethod = `squash` | `merge`

export interface LandingInput {
  method: LandingMethod
  /** The base tip the server read before the job (the CAS's `expected`). */
  base: string
  /** The PR head the server read before the job. */
  head: string
  /** The commit the device reported. */
  sha: string
  /** The message the job asked for. */
  message: string
}

export type LandingCheck =
  | { ok: true; upToDate: boolean; both: string[] }
  | { ok: false; reason: string; paths?: string[]; wrong?: WrongPath[] }

/** A tree entry as the log records it. */
export interface EntryId {
  mode: string
  oid: string
}

/** A path whose entry is not the expected one (at most 20 are kept). */
export interface WrongPath {
  path: string
  expected: EntryId | null
  found: EntryId | null
  /** The compose check: the pull request and the step (1-based) it was in. */
  pr?: number
  step?: number
}

export const WRONG_MAX = 20

export const entryId = (entry: { mode: string; sha: string } | null): EntryId | null => (entry ? { mode: entry.mode, oid: entry.sha } : null)

/** Why a merge-base could not be named. */
export type NoMergeBase = `cap` | `missing` | `none` | `many`

const LEFT = 1
const RIGHT = 2
const STALE = 4

/** git's paint-down: both sides walk at once, newest commit (committer
 *  time) first, and a commit both reached is a candidate; the walk ends
 *  once only stale commits are left. `max` caps the commits read in total.
 *  → every best common ancestor (candidates that are another's ancestor
 *  dropped), or why there is none. */
export async function mergeBases(reader: ObjectReader, a: string, b: string, max = LANDING_WALK_MAX): Promise<string[] | NoMergeBase> {
  if (a === b) return [a]
  const flags = new Map<string, number>()
  const info = new Map<string, { time: number; parents: string[] }>()
  const queue: string[] = []
  let reads = 0
  let fault: NoMergeBase | null = null
  const load = async (sha: string) => {
    const known = info.get(sha)
    if (known) return known
    if (++reads > max) {
      fault = `cap`
      return null
    }
    const commit = await readCommit(reader, sha)
    if (!commit) {
      fault = `missing`
      return null
    }
    const entry = { time: commit.committer.time, parents: commit.parents }
    info.set(sha, entry)
    return entry
  }
  const push = async (sha: string, flag: number) => {
    const before = flags.get(sha) ?? 0
    if ((before | flag) === before) return true
    const entry = await load(sha)
    if (!entry) return false
    flags.set(sha, before | flag)
    // Newest first: insert by time (ties: the order they came).
    let i = queue.length
    while (i > 0 && info.get(queue[i - 1]!)!.time < entry.time) i--
    queue.splice(i, 0, sha)
    return true
  }
  if (!(await push(a, LEFT)) || !(await push(b, RIGHT))) return fault ?? `missing`
  const candidates: string[] = []
  while (queue.some((sha) => !((flags.get(sha) ?? 0) & STALE))) {
    const sha = queue.shift()!
    let flag = flags.get(sha)!
    if ((flag & (LEFT | RIGHT)) === (LEFT | RIGHT)) {
      // A candidate stays one unless a later walk reaches it as stale.
      if (!(flag & STALE) && !candidates.includes(sha)) candidates.push(sha)
      flag |= STALE
    }
    for (const parent of info.get(sha)!.parents) {
      if (!(await push(parent, flag))) return fault ?? `missing`
    }
  }
  // The candidate itself is not marked stale by being one: only a path from
  // another candidate (it is that one's ancestor) makes it stale.
  const best = candidates.filter((sha) => !((flags.get(sha) ?? 0) & STALE))
  if (best.length === 0) return `none`
  if (best.length === 1) return best
  // Drop a candidate that is an ancestor of another (a later candidate
  // reached through a stale path).
  const kept: string[] = []
  for (const sha of best) {
    let below = false
    for (const other of best) {
      if (other === sha) continue
      const pair = await mergeBases(reader, sha, other, max - reads)
      if (typeof pair === `string`) return pair
      if (pair.length === 1 && pair[0] === sha) below = true
    }
    if (!below) kept.push(sha)
  }
  return kept.length === 0 ? `none` : kept
}

/** The one best common ancestor of `a` and `b`, or why there is none
 *  (`many` = a criss-cross: the check then counts it as a failure). */
export async function mergeBase(reader: ObjectReader, a: string, b: string, max = LANDING_WALK_MAX): Promise<string | NoMergeBase> {
  const bases = await mergeBases(reader, a, b, max)
  if (typeof bases === `string`) return bases
  return bases.length === 1 ? bases[0]! : `many`
}

/** Whether `ancestor` is an ancestor of (or is) `of`. */
export async function isAncestor(reader: ObjectReader, ancestor: string, of: string, max = LANDING_WALK_MAX): Promise<boolean> {
  return (await mergeBase(reader, ancestor, of, max)) === ancestor
}

const NO_BASE: Record<NoMergeBase, string> = {
  cap: `no merge-base within ${LANDING_WALK_MAX} commits`,
  missing: `a commit of the history is not in the repository`,
  none: `the two have no common history`,
  many: `more than one best merge-base (a criss-cross history)`,
}

/** The reason text for a merge-base that could not be named. */
export const noMergeBase = (why: NoMergeBase) => NO_BASE[why]

async function changed(reader: ObjectReader, a: string, b: string): Promise<string[] | null> {
  const paths = await diffTrees(reader, a, b)
  return paths.length > COMMIT_PATHS_MAX ? null : paths
}

const same = (x: { mode: string; sha: string } | null, y: { mode: string; sha: string } | null) =>
  x === null ? y === null : y !== null && x.mode === y.mode && x.sha === y.sha

/** The check (see the header). */
export async function checkLanding(reader: ObjectReader, input: LandingInput): Promise<LandingCheck> {
  const commit = await readCommit(reader, input.sha)
  if (!commit) return { ok: false, reason: `the reported commit ${input.sha} is not in the repository` }
  const parents = input.method === `merge` ? [input.base, input.head] : [input.base]
  if (commit.parents.length !== parents.length || commit.parents.some((p, i) => p !== parents[i])) {
    return { ok: false, reason: `its parents are ${commit.parents.join(`, `) || `none`}, not ${parents.join(`, `)}` }
  }
  if (commit.message.replace(/\n+$/, ``) !== input.message.replace(/\n+$/, ``)) {
    return { ok: false, reason: `its message is not the one the job asked for` }
  }
  const [baseCommit, headCommit] = await Promise.all([readCommit(reader, input.base), readCommit(reader, input.head)])
  if (!baseCommit || !headCommit) return { ok: false, reason: `the base or the head is not in the repository` }
  const bases = await mergeBases(reader, input.base, input.head)
  if (typeof bases === `string`) return { ok: false, reason: noMergeBase(bases) }
  if (bases.length !== 1) return { ok: false, reason: noMergeBase(`many`) }
  const mb = bases[0]!
  if (mb === input.base) {
    return commit.tree === headCommit.tree ? { ok: true, upToDate: true, both: [] } : { ok: false, reason: `its tree is not the head's` }
  }
  const mbCommit = await readCommit(reader, mb)
  if (!mbCommit) return { ok: false, reason: `the merge-base is not in the repository` }
  const [theirs, ours, result] = await Promise.all([
    changed(reader, mbCommit.tree, headCommit.tree),
    changed(reader, mbCommit.tree, baseCommit.tree),
    changed(reader, baseCommit.tree, commit.tree),
  ])
  if (!theirs || !ours || !result) return { ok: false, reason: `more than ${COMMIT_PATHS_MAX} paths changed` }
  const theirSet = new Set(theirs)
  const ourSet = new Set(ours)
  const wrong: WrongPath[] = []
  const both: string[] = []
  for (const path of new Set([...theirs, ...result])) {
    const at = await entryAt(reader, commit.tree, path)
    if (theirSet.has(path) && ourSet.has(path)) {
      both.push(path)
      continue
    }
    // Only the PR changed it: the head's. Anything else it changes: the base's.
    const expected = theirSet.has(path) ? await entryAt(reader, headCommit.tree, path) : await entryAt(reader, baseCommit.tree, path)
    if (!same(at, expected)) wrong.push({ path, expected: entryId(expected), found: entryId(at) })
  }
  if (wrong.length > 0) {
    return {
      ok: false,
      reason: `${wrong.length} path(s) are neither the pull request's nor the base's`,
      paths: wrong.slice(0, WRONG_MAX).map((w) => w.path),
      wrong: wrong.slice(0, WRONG_MAX),
    }
  }
  return { ok: true, upToDate: false, both }
}

/** How long a check may take: in `log` it never holds the train up past
 *  this; in `enforce` a check that takes longer is a failure. */
export function checkBudgetMs(mode: `log` | `enforce`): number {
  const set = Number(process.env.ECODE_CHECK_BUDGET_MS)
  const base = Number.isFinite(set) && set > 0 ? set : 10_000
  return mode === `enforce` ? base * 6 : base
}

/** `work` within `ms`; a throw or the budget running out = a failed check
 *  (`timeout`), never a throw. The work itself may go on in the background. */
export async function withinBudget<T extends { ok: boolean }>(
  work: () => Promise<T>,
  ms: number
): Promise<T | { ok: false; reason: string; timeout?: true }> {
  let timer: ReturnType<typeof setTimeout> | undefined
  const late = new Promise<{ ok: false; reason: string; timeout: true }>((resolve) => {
    timer = setTimeout(() => resolve({ ok: false, reason: `timeout`, timeout: true }), ms)
  })
  try {
    return await Promise.race([
      work().catch((err: unknown) => ({ ok: false as const, reason: `the check failed: ${err instanceof Error ? err.message : String(err)}` })),
      late,
    ])
  } finally {
    clearTimeout(timer)
  }
}
