import fixture from "@exp/domain-contract/fixtures-runtime/scope-picker.json"
import { recordScopeUse, scopeRecentKey, type ScopeEntry, type ScopeSurface } from "@exp/domain-contract/scope-picker"
import { issueCollection, sessionCollection } from "@/lib/collections"
import { readLastVisited } from "@/lib/last-visited"
import { safeLocalStorage } from "@/lib/local-storage"

// #EXP-2249 (scope-picker.json LAST USED + `storage`): the ScopePicker's last
// uses, per account and surface, newest first. A successful create writes
// them; the old device-wide last-visited board seeds `issue` once.

const isEntry = (value: unknown): value is ScopeEntry =>
  typeof value === `object` && value !== null && typeof (value as ScopeEntry).teamId === `string`

/** The stored uses; null = the key was never written. */
function stored(account: string, surface: ScopeSurface): ScopeEntry[] | null {
  try {
    const raw = safeLocalStorage()?.getItem(scopeRecentKey(account, surface))
    if (!raw) return null
    const parsed: unknown = JSON.parse(raw)
    return Array.isArray(parsed) ? parsed.filter(isEntry) : null
  } catch {
    return null
  }
}

function store(account: string, surface: ScopeSurface, entries: ScopeEntry[]): void {
  try {
    safeLocalStorage()?.setItem(scopeRecentKey(account, surface), JSON.stringify(entries))
  } catch {
    // No storage: no last used.
  }
}

/** What the legacy key needs to become ids. */
export interface ScopeLegacyWorld {
  teams: readonly { id: string; slug: string }[]
  boards: readonly { id: string; teamId: string; slug: string }[]
}

export function readScopeRecents(
  account: string | null | undefined,
  surface: ScopeSurface,
  legacy?: ScopeLegacyWorld
): ScopeEntry[] {
  if (!account) return []
  const entries = stored(account, surface)
  if (entries !== null) return entries
  if (surface !== `issue` || !legacy || fixture.storage.legacy.web === null) return []
  const last = readLastVisited()
  const team = legacy.teams.find((row) => row.slug === last?.teamSlug)
  const board = legacy.boards.find((row) => row.teamId === team?.id && row.slug === last?.boardSlug)
  if (!team || !board) return []
  const seeded = recordScopeUse([], { teamId: team.id, boardId: board.id })
  store(account, surface, seeded)
  return seeded
}

export function writeScopeUse(account: string | null | undefined, surface: ScopeSurface, entry: ScopeEntry): void {
  if (!account) return
  store(account, surface, recordScopeUse(stored(account, surface) ?? [], entry))
}

const iso = (value: unknown): string | null => {
  if (value === null || value === undefined) return null
  const date = value instanceof Date ? value : new Date(String(value))
  return Number.isNaN(date.getTime()) ? null : date.toISOString()
}

interface Activity {
  teamId: string
  at: unknown
}

/** The viewer's latest activity per team, as loaded right now. */
export function readScopeActivity(me: string | null | undefined): Map<string, string> {
  const latest = new Map<string, string>()
  if (!me) return latest
  const rows: Activity[] = []
  for (const row of collectionRows(sessionCollection)) if (row.userId === me) rows.push({ teamId: String(row.teamId), at: row.updatedAt })
  for (const row of collectionRows(issueCollection)) if (row.creatorId === me) rows.push({ teamId: String(row.teamId), at: row.createdAt })
  for (const row of rows) {
    const at = iso(row.at)
    if (at && at > (latest.get(row.teamId) ?? ``)) latest.set(row.teamId, at)
  }
  return latest
}

function collectionRows(collection: unknown): Record<string, unknown>[] {
  return (collection as { toArray?: Record<string, unknown>[] }).toArray ?? []
}

/** The synced issues named by identifier (cue:issue). */
export function readScopeIssues(identifiers: readonly string[]): { identifier: string; boardId: string }[] {
  if (identifiers.length === 0) return []
  const wanted = new Set(identifiers.map((ref) => ref.toUpperCase()))
  return collectionRows(issueCollection)
    .filter((row) => wanted.has(String(row.identifier).toUpperCase()))
    .map((row) => ({ identifier: String(row.identifier), boardId: String(row.boardId) }))
}
