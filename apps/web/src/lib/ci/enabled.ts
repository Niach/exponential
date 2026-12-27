import type { RepositoryCiConfig } from "@exp/db-schema"

/** Our CI is opt-in on a GitHub repo (Actions is its CI) and on by default
 *  for an ecode repo: `ci_config.enabled`, unset = the provider's default. */
export function ciEnabled(repo: { provider: string; ciConfig: RepositoryCiConfig | null }): boolean {
  return repo.ciConfig?.enabled ?? repo.provider === `ecode`
}
