// #EXP-2866: a repository that keeps CI secrets has its repository jobs (the
// pipeline file's read included) and its jobs with secrets run on a team
// owner's own devices only.
import { and, asc, eq, inArray, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { ciSecrets, devices } from "@/db/schema"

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

/** The repository's secrets, oldest first. */
export async function secretsOf(repositoryId: string): Promise<Array<{ id: string; createdAt: Date }>> {
  return db.select({ id: ciSecrets.id, createdAt: ciSecrets.createdAt }).from(ciSecrets).where(eq(ciSecrets.repositoryId, repositoryId)).orderBy(asc(ciSecrets.createdAt))
}
