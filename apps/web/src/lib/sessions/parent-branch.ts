import { and, eq, isNull } from "drizzle-orm"
import { TRPCError } from "@trpc/server"
import { db } from "@/db/connection"
import { repositories, type RepositorySync, type Session } from "@/db/schema"
import { forgeFor } from "@/lib/ecode/forge"
import { forgeRepoOf } from "@/lib/ecode/provider-config"

/** eagent rules `copy.parentBranchUnpublished` (drift-gated by eagent-spec.test.ts). */
export const PARENT_BRANCH_UNPUBLISHED = (branch: string) =>
  `${branch} (the parent's branch) is not on origin, and a child bases on it: push it (\`git push -u origin ${branch}\`), then start the child again.`

type RepoRow = {
  id: string
  fullName: string
  provider: string | null
  remoteUrl: string | null
  sync: RepositorySync | null
}

/** One comparable address per remote: `github.com/owner/name` or the
 *  `exp://team/name` remote, lower-cased, no scheme noise or `.git`. */
export function repoAddress(url: string | null | undefined): string | null {
  const raw = url?.trim().toLowerCase()
  if (!raw) return null
  const ssh = /^git@([^:]+):(.+)$/.exec(raw)
  const cleaned = (ssh ? `${ssh[1]}/${ssh[2]}` : raw.replace(/^[a-z][a-z0-9+.-]*:\/\/([^@/]+@)?/, ``))
    .replace(/\.git$/, ``)
    .replace(/\/+$/, ``)
  return cleaned || null
}

function ownAddress(repo: RepoRow): string | null {
  if (repo.remoteUrl) return repoAddress(repo.remoteUrl)
  return (repo.provider ?? `github`) === `github` ? repoAddress(`github.com/${repo.fullName}`) : null
}

/** #FEED-362: the repositories a parent may really push to. A repo-home
 *  cutover adds a hosted row whose `sync.url` names the old forge (or the
 *  reverse), and sessions started before it keep the old `repositoryId` while
 *  their worktrees' shared origin already points at the new home. Both rows
 *  are one repository; the session's own row is checked first. */
export function linkedHomes(own: RepoRow, team: RepoRow[]): RepoRow[] {
  const ownAddr = ownAddress(own)
  const ownLink = repoAddress(own.sync?.url)
  const linked = team.filter((other) => {
    if (other.id === own.id) return false
    const addr = ownAddress(other)
    const link = repoAddress(other.sync?.url)
    return (ownAddr !== null && link === ownAddr) || (ownLink !== null && addr === ownLink)
  })
  return [own, ...linked]
}

/** #EXP-2597 (eagent tree.json, server only: the hub knows no forge): a
 *  child's brief tells it to fetch and reset onto its parent's branch and to
 *  open its PR against it. A session starting a child on a branch that never
 *  reached origin is refused, so it pushes first; the child never falls back
 *  to the default branch in silence. A parent without a branch or a
 *  repository has nothing to check; a forge that cannot answer lets it pass.
 *  #FEED-362: the branch counts as published on any linked home (cutover). */
export async function assertParentBranchPublished(parent: Pick<Session, `branch` | `repositoryId`>): Promise<void> {
  const branch = parent.branch?.trim()
  if (!branch || !parent.repositoryId) return
  try {
    const columns = {
      id: repositories.id,
      teamId: repositories.teamId,
      fullName: repositories.fullName,
      provider: repositories.provider,
      remoteUrl: repositories.remoteUrl,
      sync: repositories.sync,
    }
    const [repo] = await db.select(columns).from(repositories).where(eq(repositories.id, parent.repositoryId)).limit(1)
    if (!repo) return
    const team = repo.teamId
      ? await db
          .select(columns)
          .from(repositories)
          .where(and(eq(repositories.teamId, repo.teamId), isNull(repositories.archivedAt)))
          .limit(200)
      : []
    for (const home of linkedHomes(repo as RepoRow, team as RepoRow[])) {
      const at = await forgeRepoOf({ id: home.id, fullName: home.fullName })
      if ((await (await forgeFor(at)).readBranch(at, branch)) !== null) return
    }
  } catch (err) {
    console.warn(`[sessions] parent branch ${branch} unreadable, the child starts anyway`, err)
    return
  }
  throw new TRPCError({ code: `PRECONDITION_FAILED`, message: PARENT_BRANCH_UNPUBLISHED(branch) })
}
