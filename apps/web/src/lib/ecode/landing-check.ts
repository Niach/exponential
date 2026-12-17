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
// A walk past its cap counts as "not an ancestor" (the stricter rule) and a
// merge-base it cannot find is a failure, never a pass.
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
  | { ok: false; reason: string; paths?: string[] }

/** Every ancestor of `from` (itself included), at most `max`; null = past the cap. */
async function ancestors(reader: ObjectReader, from: string, max = LANDING_WALK_MAX): Promise<Set<string> | null> {
  const seen = new Set<string>()
  const queue = [from]
  while (queue.length > 0) {
    const sha = queue.shift()!
    if (seen.has(sha)) continue
    seen.add(sha)
    if (seen.size > max) return null
    const commit = await readCommit(reader, sha)
    if (!commit) return null
    queue.push(...commit.parents)
  }
  return seen
}

/** The first ancestor of `b` (breadth first) that is an ancestor of `a`; null = none within the cap. */
export async function mergeBase(reader: ObjectReader, a: string, b: string, max = LANDING_WALK_MAX): Promise<string | null> {
  const left = await ancestors(reader, a, max)
  if (!left) return null
  const seen = new Set<string>()
  const queue = [b]
  while (queue.length > 0) {
    const sha = queue.shift()!
    if (left.has(sha)) return sha
    if (seen.has(sha)) continue
    seen.add(sha)
    if (seen.size > max) return null
    const commit = await readCommit(reader, sha)
    if (!commit) return null
    queue.push(...commit.parents)
  }
  return null
}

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
  const mb = await mergeBase(reader, input.base, input.head)
  if (!mb) return { ok: false, reason: `no merge-base of the base and the head within ${LANDING_WALK_MAX} commits` }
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
  const wrong: string[] = []
  const both: string[] = []
  for (const path of new Set([...theirs, ...result])) {
    const at = await entryAt(reader, commit.tree, path)
    if (theirSet.has(path) && ourSet.has(path)) {
      both.push(path)
      continue
    }
    // Only the PR changed it: the head's. Anything else it changes: the base's.
    const expected = theirSet.has(path) ? await entryAt(reader, headCommit.tree, path) : await entryAt(reader, baseCommit.tree, path)
    if (!same(at, expected)) wrong.push(path)
  }
  if (wrong.length > 0) return { ok: false, reason: `${wrong.length} path(s) are neither the pull request's nor the base's`, paths: wrong.slice(0, 20) }
  return { ok: true, upToDate: false, both }
}
