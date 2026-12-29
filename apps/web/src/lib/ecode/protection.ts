// Apart from protected-branch.ts, which loads the access and event code: the
// git and job modules ask only this.
import type { RepositoryCiConfig } from "@/db/schema"

/** THE condition: the repository's own setting. */
export function defaultBranchProtected(repo: { ciConfig?: RepositoryCiConfig | null }): boolean {
  return repo.ciConfig?.protectedDefaultBranch === true
}
