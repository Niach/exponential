// #EXP-1614: `repositories.provider_config` (server-only) holds the
// provider's settings; GitHub's is `{installationId}`. It replaced the
// `installation_id` column (dropped by contract step
// `0274_drop_repositories_installation_id`).
import { and, eq, sql, type SQL } from "drizzle-orm"
import { repositories } from "@/db/schema"
import type { ForgeRepo } from "@/lib/ecode/forge"

/** The row's GitHub installation, as a selectable/comparable column. */
export function repoInstallationId(): SQL<number | null> {
  return sql<number | null>`(${repositories.providerConfig}->>'installationId')::bigint`.mapWith(Number)
}

/** The installation id out of a loaded row's provider_config. */
export function installationIdOf(config: unknown): number | null {
  const id = (config as { installationId?: unknown } | null | undefined)?.installationId
  return typeof id === `number` ? id : typeof id === `string` && id ? Number(id) : null
}

/** #EXP-2863: GitHub's id of the row's repository, learnt at the first mint. */
export function repoGithubId(): SQL<number | null> {
  return sql<number | null>`(${repositories.providerConfig}->>'githubId')::bigint`.mapWith(Number)
}

/** For an UPDATE: the row's provider_config with `githubId` set. */
export function providerConfigWithGithubId(githubId: number): SQL {
  return sql`coalesce(${repositories.providerConfig}, '{}'::jsonb) || jsonb_build_object('githubId', ${githubId}::bigint)`
}

/** For an UPDATE: the row's provider_config with `installationId` set
 *  (and `githubId`, when given). */
export function providerConfigWithInstallation(installationId: number | null, githubId?: number | null): SQL {
  if (githubId != null) {
    return sql`coalesce(${repositories.providerConfig}, '{}'::jsonb) || jsonb_build_object('installationId', ${installationId}::bigint, 'githubId', ${githubId}::bigint)`
  }
  return sql`coalesce(${repositories.providerConfig}, '{}'::jsonb) || jsonb_build_object('installationId', ${installationId}::bigint)`
}

/** For an INSERT: a fresh GitHub provider_config. */
export function githubProviderConfig(
  installationId: number | null,
  githubId?: number | null
): { installationId: number | null; githubId?: number } {
  return githubId != null ? { installationId, githubId } : { installationId }
}

/** #EXP-2192: the forge handle of a repository row (by id, else by full
 *  name, narrowed to `teamId`): its provider picks the forge, so a hosted
 *  repo never gets GitHub's. No row = the bare name (GitHub's, as before). */
export async function forgeRepoOf(
  repo: { id?: string | null; fullName: string; teamId?: string | null },
  token?: string | null
): Promise<ForgeRepo> {
  const { db } = await import(`@/db/connection`)
  const [row] = await db
    .select({ id: repositories.id, provider: repositories.provider, installationId: repoInstallationId(), githubId: repoGithubId() })
    .from(repositories)
    .where(
      repo.id
        ? eq(repositories.id, repo.id)
        : and(eq(repositories.fullName, repo.fullName), repo.teamId ? eq(repositories.teamId, repo.teamId) : undefined)
    )
    .limit(1)
  return {
    id: row?.id ?? repo.id ?? ``,
    fullName: repo.fullName,
    ...(row?.provider ? { provider: row.provider } : {}),
    ...(row?.installationId ? { installationId: row.installationId } : {}),
    ...(row?.githubId != null ? { githubId: row.githubId } : {}),
    ...(token !== undefined ? { token } : {}),
  }
}
