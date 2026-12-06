// #EXP-2516: a team's previous slugs keep redirecting. `/t/<previous>/<rest>`
// answers 301 to `/t/<current>/<rest>` with the same query, before auth and
// for every child route (start.tsx's request middleware). A slug a team
// holds NOW always wins: it never redirects.

import { arrayContains, eq, or } from "drizzle-orm"
import { teams } from "@/db/schema"

type Db = typeof import("@/db/connection").db

/** The current slug of the team that went by `slug` before; null when a
 *  team holds `slug` now or none ever did. */
export async function currentSlugFor(db: Db, slug: string): Promise<string | null> {
  const rows = await db
    .select({ slug: teams.slug })
    .from(teams)
    .where(or(eq(teams.slug, slug), arrayContains(teams.previousSlugs, [slug])))
    .limit(2)
  if (rows.length === 0 || rows.some((row) => row.slug === slug)) return null
  return rows[0].slug
}

const TEAM_PATH = /^\/t\/([^/]+)(\/.*)?$/

/** `/t/<slug>/…` → its decoded slug and the rest (`""` or `/…`), else null. */
export function parseTeamPath(pathname: string): { slug: string; rest: string } | null {
  const match = TEAM_PATH.exec(pathname)
  if (!match) return null
  let slug = match[1]
  try {
    slug = decodeURIComponent(slug)
  } catch {
    return null
  }
  if (!slug || slug === `default`) return null
  return { slug, rest: match[2] ?? `` }
}

// A slug that is nobody's previous slug is the common case: remember the
// misses for a minute so a page load costs no query (a rename appends at
// most one slug a day; a minute's stale miss is a 404 → reload away).
const MISS_TTL_MS = 60_000
const MISS_MAX = 5_000
const misses = new Map<string, number>()

export function forgetSlugMisses() {
  misses.clear()
}

/** The 301 for a request to a previous slug, else null. */
export async function teamSlugRedirect(request: Request, db: Db): Promise<Response | null> {
  if (request.method !== `GET` && request.method !== `HEAD`) return null
  const url = new URL(request.url)
  const parsed = parseTeamPath(url.pathname)
  if (!parsed) return null
  const now = Date.now()
  const missedAt = misses.get(parsed.slug)
  if (missedAt !== undefined && now - missedAt < MISS_TTL_MS) return null
  const current = await currentSlugFor(db, parsed.slug)
  if (!current) {
    if (misses.size >= MISS_MAX) misses.clear()
    misses.set(parsed.slug, now)
    return null
  }
  return new Response(null, {
    status: 301,
    headers: { location: `/t/${encodeURIComponent(current)}${parsed.rest}${url.search}` },
  })
}
