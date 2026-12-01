import { fetchSessionOnce, peekRestoredSession, peekSession, type SessionData } from "@/lib/auth/client"
import { hasCompletedOnboarding } from "@/lib/auth/app-user"

// #PERF-7: the `/t/$teamSlug` layout's beforeLoad ran on EVERY navigation
// inside a team and awaited, in series, the auth session (past its 30 s
// cache) and `teams.getBySlug` before the router even started the next
// page: two round trips in front of each session, settings or needs-you
// page. Once the server confirmed this user's membership of a slug in this
// page life, and the members-only `teams` shape still holds that team (a
// removal deletes the row live, sending the next navigation back through
// the server check), the gate passes at once and refreshes the session in
// the background. A first visit, another user, or a team that left the
// shape keeps the full server check.

/** How old a cached session may be for a confirmed team's fast path. */
export const STALE_SESSION_MS = 10 * 60_000

const confirmed = new Set<string>()
const pairKey = (userId: string, slug: string) => `${userId}\u0000${slug}`

// #EXP-2245: what the gates learned, kept for the next COLD load (a reload,
// a new tab) so it passes on the last known session and paints the rows on
// disk before, or without, the server: the user's confirmed team slugs and
// default team. It only ever skips the WAIT: a cold pass starts the same
// server checks in the background (`fastTeamGate`'s `verify`, the session
// refresh), and a deliberate sign-out forgets it (`forgetGateMemory`).
const GATE_KEY = `exp.gate.last`
interface GateMemory {
  userId: string
  slugs: string[]
  defaultTeamSlug: string | null
}

function readGateMemory(userId: string): GateMemory {
  try {
    const parsed = JSON.parse(window.localStorage.getItem(GATE_KEY) ?? `null`) as GateMemory | null
    if (parsed?.userId === userId && Array.isArray(parsed.slugs)) return parsed
  } catch {
    // unreadable or blocked: nothing remembered
  }
  return { userId, slugs: [], defaultTeamSlug: null }
}

function writeGateMemory(memory: GateMemory): void {
  try {
    window.localStorage.setItem(GATE_KEY, JSON.stringify(memory))
  } catch {
    // storage blocked or full: the next cold load asks the server first
  }
}

/** The server answered `teams.getBySlug` for this user and slug. */
export function rememberTeamMembership(userId: string, slug: string): void {
  confirmed.add(pairKey(userId, slug))
  if (typeof window === `undefined`) return
  const memory = readGateMemory(userId)
  if (!memory.slugs.includes(slug)) writeGateMemory({ ...memory, slugs: [...memory.slugs, slug] })
}

/** The server no longer answers `teams.getBySlug` for this user and slug. */
export function forgetTeamMembership(userId: string, slug: string): void {
  confirmed.delete(pairKey(userId, slug))
  if (typeof window === `undefined`) return
  const memory = readGateMemory(userId)
  writeGateMemory({ ...memory, slugs: memory.slugs.filter((known) => known !== slug) })
}

/** The server named this user's default team. */
export function rememberDefaultTeam(userId: string, slug: string): void {
  if (typeof window === `undefined`) return
  const memory = readGateMemory(userId)
  if (memory.defaultTeamSlug !== slug) writeGateMemory({ ...memory, defaultTeamSlug: slug })
}

/** The default team the last page life resolved for this user, if any. */
export function rememberedDefaultTeam(userId: string): string | null {
  return typeof window === `undefined` ? null : readGateMemory(userId).defaultTeamSlug
}

/** A sign-out: the next person's cold load asks the server first. */
export function forgetGateMemory(): void {
  confirmed.clear()
  try {
    window.localStorage.removeItem(GATE_KEY)
  } catch {
    // nothing stored
  }
}

/** Test seam: forget every confirmation. */
export function forgetTeamMemberships(): void {
  confirmed.clear()
}

/**
 * The session to pass through without a round trip, or null when the gate
 * must ask the server. `teamSynced` = the synced `teams` shape holds `slug`.
 * On a hit the session refreshes in the background; a refresh that finds
 * the user signed out calls `onSignedOut` (the login page).
 */
export function fastTeamGate(
  slug: string,
  teamSynced: (slug: string) => boolean,
  onSignedOut: () => void,
  /** #EXP-2245, a cold pass only: ask the server for this team again in
   *  the background (it handles a lost membership itself). */
  verify?: (userId: string) => void
): SessionData | null {
  const cached = peekSession(STALE_SESSION_MS)
  if (cached?.user?.id && confirmed.has(pairKey(cached.user.id, slug)) && teamSynced(slug)) {
    void fetchSessionOnce().then((fresh) => {
      if (!fresh) onSignedOut()
    })
    return cached
  }
  // #EXP-2245: a COLD load of a team the last page life confirmed passes on
  // the last known session (the `teams` rows are still on their way from
  // disk, so they cannot vouch here); the server's answers follow.
  const last = peekRestoredSession()
  if (!last?.user?.id || !readGateMemory(last.user.id).slugs.includes(slug)) return null
  const userId = last.user.id
  void fetchSessionOnce().then((fresh) => {
    if (!fresh) onSignedOut()
    else if (fresh.user.id === userId) verify?.(userId)
  })
  return last
}

/**
 * #EXP-2241: the same fast path for the team-less `/_app` gate (Home, Chats,
 * Needs you, Drafts, CI, the device and personal settings pages), which
 * awaited the session round trip on the first switch after every 30 s. A
 * cached session of an onboarded user whose default team this page life
 * already resolved (`defaultTeamOf`) passes at once and refreshes in the
 * background; a first visit, a user still in onboarding or a session older
 * than `STALE_SESSION_MS` keeps the server check.
 */
export function fastAppGate(
  defaultTeamOf: (userId: string) => string | null,
  onSignedOut: () => void
): { session: SessionData; defaultTeamSlug: string } | null {
  // #EXP-2245: a cold load passes on the last known session and the default
  // team the last page life resolved.
  const restored = peekRestoredSession()
  const cached = peekSession(STALE_SESSION_MS) ?? restored
  if (!cached?.user?.id || !hasCompletedOnboarding(cached.user)) return null
  const defaultTeamSlug = defaultTeamOf(cached.user.id) ?? (restored ? rememberedDefaultTeam(cached.user.id) : null)
  if (!defaultTeamSlug) return null
  void fetchSessionOnce().then((fresh) => {
    if (!fresh) onSignedOut()
  })
  return { session: cached, defaultTeamSlug }
}
