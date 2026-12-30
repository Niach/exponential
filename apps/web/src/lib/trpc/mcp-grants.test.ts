import { beforeEach, describe, expect, it, vi } from "vitest"
import { TRPCError } from "@trpc/server"

// The mcp-grants router reads the MODULE-LEVEL `db` from @/db/connection (not
// ctx.db), so the fake db is installed through the mock rather than the caller
// ctx. `select()` shifts pre-seeded rows off a FIFO queue; `insert().values()
// ` records the written values and stamps `write` on a
// shared call log; `oauth2Consent` stamps `consent`. The call log is the
// invariant under test — consent must complete before the sign-in is written.
const h = vi.hoisted(() => {
  const selectQueue: unknown[][] = []
  const upserts: Record<string, unknown>[] = []
  const callLog: string[] = []
  const whereArgs: unknown[] = []
  const oauth2Consent = vi.fn()

  function selectChain(): Promise<unknown[]> &
    Record<string, (...args: unknown[]) => unknown> {
    const p = Promise.resolve(selectQueue.shift() ?? []) as Promise<unknown[]> &
      Record<string, (...args: unknown[]) => unknown>
    for (const m of [`from`, `innerJoin`, `orderBy`, `limit`]) {
      p[m] = () => p
    }
    // The fake never evaluates SQL — record the where clause so user-scoping
    // can still be asserted (see findParamValues below).
    p.where = (...args: unknown[]) => {
      whereArgs.push(args[0])
      return p
    }
    return p
  }

  const fakeDb = {
    select: () => selectChain(),
    insert: () => ({
      values: (v: Record<string, unknown>) => ({
        then: (resolve: (v: unknown) => unknown) => {
          upserts.push(v)
          callLog.push(`write`)
          return Promise.resolve().then(resolve)
        },
      }),
    }),
    delete: () => ({ where: () => Promise.resolve() }),
    transaction: (fn: (tx: unknown) => Promise<unknown>) => fn(fakeDb),
  }

  return { selectQueue, upserts, callLog, whereArgs, oauth2Consent, fakeDb }
})

vi.mock(`@/db/connection`, () => ({ db: h.fakeDb }))
vi.mock(`@/lib/auth`, () => ({
  auth: { api: { oauth2Consent: h.oauth2Consent } },
}))

import { hashOAuthToken } from "@/lib/auth/oauth-token-hash"
import { mcpGrantsRouter } from "@/lib/trpc/mcp-grants"

// The callers here have no sign-in row.
vi.mock(`@/lib/auth/sign-in-row`, async (original) => ({ ...(await original<object>()), assertCredentialStands: async () => {} }))
vi.mock(`@/lib/auth/api-key-kind`, async (original) => ({ ...(await original<object>()), assertSignedIn: async () => {} }))
const stands = vi.hoisted(() => ({ signIn: true }))
vi.mock(`@/lib/auth/device-sign-ins`, async (original) => ({ ...(await original<object>()), holdSignInInTx: async () => stands.signIn }))

const REDIRECT = `https://client.example/cb?code=x`
const WS1 = `11111111-1111-4111-8111-111111111111`
const WS2 = `22222222-2222-4222-8222-222222222222`
const PROJ1 = `33333333-3333-4333-8333-333333333333`

// The consent page's signed query (oauth-provider), naming client-1.
const QUERY = `response_type=code&client_id=client-1&scope=openid&exp=1&sig=s`

function caller() {
  return mcpGrantsRouter.createCaller({
    session: { user: { id: `actor` }, session: { id: `sign-in-1` } },
    db: h.fakeDb,
    request: new Request(`http://localhost/`),
  } as never)
}

// Recursively collect every bound parameter value from a drizzle SQL object
// (Param nodes carry a string `value`) — how the tests see what a recorded
// where clause was actually scoped to.
function findParamValues(
  node: unknown,
  out: string[] = [],
  seen = new Set<object>()
): string[] {
  if (!node || typeof node !== `object` || seen.has(node)) return out
  seen.add(node)
  const record = node as Record<string, unknown>
  if (typeof record.value === `string`) out.push(record.value)
  for (const value of Object.values(record)) findParamValues(value, out, seen)
  return out
}

beforeEach(() => {
  h.selectQueue.length = 0
  h.upserts.length = 0
  h.callLog.length = 0
  h.whereArgs.length = 0
  h.oauth2Consent.mockReset()
  // Default: consent succeeds and returns the client callback URL.
  h.oauth2Consent.mockImplementation(async () => {
    h.callLog.push(`consent`)
    return { redirect: true, url: REDIRECT }
  })
})

describe(`mcpGrants.hasAny — user-level MCP-connected existence check (EXP-141)`, () => {
  it(`returns false when the user has no grant rows`, async () => {
    h.selectQueue.push([])
    await expect(caller().hasAny()).resolves.toEqual({ hasAny: false })
  })

  it(`returns true when the user has a grant row`, async () => {
    h.selectQueue.push([{ id: `grant-1` }])
    await expect(caller().hasAny()).resolves.toEqual({ hasAny: true })
  })

  it(`scopes the lookup to the calling user — someone else's rows never count`, async () => {
    // The fake db can't evaluate SQL, so "another user's row only" is asserted
    // structurally: the recorded where clause must bind the CALLER's id — the
    // filter that keeps foreign rows out of the real query.
    h.selectQueue.push([], [{ id: `grant-of-someone-else` }])
    await caller().hasAny()
    expect(h.whereArgs).toHaveLength(2)
    for (const where of h.whereArgs) expect(findParamValues(where)).toContain(`actor`)
  })
})

describe(`mcpGrants.grantAndConsent — consent completes before the grant upsert`, () => {
  it(`hands the signed query to /oauth2/consent`, async () => {
    await caller().grantAndConsent({ clientId: `client-1`, oauthQuery: `?${QUERY}`, accept: false })
    expect(h.oauth2Consent.mock.calls[0]![0].body).toEqual({ accept: false, oauth_query: QUERY })
  })

  it(`refuses a signed query that names another client, before any consent`, async () => {
    await expect(
      caller().grantAndConsent({
        clientId: `client-2`,
        oauthQuery: QUERY,
        accept: true,
        allTeams: true,
      })
    ).rejects.toMatchObject({ code: `BAD_REQUEST` })
    expect(h.oauth2Consent).not.toHaveBeenCalled()
    expect(h.upserts).toHaveLength(0)
  })

  it(`accept with an expired/replayed consent code rejects and never rewrites the grant`, async () => {
    h.selectQueue.push([{ clientId: `client-1` }]) // client lookup
    h.selectQueue.push([]) // member teams
    h.oauth2Consent.mockImplementation(async () => {
      h.callLog.push(`consent`)
      throw new TRPCError({ code: `UNAUTHORIZED`, message: `expired` })
    })

    await expect(
      caller().grantAndConsent({
        clientId: `client-1`,
        oauthQuery: QUERY,
        accept: true,
        allTeams: true,
      })
    ).rejects.toThrow()

    // The bug this fixes: a failed consent used to still rewrite the grant.
    expect(h.upserts).toHaveLength(0)
    expect(h.callLog).toEqual([`consent`])
  })

  it(`accept where consent returns no redirectURI rejects BAD_REQUEST with no upsert`, async () => {
    h.selectQueue.push([{ clientId: `client-1` }])
    h.selectQueue.push([])
    h.oauth2Consent.mockImplementation(async () => {
      h.callLog.push(`consent`)
      return { redirect: true }
    })

    await expect(
      caller().grantAndConsent({
        clientId: `client-1`,
        oauthQuery: QUERY,
        accept: true,
        allTeams: true,
      })
    ).rejects.toMatchObject({ code: `BAD_REQUEST` })

    expect(h.upserts).toHaveLength(0)
  })

  it(`accept persists the clamped selection only after consent completes`, async () => {
    h.selectQueue.push([{ clientId: `client-1` }]) // client lookup
    h.selectQueue.push([{ id: WS1 }, { id: WS2 }]) // member teams
    h.selectQueue.push([{ id: PROJ1, teamId: WS2 }]) // board clamp

    const result = await caller().grantAndConsent({
      clientId: `client-1`,
      oauthQuery: QUERY,
      accept: true,
      allTeams: false,
      teamIds: [WS1],
      boardIds: [PROJ1],
    })

    expect(result).toEqual({ redirectURI: REDIRECT })
    // Order is the invariant: consent (which mints the code) then the sign-in it is bound to.
    expect(h.callLog).toEqual([`consent`, `write`])
    expect(h.upserts).toHaveLength(1)
    expect(h.upserts[0]).toMatchObject({
      userId: `actor`,
      clientId: `client-1`,
      authorizationCodeId: hashOAuthToken(`x`),
      allTeams: false,
      teamIds: [WS1],
      boardIds: [PROJ1],
    })
  })

  it(`a sign-in that ended during the consent writes nothing and hands out no code`, async () => {
    h.selectQueue.push([{ clientId: `client-1` }], [])
    stands.signIn = false
    try {
      await expect(caller().grantAndConsent({ clientId: `client-1`, oauthQuery: QUERY, accept: true, allTeams: true })).rejects.toMatchObject({ code: `UNAUTHORIZED` })
    } finally {
      stands.signIn = true
    }
    expect(h.upserts).toHaveLength(0)
  })

  it(`a consent that answers without a code (a fresh login is due) writes nothing`, async () => {
    h.selectQueue.push([{ clientId: `client-1` }], [])
    h.oauth2Consent.mockImplementation(async () => ({ redirect: true, url: `https://app.example/auth/login?sig=s` }))
    await caller().grantAndConsent({ clientId: `client-1`, oauthQuery: QUERY, accept: true, allTeams: true })
    expect(h.upserts).toHaveLength(0)
  })

  it(`deny completes consent negatively, writes no grant, and reads no db`, async () => {
    h.selectQueue.push([{ sentinel: true }])

    const result = await caller().grantAndConsent({
      clientId: `client-1`,
      oauthQuery: QUERY,
      accept: false,
    })

    expect(result).toEqual({ redirectURI: REDIRECT })
    expect(h.upserts).toHaveLength(0)
    expect(h.callLog).toEqual([`consent`])
    // The deny path short-circuits before any select — queue is untouched.
    expect(h.selectQueue).toHaveLength(1)
  })

  it(`accept with an empty selection rejects before consuming the consent code`, async () => {
    await expect(
      caller().grantAndConsent({
        clientId: `client-1`,
        oauthQuery: QUERY,
        accept: true,
        allTeams: false,
      })
    ).rejects.toMatchObject({ code: `BAD_REQUEST` })

    // Validation failures must leave the consent code alive for a retry.
    expect(h.oauth2Consent).not.toHaveBeenCalled()
    expect(h.upserts).toHaveLength(0)
    expect(h.callLog).toEqual([])
  })
})
