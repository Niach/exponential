// #EXP-2863: the repository rows a GitHub App delivery is about: those of the
// installation that sent it. Every webhook event resolves its rows here.
import { and, eq, isNull, or, sql } from "drizzle-orm"
import { mirrorTarget } from "@exp/domain-contract/merge-train"
import { db } from "@/db/connection"
import { repositories } from "@/db/schema"
import { repoInstallationId } from "@/lib/ecode/provider-config"

export interface GithubDelivery {
  fullName: string
  /** The payload's `installation.id`; the App's deliveries always name it,
   *  one that does not is about no row. */
  installationId: number | null
}

/** The GitHub rows an installation's access and rename events keep in step:
 *  bound to it, or not bound to any yet (the event binds them). Never a
 *  hosted row. */
export function installationRows(installationId: number) {
  return and(
    eq(repositories.provider, `github`),
    or(isNull(repoInstallationId()), eq(repoInstallationId(), installationId))
  )!
}

/** The connected repositories the delivery is about (one per team): bound to
 *  the installation that sent it. */
export async function deliveredRepositories(delivery: GithubDelivery): Promise<Array<{ id: string; teamId: string }>> {
  if (delivery.installationId == null) return []
  return db
    .select({ id: repositories.id, teamId: repositories.teamId })
    .from(repositories)
    .where(
      and(
        eq(repositories.provider, `github`),
        eq(repoInstallationId(), delivery.installationId),
        eq(repositories.fullName, delivery.fullName)
      )
    )
}

/** #EXP-2534: the hosted repositories whose sync mirrors to the delivery's
 *  repository (merge-train.json `pipeline.mirrorBridge`): a finished
 *  check there asks the hosted row's train to read its own. Only where the hosted row's own
 *  team connected that repository through the delivering installation
 *  (`connectedInstallations`, the rule its credentials follow). */
export async function deliveredMirrors(delivery: GithubDelivery): Promise<string[]> {
  if (delivery.installationId == null) return []
  const wanted = delivery.fullName.toLowerCase()
  const rows = await db
    .select({ id: repositories.id, teamId: repositories.teamId, sync: repositories.sync })
    .from(repositories)
    .where(
      and(
        eq(repositories.provider, `ecode`),
        sql`${repositories.sync}->>'mode' = 'mirror'`,
        sql`strpos(lower(${repositories.sync}->>'url'), ${`github.com/${wanted}`}) > 0`
      )
    )
  const mirrors = rows.filter((row) => mirrorTarget(row.sync)?.toLowerCase() === wanted)
  if (mirrors.length === 0) return []
  const { connectedInstallations } = await import(`@/lib/ecode/sync`)
  const ids: string[] = []
  for (const row of mirrors) {
    if ((await connectedInstallations(row.teamId, wanted)).includes(delivery.installationId)) ids.push(row.id)
  }
  return ids
}
