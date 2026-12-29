// #EXP-2226: `repo_commits`, the path index of an `ecode` repo. Written at
// push (`indexRepository`, from the refs' tips, parents first) and lazily
// by any read whose commit is not in it yet (a repo pushed before this
// existed backfills on its first open). The last commit per entry and a
// path's History are then one query each: the commit's ancestors (a
// recursive walk over these ROWS, not the objects) filtered by `paths`.
import { and, eq, inArray, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { repoBlames, repoCommits } from "@/db/schema"
import { WIP, listRefs } from "@/lib/ecode/git-store"
import { commitRow, newCommits } from "@/lib/ecode/code/commit-walk"
import { peelToCommit, type ObjectReader } from "@/lib/ecode/code/object-reader"
import type { CodeCommit } from "@/lib/ecode/code-types"
import type { BlameRanges } from "@/lib/ecode/code/blame"

const indexing = new Map<string, Promise<number>>()

async function knownShas(repositoryId: string, shas: string[]): Promise<Set<string>> {
  const out = new Set<string>()
  for (let i = 0; i < shas.length; i += 1000) {
    const rows = await db
      .select({ sha: repoCommits.sha })
      .from(repoCommits)
      .where(and(eq(repoCommits.repositoryId, repositoryId), inArray(repoCommits.sha, shas.slice(i, i + 1000))))
    for (const row of rows) out.add(row.sha)
  }
  return out
}

/** Writes the rows of every commit reachable from `tips` the index lacks
 *  (parents first, in batches). The number written. One run per repo at a
 *  time in this process; a concurrent writer elsewhere only re-inserts. */
export async function indexCommits(repositoryId: string, reader: ObjectReader, tips: string[]): Promise<number> {
  const running = indexing.get(repositoryId)
  if (running) await running.catch(() => 0)
  const job = (async () => {
    const commits = await newCommits(reader, tips, (shas) => knownShas(repositoryId, shas))
    let batch: Array<typeof repoCommits.$inferInsert> = []
    const flush = async () => {
      if (batch.length === 0) return
      await db.insert(repoCommits).values(batch).onConflictDoNothing()
      batch = []
    }
    for (const { sha, commit } of commits) {
      batch.push({ repositoryId, ...(await commitRow(reader, sha, commit)) })
      if (batch.length >= 200) await flush()
    }
    await flush()
    return commits.length
  })()
  indexing.set(repositoryId, job)
  try {
    return await job
  } finally {
    if (indexing.get(repositoryId) === job) indexing.delete(repositoryId)
  }
}

/** Every ref's commit (tags peeled) into the index: the push hook and the
 *  backfill (`scripts`-free: also the lazy path through `ensureIndexed`). */
export async function indexRepository(repositoryId: string, reader: ObjectReader): Promise<number> {
  const refs = await listRefs(repositoryId)
  const tips: string[] = []
  // #EXP-2393: a work-in-progress snapshot is no commit of the repo's history.
  for (const sha of new Set(Object.entries(refs).flatMap(([ref, sha]) => (ref.startsWith(WIP) ? [] : [sha])))) {
    const commit = await peelToCommit(reader, sha)
    if (commit) tips.push(commit)
  }
  return indexCommits(repositoryId, reader, tips)
}

/** A read's commit is in the index (indexed now when it is not). */
export async function ensureIndexed(repositoryId: string, reader: ObjectReader, commit: string): Promise<void> {
  if ((await knownShas(repositoryId, [commit])).has(commit)) return
  await indexCommits(repositoryId, reader, [commit])
}

interface Row {
  sha: string
  message: string
  author_name: string
  author_email: string
  authored_at: Date | string
}

export function toCodeCommit(row: Row): CodeCommit {
  return {
    sha: row.sha,
    message: row.message,
    authorName: row.author_name || null,
    authorEmail: row.author_email || null,
    authorLogin: null,
    authorAvatarUrl: null,
    authoredAt: new Date(row.authored_at).toISOString(),
  }
}

/** The ancestors of `commit` (itself included), as the recursive CTE `name`. */
const walk = (name: `anc` | `other`, repositoryId: string, commit: string) => sql`
  ${sql.raw(name)}(sha) AS (
    SELECT ${commit}::varchar
    UNION
    SELECT unnest(c.parents)::varchar FROM repo_commits c JOIN ${sql.raw(name)} w ON c.sha = w.sha AND c.repository_id = ${repositoryId}
  )`
const ancestors = (repositoryId: string, commit: string) => sql`WITH RECURSIVE ${walk(`anc`, repositoryId, commit)}`

/** `p` touches folder or file `path` ('' = everything). */
const touches = (path: string) =>
  path === ``
    ? sql`true`
    : sql`(c.paths_truncated OR EXISTS (SELECT 1 FROM unnest(c.paths) p WHERE p = ${path} OR left(p, ${path.length + 1}) = ${`${path}/`}))`

const rowsOf = (result: unknown): Row[] => ((result as { rows?: Row[] }).rows ?? (result as Row[]))

/** The last commit touching each entry of `dir` (and `dir` itself), at
 *  `commit`: newest first by commit time. */
export async function lastCommitsFor(
  repositoryId: string,
  commit: string,
  dir: string,
  entries: readonly string[]
): Promise<{ folder: CodeCommit | null; entries: Record<string, CodeCommit | null> }> {
  const prefix = dir === `` ? `` : `${dir}/`
  const names = entries.length > 0 ? sql`ARRAY[${sql.join(entries.map((e) => sql`${e}`), sql`, `)}]::text[]` : sql`ARRAY[]::text[]`
  const result = await db.execute(sql`
    ${ancestors(repositoryId, commit)}
    , touched AS (
      SELECT c.sha, c.message, c.author_name, c.author_email, c.authored_at, c.committed_at, c.paths, c.paths_truncated
      FROM repo_commits c JOIN anc ON anc.sha = c.sha
      WHERE c.repository_id = ${repositoryId} AND ${touches(dir)}
    )
    SELECT DISTINCT ON (seg) seg, sha, message, author_name, author_email, authored_at FROM (
      SELECT t.sha, t.message, t.author_name, t.author_email, t.authored_at, t.committed_at, s.seg FROM touched t
      CROSS JOIN LATERAL (
        SELECT DISTINCT split_part(substr(p, ${prefix.length + 1}), '/', 1) AS seg FROM unnest(t.paths) p
        WHERE ${prefix} = '' OR left(p, ${prefix.length}) = ${prefix}
      ) s
      WHERE s.seg = ANY(${names})
      UNION ALL
      SELECT t.sha, t.message, t.author_name, t.author_email, t.authored_at, t.committed_at, e.seg
      FROM touched t CROSS JOIN unnest(${names}) e(seg) WHERE t.paths_truncated
      UNION ALL
      SELECT t.sha, t.message, t.author_name, t.author_email, t.authored_at, t.committed_at, '' AS seg FROM touched t
    ) x
    ORDER BY seg, committed_at DESC, sha
  `)
  const wanted = new Set(entries)
  const out: Record<string, CodeCommit | null> = Object.fromEntries(entries.map((e) => [e, null]))
  let folder: CodeCommit | null = null
  for (const row of rowsOf(result) as Array<Row & { seg: string }>) {
    if (row.seg === ``) folder = toCodeCommit(row)
    else if (wanted.has(row.seg)) out[row.seg] = toCodeCommit(row)
  }
  return { folder, entries: out }
}

/** One page of `path`'s history at `commit`, newest first. */
export async function logFor(
  repositoryId: string,
  commit: string,
  path: string,
  offset: number,
  limit: number
): Promise<{ commits: CodeCommit[]; more: boolean }> {
  const result = await db.execute(sql`
    ${ancestors(repositoryId, commit)}
    SELECT c.sha, c.message, c.author_name, c.author_email, c.authored_at
    FROM repo_commits c JOIN anc ON anc.sha = c.sha
    WHERE c.repository_id = ${repositoryId} AND ${touches(path)}
    ORDER BY c.committed_at DESC, c.sha
    OFFSET ${offset} LIMIT ${limit + 1}
  `)
  const rows = rowsOf(result)
  return { commits: rows.slice(0, limit).map(toCodeCommit), more: rows.length > limit }
}

/** #EXP-2233: how many commits reachable from `commit` touch `path` ('' =
 *  every ancestor): the `repo_commits` ancestry, the same rows `logFor`
 *  pages through. */
export async function countFor(repositoryId: string, commit: string, path: string): Promise<number> {
  const result = await db.execute(sql`
    ${ancestors(repositoryId, commit)}
    SELECT count(*)::int AS n FROM repo_commits c JOIN anc ON anc.sha = c.sha
    WHERE c.repository_id = ${repositoryId} AND ${touches(path)}
  `)
  const row = (rowsOf(result) as unknown as Array<{ n: number | string }>)[0]
  return Number(row?.n ?? 0)
}

/** #FEED-418: git's merge base of two indexed commits, null = none. The
 *  common ancestors are closed under parents, so the best ones are those no
 *  other common ancestor has as a parent; several (criss-cross) = the newest. */
export async function mergeBaseOf(repositoryId: string, a: string, b: string): Promise<string | null> {
  const result = await db.execute(sql`
    WITH RECURSIVE ${walk(`anc`, repositoryId, a)}, ${walk(`other`, repositoryId, b)}
    , common AS (
      SELECT c.sha, c.parents, c.committed_at FROM repo_commits c
      JOIN anc ON anc.sha = c.sha JOIN other ON other.sha = c.sha
      WHERE c.repository_id = ${repositoryId}
    )
    SELECT sha FROM common
    WHERE NOT EXISTS (SELECT 1 FROM (SELECT unnest(parents) AS sha FROM common) p WHERE p.sha = common.sha)
    ORDER BY committed_at DESC, sha LIMIT 1
  `)
  return rowsOf(result)[0]?.sha ?? null
}

/** The commits touching `path` at `commit` as shas with parents, newest
 *  first (blame's walk). */
export async function pathHistory(repositoryId: string, commit: string, path: string, limit = 5000): Promise<Array<{ sha: string; parents: string[] }>> {
  const result = await db.execute(sql`
    ${ancestors(repositoryId, commit)}
    SELECT c.sha, c.parents FROM repo_commits c JOIN anc ON anc.sha = c.sha
    WHERE c.repository_id = ${repositoryId} AND ${touches(path)}
    ORDER BY c.committed_at DESC, c.sha
    LIMIT ${limit}
  `)
  return (rowsOf(result) as unknown as Array<{ sha: string; parents: string[] }>).map((r) => ({ sha: r.sha, parents: r.parents }))
}

/** Rows by sha (blame's commits). */
export async function commitsBySha(repositoryId: string, shas: string[]): Promise<Map<string, CodeCommit>> {
  const out = new Map<string, CodeCommit>()
  for (let i = 0; i < shas.length; i += 1000) {
    const rows = await db
      .select({
        sha: repoCommits.sha,
        message: repoCommits.message,
        author_name: repoCommits.authorName,
        author_email: repoCommits.authorEmail,
        authored_at: repoCommits.authoredAt,
      })
      .from(repoCommits)
      .where(and(eq(repoCommits.repositoryId, repositoryId), inArray(repoCommits.sha, shas.slice(i, i + 1000))))
    for (const row of rows) out.set(row.sha, toCodeCommit(row))
  }
  return out
}

/** Blame by (blob, newest commit, path): computed once, then read back. */
export async function cachedBlame(
  repositoryId: string,
  blobSha: string,
  commitSha: string,
  path: string,
  compute: () => Promise<BlameRanges>
): Promise<BlameRanges> {
  const key = and(
    eq(repoBlames.repositoryId, repositoryId),
    eq(repoBlames.blobSha, blobSha),
    eq(repoBlames.commitSha, commitSha),
    eq(repoBlames.path, path)
  )
  const [hit] = await db.select({ ranges: repoBlames.ranges }).from(repoBlames).where(key).limit(1)
  if (hit) return hit.ranges
  const ranges = await compute()
  await db.insert(repoBlames).values({ repositoryId, blobSha, commitSha, path, ranges }).onConflictDoNothing()
  return ranges
}
