import { beforeEach, describe, expect, it, vi } from "vitest"

// #EXP-2873 (devices-list.json `signedOut.copy.session`): the sign-in page
// gives a reason only when the server ended the session of this browser.
const getSession = vi.hoisted(() => vi.fn())
vi.mock(`better-auth/react`, () => ({ createAuthClient: () => ({ getSession }) }))

const live = { data: { session: { id: `s`, token: `t` }, user: { id: `u` } }, error: null }
const none = { data: null, error: null }

async function load() {
  vi.resetModules()
  return import(`./client`)
}

describe(`sessionHasEnded`, () => {
  beforeEach(() => window.localStorage.clear())

  it(`never signed in: no reason`, async () => {
    const client = await load()
    getSession.mockResolvedValue(none)
    await client.fetchSessionOnce()
    expect(client.sessionHasEnded()).toBe(false)
  })

  it(`ended by the server: a reason, until somebody signs in`, async () => {
    let client = await load()
    getSession.mockResolvedValue(live)
    await client.fetchSessionOnce()
    client = await load()
    getSession.mockResolvedValue({ data: null, error: { status: 503 } })
    await client.fetchSessionOnce()
    expect(client.sessionHasEnded()).toBe(false)
    getSession.mockResolvedValue(none)
    await client.fetchSessionOnce()
    expect(client.sessionHasEnded()).toBe(true)
    client = await load()
    expect(client.sessionHasEnded()).toBe(true)
    getSession.mockResolvedValue(live)
    await client.fetchSessionOnce()
    expect(client.sessionHasEnded()).toBe(false)
  })

  it(`signed out by hand: no reason, in another tab either`, async () => {
    const client = await load()
    getSession.mockResolvedValue(live)
    await client.fetchSessionOnce()
    const other = await load()
    client.invalidateSessionCache()
    getSession.mockResolvedValue(none)
    await client.fetchSessionOnce()
    await other.fetchSessionOnce()
    expect(client.sessionHasEnded()).toBe(false)
  })
})
