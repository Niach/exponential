// #EXP-2175 (session-brief.json `starterCiCases`): onboarding without GitHub.
// A root chat on a HOSTED repository whose default branch holds no pipeline
// (`.exponential/ci.json`, `.github/workflows/*.yml`; an empty repository
// too) gets the brief's CI section proposing the starter pipeline. Reads the
// packs on the server (the code reads), never a device job; a read that
// fails proposes nothing.

import { and, eq, isNull } from "drizzle-orm"
import { db } from "@/db/connection"
import { repositories } from "@/db/schema"
import { forgeFor } from "@/lib/ecode/forge"
import { holdsPipeline } from "@/lib/ci/pipeline-paths"

/** The CI section's input for a chat on `repositoryId`, null = none. */
export async function starterCiFor(repositoryId: string | null): Promise<{ branch: string } | null> {
  if (!repositoryId) return null
  try {
    const [repo] = await db
      .select({
        id: repositories.id,
        fullName: repositories.fullName,
        provider: repositories.provider,
        defaultBranch: repositories.defaultBranch,
        defaultBranchOverride: repositories.defaultBranchOverride,
      })
      .from(repositories)
      .where(and(eq(repositories.id, repositoryId), isNull(repositories.archivedAt)))
      .limit(1)
    if (!repo || repo.provider !== `ecode`) return null
    const branch = repo.defaultBranchOverride ?? repo.defaultBranch
    const forgeRepo = { id: repo.id, fullName: repo.fullName, provider: repo.provider, installationId: null }
    const forge = await forgeFor(forgeRepo)
    const commit = await forge.resolveRef(forgeRepo, branch)
    if (!commit) return { branch }
    const files = await forge.listPaths(forgeRepo, { commit })
    return holdsPipeline(files.paths) ? null : { branch }
  } catch {
    return null
  }
}
