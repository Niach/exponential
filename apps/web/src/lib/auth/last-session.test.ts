// #EXP-2245: the last known session (lib/auth/client.ts). A cold load reads
// it from localStorage to pass the gates and paint the rows on disk before,
// or without, the server; it never holds the session token; the server's
// first answer replaces it; a sign-out and a clean "no session" remove it.
import { beforeEach, describe, expect, it, vi } from "vitest"

const KEY = `exp.session.last`
const server = vi.hoisted(() => ({
  answer: (): Promise<{ data: unknown; error?: unknown }> => Promise.resolve({ data: null }),
}))
const store = vi.hoisted(() => ({ account: [] as (string | null)[], elsewhere: [] as (string | null)[] }))
vi.mock(`better-auth/react`, () => ({ createAuthClient: () => ({ getSession: () => server.answer() }) }))
vi.mock(`better-auth/client/plugins`, () => ({
  deviceAuthorizationClient: () => ({}),
  emailOTPClient: () => ({}),
  inferAdditionalFields: () => ({}),
}))
vi.mock(`@better-auth/passkey/client`, () => ({ passkeyClient: () => ({}) }))
vi.mock(`@creem_io/better-auth/client`, () => ({ creemClient: () => ({}) }))
vi.mock(`@/lib/sync-store/account`, () => ({
  setSyncStoreAccount: (userId: string | null) => void store.account.push(userId),
  noteSessionElsewhere: (userId: string | null) => void store.elsewhere.push(userId),
}))

const inAnHour = () => new Date(Date.now() + 3_600_000).toISOString()
const alice = () => ({
  session: { id: `s1`, token: `SECRET-TOKEN`, userId: `alice`, expiresAt: inAnHour() },
  user: { id: `alice`, name: `Alice`, email: `alice@example.com`, onboardingCompletedAt: `2026-01-01T00:00:00.000Z` },
})

/** A new page: the module evaluates again over what localStorage holds. */
async function coldLoad() {
  vi.resetModules()
  store.account = []
  store.elsewhere = []
  return import(`./client`)
}

beforeEach(() => {
  window.localStorage.clear()
  server.answer = () => Promise.resolve({ data: null })
})

describe(`the last known session`, () => {
  it(`the server's answer is kept, WITHOUT the session token`, async () => {
    const client = await coldLoad()
    server.answer = () => Promise.resolve({ data: alice() })
    expect((await client.fetchSessionOnce())?.user.id).toBe(`alice`)
    const stored = window.localStorage.getItem(KEY)!
    expect(stored).not.toContain(`SECRET-TOKEN`)
    expect(JSON.parse(stored).session.token).toBe(``)
    expect(JSON.parse(stored).user.id).toBe(`alice`)
    expect(store.account).toEqual([`alice`])
  })

  it(`a page that starts over as somebody else begins with their session; the sign-in pages leave by themselves`, async () => {
    const client = await coldLoad()
    server.answer = () => Promise.resolve({ data: alice() })
    await client.fetchSessionOnce()
    const bob = { session: { ...alice().session, id: `s2`, userId: `bob` }, user: { ...alice().user, id: `bob` } } as never
    const reload = vi.spyOn(console, `error`).mockImplementation(() => {})
    window.history.pushState({}, ``, `/auth/login`)
    client.startOverAs(bob)
    expect(JSON.parse(window.localStorage.getItem(KEY)!).user.id).toBe(`alice`)
    window.history.pushState({}, ``, `/`)
    client.startOverAs(bob)
    expect(window.localStorage.getItem(KEY)).not.toContain(`SECRET-TOKEN`)
    expect((await coldLoad()).lastKnownSession()?.user.id).toBe(`bob`)
    reload.mockRestore()
  })

  it(`a cold load restores it at once: the store learns the account, the gates may pass on it, dates are dates`, async () => {
    window.localStorage.setItem(KEY, JSON.stringify({ ...alice(), session: { ...alice().session, token: `` } }))
    const client = await coldLoad()
    expect(store.account).toEqual([`alice`])
    const restored = client.peekRestoredSession()
    expect(restored?.user.id).toBe(`alice`)
    expect((restored?.user as { onboardingCompletedAt?: unknown }).onboardingCompletedAt).toBeInstanceOf(Date)
    expect(client.lastKnownSession()?.user.id).toBe(`alice`)
    // It is NOT a fresh session: every freshness check still asks the server.
    expect(client.peekSession(10 * 60_000)).toBeNull()
  })

  it(`the server's first answer replaces it`, async () => {
    window.localStorage.setItem(KEY, JSON.stringify(alice()))
    const client = await coldLoad()
    server.answer = () => Promise.resolve({ data: alice() })
    await client.fetchSessionOnce()
    expect(client.peekRestoredSession()).toBeNull()
    expect(client.peekSession(10 * 60_000)?.user.id).toBe(`alice`)
  })

  it(`OFFLINE: an unreachable server keeps it (the app reads what is on disk)`, async () => {
    window.localStorage.setItem(KEY, JSON.stringify(alice()))
    const client = await coldLoad()
    server.answer = () => Promise.reject(new TypeError(`Failed to fetch`))
    expect((await client.fetchSessionOnce())?.user.id).toBe(`alice`)
    expect(client.peekRestoredSession()?.user.id).toBe(`alice`)
    // A 5xx / rate limit answers with an error object instead of throwing.
    server.answer = () => Promise.resolve({ data: null, error: { status: 503 } })
    expect((await client.fetchSessionOnce())?.user.id).toBe(`alice`)
    expect(window.localStorage.getItem(KEY)).not.toBeNull()
  })

  it(`a clean "no session" answer (expired, revoked) removes it: the gate sends the person to the login`, async () => {
    window.localStorage.setItem(KEY, JSON.stringify(alice()))
    const client = await coldLoad()
    server.answer = () => Promise.resolve({ data: null })
    expect(await client.fetchSessionOnce()).toBeNull()
    expect(window.localStorage.getItem(KEY)).toBeNull()
    expect(client.peekRestoredSession()).toBeNull()
    expect(client.lastKnownSession()).toBeNull()
    // The store is told nobody is signed in (it deletes nothing for an expiry).
    expect(store.account).toEqual([`alice`, null])
  })

  it(`SIGN-OUT removes it: the next person's cold load starts with nothing`, async () => {
    window.localStorage.setItem(KEY, JSON.stringify(alice()))
    const client = await coldLoad()
    client.invalidateSessionCache()
    expect(window.localStorage.getItem(KEY)).toBeNull()
    expect(client.peekRestoredSession()).toBeNull()
    expect(client.lastKnownSession()).toBeNull()
    const next = await coldLoad()
    expect(next.peekRestoredSession()).toBeNull()
    expect(store.account).toEqual([])
  })

  it(`an expired or unreadable one is not restored`, async () => {
    window.localStorage.setItem(KEY, JSON.stringify({ ...alice(), session: { ...alice().session, expiresAt: new Date(Date.now() - 1000).toISOString() } }))
    expect((await coldLoad()).peekRestoredSession()).toBeNull()
    window.localStorage.setItem(KEY, `{not json`)
    expect((await coldLoad()).peekRestoredSession()).toBeNull()
    window.localStorage.setItem(KEY, JSON.stringify({ user: {} }))
    expect((await coldLoad()).peekRestoredSession()).toBeNull()
  })

  it(`SEVERAL TABS: another tab's sign-out or sign-in reaches the store through the shared key`, async () => {
    window.localStorage.setItem(KEY, JSON.stringify(alice()))
    await coldLoad()
    const fire = (newValue: string | null) => {
      if (newValue === null) window.localStorage.removeItem(KEY)
      else window.localStorage.setItem(KEY, newValue)
      window.dispatchEvent(new StorageEvent(`storage`, { key: KEY, newValue, storageArea: window.localStorage }))
    }
    fire(null)
    fire(JSON.stringify({ ...alice(), user: { ...alice().user, id: `bob` } }))
    window.dispatchEvent(new StorageEvent(`storage`, { key: `something.else`, storageArea: window.localStorage }))
    // (Every cold load of this file left a listener on the one test window.)
    expect([...new Set(store.elsewhere)]).toEqual([null, `bob`])
  })
})
