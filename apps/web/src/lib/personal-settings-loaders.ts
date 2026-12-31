import { trpc } from "@/lib/trpc-client"

// #EXP-2422: the personal settings pages' route options (search + loaders),
// apart from their components so the route tree never loads the pages.

export type AccountLinkSearch = {
  linked?: string
  link_error?: string
  error?: string
}

const nonEmpty = (value: unknown): string | undefined =>
  typeof value === `string` && value !== `` ? value : undefined
// The router JSON-parses search values, so a `?link_error=1` marker arrives
// as the number 1: any present, non-empty value counts.
const present = (value: unknown): string | undefined =>
  value === undefined || value === null || value === `` || value === false
    ? undefined
    : String(value)

/** EXP-1126: where a provider link round-trip lands. `?linked=<id>` on
 *  success; on failure Better Auth appends `&error=<reason>` to our
 *  `?link_error=1` errorCallbackURL. */
export function parseAccountSearch(search: Record<string, unknown>): AccountLinkSearch {
  return {
    linked: nonEmpty(search.linked),
    link_error: present(search.link_error),
    error: nonEmpty(search.error),
  }
}

export async function loadAccountSettings() {
  const [timezone, signInMethods] = await Promise.all([
    trpc.users.timezone.query(),
    trpc.users.signInMethods.query(),
  ])
  return { timezone: timezone.timezone, signInMethods }
}

export async function loadNotificationSettings() {
  const emailPrefs = await trpc.notifications.emailPrefs.query()
  return { emailPrefs }
}

export async function loadSecuritySettings() {
  const { keys } = await trpc.users.listPersonalApiKeys.query()
  return { keys }
}

/** #AOS-4: the picks, and the local models of the person's computers (never
 *  part of the synced device rows). */
export async function loadModelJobs() {
  const [stored, computers] = await Promise.all([trpc.modelJobs.get.query(), trpc.devices.privateModels.query()])
  return { jobs: stored?.jobs ?? {}, models: computers.devices }
}
