// #PERF-7: the team layout's gate passes a confirmed, still-synced team
// without a round trip; everything else keeps the server check.
import { beforeEach, describe, expect, it, vi } from "vitest"

const auth = vi.hoisted(() => ({
  cached: null as null | { session: { id: string }; user: { id: string; onboardingCompletedAt?: Date | null } },
  fresh: null as null | { session: { id: string }; user: { id: string; onboardingCompletedAt?: Date | null } },
  /** #EXP-2245: a cold load's last known session (the server has not answered). */
  restored: null as null | { session: { id: string }; user: { id: string; onboardingCompletedAt?: Date | null } },
}))
vi.mock(`@/lib/auth/client`, () => ({
  peekSession: () => auth.cached,
  peekRestoredSession: () => auth.restored,
  fetchSessionOnce: async () => auth.fresh,
}))

const {
  fastAppGate,
  fastTeamGate,
  forgetGateMemory,
  forgetTeamMembership,
  forgetTeamMemberships,
  rememberDefaultTeam,
  rememberedDefaultTeam,
  rememberTeamMembership,
} = await import(`./team-route-gate`)

const alice = { session: { id: `s1` }, user: { id: `alice`, onboardingCompletedAt: new Date(0) } }
const synced = () => true
const notSynced = () => false

describe(`fastTeamGate`, () => {
  beforeEach(() => {
    forgetGateMemory()
    auth.cached = alice
    auth.fresh = alice
    auth.restored = null
  })

  it(`asks the server on a first visit`, () => {
    expect(fastTeamGate(`acme`, synced, vi.fn())).toBeNull()
  })

  it(`passes a confirmed, synced team without waiting`, () => {
    rememberTeamMembership(`alice`, `acme`)
    expect(fastTeamGate(`acme`, synced, vi.fn())).toBe(alice)
  })

  it(`asks the server again once the team left the members-only shape`, () => {
    rememberTeamMembership(`alice`, `acme`)
    expect(fastTeamGate(`acme`, notSynced, vi.fn())).toBeNull()
  })

  it(`never carries a confirmation over to another user or team`, () => {
    rememberTeamMembership(`bob`, `acme`)
    rememberTeamMembership(`alice`, `globex`)
    expect(fastTeamGate(`acme`, synced, vi.fn())).toBeNull()
  })

  it(`asks the server without a cached session`, () => {
    rememberTeamMembership(`alice`, `acme`)
    auth.cached = null
    expect(fastTeamGate(`acme`, synced, vi.fn())).toBeNull()
  })

  it(`sends a user the background refresh finds signed out to the login`, async () => {
    rememberTeamMembership(`alice`, `acme`)
    auth.fresh = null
    const onSignedOut = vi.fn()
    expect(fastTeamGate(`acme`, synced, onSignedOut)).toBe(alice)
    await Promise.resolve()
    await Promise.resolve()
    expect(onSignedOut).toHaveBeenCalledTimes(1)
  })

  it(`leaves a signed-in user alone after the refresh`, async () => {
    rememberTeamMembership(`alice`, `acme`)
    const onSignedOut = vi.fn()
    fastTeamGate(`acme`, synced, onSignedOut)
    await Promise.resolve()
    await Promise.resolve()
    expect(onSignedOut).not.toHaveBeenCalled()
  })
})

// #EXP-2241: the team-less gate's fast path.
describe(`fastAppGate`, () => {
  const acme = (userId: string) => (userId === `alice` ? `acme` : null)

  beforeEach(() => {
    forgetGateMemory()
    auth.cached = alice
    auth.fresh = alice
    auth.restored = null
  })

  it(`passes an onboarded user whose default team is known without waiting`, () => {
    expect(fastAppGate(acme, vi.fn())).toEqual({ session: alice, defaultTeamSlug: `acme` })
  })

  it(`asks the server without a cached session`, () => {
    auth.cached = null
    expect(fastAppGate(acme, vi.fn())).toBeNull()
  })

  it(`asks the server while the default team is unknown (a first visit, another user)`, () => {
    expect(fastAppGate(() => null, vi.fn())).toBeNull()
    auth.cached = { session: { id: `s2` }, user: { id: `bob`, onboardingCompletedAt: new Date(0) } }
    expect(fastAppGate(acme, vi.fn())).toBeNull()
  })

  it(`asks the server for a user still in onboarding`, () => {
    auth.cached = { session: { id: `s1` }, user: { id: `alice`, onboardingCompletedAt: null } }
    expect(fastAppGate(acme, vi.fn())).toBeNull()
  })

  it(`sends a user the background refresh finds signed out to the login`, async () => {
    auth.fresh = null
    const onSignedOut = vi.fn()
    expect(fastAppGate(acme, onSignedOut)).not.toBeNull()
    await Promise.resolve()
    await Promise.resolve()
    expect(onSignedOut).toHaveBeenCalledTimes(1)
  })

  it(`leaves a signed-in user alone after the refresh`, async () => {
    const onSignedOut = vi.fn()
    fastAppGate(acme, onSignedOut)
    await Promise.resolve()
    await Promise.resolve()
    expect(onSignedOut).not.toHaveBeenCalled()
  })
})

// #EXP-2245: a COLD load (a reload, a new tab) has no page-life memory: it
// passes on the last known session and what the last page life confirmed,
// kept in localStorage, and asks the server in the background.
describe(`a cold load`, () => {
  const settle = async () => {
    await Promise.resolve()
    await Promise.resolve()
  }

  beforeEach(() => {
    forgetGateMemory()
    // A new page: nothing cached in memory, the session restored from disk.
    auth.cached = null
    auth.restored = alice
    auth.fresh = alice
  })

  it(`the team gate passes a team the last page life confirmed, before its rows are off the disk`, async () => {
    rememberTeamMembership(`alice`, `acme`)
    forgetTeamMemberships() // the reload: the in-memory confirmations are gone
    const verify = vi.fn()
    expect(fastTeamGate(`acme`, notSynced, vi.fn(), verify)).toBe(alice)
    await settle()
    // The server is asked for the team again, in the background.
    expect(verify).toHaveBeenCalledWith(`alice`)
  })

  it(`the team gate asks the server for a team nobody confirmed, or confirmed for someone else`, () => {
    expect(fastTeamGate(`acme`, synced, vi.fn(), vi.fn())).toBeNull()
    rememberTeamMembership(`bob`, `acme`)
    forgetTeamMemberships()
    expect(fastTeamGate(`acme`, synced, vi.fn(), vi.fn())).toBeNull()
  })

  it(`a lost membership the server reported is forgotten: the next cold load asks first`, () => {
    rememberTeamMembership(`alice`, `acme`)
    forgetTeamMembership(`alice`, `acme`)
    expect(fastTeamGate(`acme`, synced, vi.fn(), vi.fn())).toBeNull()
  })

  it(`a cold pass whose refresh finds the person signed out goes to the login, without the team check`, async () => {
    rememberTeamMembership(`alice`, `acme`)
    forgetTeamMemberships()
    auth.fresh = null
    const onSignedOut = vi.fn()
    const verify = vi.fn()
    expect(fastTeamGate(`acme`, notSynced, onSignedOut, verify)).toBe(alice)
    await settle()
    expect(onSignedOut).toHaveBeenCalledTimes(1)
    expect(verify).not.toHaveBeenCalled()
  })

  it(`a cold pass whose refresh finds SOMEONE ELSE signed in checks nothing for the old person`, async () => {
    rememberTeamMembership(`alice`, `acme`)
    forgetTeamMemberships()
    auth.fresh = { session: { id: `s9` }, user: { id: `bob`, onboardingCompletedAt: new Date(0) } }
    const verify = vi.fn()
    fastTeamGate(`acme`, notSynced, vi.fn(), verify)
    await settle()
    expect(verify).not.toHaveBeenCalled()
  })

  it(`the team-less gate passes on the default team the last page life resolved`, () => {
    rememberDefaultTeam(`alice`, `acme`)
    expect(rememberedDefaultTeam(`alice`)).toBe(`acme`)
    expect(fastAppGate(() => null, vi.fn())).toEqual({ session: alice, defaultTeamSlug: `acme` })
  })

  it(`the team-less gate asks the server when no default team is remembered, or another person's is`, () => {
    expect(fastAppGate(() => null, vi.fn())).toBeNull()
    rememberDefaultTeam(`bob`, `globex`)
    expect(fastAppGate(() => null, vi.fn())).toBeNull()
  })

  it(`a person still in onboarding never passes cold`, () => {
    rememberDefaultTeam(`alice`, `acme`)
    auth.restored = { session: { id: `s1` }, user: { id: `alice`, onboardingCompletedAt: null } }
    expect(fastAppGate(() => null, vi.fn())).toBeNull()
  })

  it(`the remembered default team is only a cold load's: a live page asks the server as before`, () => {
    rememberDefaultTeam(`alice`, `acme`)
    auth.restored = null
    auth.cached = alice
    expect(fastAppGate(() => null, vi.fn())).toBeNull()
  })

  it(`SIGN-OUT forgets it all: the next person's cold load asks the server first`, () => {
    rememberTeamMembership(`alice`, `acme`)
    rememberDefaultTeam(`alice`, `acme`)
    forgetGateMemory()
    expect(window.localStorage.getItem(`exp.gate.last`)).toBeNull()
    expect(fastTeamGate(`acme`, synced, vi.fn(), vi.fn())).toBeNull()
    expect(fastAppGate(() => null, vi.fn())).toBeNull()
  })
})
