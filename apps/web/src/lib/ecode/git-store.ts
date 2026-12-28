// #EXP-1616: eCode's own git on the server, without git. The team bucket IS
// the remote: a repo is its `repo_refs` rows (ref → sha, moved ONLY by
// compare-and-swap here: the one serialization point) plus its packs in the
// bucket (`repo_packs`, every pack a device ever pushed, until a repack or a
// restore supersedes them). A fetch = every live pack in `seq` order; a push
// = one new pack + a CAS over its ref updates, in one transaction.
import { and, arrayContains, asc, desc, eq, inArray, isNull, lt, or, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { repoPacks, repoRefs, repositories, teams } from "@/db/schema"
import { ownersOnlySince } from "@/lib/ci/owner-devices"
import type { TokenJob } from "@/lib/ecode/jobs"
import { defaultBranchProtected } from "@/lib/ecode/protection"
import type { StorageRepoUsage } from "@/lib/storage-usage"

type Db = typeof db
type Tx = Parameters<Parameters<Db[`transaction`]>[0]>[0]

export const HEADS = `refs/heads/`
/** #EXP-2393: the desktop's snapshot of a session's uncommitted work
 *  (`refs/exp-wip/<branch>`, auto_push.rs). Stored and fetched like any ref,
 *  but never a branch: no PR, CI, merge train, mirror or code index. */
export const WIP = `refs/exp-wip/`

/** A ref name the store accepts (git's check-ref-format, the safe subset). */
export function validRef(ref: string): boolean {
  if (!ref.startsWith(`refs/`) || ref.length > 255) return false
  if (/[\s~^:?*[\\\x00-\x1f\x7f]/.test(ref)) return false
  if (ref.includes(`..`) || ref.includes(`//`) || ref.includes(`@{`) || ref.endsWith(`/`) || ref.endsWith(`.`) || ref.endsWith(`.lock`)) return false
  return ref.split(`/`).every((part) => part.length > 0 && !part.startsWith(`.`))
}

export const validSha = (sha: string) => /^[0-9a-f]{40}([0-9a-f]{24})?$/.test(sha)

/** The bucket prefix of one repo's objects. */
export function repoObjectPrefix(teamId: string, repositoryId: string): string {
  return `ecode/${teamId}/${repositoryId}/`
}

/** Every ref of a repo (full names). */
export async function listRefs(repositoryId: string, database: Pick<Db, `select`> = db): Promise<Record<string, string>> {
  const rows = await database
    .select({ ref: repoRefs.ref, sha: repoRefs.sha })
    .from(repoRefs)
    .where(eq(repoRefs.repositoryId, repositoryId))
    .orderBy(asc(repoRefs.ref))
  return Object.fromEntries(rows.map((row) => [row.ref, row.sha]))
}

/** One ref update: `old` null = must not exist, `new` null = delete. */
export interface RefUpdate {
  ref: string
  old: string | null
  new: string | null
}

class CasFailed extends Error {
  constructor(readonly ref: string) {
    super(`ref moved: ${ref}`)
  }
}

/** The CAS itself, inside the caller's transaction: every update applies or
 *  this throws (the caller's transaction rolls back). */
async function casInTx(tx: Tx, repositoryId: string, updates: RefUpdate[]): Promise<void> {
  for (const update of updates) {
    let moved: unknown[]
    if (update.old === null) {
      if (update.new === null) continue
      moved = await tx
        .insert(repoRefs)
        .values({ repositoryId, ref: update.ref, sha: update.new })
        .onConflictDoNothing()
        .returning({ ref: repoRefs.ref })
    } else if (update.new === null) {
      moved = await tx
        .delete(repoRefs)
        .where(and(eq(repoRefs.repositoryId, repositoryId), eq(repoRefs.ref, update.ref), eq(repoRefs.sha, update.old)))
        .returning({ ref: repoRefs.ref })
    } else {
      moved = await tx
        .update(repoRefs)
        .set({ sha: update.new, updatedAt: new Date() })
        .where(and(eq(repoRefs.repositoryId, repositoryId), eq(repoRefs.ref, update.ref), eq(repoRefs.sha, update.old)))
        .returning({ ref: repoRefs.ref })
    }
    if (moved.length === 0) throw new CasFailed(update.ref)
  }
}

/** All or nothing: true = every ref moved; false = one had moved meanwhile,
 *  or (#EXP-2866) a device's work from `madeAt` is older than the rule for
 *  the repository's jobs, read under its row's lock. */
export async function compareAndSwapRefs(repositoryId: string, updates: RefUpdate[], madeAt?: Date): Promise<boolean> {
  try {
    await db.transaction(async (tx) => {
      const since = madeAt ? await ownersOnlySince(repositoryId, tx) : null
      if (since && madeAt! < since) throw new CasFailed(updates[0]?.ref ?? ``)
      await casInTx(tx, repositoryId, updates)
    })
    return true
  } catch (err) {
    if (err instanceof CasFailed) return false
    throw err
  }
}

/** A committed object over its upload row (`kind = upload`): its kind and
 *  real size, and a FRESH `seq` (a pack committed after a later upload must
 *  still sort after every pack a fetcher's cursor has passed). */
function commitObject(
  tx: Tx,
  row: { teamId: string; repositoryId: string; kind: `pack` | `bundle`; key: string; bytes: number; refs?: Record<string, string> }
) {
  return tx
    .insert(repoPacks)
    .values({ ...row, refs: row.refs ?? null })
    .onConflictDoUpdate({
      target: repoPacks.key,
      set: {
        kind: row.kind,
        bytes: row.bytes,
        refs: row.refs ?? null,
        seq: sql`nextval(pg_get_serial_sequence('repo_packs', 'seq'))`,
        createdAt: new Date(),
      },
      // Only an upload row of THIS repo becomes the object; a committed one stays.
      setWhere: and(eq(repoPacks.kind, `upload`), eq(repoPacks.repositoryId, row.repositoryId)),
    })
}

/** An upload grant: the object counts toward storage from now on (as
 *  `kind = upload`) until a commit turns it into a pack or bundle, or the
 *  sweep deletes it (`sweepOrphanUploads`). */
export async function recordUpload(args: { teamId: string; repositoryId: string; key: string; bytes: number }): Promise<void> {
  await db.insert(repoPacks).values({ ...args, kind: `upload` }).onConflictDoNothing()
}

/** Uploads never committed within this grace are orphans. */
export const ORPHAN_UPLOAD_GRACE_MS = 6 * 60 * 60_000

/** The watchdog's sweep: orphan uploads (a push that died between its
 *  upload and its commit) and superseded objects past their grace leave
 *  the bucket and stop counting. */
export async function sweepOrphanUploads(now = new Date()): Promise<number> {
  const rows = await db
    .select({ id: repoPacks.id, key: repoPacks.key })
    .from(repoPacks)
    .where(
      or(
        and(eq(repoPacks.kind, `upload`), lt(repoPacks.createdAt, new Date(now.getTime() - ORPHAN_UPLOAD_GRACE_MS))),
        lt(repoPacks.supersededAt, new Date(now.getTime() - SUPERSEDED_GRACE_MS))
      )
    )
    .limit(500)
  if (rows.length === 0) return 0
  const { deleteObject } = await import(`@/lib/storage`)
  const gone: string[] = []
  for (const row of rows) {
    try {
      await deleteObject(row.key)
      gone.push(row.id)
    } catch (err) {
      console.warn(`[ecode] sweeping ${row.key} failed`, err)
    }
  }
  if (gone.length > 0) await db.delete(repoPacks).where(inArray(repoPacks.id, gone))
  return gone.length
}

export interface PackRow {
  id: string
  key: string
  bytes: number
  seq: number
}

/** The live packs of a repo, oldest first (`after` = only newer than that seq). */
export async function livePacks(repositoryId: string, after = 0): Promise<PackRow[]> {
  return db
    .select({ id: repoPacks.id, key: repoPacks.key, bytes: repoPacks.bytes, seq: repoPacks.seq })
    .from(repoPacks)
    .where(
      and(
        eq(repoPacks.repositoryId, repositoryId),
        eq(repoPacks.kind, `pack`),
        isNull(repoPacks.supersededAt),
        sql`${repoPacks.seq} > ${after}`
      )
    )
    .orderBy(asc(repoPacks.seq))
}

class ProtectedRef extends Error {}
/** The job a push or restore came from ended before its refs moved. */
export class JobOver extends Error {}

/** #EXP-2860: the job still runs, read under the repository's lock: what
 *  ends it (protected-branch.ts) holds the row until it did. */
async function requireJobInTx(tx: Tx, job: TokenJob): Promise<void> {
  await tx.select({ id: repositories.id }).from(repositories).where(eq(repositories.id, job.repositoryId)).for(`share`).limit(1)
  const { jobRuns } = await import(`@/lib/ecode/jobs`)
  if (!(await jobRuns(job, tx))) throw new JobOver(`This job is over`)
}

/** #EXP-2860 (protected-branch.ts): throws when `updates` would change a
 *  protected default branch. The repository row is share-locked, so neither
 *  its default branch nor its protection changes until the refs moved. */
async function refuseProtectedInTx(tx: Tx, repositoryId: string, updates: RefUpdate[]): Promise<void> {
  const [repo] = await tx
    .select({ defaultBranch: repositories.defaultBranch, override: repositories.defaultBranchOverride, ciConfig: repositories.ciConfig })
    .from(repositories)
    .where(eq(repositories.id, repositoryId))
    .for(`share`)
    .limit(1)
  if (!repo || !defaultBranchProtected(repo)) return
  const ref = `${HEADS}${repo.override ?? repo.defaultBranch}`
  if (!updates.some((update) => update.ref === ref)) return
  const [exists] = await tx
    .select({ ref: repoRefs.ref })
    .from(repoRefs)
    .where(and(eq(repoRefs.repositoryId, repositoryId), eq(repoRefs.ref, ref)))
    .limit(1)
  // Its first push creates it.
  if (exists) throw new ProtectedRef(ref)
}

/** A push: its pack (if it brought objects) and its ref updates, atomically.
 *  `rejected` = the ref that had moved (the client fetches and retries);
 *  `protected` = the push would change a protected default branch
 *  (`importJob`: an import's own job may). Either way nothing of it lands. */
export async function recordPush(args: {
  teamId: string
  repositoryId: string
  pack: { key: string; bytes: number } | null
  updates: RefUpdate[]
  importJob?: TokenJob
}): Promise<{ ok: true } | { ok: false; rejected: string } | { ok: false; protected: true }> {
  try {
    await db.transaction(async (tx) => {
      if (args.importJob) await requireJobInTx(tx, args.importJob)
      else if (args.updates.length > 0) await refuseProtectedInTx(tx, args.repositoryId, args.updates)
      if (args.pack) {
        await commitObject(tx, { teamId: args.teamId, repositoryId: args.repositoryId, kind: `pack`, key: args.pack.key, bytes: args.pack.bytes })
      }
      await casInTx(tx, args.repositoryId, args.updates)
    })
    return { ok: true }
  } catch (err) {
    if (err instanceof CasFailed) return { ok: false, rejected: err.ref }
    if (err instanceof ProtectedRef) return { ok: false, protected: true }
    throw err
  }
}

/** A repack: one pack replaces `replaces` (the refs do not move). */
export async function swapPacks(args: {
  teamId: string
  repositoryId: string
  pack: { key: string; bytes: number }
  replaces: string[]
}): Promise<void> {
  await db.transaction(async (tx) => {
    await commitObject(tx, { teamId: args.teamId, repositoryId: args.repositoryId, kind: `pack`, key: args.pack.key, bytes: args.pack.bytes })
    if (args.replaces.length > 0) {
      await tx
        .update(repoPacks)
        .set({ supersededAt: new Date() })
        .where(and(eq(repoPacks.repositoryId, args.repositoryId), inArray(repoPacks.id, args.replaces), isNull(repoPacks.supersededAt)))
    }
  })
}

/** A restore: ONE pack (the bundle's objects) and the bundle's refs replace
 *  every pack and every ref of the repo. */
export async function replaceRepository(args: {
  teamId: string
  repositoryId: string
  pack: { key: string; bytes: number }
  refs: Record<string, string>
  job?: TokenJob
}): Promise<void> {
  await db.transaction(async (tx) => {
    if (args.job) await requireJobInTx(tx, args.job)
    await tx
      .update(repoPacks)
      .set({ supersededAt: new Date() })
      .where(and(eq(repoPacks.repositoryId, args.repositoryId), eq(repoPacks.kind, `pack`), isNull(repoPacks.supersededAt)))
    await commitObject(tx, { teamId: args.teamId, repositoryId: args.repositoryId, kind: `pack`, key: args.pack.key, bytes: args.pack.bytes })
    await tx.delete(repoRefs).where(eq(repoRefs.repositoryId, args.repositoryId))
    const rows = Object.entries(args.refs).map(([ref, sha]) => ({ repositoryId: args.repositoryId, ref, sha }))
    if (rows.length > 0) await tx.insert(repoRefs).values(rows)
  })
}

/** How many bundle snapshots a repo keeps (older ones go). */
export const BUNDLES_KEPT = 5

export interface BundleRow {
  id: string
  key: string
  bytes: number
  refs: Record<string, string>
  createdAt: Date
}

/** The repo's backups, newest first. */
export async function listBundles(repositoryId: string): Promise<BundleRow[]> {
  const rows = await db
    .select({ id: repoPacks.id, key: repoPacks.key, bytes: repoPacks.bytes, refs: repoPacks.refs, createdAt: repoPacks.createdAt })
    .from(repoPacks)
    .where(and(eq(repoPacks.repositoryId, repositoryId), eq(repoPacks.kind, `bundle`), isNull(repoPacks.supersededAt)))
    .orderBy(desc(repoPacks.seq))
  return rows.map((row) => ({ ...row, refs: row.refs ?? {} }))
}

/** A backup landed: record it; the ones past BUNDLES_KEPT are superseded. */
export async function recordBundle(args: {
  teamId: string
  repositoryId: string
  key: string
  bytes: number
  refs: Record<string, string>
}): Promise<void> {
  await db.transaction(async (tx) => {
    await commitObject(tx, { teamId: args.teamId, repositoryId: args.repositoryId, kind: `bundle`, key: args.key, bytes: args.bytes, refs: args.refs })
    const kept = await tx
      .select({ id: repoPacks.id })
      .from(repoPacks)
      .where(and(eq(repoPacks.repositoryId, args.repositoryId), eq(repoPacks.kind, `bundle`), isNull(repoPacks.supersededAt)))
      .orderBy(desc(repoPacks.seq))
    const old = kept.slice(BUNDLES_KEPT).map((row) => row.id)
    if (old.length > 0) await tx.update(repoPacks).set({ supersededAt: new Date() }).where(inArray(repoPacks.id, old))
  })
}

/** Superseded objects older than this are deleted (a device mid-fetch may
 *  still hold a presigned URL to one). */
export const SUPERSEDED_GRACE_MS = 60 * 60_000

/** Deletes the superseded objects past the grace: rows and bucket objects. */
export async function pruneSuperseded(repositoryId: string, now = new Date()): Promise<number> {
  const rows = await db
    .select({ id: repoPacks.id, key: repoPacks.key })
    .from(repoPacks)
    .where(and(eq(repoPacks.repositoryId, repositoryId), lt(repoPacks.supersededAt, new Date(now.getTime() - SUPERSEDED_GRACE_MS))))
  if (rows.length === 0) return 0
  const { deleteObject } = await import(`@/lib/storage`)
  for (const row of rows) await deleteObject(row.key).catch(() => {})
  await db.delete(repoPacks).where(inArray(repoPacks.id, rows.map((row) => row.id)))
  return rows.length
}

/** Every bucket object of the given repos (a repo or team delete strands
 *  them otherwise: the cascade never touches the bucket). */
export async function collectRepoStorageKeys(
  database: Pick<Db, `select`>,
  filter: { repositoryIds?: string[]; teamIds?: string[] }
): Promise<string[]> {
  const where = filter.repositoryIds
    ? filter.repositoryIds.length > 0
      ? inArray(repoPacks.repositoryId, filter.repositoryIds)
      : null
    : filter.teamIds && filter.teamIds.length > 0
      ? inArray(repoPacks.teamId, filter.teamIds)
      : null
  if (!where) return []
  const rows = await database.select({ key: repoPacks.key }).from(repoPacks).where(where)
  return rows.map((row) => row.key)
}

/** #EXP-2785: each repo's live bytes, packs (uploads in flight included)
 *  and kept bundles apart, biggest first. */
export async function teamRepoUsage(teamId: string, database: Pick<Db, `select`> = db): Promise<StorageRepoUsage[]> {
  const rows = await database
    .select({
      repositoryId: repoPacks.repositoryId,
      fullName: repositories.fullName,
      packBytes: sql<string>`coalesce(sum(${repoPacks.bytes}) filter (where ${repoPacks.kind} <> 'bundle'), 0)::bigint`,
      bundleBytes: sql<string>`coalesce(sum(${repoPacks.bytes}) filter (where ${repoPacks.kind} = 'bundle'), 0)::bigint`,
      bundles: sql<number>`(count(*) filter (where ${repoPacks.kind} = 'bundle'))::int`,
    })
    .from(repoPacks)
    .innerJoin(repositories, eq(repositories.id, repoPacks.repositoryId))
    .where(and(eq(repoPacks.teamId, teamId), isNull(repoPacks.supersededAt)))
    .groupBy(repoPacks.repositoryId, repositories.fullName)
  return rows
    .map((row) => ({ ...row, packBytes: Number(row.packBytes), bundleBytes: Number(row.bundleBytes), bundles: Number(row.bundles) }))
    .sort((a, b) => b.packBytes + b.bundleBytes - (a.packBytes + a.bundleBytes))
}

/** The bytes a team's repos hold in the bucket (live packs and kept bundles). */
export async function teamRepoBytes(teamId: string, database: Pick<Db, `select`> = db): Promise<number> {
  const [row] = await database
    .select({ bytes: sql<string>`coalesce(sum(${repoPacks.bytes}), 0)::bigint` })
    .from(repoPacks)
    .where(and(eq(repoPacks.teamId, teamId), isNull(repoPacks.supersededAt)))
  return Number(row?.bytes ?? 0)
}

/** The `ecode` repo a `exp://<team>/<name>` remote names, null = none. The
 *  team by its CURRENT slug, else one it went by (#EXP-2767); the name = the full name's last segment (a
 *  renamed team keeps its repos reachable), then a former name of a renamed
 *  repo (#EXP-2745; two such: the one updated last). */
export async function repositoryByRemote(teamSlug: string, name: string) {
  const [row] = await db
    .select({ id: repositories.id, teamId: repositories.teamId })
    .from(repositories)
    .innerJoin(teams, eq(teams.id, repositories.teamId))
    .where(
      and(
        // #EXP-2767: a team's previous slug answers too (`exp://<old>/<name>`
        // remotes keep fetching and pushing after a slug rename).
        or(eq(teams.slug, teamSlug), arrayContains(teams.previousSlugs, [teamSlug])),
        eq(repositories.provider, `ecode`),
        // #EXP-2745: a renamed repo answers to its former names too, the
        // repo holding the name NOW first.
        or(
          sql`split_part(${repositories.fullName}, '/', 2) = ${name}`,
          sql`${repositories.providerConfig}->'formerNames' @> ${JSON.stringify([{ name }])}::jsonb`
        ),
        isNull(repositories.archivedAt)
      )
    )
    .orderBy(
      sql`(${teams.slug} = ${teamSlug}) DESC`,
      sql`(split_part(${repositories.fullName}, '/', 2) = ${name}) DESC`,
      desc(repositories.updatedAt)
    )
    .limit(1)
  return row ?? null
}
