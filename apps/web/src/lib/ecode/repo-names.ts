// #EXP-1616: the names eCode's own git accepts (shared by the router and
// the repo operations).
import { z } from "zod"

/** A repo name: one `exp://<team>/<name>` path segment (remote.json). */
export const ecodeRepoName = z
  .string()
  .min(1)
  .max(100)
  .regex(/^[A-Za-z0-9._-]+$/, `Use letters, digits, '.', '_' or '-'`)
  .refine((name) => !name.startsWith(`.`) && !name.endsWith(`.git`), `Not a valid repository name`)

export const branchName = z
  .string()
  .min(1)
  .max(200)
  .refine((name) => /^[A-Za-z0-9._/-]+$/.test(name) && !name.includes(`..`) && !name.startsWith(`/`) && !name.endsWith(`/`), `Not a valid branch name`)

/** A branch name git accepts (`git check-ref-format --branch`): a
 *  connected GitHub repository's branches may use more than `branchName`. */
export const gitBranchName = z
  .string()
  .min(1)
  .max(255)
  .refine(
    (name) =>
      // eslint-disable-next-line no-control-regex
      !/[\x00-\x20\x7f~^:?*[\\]|\.\.|@\{|\/\/|\/\.|\.lock(\/|$)/.test(name) && !/^[-./]|[./]$/.test(name) && name !== `@`,
    `Not a valid branch name`
  )

/** #EXP-2745: a name a hosted repository was renamed away from, and the
 *  slug it had (`provider_config.formerNames`, SERVER-ONLY, oldest first):
 *  `exp://<team>/<name>` remotes and `/repos/<slug>/…` links keep
 *  resolving to it while no repository of the team holds them now. */
export interface FormerName {
  name: string
  slug: string
}

/** At most this many former names are kept (the oldest drop). */
export const FORMER_NAMES_MAX = 20

export function formerNamesOf(providerConfig: unknown): FormerName[] {
  const list = (providerConfig as { formerNames?: unknown } | null)?.formerNames
  if (!Array.isArray(list)) return []
  return list.filter(
    (entry): entry is FormerName => typeof entry?.name === `string` && typeof entry?.slug === `string`
  )
}

/** The former names after renaming `from` to `to`: `from` appended (once),
 *  `to` dropped (a rename back takes its name again). */
export function nextFormerNames(current: readonly FormerName[], from: FormerName, to: string): FormerName[] {
  const kept = current.filter((entry) => entry.name !== from.name && entry.name !== to)
  return [...kept, from].slice(-FORMER_NAMES_MAX)
}

/** The `populate_repository_slug` trigger's `repository_slug_part`
 *  (0001_triggers.sql): lowercased, runs outside [a-z0-9._-] one `-`,
 *  trimmed of `-`, at most 100, `repo` when empty. */
export function repositorySlugPart(input: string): string {
  const slug = input
    .toLowerCase()
    .replace(/[^a-z0-9._-]+/g, `-`)
    .replace(/^-+|-+$/g, ``)
    .slice(0, 100)
  return slug || `repo`
}

/** The trigger's slug rule for a renamed repository: the name's slug, the
 *  whole `owner/name` on a clash, then `-` + the id's first 8. */
export function repositorySlugFor(fullName: string, id: string, taken: ReadonlySet<string>): string {
  const last = repositorySlugPart(fullName.replace(/^.*\//, ``))
  if (!taken.has(last)) return last
  const whole = repositorySlugPart(fullName)
  if (!taken.has(whole)) return whole
  return `${whole.slice(0, 91)}-${id.slice(0, 8)}`
}

/** The slug a renamed hosted repo has now, when `name` is one it had
 *  (`repositories.list` `formerSlugs`) and no repo holds it today (the repo
 *  page sends the old link on). */
export function renamedRepoSlug(repos: readonly { slug: string; formerSlugs?: readonly string[] }[], name: string): string | null {
  if (repos.some((repo) => repo.slug === name)) return null
  return repos.find((repo) => repo.formerSlugs?.includes(name))?.slug ?? null
}
