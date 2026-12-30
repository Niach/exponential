// #EXP-2866: a hosted repository whose default branch is protected, or any that
// keeps CI secrets or a sync's deploy token, has its repository jobs (the pipeline file's read included)
// and its jobs with secrets run on a team owner's own devices only.
import { and, asc, eq, inArray, isNotNull, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { ciSecrets, devices, repositories } from "@/db/schema"
import { defaultBranchProtected } from "@/lib/ecode/protection"

/** `devices` rows whose person is an owner of the team now. The names are
 *  written out: in a select's fields drizzle drops a column's table. */
export function ownersDevice(teamId: string) {
  return sql<boolean>`EXISTS (SELECT 1 FROM team_members tm WHERE tm.team_id = ${teamId} AND tm.user_id = "devices"."user_id" AND tm.role = 'owner')`
}

export async function isOwnersDevice(teamId: string, deviceRowId: string | null, from: Pick<typeof db, `select`> = db): Promise<boolean> {
  if (!deviceRowId) return false
  const [row] = await from.select({ id: devices.id }).from(devices).where(and(eq(devices.id, deviceRowId), ownersDevice(teamId))).limit(1)
  return row !== undefined
}

/** Those of the repositories that hold at least one secret. */
export async function reposWithSecrets(repositoryIds: readonly string[], from: Pick<typeof db, `selectDistinct`> = db): Promise<Set<string>> {
  if (repositoryIds.length === 0) return new Set()
  const rows = await from.selectDistinct({ id: ciSecrets.repositoryId }).from(ciSecrets).where(inArray(ciSecrets.repositoryId, [...repositoryIds]))
  return new Set(rows.map((row) => row.id))
}

export const keepsSecrets = async (repositoryId: string): Promise<boolean> => (await reposWithSecrets([repositoryId])).has(repositoryId)

type Reads = Pick<typeof db, `select`>
/** Read under the row's share lock: a switch of the setting in flight
 *  (protected-branch.ts holds the row) is waited for. A transaction that
 *  changed the row passes itself as `from`, or this waits for it forever. */
async function lockedRepo(repositoryId: string, from: Reads) {
  const [repo] = await from
    .select({ provider: repositories.provider, ciConfig: repositories.ciConfig })
    .from(repositories)
    .where(eq(repositories.id, repositoryId))
    .for(`share`)
    .limit(1)
  return repo?.provider === `ecode` && defaultBranchProtected(repo) ? repo : null
}

/** Whether the repository's own jobs run on owners' devices only. */
export async function ownersOnly(repositoryId: string): Promise<boolean> {
  return (await lockedRepo(repositoryId, db)) !== null || (await keepsSecrets(repositoryId)) || (await keepsDeployToken(repositoryId))
}

/** Whether an owner stored a deploy token for its sync: the sync's jobs carry it. */
async function keepsDeployToken(repositoryId: string): Promise<boolean> {
  const [row] = await db
    .select({ id: repositories.id })
    .from(repositories)
    .where(and(eq(repositories.id, repositoryId), isNotNull(repositories.syncTokenCiphertext)))
    .limit(1)
  return row !== undefined
}

/** Since when; null = they do not, or it was never written down. A train, a
 *  merge and a file list count only under the rule in force: older = made again. */
export async function ownersOnlySince(repositoryId: string, from: Reads = db): Promise<Date | null> {
  const since = (await lockedRepo(repositoryId, from))?.ciConfig?.protectedSince
  const on = since ? new Date(since) : null
  const [secret] = await secretsOf(repositoryId, from)
  if (!on || !secret) return on ?? secret?.createdAt ?? null
  return on < secret.createdAt ? on : secret.createdAt
}

/** The repository's secrets, oldest first. */
export async function secretsOf(repositoryId: string, from: Reads = db): Promise<Array<{ id: string; createdAt: Date }>> {
  return from.select({ id: ciSecrets.id, createdAt: ciSecrets.createdAt }).from(ciSecrets).where(eq(ciSecrets.repositoryId, repositoryId)).orderBy(asc(ciSecrets.createdAt))
}
