// #EXP-2175 (session-brief.json `starterCiCases`): onboarding without GitHub.
// A root chat on a HOSTED repository whose default branch holds no pipeline
// (`.exponential/ci.json`, `.github/workflows/*.yml`; an empty repository
// too) gets the brief's CI section proposing the starter pipeline. Reads the
// packs on the server (the code reads), never a device job; a read that
// fails proposes nothing.
// #FEED-369: only the two folders a pipeline can live in are read, never the
// whole tree (a cold walk of a big repo's ~2,300 trees outlived the
// launcher's 30 s brief timeout), and the read has a time budget: past it
// the brief proposes nothing rather than hold the launch.

import { and, eq, isNull } from "drizzle-orm"
import { db } from "@/db/connection"
import { repositories } from "@/db/schema"
import { forgeFor, type Forge, type ForgeRepo } from "@/lib/ecode/forge"
import { holdsPipeline } from "@/lib/ci/pipeline-paths"

/** The longest the brief waits on the pipeline read. */
export const STARTER_CI_BUDGET_MS = 5_000

/** The folders `holdsPipeline` looks in (`.exponential/ci.json`, a
 *  workflow directly in `.github/workflows`). */
const PIPELINE_FOLDERS = [`.exponential`, `.github/workflows`] as const

/** Whether `commit` holds a pipeline, reading only its pipeline folders. */
export async function commitHoldsPipeline(
  forge: Pick<Forge, `tree`>,
  repo: ForgeRepo,
  commit: string
): Promise<boolean> {
  const folders = await Promise.all(PIPELINE_FOLDERS.map((path) => forge.tree(repo, { commit, path })))
  const paths = folders.flatMap((folder) =>
    (folder?.entries ?? []).filter((entry) => entry.kind === `file` || entry.kind === `symlink`).map((entry) => entry.path)
  )
  return holdsPipeline(paths)
}

async function withinBudget<T>(work: Promise<T>, ms: number): Promise<T | null> {
  let timer: ReturnType<typeof setTimeout> | undefined
  const late = new Promise<null>((resolve) => {
    timer = setTimeout(() => resolve(null), ms)
  })
  try {
    return await Promise.race([work, late])
  } finally {
    clearTimeout(timer)
  }
}

/** The CI section's input for a chat on `repositoryId`, null = none. */
export async function starterCiFor(
  repositoryId: string | null,
  budgetMs: number = STARTER_CI_BUDGET_MS
): Promise<{ branch: string } | null> {
  if (!repositoryId) return null
  // A read past the budget keeps running (it warms the caches) but its
  // answer is dropped; its failure then must not surface unhandled.
  const read = proposal(repositoryId).catch(() => null)
  return withinBudget(read, budgetMs)
}

async function proposal(repositoryId: string): Promise<{ branch: string } | null> {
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
  return (await commitHoldsPipeline(forge, forgeRepo, commit)) ? null : { branch }
}
