// #EXP-2516: a team's previous slugs keep redirecting. `/t/<previous>/<rest>`
// answers 301 to `/t/<current>/<rest>` with the same query, before auth and
// for every child route (start.tsx's request middleware). A slug a team
// holds NOW always wins: it never redirects.

import { arrayContains, eq, or } from "drizzle-orm"
import { boardForSlug, currentIdentifier } from "@exp/domain-contract/renames"
import { boards, teams } from "@/db/schema"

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
  const fresh = missedAt !== undefined && now - missedAt < MISS_TTL_MS
  const current = fresh ? null : await currentSlugFor(db, parsed.slug)
  if (!current && !fresh) {
    if (misses.size >= MISS_MAX) misses.clear()
    misses.set(parsed.slug, now)
  }
  // #EXP-2767: a board's previous slug and an identifier under a previous
  // prefix redirect too (renames.json), in the same 301.
  const rest = (await boardRestRedirect(db, current ?? parsed.slug, parsed.rest)) ?? parsed.rest
  if (!current && rest === parsed.rest) return null
  return new Response(null, {
    status: 301,
    headers: { location: `/t/${encodeURIComponent(current ?? parsed.slug)}${rest}${url.search}` },
  })
}

const BOARD_REST = /^\/boards\/([^/]+)(\/issues\/([^/]+))?(\/.*)?$/
const ISSUE_REST = /^\/issues\/([^/]+)(\/.*)?$/

type BoardNames = { slug: string; previousSlugs: string[]; prefix: string; previousPrefixes: string[] }

// A team's boards' names, only when one of them was renamed (the common
// team has none: one query a minute).
const BOARDS_TTL_MS = 60_000
const renamedBoards = new Map<string, { at: number; boards: BoardNames[] | null }>()

export function forgetRenamedBoards() {
  renamedBoards.clear()
}

async function boardsOfTeam(db: Db, teamSlug: string): Promise<BoardNames[] | null> {
  const now = Date.now()
  const cached = renamedBoards.get(teamSlug)
  if (cached && now - cached.at < BOARDS_TTL_MS) return cached.boards
  const rows = await db
    .select({ slug: boards.slug, previousSlugs: boards.previousSlugs, prefix: boards.prefix, previousPrefixes: boards.previousPrefixes })
    .from(boards)
    .innerJoin(teams, eq(teams.id, boards.teamId))
    .where(eq(teams.slug, teamSlug))
  const renamed = rows.some((row) => row.previousSlugs.length > 0 || row.previousPrefixes.length > 0) ? rows : null
  if (renamedBoards.size >= MISS_MAX) renamedBoards.clear()
  renamedBoards.set(teamSlug, { at: now, boards: renamed })
  return renamed
}

function decoded(segment: string): string | null {
  try {
    return decodeURIComponent(segment)
  } catch {
    return null
  }
}

/** `rest` with a previous board slug and an aliased identifier made
 *  current, null when nothing changes. */
export async function boardRestRedirect(db: Db, teamSlug: string, rest: string): Promise<string | null> {
  const board = BOARD_REST.exec(rest)
  const issue = board ? null : ISSUE_REST.exec(rest)
  if (!board && !issue) return null
  const named = await boardsOfTeam(db, teamSlug)
  if (!named) return null
  const fix = (identifier: string | undefined) => {
    const raw = identifier === undefined ? null : decoded(identifier)
    if (raw === null) return identifier
    const current = currentIdentifier(raw, named)
    return current === raw.toUpperCase() ? identifier : encodeURIComponent(current)
  }
  if (issue) {
    const identifier = fix(issue[1])
    return identifier === issue[1] ? null : `/issues/${identifier}${issue[2] ?? ``}`
  }
  const slug = decoded(board![1])
  const holder = slug === null ? null : boardForSlug(slug, named.map((row, index) => ({ ...row, id: String(index) })))
  const boardSlug = holder && holder.slug !== slug ? encodeURIComponent(holder.slug) : board![1]
  const identifier = board![3] === undefined ? undefined : fix(board![3])
  if (boardSlug === board![1] && identifier === board![3]) return null
  return `/boards/${boardSlug}${identifier === undefined ? `` : `/issues/${identifier}`}${board![4] ?? ``}`
}
