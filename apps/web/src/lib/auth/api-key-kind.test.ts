import { describe, expect, it } from "vitest"
import {
  apiKeyKindOf,
  apiKeySessionKind,
  apiKeySessionMetadata,
  parseApiKeyMetadata,
  assertNotAgentApiKeySession,
  assertNotApiKeySession,
  isAgentApiKeySession,
  assertSignedIn,
  isApiKeySession,
  isApiKeyToken,
  isSignInCredential,
  presentedApiKey,
  presentsTwoApiKeys,
} from "@/lib/auth/api-key-kind"
import { createFakeDb } from "@/lib/emcp/upstream/test-db"

// EXP-1140: the launcher's hidden agent key is told apart from a person's by
// the `kind` the mint stamped into the plugin's JSON `metadata`. Untagged and
// unparsable metadata (every key minted before the tag) reads as a person's.
describe(`apiKeyKindOf`, () => {
  it(`reads the mint's kind and defaults to personal`, () => {
    expect(apiKeyKindOf(JSON.stringify({ kind: `agent` }))).toBe(`agent`)
    expect(apiKeyKindOf(JSON.stringify({ kind: `personal` }))).toBe(`personal`)
    expect(apiKeyKindOf(JSON.stringify({}))).toBe(`personal`)
    expect(apiKeyKindOf(null)).toBe(`personal`)
    expect(apiKeyKindOf(undefined)).toBe(`personal`)
    expect(apiKeyKindOf(`not json`)).toBe(`personal`)
    expect(apiKeyKindOf(`"agent"`)).toBe(`personal`)
  })
})

// FEED-76: the same metadata carries a scoped key's team/board selection.
describe(`parseApiKeyMetadata`, () => {
  it(`#EXP-1720: keeps the Assistant's live all-teams scope (MCP-only, never a full key)`, () => {
    expect(
      parseApiKeyMetadata(JSON.stringify({ kind: `agent`, scope: { allTeams: false, teamIds: [], boardIds: [], assistant: true } }))
    ).toEqual({ kind: `agent`, scope: { allTeams: false, teamIds: [], boardIds: [], assistant: true } })
  })

  it(`reads kind and scope, unscoped when absent`, () => {
    expect(parseApiKeyMetadata(null)).toEqual({ kind: `personal`, scope: null })
    expect(parseApiKeyMetadata(`not json`)).toEqual({ kind: `personal`, scope: null })
    expect(parseApiKeyMetadata(JSON.stringify({ kind: `agent` }))).toEqual({
      kind: `agent`,
      scope: null,
    })
    expect(
      parseApiKeyMetadata(
        JSON.stringify({
          kind: `personal`,
          scope: { allTeams: false, teamIds: [`t-1`], boardIds: [`b-1`, `b-2`] },
        })
      )
    ).toEqual({
      kind: `personal`,
      scope: { allTeams: false, teamIds: [`t-1`], boardIds: [`b-1`, `b-2`] },
    })
  })

  it(`an "everything" scope is no scope`, () => {
    expect(
      parseApiKeyMetadata(
        JSON.stringify({ scope: { allTeams: true, teamIds: [`t-1`], boardIds: [] } })
      ).scope
    ).toBeNull()
  })

  it(`a present but malformed scope fails closed`, () => {
    const closed = { allTeams: false, teamIds: [], boardIds: [] }
    expect(parseApiKeyMetadata(JSON.stringify({ scope: `x` })).scope).toEqual(closed)
    expect(
      parseApiKeyMetadata(JSON.stringify({ scope: { teamIds: `t-1`, boardIds: [] } })).scope
    ).toEqual(closed)
    expect(
      parseApiKeyMetadata(JSON.stringify({ scope: { teamIds: [`t-1`] } })).scope
    ).toEqual(closed)
    expect(
      parseApiKeyMetadata(JSON.stringify({ scope: { teamIds: [1], boardIds: [] } })).scope
    ).toEqual(closed)
  })
})

describe(`apiKeySessionMetadata`, () => {
  const db = createFakeDb({
    apikeys: [
      {
        id: `key-scoped`,
        referenceId: `actor`,
        metadata: JSON.stringify({
          kind: `personal`,
          scope: { allTeams: false, teamIds: [`t-1`], boardIds: [] },
        }),
      },
      { id: `key-plain`, referenceId: `actor`, metadata: null },
    ],
  })
  const session = (id: string | undefined, userId = `actor`) =>
    ({ user: { id: userId }, session: id ? { id } : undefined }) as never

  it(`returns the caller's own key row parsed, null for a real session`, async () => {
    expect(await apiKeySessionMetadata(db, session(`key-scoped`))).toEqual({
      kind: `personal`,
      scope: { allTeams: false, teamIds: [`t-1`], boardIds: [] },
    })
    expect(await apiKeySessionMetadata(db, session(`key-plain`))).toEqual({
      kind: `personal`,
      scope: null,
    })
    expect(await apiKeySessionMetadata(db, session(`sess-1`))).toBeNull()
    expect(await apiKeySessionMetadata(db, session(undefined))).toBeNull()
    expect(await apiKeySessionMetadata(db, session(`key-scoped`, `other`))).toBeNull()
  })
})

describe(`isAgentApiKeySession`, () => {
  const db = createFakeDb({
    apikeys: [
      { id: `key-agent`, referenceId: `actor`, metadata: JSON.stringify({ kind: `agent` }) },
      { id: `key-person`, referenceId: `actor`, metadata: JSON.stringify({ kind: `personal` }) },
    ],
  })
  const session = (id: string | undefined, userId = `actor`) =>
    ({ user: { id: userId }, session: id ? { id } : undefined }) as never

  it(`is true only for the caller's own agent-kind key row`, async () => {
    expect(await isAgentApiKeySession(db, session(`key-agent`))).toBe(true)
    expect(await isAgentApiKeySession(db, session(`key-person`))).toBe(false)
    // A cookie/bearer session id matches no key row.
    expect(await isAgentApiKeySession(db, session(`sess-1`))).toBe(false)
    expect(await isAgentApiKeySession(db, session(undefined))).toBe(false)
    // Another user's key id never classifies this user's request.
    expect(await isAgentApiKeySession(db, session(`key-agent`, `other`))).toBe(false)
  })
})

describe(`apiKeySessionKind / isApiKeySession / the assert helpers`, () => {
  const db = createFakeDb({
    apikeys: [
      { id: `key-agent`, referenceId: `actor`, metadata: JSON.stringify({ kind: `agent` }) },
      { id: `key-person`, referenceId: `actor`, metadata: null },
    ],
  })
  const session = (id: string | undefined) =>
    ({ user: { id: `actor` }, session: id ? { id } : undefined }) as never

  it(`tells a key session (either kind) from a real one`, async () => {
    expect(await apiKeySessionKind(db, session(`key-agent`))).toBe(`agent`)
    expect(await apiKeySessionKind(db, session(`key-person`))).toBe(`personal`)
    expect(await apiKeySessionKind(db, session(`sess-1`))).toBeNull()
    expect(await isApiKeySession(db, session(`key-person`))).toBe(true)
    expect(await isApiKeySession(db, session(`sess-1`))).toBe(false)
  })

  it(`assertNotApiKeySession refuses ANY key, assertNotAgentApiKeySession only the agent's`, async () => {
    await expect(assertNotApiKeySession(db, session(`key-person`))).rejects.toMatchObject({
      code: `UNAUTHORIZED`,
    })
    await expect(assertNotApiKeySession(db, session(`key-agent`))).rejects.toMatchObject({
      code: `UNAUTHORIZED`,
    })
    await expect(assertNotApiKeySession(db, session(`sess-1`))).resolves.toBeUndefined()

    await expect(
      assertNotAgentApiKeySession(db, session(`key-agent`), `nope`)
    ).rejects.toMatchObject({ code: `FORBIDDEN`, message: `nope` })
    await expect(assertNotAgentApiKeySession(db, session(`key-person`), `nope`)).resolves.toBeUndefined()
    await expect(assertNotAgentApiKeySession(db, session(`sess-1`), `nope`)).resolves.toBeUndefined()
  })
})

describe(`#EXP-2864: a key is told from a sign-in`, () => {
  const db = createFakeDb({ apikeys: [{ id: `key-1`, referenceId: `actor`, metadata: null }] })
  const session = (id: string, token: string) => ({ user: { id: `actor` }, session: { id, token } }) as never

  it(`by the token or by the row`, async () => {
    expect(isApiKeyToken(`expu_abc`)).toBe(true)
    for (const token of [`abcDEF123`, `expi_abc`, `xexpu_abc`, ``, undefined, 7]) expect(isApiKeyToken(token)).toBe(false)
    expect(await isApiKeySession(db, session(`other`, `expu_abc`))).toBe(true)
    expect(await isApiKeySession(db, session(`key-1`, `abc`))).toBe(true)
    expect(await isApiKeySession(db, session(`sess-1`, `abc`))).toBe(false)
  })

  it(`#EXP-2888: a sign-in credential is no key of any kind`, () => {
    const of = (kind: string | null, headers: Record<string, string>) => isSignInCredential(kind, new Headers(headers))
    expect(of(null, {})).toBe(true)
    expect(of(null, { authorization: `Bearer sess_abc` })).toBe(true)
    // An unscoped personal or agent key reaches tRPC with a session: never a sign-in.
    expect(of(`personal`, { authorization: `Bearer expu_abc` })).toBe(false)
    expect(of(`agent`, { "x-api-key": `expu_abc` })).toBe(false)
    expect(of(`space`, { authorization: `Bearer expu_abc` })).toBe(false)
    // A key whose row names no kind is still a key.
    expect(of(null, { authorization: `Bearer expu_abc` })).toBe(false)
    expect(of(null, { "x-api-key": `anything` })).toBe(false)
  })

  it(`presentedApiKey reads both headers, never a session token`, () => {
    const of = (headers: Record<string, string>) => presentedApiKey(new Headers(headers))
    expect(of({ "x-api-key": `expu_abc` })).toBe(`expu_abc`)
    expect(of({ authorization: `Bearer expu_abc` })).toBe(`expu_abc`)
    expect(of({ authorization: `bearer  EXPU_abc` })).toBe(`EXPU_abc`)
    expect(of({ authorization: `Bearer sess_abc` })).toBeNull()
    expect(of({ authorization: `Bearer %zz` })).toBeNull()
    expect(of({ authorization: `Basic expu_abc` })).toBeNull()
    expect(of({})).toBeNull()
    expect(of({ "x-api-key": ` `, authorization: `Bearer expu_abc` })).toBe(`expu_abc`)
    expect(of({ "x-api-key": ``, authorization: `Bearer sess_abc` })).toBeNull()
    expect(of({ "x-api-key": `expu_abc`, authorization: `Bearer sess_abc` })).toBe(`expu_abc`)
    expect(presentedApiKey(undefined)).toBeNull()
  })

  it(`a request carries one API key`, () => {
    const two = (headers: Record<string, string>) => presentsTwoApiKeys(new Headers(headers))
    expect(two({ "x-api-key": `expu_abc`, authorization: `Bearer expu_def` })).toBe(true)
    expect(two({ "x-api-key": `expu_abc`, authorization: `Bearer expu_abc` })).toBe(false)
    expect(two({ "x-api-key": `expu_abc`, authorization: `Bearer sess_abc` })).toBe(false)
    expect(two({ "x-api-key": ``, authorization: `Bearer expu_def` })).toBe(false)
    expect(two({ "x-api-key": `expu_abc` })).toBe(false)
    expect(presentsTwoApiKeys(undefined)).toBe(false)
  })

  it(`assertSignedIn passes a sign-in and answers a key FORBIDDEN`, async () => {
    await expect(assertSignedIn(db, session(`sess-1`, `abc`), `x`)).resolves.toBeUndefined()
    await expect(assertSignedIn(db, session(`key-1`, `expu_abc`), `x`)).rejects.toMatchObject({ code: `FORBIDDEN` })
  })
})

describe(`#EXP-2161 member space keys`, () => {
  const spaceId = `0b7cb8b0-3a0d-4f0c-9a57-0d7f0b8a1c11`
  const nothing = { allTeams: false, teamIds: [], boardIds: [] }

  it(`reads the space's own key and the agent keys minted through it`, () => {
    expect(parseApiKeyMetadata(JSON.stringify({ kind: `space`, spaceId }))).toEqual({ kind: `space`, scope: null, spaceId })
    expect(parseApiKeyMetadata(JSON.stringify({ kind: `agent`, spaceId }))).toEqual({ kind: `agent`, scope: null, spaceId })
    expect(parseApiKeyMetadata(JSON.stringify({ kind: `agent`, sessionId: spaceId, spaceId }))).toEqual({ kind: `agent`, scope: null, sessionId: spaceId, spaceId })
  })

  it(`a malformed or missing space grants nothing`, () => {
    for (const metadata of [
      { kind: `space` },
      { kind: `space`, spaceId: `nope` },
      { kind: `space`, spaceId: 7 },
      { kind: `agent`, spaceId: `nope` },
      { kind: `personal`, spaceId },
      { spaceId },
    ]) {
      expect(parseApiKeyMetadata(JSON.stringify(metadata)).scope).toEqual(nothing)
      expect(parseApiKeyMetadata(JSON.stringify(metadata)).spaceId ?? null).toBeNull()
    }
  })
})
