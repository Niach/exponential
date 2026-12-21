// #EXP-1616: the repositories of eCode's own git (provider `ecode`), behind
// `repositories.*`. Access (resolveTeamAccess): OWNERS create and delete
// repos and change their settings (mirror, restore); MEMBERS read, push and
// get a credential. A repo is born empty: its first `git push exp://…`
// creates its branches.
import { TRPCError } from "@trpc/server"
import { and, eq, ne, sql } from "drizzle-orm"
import { parseRemote } from "@exp/ecode"
import { db } from "@/db/connection"
import { pullRequests, repositories, teams } from "@/db/schema"
import { resolveTeamAccess } from "@/lib/auth/access"
import { HEADS, collectRepoStorageKeys, listBundles, listRefs, repositoryByRemote } from "@/lib/ecode/git-store"
import { queueMaintenance } from "@/lib/ecode/jobs"
import { SYNC_NEEDS_TOKEN_MESSAGE, SYNC_NOT_CONNECTED_MESSAGE, mirrorNeedsDeployToken, setRepositorySync, syncNotConnected, syncView, validSyncUrl } from "@/lib/ecode/sync"
import { mintRepoToken } from "@/lib/ecode/repo-token"
import { formerNamesOf, nextFormerNames, repositorySlugFor } from "@/lib/ecode/repo-names"
import { emitEventInTx } from "@/lib/events"
import { defaultBranchProtected } from "@/lib/ecode/protected-branch"

export const REPOSITORY_RENAMED_EVENT = `repository.renamed`

function fail(code: TRPCError[`code`], message: string): never {
  throw new TRPCError({ code, message })
}

async function assertOwner(userId: string, teamId: string) {
  await resolveTeamAccess(userId, teamId, `mutate_resources`, { roles: [`owner`] })
}

/** The `exp://<team>/<name>` remote of a repo row. */
export function ecodeRemoteUrl(teamSlug: string, name: string): string {
  return `exp://${teamSlug}/${name}`
}

async function loadEcodeRepo(repositoryId: string) {
  const [repo] = await db
    .select({
      id: repositories.id,
      teamId: repositories.teamId,
      provider: repositories.provider,
      fullName: repositories.fullName,
      slug: repositories.slug,
      remoteUrl: repositories.remoteUrl,
      defaultBranch: repositories.defaultBranch,
      defaultBranchOverride: repositories.defaultBranchOverride,
      providerConfig: repositories.providerConfig,
      ciConfig: repositories.ciConfig,
      sync: repositories.sync,
      syncTokenCiphertext: repositories.syncTokenCiphertext,
      archivedAt: repositories.archivedAt,
    })
    .from(repositories)
    .where(eq(repositories.id, repositoryId))
    .limit(1)
  if (!repo) fail(`NOT_FOUND`, `Repository not found`)
  if (repo.provider !== `ecode`) fail(`PRECONDITION_FAILED`, `${repo.fullName} is not an Exponential repository`)
  return repo
}

/** Owner: a new, empty repo on eCode's own git. */
export async function createEcodeRepository(
  userId: string,
  input: { teamId: string; name: string; defaultBranch?: string; mirrorUrl?: string | null; description?: string | null; /** The mirror `setRepositorySync` is about to set. */ mirrorNext?: string | null }
) {
  await assertOwner(userId, input.teamId)
  if (input.mirrorUrl && !validSyncUrl(input.mirrorUrl)) fail(`BAD_REQUEST`, `The mirror must be an https git URL`)
  const [team] = await db.select({ slug: teams.slug }).from(teams).where(eq(teams.id, input.teamId)).limit(1)
  if (!team) fail(`NOT_FOUND`, `Team not found`)
  const mirror = input.mirrorUrl ?? input.mirrorNext
  // #EXP-2863: a mirror pushes only with a credential; none comes along here.
  if (mirror && mirrorNeedsDeployToken(mirror)) fail(`PRECONDITION_FAILED`, SYNC_NEEDS_TOKEN_MESSAGE)
  if (mirror && (await syncNotConnected({ teamId: input.teamId, syncTokenCiphertext: null }, mirror))) {
    fail(`PRECONDITION_FAILED`, SYNC_NOT_CONNECTED_MESSAGE)
  }
  const fullName = `${team.slug}/${input.name}`
  const [row] = await db
    .insert(repositories)
    .values({
      teamId: input.teamId,
      provider: `ecode`,
      fullName,
      remoteUrl: ecodeRemoteUrl(team.slug, input.name),
      defaultBranch: input.defaultBranch ?? `main`,
      private: true,
      description: input.description?.trim() || null,
      sync: input.mirrorUrl ? { mode: `mirror`, url: input.mirrorUrl } : { mode: `none` },
      // #EXP-2192: the creator is its sharer (manages it alongside owners),
      // as a GitHub connect makes the connector (EXP-557).
      sharedByUserId: userId,
    })
    .onConflictDoNothing()
    .returning()
  if (!row) fail(`CONFLICT`, `This team already has a repository named ${input.name}`)
  return row
}

/** Owner: deletes the repo, its refs, its PR rows and every bucket object. */
export async function removeEcodeRepository(userId: string, repositoryId: string): Promise<void> {
  const repo = await loadEcodeRepo(repositoryId)
  await assertOwner(userId, repo.teamId)
  // #EXP-2171: a board naming it as its default loses the default
  // (`boards.repository_id` is `set null`); the clients confirm first.
  const keys = await collectRepoStorageKeys(db, { repositoryIds: [repo.id] })
  await db.delete(repositories).where(eq(repositories.id, repo.id))
  const { deleteObject } = await import(`@/lib/storage`)
  for (const key of keys) await deleteObject(key).catch((err: unknown) => console.warn(`[ecode] deleting ${key} failed`, err))
}

/** #EXP-2745: owner: a new name (and slug) for a hosted repository. The row
 *  keeps its id, so its PRs, issue links, CI config, sessions and backups
 *  stay; its PR urls (`ecodePullUrl`, the full name's last segment) follow
 *  the name; the old name and slug go to `provider_config.formerNames`, so
 *  `exp://<team>/<old>` remotes and `/repos/<old slug>/…` links keep
 *  resolving while no repository of the team takes them. */
export async function renameEcodeRepository(userId: string, input: { repositoryId: string; name: string }) {
  const repo = await loadEcodeRepo(input.repositoryId)
  await assertOwner(userId, repo.teamId)
  if (repo.archivedAt) fail(`PRECONDITION_FAILED`, `${repo.fullName} is archived for this team`)
  const [owner, current] = repo.fullName.split(`/`)
  if (input.name === current) {
    const [row] = await db.select().from(repositories).where(eq(repositories.id, repo.id)).limit(1)
    return row!
  }
  const [team] = await db.select({ slug: teams.slug }).from(teams).where(eq(teams.id, repo.teamId)).limit(1)
  if (!team) fail(`NOT_FOUND`, `Team not found`)
  const fullName = `${owner}/${input.name}`
  return db.transaction(async (tx) => {
    // One rename of the team's repositories at a time: the slug and the
    // name are picked against the others.
    await tx.execute(sql`SELECT pg_advisory_xact_lock(hashtext(${`repository-rename:${repo.teamId}`}))`)
    const others = await tx
      .select({ fullName: repositories.fullName, slug: repositories.slug })
      .from(repositories)
      .where(and(eq(repositories.teamId, repo.teamId), ne(repositories.id, repo.id)))
    if (others.some((other) => other.fullName === fullName)) fail(`CONFLICT`, `This team already has a repository named ${input.name}`)
    const slug = repositorySlugFor(fullName, repo.id, new Set(others.map((other) => other.slug)))
    const formerNames = nextFormerNames(formerNamesOf(repo.providerConfig), { name: current!, slug: repo.slug }, input.name)
    const [row] = await tx
      .update(repositories)
      .set({
        fullName,
        slug,
        remoteUrl: ecodeRemoteUrl(team.slug, input.name),
        providerConfig: { ...repo.providerConfig, formerNames },
      })
      .where(eq(repositories.id, repo.id))
      .returning()
    // The PR urls name the repository (`/t/<team>/repos/<name>/pulls/<n>`,
    // read back by `repoFromPrUrl`): they follow it.
    await tx
      .update(pullRequests)
      .set({ url: sql`regexp_replace(${pullRequests.url}, '/repos/[^/]+/pulls/([0-9]+)$', ${`/repos/${input.name}/pulls/\\1`})` })
      .where(eq(pullRequests.repositoryId, repo.id))
    await emitEventInTx(tx, {
      teamId: repo.teamId,
      name: REPOSITORY_RENAMED_EVENT,
      payload: { repositoryId: repo.id, from: repo.fullName, to: fullName, slug },
      emittedBy: { userId },
    })
    return row!
  })
}

/** Member: the credential git-remote-exp uses (`repositories.credentials`). */
export async function ecodeCredentials(userId: string, repositoryId: string) {
  const repo = await loadEcodeRepo(repositoryId)
  if (repo.archivedAt) fail(`PRECONDITION_FAILED`, `${repo.fullName} is archived for this team`)
  await resolveTeamAccess(userId, repo.teamId)
  const { token, expiresAt } = mintRepoToken({ repositoryId: repo.id, userId })
  const [teamSlug, name] = repo.fullName.split(`/`)
  return {
    token,
    expiresAt,
    remoteUrl: repo.remoteUrl ?? ecodeRemoteUrl(teamSlug!, name!),
    username: `exp`,
    fullName: repo.fullName,
    defaultBranch: repo.defaultBranchOverride ?? repo.defaultBranch,
  }
}

/** The repo an `exp://<team>/<name>` URL names (git-remote-exp's first call). */
export async function ecodeRepositoryIdForRemote(remote: string): Promise<string> {
  const parsed = parseRemote(remote)
  if (!parsed || parsed.scheme !== `exp`) fail(`BAD_REQUEST`, `Expected exp://<team>/<repo>`)
  const repo = await repositoryByRemote(parsed.host, parsed.path)
  if (!repo) fail(`NOT_FOUND`, `${remote} is not a repository`)
  return repo.id
}

/** Member: the repo's branches, from its refs. */
export async function ecodeBranches(userId: string, repositoryId: string): Promise<Array<{ name: string; sha: string }>> {
  const repo = await loadEcodeRepo(repositoryId)
  await resolveTeamAccess(userId, repo.teamId)
  const refs = await listRefs(repo.id)
  return Object.entries(refs)
    .filter(([ref]) => ref.startsWith(HEADS))
    .map(([ref, sha]) => ({ name: ref.slice(HEADS.length), sha }))
}

/** Owner: the default branch (an empty repo takes any valid name). */
export async function setEcodeDefaultBranch(userId: string, repositoryId: string, branch: string) {
  const repo = await loadEcodeRepo(repositoryId)
  await assertOwner(userId, repo.teamId)
  const refs = await listRefs(repo.id)
  if (Object.keys(refs).length > 0 && !refs[`${HEADS}${branch}`]) fail(`BAD_REQUEST`, `'${branch}' is not a branch of ${repo.fullName}`)
  const [updated] = await db
    .update(repositories)
    .set({ defaultBranch: branch, defaultBranchOverride: null })
    .where(eq(repositories.id, repo.id))
    .returning()
  return updated!
}

/** Owner: the optional mirror, the released clients' `setMirror` (#EXP-2176:
 *  `setRepositorySync` with mode `mirror` or `none`). */
export async function setEcodeMirror(userId: string, input: { repositoryId: string; mirrorUrl: string | null; enabled: boolean }) {
  const url = input.mirrorUrl?.trim() || null
  const enabled = input.enabled && Boolean(url)
  await setRepositorySync(userId, { repositoryId: input.repositoryId, mode: enabled ? `mirror` : `none`, url })
  return { mirrorUrl: url, mirrorEnabled: enabled }
}

/** Member: the repo's settings as its page shows them. */
export async function ecodeRepositorySettings(userId: string, repositoryId: string) {
  const repo = await loadEcodeRepo(repositoryId)
  await resolveTeamAccess(userId, repo.teamId)
  const backups = await listBundles(repo.id)
  return {
    id: repo.id,
    fullName: repo.fullName,
    remoteUrl: repo.remoteUrl,
    defaultBranch: repo.defaultBranchOverride ?? repo.defaultBranch,
    defaultBranchProtected: defaultBranchProtected(repo),
    mirrorUrl: repo.sync.url ?? null,
    mirrorEnabled: repo.sync.mode === `mirror` && Boolean(repo.sync.url),
    // #EXP-2176: the sync status (mode, the other side, its last outcome).
    sync: syncView(repo),
    backups: backups.map((b) => ({ id: b.id, createdAt: b.createdAt, bytes: b.bytes, refs: Object.keys(b.refs).length })),
  }
}

/** #EXP-2201: what a restore of `backup` would do to the current refs:
 *  every ref whose sha changes (`to: null` = it goes, `from: null` = it comes
 *  back). Empty = the backup IS the current state. */
export function restoreRefChanges(
  current: Record<string, string>,
  backup: Record<string, string>
): Array<{ ref: string; from: string | null; to: string | null }> {
  const names = [...new Set([...Object.keys(current), ...Object.keys(backup)])].sort()
  return names.flatMap((ref) => {
    const from = current[ref] ?? null
    const to = backup[ref] ?? null
    return from === to ? [] : [{ ref, from, to }]
  })
}

/** How long a restore waits for the fresh backup it takes first. */
const FRESH_BACKUP_WAIT_MS = 120_000

/** Owner: restore a backup (a device job replaces every pack and ref).
 *  #EXP-2201: a backup whose refs differ from the current ones (branches
 *  would roll back, vanish or come back) is refused unless `force`, naming
 *  them; and every restore first takes a FRESH backup of the current state
 *  (awaited), so the state it replaces can be restored in turn. */
export async function restoreEcodeBackup(userId: string, input: { repositoryId: string; backupId: string; force?: boolean }) {
  const repo = await loadEcodeRepo(input.repositoryId)
  await assertOwner(userId, repo.teamId)
  const backup = (await listBundles(repo.id)).find((b) => b.id === input.backupId)
  if (!backup) fail(`NOT_FOUND`, `Backup not found`)
  const changes = restoreRefChanges(await listRefs(repo.id), backup.refs)
  if (changes.length > 0 && !input.force) {
    const names = changes.map((c) => `${c.ref.replace(/^refs\/heads\//, ``)} (${c.to === null ? `removed` : c.from === null ? `restored` : `rolled back`})`)
    fail(`PRECONDITION_FAILED`, `Restoring this backup would change ${changes.length} ref${changes.length === 1 ? `` : `s`}: ${names.slice(0, 10).join(`, `)}${names.length > 10 ? `, …` : ``}. Pass force to restore anyway.`)
  }
  const backupId = await queueMaintenance(repo, { op: `backup` })
  if (!backupId) fail(`PRECONDITION_FAILED`, `No CI runner of the team is online to restore ${repo.fullName}`)
  const { awaitDeviceCommand } = await import(`@/lib/trpc/devices`)
  const fresh = await awaitDeviceCommand(db, backupId, FRESH_BACKUP_WAIT_MS)
  if (!fresh || fresh.status !== `done`) fail(`PRECONDITION_FAILED`, `The fresh backup before the restore did not finish, so nothing was restored`)
  const commandId = await queueMaintenance(repo, { op: `restore`, bundle: backup.key })
  if (!commandId) fail(`PRECONDITION_FAILED`, `No CI runner of the team is online to restore ${repo.fullName}`)
  return { commandId, changes }
}
