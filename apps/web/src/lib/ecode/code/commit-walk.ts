// #EXP-2226 (pure): the commits a push brought, as `repo_commits` rows,
// parents first. From the new tips the walk stops at every commit the
// index already holds (a row exists only once its ancestors have one, so
// a known commit's whole history is known), then each new commit's changed
// paths: a tree diff against its parent (a root: every file; a merge: only
// the paths differing from EVERY parent, git's history simplification, so
// a merged branch's own commits stay the last commit of what they changed).
import { firstLine, isTreeMode, type Commit } from "@/lib/ecode/code/objects"
import { readCommit, readTree, type ObjectReader } from "@/lib/ecode/code/object-reader"

/** Past this many changed paths a commit counts as touching everything. */
export const COMMIT_PATHS_MAX = 20_000

export interface CommitRow {
  sha: string
  parents: string[]
  tree: string
  authorName: string
  authorEmail: string
  authoredAt: Date
  committedAt: Date
  message: string
  paths: string[]
  pathsTruncated: boolean
}

/** The file paths that differ between two trees (null = empty tree). */
export async function diffTrees(reader: ObjectReader, a: string | null, b: string | null, prefix = ``, out: string[] = [], max = COMMIT_PATHS_MAX + 1): Promise<string[]> {
  if (a === b || out.length >= max) return out
  const left = a ? ((await readTree(reader, a)) ?? []) : []
  const right = b ? ((await readTree(reader, b)) ?? []) : []
  const byName = new Map(left.map((item) => [item.name, item]))
  const seen = new Set<string>()
  for (const item of right) {
    seen.add(item.name)
    const old = byName.get(item.name)
    const path = prefix + item.name
    if (old && old.sha === item.sha && old.mode === item.mode) continue
    const oldTree = old && isTreeMode(old.mode) ? old.sha : null
    const newTree = isTreeMode(item.mode) ? item.sha : null
    if (newTree || oldTree) await diffTrees(reader, oldTree, newTree, `${path}/`, out, max)
    // A file on either side (also a file ↔ folder swap).
    if (!newTree || (old && !oldTree)) out.push(path)
    if (out.length >= max) return out
  }
  for (const item of left) {
    if (seen.has(item.name)) continue
    if (isTreeMode(item.mode)) await diffTrees(reader, item.sha, null, `${prefix}${item.name}/`, out, max)
    else out.push(prefix + item.name)
    if (out.length >= max) return out
  }
  return out
}

/** A commit's changed paths (see the header). */
export async function changedPaths(reader: ObjectReader, commit: Commit): Promise<{ paths: string[]; truncated: boolean }> {
  const parentTrees: Array<string | null> = []
  for (const parent of commit.parents) parentTrees.push((await readCommit(reader, parent))?.tree ?? null)
  if (parentTrees.length === 0) parentTrees.push(null)
  let result: Set<string> | null = null
  for (const tree of parentTrees) {
    const diff = await diffTrees(reader, tree, commit.tree)
    if (diff.length > COMMIT_PATHS_MAX) {
      if (parentTrees.length === 1) return { paths: [], truncated: true }
      continue
    }
    result = result ? new Set(diff.filter((p) => result!.has(p))) : new Set(diff)
    if (result.size === 0) break
  }
  if (!result) return { paths: [], truncated: true }
  return { paths: [...result].sort(), truncated: false }
}

/** The new commits reachable from `tips`, parents first. `known` answers
 *  which shas the index already holds (batched). */
export async function newCommits(
  reader: ObjectReader,
  tips: string[],
  known: (shas: string[]) => Promise<Set<string>>,
  opts: { max?: number } = {}
): Promise<Array<{ sha: string; commit: Commit }>> {
  const max = opts.max ?? 1_000_000
  const loaded = new Map<string, Commit | null>()
  let frontier = [...new Set(tips)]
  while (frontier.length > 0) {
    const have = await known(frontier)
    const next: string[] = []
    for (const sha of frontier) {
      if (have.has(sha) || loaded.has(sha)) continue
      // A missing object (a shallow push) ends that line of history.
      const commit = await readCommit(reader, sha)
      loaded.set(sha, commit)
      if (loaded.size > max) throw new Error(`more than ${max} new commits`)
      if (commit) for (const parent of commit.parents) if (!loaded.has(parent)) next.push(parent)
    }
    frontier = [...new Set(next)]
  }
  // Parents first: an iterative post-order DFS.
  const order: Array<{ sha: string; commit: Commit }> = []
  const done = new Set<string>()
  for (const tip of tips) {
    const stack: Array<{ sha: string; i: number }> = [{ sha: tip, i: 0 }]
    while (stack.length > 0) {
      const top = stack[stack.length - 1]!
      const commit = loaded.get(top.sha)
      if (!commit || done.has(top.sha)) {
        stack.pop()
        continue
      }
      if (top.i < commit.parents.length) {
        const parent = commit.parents[top.i++]!
        if (!done.has(parent) && loaded.get(parent)) stack.push({ sha: parent, i: 0 })
        continue
      }
      stack.pop()
      done.add(top.sha)
      order.push({ sha: top.sha, commit })
    }
  }
  return order
}

export async function commitRow(reader: ObjectReader, sha: string, commit: Commit): Promise<CommitRow> {
  const { paths, truncated } = await changedPaths(reader, commit)
  return {
    sha,
    parents: commit.parents,
    tree: commit.tree,
    authorName: commit.author.name.slice(0, 500),
    authorEmail: commit.author.email.slice(0, 500),
    authoredAt: new Date(commit.author.time * 1000),
    committedAt: new Date(commit.committer.time * 1000),
    message: firstLine(commit.message).slice(0, 1000),
    paths,
    pathsTruncated: truncated,
  }
}
