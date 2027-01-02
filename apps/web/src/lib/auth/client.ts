import { closeSealedFiles } from "@/lib/enet/sealed-files"
import { createAuthClient } from "better-auth/react"
import {
  deviceAuthorizationClient,
  emailOTPClient,
  inferAdditionalFields,
} from "better-auth/client/plugins"
import { passkeyClient } from "@better-auth/passkey/client"
import { creemClient } from "@creem_io/better-auth/client"
import type { auth } from "@/lib/auth"
import { noteSessionElsewhere, setSyncStoreAccount } from "@/lib/sync-store/account"

export const authClient = createAuthClient({
  baseURL:
    typeof window !== `undefined`
      ? window.location.origin
      : undefined,
  // better-auth 1.7: generic OIDC providers sign in and link through the
  // social endpoints (signIn.social / linkSocial), no client plugin.
  plugins: [
    inferAdditionalFields<typeof auth>(),
    creemClient(),
    // /auth/device verification page (EXP-403 CLI device-code login).
    deviceAuthorizationClient(),
    // EXP-857: one-time-code login + passkeys (sign-in, and the Account
    // page's add/list/delete).
    emailOTPClient(),
    passkeyClient(),
  ],
})

export type SessionData = NonNullable<
  Awaited<ReturnType<typeof authClient.getSession>>[`data`]
>

let cachedSession: SessionData | null = null
let cacheTimestamp = 0
const CACHE_TTL_MS = 30_000

// #EXP-2245: the LAST KNOWN session, kept in localStorage so a cold load
// (a reload, a new tab) can pass the route gates and paint the rows on disk
// before, or without, the session round trip. It is what `getSession`
// answered minus the session token, and only ever says "this browser was
// signed in as this person": every request still rides the cookie, and the
// first answer of the server replaces it (a clean "no session" removes it
// and sends the person to the login page). A deliberate sign-out removes it.
const LAST_SESSION_KEY = `exp.session.last`
/** The cached session came from disk and the server has not answered yet. */
let restored = false

// #EXP-2873: the server ended the session this browser had. The login page
// says so until somebody signs in; a deliberate sign-out never sets it (it
// has removed the last known session by then).
const SESSION_ENDED_KEY = `exp.session.ended`

function noteSessionEnded(): void {
  try {
    if (window.localStorage.getItem(LAST_SESSION_KEY)) window.localStorage.setItem(SESSION_ENDED_KEY, `1`)
  } catch {
    // storage blocked: the login page gives no reason
  }
}

export function sessionHasEnded(): boolean {
  try {
    return window.localStorage.getItem(SESSION_ENDED_KEY) !== null
  } catch {
    return false
  }
}

function storeLastSession(data: SessionData | null): void {
  try {
    if (data) window.localStorage.removeItem(SESSION_ENDED_KEY)
    if (!data) window.localStorage.removeItem(LAST_SESSION_KEY)
    else window.localStorage.setItem(LAST_SESSION_KEY, JSON.stringify({ ...data, session: { ...data.session, token: `` } }))
  } catch {
    // storage blocked or full: the next cold load asks the server first
  }
}

/** Somebody else signed in on this browser: an open page starts over as them,
 *  so nothing of the person before stays on it. Their session is stored
 *  first: the new page begins with it, not with the one before. */
export function startOverAs(data: SessionData): void {
  // Signing in leaves these pages by a full load of its own.
  if (window.location.pathname.startsWith(`/auth/`)) return
  storeLastSession(data)
  window.location.reload()
}

/** Dates survive JSON as strings: the fields the client reads as dates. */
function reviveDates<T extends Record<string, unknown>>(row: T): T {
  const out: Record<string, unknown> = { ...row }
  for (const key of [`createdAt`, `updatedAt`, `expiresAt`, `emailVerifiedAt`, `onboardingCompletedAt`]) {
    if (typeof out[key] === `string`) out[key] = new Date(out[key] as string)
  }
  return out as T
}

function readLastSession(): SessionData | null {
  try {
    const raw = window.localStorage.getItem(LAST_SESSION_KEY)
    if (!raw) return null
    const parsed = JSON.parse(raw) as SessionData
    if (!parsed?.user?.id || !parsed.session) return null
    const data = { ...parsed, user: reviveDates(parsed.user), session: reviveDates(parsed.session) } as SessionData
    const expiresAt = (data.session as { expiresAt?: Date }).expiresAt
    // An expired session is not worth a flash of the app.
    if (expiresAt instanceof Date && expiresAt.getTime() <= Date.now()) return null
    return data
  } catch {
    return null
  }
}

function setSession(data: SessionData | null): void {
  cachedSession = data
  setSyncStoreAccount(data?.user?.id ?? null)
}

if (typeof window !== `undefined`) {
  const last = readLastSession()
  if (last) {
    // Timestamp 0: every freshness check still asks the server; only
    // `peekRestoredSession` and the offline fallbacks read it.
    setSession(last)
    restored = true
  }
  // The tabs of one browser share the session: when another tab signs out
  // or signs someone else in, a page holding the previous person's synced
  // rows starts over (`lib/sync-store/account.ts`).
  window.addEventListener(`storage`, (event) => {
    if (event.key !== LAST_SESSION_KEY || event.storageArea !== window.localStorage) return
    noteSessionElsewhere(readLastSession()?.user.id ?? null)
  })
}

/** #EXP-2245: who this browser is signed in as, as far as the page knows:
 *  the server's last answer, or a cold load's last known session until the
 *  server answers (never after a sign-out or a clean "no session"). The
 *  session context falls back to it while the live session has not arrived
 *  (a cold load, the server unreachable). */
export function lastKnownSession(): SessionData | null {
  return cachedSession
}

/** #EXP-2245: the last known session of a COLD load, until the server's
 *  first answer in this page life (then the cache is the server's own). */
export function peekRestoredSession(): SessionData | null {
  return restored ? cachedSession : null
}

let inflight: Promise<SessionData | null> | null = null
// Bumped on every invalidation so a getSession that was already in flight
// when sign-out cleared the cache can be recognized as stale: its result
// describes the OLD identity and must neither repopulate the cache nor be
// reported as a live session.
let generation = 0

export async function fetchSessionOnce(): Promise<SessionData | null> {
  if (cachedSession && Date.now() - cacheTimestamp < CACHE_TTL_MS) {
    return cachedSession
  }

  if (inflight) return inflight

  const startedGeneration = generation
  inflight = authClient.getSession().then((result) => {
    if (generation !== startedGeneration) {
      // Invalidated (signed out) while this request was in flight — fail
      // closed and leave the module state alone: `inflight` was already
      // cleared (or belongs to a newer request by now).
      return null
    }
    const data = result.data?.session ? (result.data as SessionData) : null
    if (data) {
      restored = false
      setSession(data)
      cacheTimestamp = Date.now()
      storeLastSession(data)
    } else if (result.error) {
      // 429 or transient error — return the last known session instead of
      // treating it as "logged out" and redirecting to login.
      if (cachedSession && !restored) cacheTimestamp = Date.now()
    } else {
      // The server answered cleanly with no session (expired, revoked,
      // deleted account) — the user IS logged out. Clearing the cache here
      // lets the auth guard redirect instead of resurrecting a dead session
      // whose tRPC calls all 401.
      restored = false
      noteSessionEnded()
      void closeSealedFiles()
      setSession(null)
      cacheTimestamp = Date.now()
      storeLastSession(null)
    }
    inflight = null
    return data ?? cachedSession
  }).catch(() => {
    if (generation !== startedGeneration) return null
    inflight = null
    return cachedSession
  })

  return inflight
}

/** #PERF-7: the cached session when it is at most `maxAgeMs` old (past the
 *  fetch TTL too), else null: a caller that refreshes it in the background
 *  (`fetchSessionOnce`) need not wait for the round trip. Never a session
 *  from before an invalidation (sign-out clears the cache). */
export function peekSession(maxAgeMs: number): SessionData | null {
  if (!cachedSession || Date.now() - cacheTimestamp > maxAgeMs) return null
  return cachedSession
}

export function invalidateSessionCache() {
  // The sync store's account is NOT cleared here: an invalidation is also a
  // plain re-read (onboarding just completed). A sign-out wipes the store
  // itself (`signOutSyncStore`), an expiry clears it on the server's answer.
  cachedSession = null
  restored = false
  if (typeof window !== `undefined`) {
    storeLastSession(null)
    try {
      window.localStorage.removeItem(SESSION_ENDED_KEY)
    } catch {
      // nothing stored
    }
  }
  cacheTimestamp = 0
  // Also drop the in-flight request: handing it to a later caller (or letting
  // its resolution write the cache) would resurrect the pre-sign-out session
  // for the full cache TTL.
  inflight = null
  generation += 1
}
