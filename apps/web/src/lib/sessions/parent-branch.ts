import { eq } from "drizzle-orm"
import { TRPCError } from "@trpc/server"
import { db } from "@/db/connection"
import { repositories, type Session } from "@/db/schema"
import { forgeFor } from "@/lib/ecode/forge"
import { forgeRepoOf } from "@/lib/ecode/provider-config"

/** eagent rules `copy.parentBranchUnpublished` (drift-gated by eagent-spec.test.ts). */
export const PARENT_BRANCH_UNPUBLISHED = (branch: string) =>
  `${branch} (the parent's branch) is not on origin, and a child bases on it: push it (\`git push -u origin ${branch}\`), then start the child again.`

/** #EXP-2597 (eagent tree.json, server only: the hub knows no forge): a
 *  child's brief tells it to fetch and reset onto its parent's branch and to
 *  open its PR against it. A session starting a child on a branch that never
 *  reached origin is refused, so it pushes first; the child never falls back
 *  to the default branch in silence. A parent without a branch or a
 *  repository has nothing to check; a forge that cannot answer lets it pass. */
export async function assertParentBranchPublished(parent: Pick<Session, `branch` | `repositoryId`>): Promise<void> {
  const branch = parent.branch?.trim()
  if (!branch || !parent.repositoryId) return
  let sha: string | null
  try {
    const [repo] = await db
      .select({ id: repositories.id, fullName: repositories.fullName })
      .from(repositories)
      .where(eq(repositories.id, parent.repositoryId))
      .limit(1)
    if (!repo) return
    const at = await forgeRepoOf({ id: repo.id, fullName: repo.fullName })
    sha = await (await forgeFor(at)).readBranch(at, branch)
  } catch (err) {
    console.warn(`[sessions] parent branch ${branch} unreadable, the child starts anyway`, err)
    return
  }
  if (sha === null) throw new TRPCError({ code: `PRECONDITION_FAILED`, message: PARENT_BRANCH_UNPUBLISHED(branch) })
}
