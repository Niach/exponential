import { beforeEach, describe, expect, it, vi } from "vitest"
import { APIError } from "better-auth/api"

// Regression lock for the cross-account leak: Better Auth's `session_data`
// cookie cache is trusted over the bearer inside getSession, so a token
// (mobile bearer / `expu_` api key) request that ALSO carries a stale cookie
// from a previous user must resolve identity from the TOKEN alone. resolveSession
// strips the Cookie header whenever an Authorization header is present; cookie-only
// (web) requests keep their cookie untouched.

const h = vi.hoisted(() => {
  const state = {
    lastHeaders: undefined as Headers | undefined,
    user: { id: `user-token` } as { id: string } | null,
    session: undefined as { id: string; token: string } | undefined,
    calls: 0,
    throwNext: false,
    rejectKeyNext: false,
    swallowDbFailureNext: false,
  }
  return { state }
})

vi.mock(`@/lib/auth`, () => ({
  auth: {
    api: {
      getSession: vi.fn(async ({ headers }: { headers: Headers }) => {
        h.state.calls++
        h.state.lastHeaders = headers
        if (h.state.throwNext) {
          h.state.throwNext = false
          throw new Error(`db down`)
        }
        if (h.state.rejectKeyNext) {
          h.state.rejectKeyNext = false
          // What the apiKey plugin does with a key it cannot verify: it
          // THROWS rather than resolving to null (EXP-1313).
          throw new APIError(`FORBIDDEN`, {
            message: `Invalid API key.`,
            code: `INVALID_API_KEY`,
          })
        }
        if (h.state.swallowDbFailureNext) {
          h.state.swallowDbFailureNext = false
          // What the customSession plugin actually does: the adapter call
          // fails, the plugin catches it, and the caller sees a plain null.
          noteAuthDbFailure()
          return null
        }
        return h.state.user ? { user: h.state.user, session: h.state.session } : null
      }),
    },
  },
}))

// EXP-759: resolveSession touches the client-platform ledger. The db handle
// is a stand-in (the touch is mocked) — DATABASE_URL is not set under vitest.
// `signInRows` = what the sign-in row's lookup finds; undefined = it fails.
const signInRows = vi.hoisted(() => ({ current: undefined as { id: string }[] | undefined }))
vi.mock(`@/db/connection`, () => ({
  db: {
    select: () => {
      if (!signInRows.current) throw new Error(`db down`)
      return { from: () => ({ where: () => ({ limit: async () => signInRows.current }) }) }
    },
  },
}))
// FEED-76: the scoped-key probe is mocked too; `null` = a real session or an
// unscoped key, so every pre-FEED-76 case below holds unchanged.
const { apiKeySessionMetadata } = vi.hoisted(() => ({
  apiKeySessionMetadata: vi.fn(
    async (): Promise<{ kind: string; scope: unknown } | null> => null
  ),
}))
vi.mock(`@/lib/auth/api-key-kind`, async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/auth/api-key-kind")>()),
  apiKeySessionMetadata,
}))
const { touchUserClientPlatform } = vi.hoisted(() => ({
  touchUserClientPlatform: vi.fn(() => true),
}))
vi.mock(`@/lib/client-platforms`, async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/client-platforms")>()),
  touchUserClientPlatform,
}))

import { noteAuthDbFailure } from "@/lib/auth/db-failure-signal"
import {
  invalidateSessionCache,
  resolveMcpCredential,
  resolveSession,
  resolveSessionUserId,
  SessionResolveError,
} from "@/lib/auth/resolve-bearer"

beforeEach(() => {
  h.state.lastHeaders = undefined
  h.state.user = { id: `user-token` }
  h.state.session = undefined
  signInRows.current = undefined
  h.state.calls = 0
  h.state.throwNext = false
  h.state.swallowDbFailureNext = false
  // The REV2-7 session cache is a module singleton — clear it so each
  // test starts cold (several tests reuse the same bearer literal).
  invalidateSessionCache()
  touchUserClientPlatform.mockClear()
  apiKeySessionMetadata.mockClear()
  apiKeySessionMetadata.mockImplementation(async () => null)
})

// FEED-76: a SCOPED `expu_` key is an MCP-only credential — the general
// surface reads it as unauthenticated, /api/mcp gets the session plus the
// scope it must confine to. One getSession + one key probe per TTL.
describe(`scoped api keys (FEED-76)`, () => {
  const SCOPE = { allTeams: false as const, teamIds: [`t-1`], boardIds: [] }
  const keyRequest = () =>
    new Request(`https://x/api/trpc/issues.list`, {
      headers: { authorization: `Bearer expu_scoped` },
    })

  it(`resolveSession hides a scoped key; resolveMcpCredential carries its scope`, async () => {
    apiKeySessionMetadata.mockImplementation(async () => ({
      kind: `personal`,
      scope: SCOPE,
    }))
    expect(await resolveSession(keyRequest())).toBeNull()
    expect(await resolveSessionUserId(keyRequest())).toBeNull()
    const resolved = await resolveMcpCredential(keyRequest())
    expect(resolved.session?.user?.id).toBe(`user-token`)
    expect(resolved.keyScope).toEqual(SCOPE)
    // All three calls shared ONE cached resolution.
    expect(h.state.calls).toBe(1)
    expect(apiKeySessionMetadata).toHaveBeenCalledTimes(1)
  })

  it(`#EXP-1383: a team agent's key is MCP-only too and reads as an agent key there`, async () => {
    apiKeySessionMetadata.mockImplementation(async () => ({ kind: `agent`, scope: SCOPE }))
    expect(await resolveSession(keyRequest())).toBeNull()
    const resolved = await resolveMcpCredential(keyRequest())
    expect(resolved).toMatchObject({ keyScope: SCOPE, keyKind: `agent` })
  })

  it(`an unscoped key resolves everywhere, probed once per TTL`, async () => {
    expect((await resolveSession(keyRequest()))?.user?.id).toBe(`user-token`)
    const resolved = await resolveMcpCredential(keyRequest())
    expect(resolved.keyScope).toBeNull()
    expect(resolved.session?.user?.id).toBe(`user-token`)
    expect(h.state.calls).toBe(1)
    expect(apiKeySessionMetadata).toHaveBeenCalledTimes(1)
  })

  it(`probes only expu_ credentials: session bearers and cookies pay nothing`, async () => {
    await resolveSession(
      new Request(`https://x/api/shapes/issues`, {
        headers: { authorization: `Bearer session-xyz` },
      })
    )
    await resolveSession(
      new Request(`https://x/api/trpc/x`, {
        headers: { cookie: `__Secure-better-auth.session_token=web-user` },
      })
    )
    expect(apiKeySessionMetadata).not.toHaveBeenCalled()
    await resolveSession(
      new Request(`https://x/api/shapes/issues`, {
        headers: { "x-api-key": `expu_abc` },
      })
    )
    expect(apiKeySessionMetadata).toHaveBeenCalledTimes(1)
  })

  it(`a failed probe is a SessionResolveError and is not cached`, async () => {
    apiKeySessionMetadata.mockImplementationOnce(async () => {
      throw new Error(`db down`)
    })
    await expect(resolveSession(keyRequest())).rejects.toBeInstanceOf(
      SessionResolveError
    )
    expect((await resolveSession(keyRequest()))?.user?.id).toBe(`user-token`)
    expect(h.state.calls).toBe(2)
  })

  it(`never probes when getSession found no user`, async () => {
    h.state.user = null
    expect(await resolveSession(keyRequest())).toBeNull()
    expect(apiKeySessionMetadata).not.toHaveBeenCalled()
  })
})

// #EXP-2864: a cookie holds a sign-in; an API key authenticates by header only.
describe(`a cookie session is a sign-in, never a key`, () => {
  const cookieRequest = () => new Request(`https://x/api/trpc/x`, { headers: { cookie: `better-auth.session_token=a` } })

  it(`needs a sign-in row`, async () => {
    h.state.session = { id: `key-1`, token: `expu_abc` }
    expect(await resolveSession(cookieRequest())).toBeNull()
    expect((await resolveMcpCredential(cookieRequest())).session).toBeNull()
    h.state.session = { id: `sess-1`, token: `abc` }
    signInRows.current = []
    expect(await resolveSession(cookieRequest())).toBeNull()
    signInRows.current = [{ id: `sess-1` }]
    expect((await resolveSession(cookieRequest()))?.user?.id).toBe(`user-token`)
  })

  it(`a lookup that fails is a SessionResolveError, never a pass`, async () => {
    h.state.session = { id: `sess-1`, token: `abc` }
    apiKeySessionMetadata.mockImplementation(async () => null)
    await expect(resolveSession(cookieRequest())).rejects.toBeInstanceOf(SessionResolveError)
  })
})

describe(`resolveSession bearer/cookie isolation`, () => {

  it(`strips the Cookie header when an Authorization bearer is present`, async () => {
    const request = new Request(`https://x/api/shapes/issues`, {
      headers: {
        authorization: `Bearer sometoken`,
        cookie: `__Secure-better-auth.session_data=stale-other-user`,
      },
    })
    await resolveSession(request)
    expect(h.state.lastHeaders?.get(`cookie`)).toBeNull()
    // The bearer itself must survive — it's what the session resolves from.
    expect(h.state.lastHeaders?.get(`authorization`)).toBe(`Bearer sometoken`)
  })

  it(`strips the Cookie header for an expu_ api key too`, async () => {
    const request = new Request(`https://x/api/trpc/issues.list`, {
      headers: {
        authorization: `Bearer expu_abc123`,
        cookie: `__Secure-better-auth.session_data=stale-other-user`,
      },
    })
    await resolveSession(request)
    expect(h.state.lastHeaders?.get(`cookie`)).toBeNull()
  })

  it(`strips the Cookie header for an x-api-key request`, async () => {
    const request = new Request(`https://x/api/shapes/issues`, {
      headers: {
        "x-api-key": `expu_abc123`,
        cookie: `__Secure-better-auth.session_data=stale-other-user`,
      },
    })
    await resolveSession(request)
    expect(h.state.lastHeaders?.get(`cookie`)).toBeNull()
    expect(h.state.lastHeaders?.get(`x-api-key`)).toBe(`expu_abc123`)
  })

  it(`preserves the Cookie header for a cookie-only (web) request`, async () => {
    const request = new Request(`https://x/api/trpc/issues.list`, {
      headers: { cookie: `__Secure-better-auth.session_token=web-user` },
    })
    await resolveSession(request)
    expect(h.state.lastHeaders?.get(`cookie`)).toBe(
      `__Secure-better-auth.session_token=web-user`
    )
  })

  it(`does not mutate the original request headers`, async () => {
    const request = new Request(`https://x/api/shapes/issues`, {
      headers: { authorization: `Bearer t`, cookie: `session_data=x` },
    })
    await resolveSession(request)
    expect(request.headers.get(`cookie`)).toBe(`session_data=x`)
  })

  it(`returns null when getSession yields no user`, async () => {
    h.state.user = null
    const request = new Request(`https://x/api/shapes/issues`, {
      headers: { authorization: `Bearer t` },
    })
    expect(await resolveSession(request)).toBeNull()
    expect(await resolveSessionUserId(request)).toBeNull()
  })
})

// REV2-20: Better Auth's customSession plugin catches a failed core session
// lookup and answers null, so a DB outage is indistinguishable from "logged
// out" at this layer unless we look at the adapter failure signal.
describe(`resolveSession swallowed lookup failures (REV2-20)`, () => {
  it(`reports a null session that coincided with an auth DB failure as SessionResolveError`, async () => {
    h.state.swallowDbFailureNext = true
    const request = new Request(`https://x/api/shapes/issues`, {
      headers: { authorization: `Bearer sometoken` },
    })
    await expect(resolveSession(request)).rejects.toBeInstanceOf(
      SessionResolveError
    )
  })

  it(`applies to cookie-only (web) requests too`, async () => {
    h.state.swallowDbFailureNext = true
    const request = new Request(`https://x/api/shapes/issues`, {
      headers: { cookie: `__Secure-better-auth.session_token=web-user` },
    })
    await expect(resolveSession(request)).rejects.toBeInstanceOf(
      SessionResolveError
    )
  })

  it(`still returns null for a clean no-session lookup`, async () => {
    h.state.user = null
    const request = new Request(`https://x/api/shapes/issues`, {
      headers: { authorization: `Bearer deadtoken` },
    })
    expect(await resolveSession(request)).toBeNull()
  })

  // EXP-1313: a key the apiKey plugin REJECTS (it throws a 4xx APIError
  // instead of answering null) is a bad credential — null, never a 500.
  it(`treats a credential the apiKey plugin rejects as no session, uncached`, async () => {
    h.state.rejectKeyNext = true
    const request = () =>
      new Request(`https://x/api/attachments/a`, {
        headers: { "x-api-key": `expu_bogus` },
      })
    expect(await resolveSession(request())).toBeNull()
    // Not cached (a null resolution never is): the next call re-resolves.
    expect((await resolveSession(request()))?.user?.id).toBe(`user-token`)
    expect(h.state.calls).toBe(2)
  })

  it(`keeps any other getSession failure a SessionResolveError`, async () => {
    h.state.throwNext = true
    const request = new Request(`https://x/api/attachments/a`, {
      headers: { "x-api-key": `expu_bogus` },
    })
    await expect(resolveSession(request)).rejects.toBeInstanceOf(
      SessionResolveError
    )
  })
})

// REV2-7: token-credentialed sessions are cached ~30s in-process, because the
// cookie strip above deliberately bypasses Better Auth's cookieCache — before
// this cache every one of a native client's 14 shape long-poll renewals per
// cycle was a real session/apikey DB lookup.
describe(`resolveSession token-session cache (REV2-7)`, () => {
  it(`caches a token-credentialed session within the TTL`, async () => {
    const request = () =>
      new Request(`https://x/api/shapes/issues`, {
        headers: { authorization: `Bearer sometoken` },
      })
    expect((await resolveSession(request()))?.user?.id).toBe(`user-token`)
    expect((await resolveSession(request()))?.user?.id).toBe(`user-token`)
    expect(h.state.calls).toBe(1)
  })

  it(`coalesces concurrent lookups for the same token`, async () => {
    const request = () =>
      new Request(`https://x/api/shapes/issues`, {
        headers: { "x-api-key": `expu_abc123` },
      })
    const [a, b] = await Promise.all([
      resolveSession(request()),
      resolveSession(request()),
    ])
    expect(a?.user?.id).toBe(`user-token`)
    expect(b?.user?.id).toBe(`user-token`)
    expect(h.state.calls).toBe(1)
  })

  it(`different tokens resolve independently`, async () => {
    await resolveSession(
      new Request(`https://x/api/shapes/issues`, {
        headers: { authorization: `Bearer token-a` },
      })
    )
    await resolveSession(
      new Request(`https://x/api/shapes/issues`, {
        headers: { authorization: `Bearer token-b` },
      })
    )
    expect(h.state.calls).toBe(2)
  })

  it(`never caches a null resolution (dead/revoked token)`, async () => {
    h.state.user = null
    const request = () =>
      new Request(`https://x/api/shapes/issues`, {
        headers: { authorization: `Bearer deadtoken` },
      })
    expect(await resolveSession(request())).toBeNull()
    expect(await resolveSession(request())).toBeNull()
    expect(h.state.calls).toBe(2)
  })

  it(`surfaces a failed getSession as SessionResolveError and caches nothing`, async () => {
    h.state.throwNext = true
    const request = () =>
      new Request(`https://x/api/shapes/issues`, {
        headers: { authorization: `Bearer sometoken` },
      })
    // EXP-264: a LOOKUP failure must not be flattened to null — callers would
    // answer 401 and push native clients into unauthorized backoff over a
    // transient DB blip. The rejection is not cached (TtlPromiseCache evicts
    // rejected entries on settle)…
    await expect(resolveSession(request())).rejects.toBeInstanceOf(
      SessionResolveError
    )
    // …so the next call re-resolves and succeeds.
    expect((await resolveSession(request()))?.user?.id).toBe(`user-token`)
    expect(h.state.calls).toBe(2)
  })

  it(`never caches cookie-only (web) requests — cookieCache covers those`, async () => {
    const request = () =>
      new Request(`https://x/api/trpc/issues.list`, {
        headers: { cookie: `__Secure-better-auth.session_token=web-user` },
      })
    await resolveSession(request())
    await resolveSession(request())
    expect(h.state.calls).toBe(2)
  })

  it(`invalidateSessionCache drops cached token sessions`, async () => {
    const request = () =>
      new Request(`https://x/api/shapes/issues`, {
        headers: { authorization: `Bearer sometoken` },
      })
    await resolveSession(request())
    invalidateSessionCache()
    await resolveSession(request())
    expect(h.state.calls).toBe(2)
  })
})

describe(`client-platform touch (EXP-759)`, () => {
  it(`records a cookie-only request as web`, async () => {
    h.state.session = { id: `sess-1`, token: `abc` }
    signInRows.current = [{ id: `sess-1` }]
    await resolveSession(
      new Request(`https://app.example/api/trpc/x`, {
        headers: { cookie: `better-auth.session_token=abc` },
      })
    )
    expect(touchUserClientPlatform).toHaveBeenCalledWith(expect.anything(), {
      userId: `user-token`,
      platform: `web`,
      version: null,
    })
  })

  it(`records the native header's platform and version, also on cache hits`, async () => {
    const make = () =>
      new Request(`https://app.example/api/shapes/issues`, {
        headers: {
          authorization: `Bearer session-xyz`,
          "x-client-version": `ios/0.14.24`,
        },
      })
    await resolveSession(make())
    await resolveSession(make())
    expect(h.state.calls).toBe(1)
    expect(touchUserClientPlatform).toHaveBeenCalledTimes(2)
    expect(touchUserClientPlatform).toHaveBeenLastCalledWith(
      expect.anything(),
      { userId: `user-token`, platform: `ios`, version: `0.14.24` }
    )
  })

  it(`skips token credentials without the header and anonymous requests`, async () => {
    await resolveSession(
      new Request(`https://app.example/api/trpc/x`, {
        headers: { authorization: `Bearer expu_key` },
      })
    )
    expect(touchUserClientPlatform).not.toHaveBeenCalled()
    h.state.user = null
    await resolveSession(new Request(`https://app.example/api/trpc/x`))
    expect(touchUserClientPlatform).not.toHaveBeenCalled()
  })
})
