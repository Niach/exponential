// @vitest-environment node
// better-auth 1.7: the sign-in surface against the REAL migrated Postgres and
// the PRODUCTION auth config (lib/auth/index.ts), driven over HTTP through the
// /api/auth route (its 1.6 aliases and the MCP authorize guard included):
// email + password sign-in and the bearer token, session refresh, a passkey
// registered and used by a software authenticator, MCP OAuth end to end
// (dynamic registration, login bounce, consent, code, refresh, revocation),
// the 1.6 rows migration 0267 carries over (hashed tokens, sealed secrets),
// and generic OIDC sign-in on the web and through the native handoff against
// mock identity providers that only know the 1.6 callback URI (one without
// PKCE, one advertising S256 whose token endpoint checks the verifier).
import { afterAll, beforeAll, describe, expect, it, vi } from "vitest"
import { createServer, type Server } from "node:http"
import { createHash, generateKeyPairSync, randomBytes, sign as signData, type KeyObject } from "node:crypto"
import { readFileSync } from "node:fs"
import { dirname, join } from "node:path"
import { fileURLToPath } from "node:url"
import { SignJWT, exportJWK, generateKeyPair } from "jose"
import { probeRealDb } from "@/test/real-db"

const BASE = `http://localhost:3000`
const REDIRECT = `http://127.0.0.1:53682/callback`
const id8 = () => crypto.randomUUID().slice(0, 8)
const b64url = (b: Buffer | Uint8Array | string) => Buffer.from(b).toString(`base64url`)
const sha256 = (b: Buffer | string) => createHash(`sha256`).update(b).digest()

// ── The mock OIDC providers (started before the auth config reads its env) ──
// `mockidp` predates PKCE (no code_challenge_methods_supported) and refuses a
// stray code_verifier; `pkceidp` advertises S256 and checks the verifier
// against the authorize request's challenge, like a real IdP.
async function mockIdp(providerId: string, opts: { s256: boolean }) {
  const { privateKey, publicKey } = await generateKeyPair(`RS256`)
  const jwk = { ...(await exportJWK(publicKey)), kid: `k1`, alg: `RS256`, use: `sig` }
  const seen = {
    redirectUris: [] as string[],
    verifiers: [] as (string | null)[],
    nonce: null as string | null,
    challenge: null as string | null,
  }
  const profile = { sub: `idp-${id8()}`, email: `oidc-${id8()}@${providerId}.test`, name: `Ida Provider` }
  /** What it says about the address. */
  const says: { email_verified?: unknown } = { email_verified: true }
  const server: Server = createServer(async (req, res) => {
    const url = new URL(req.url ?? `/`, `http://127.0.0.1`)
    const json = (body: unknown, status = 200) => {
      res.writeHead(status, { "content-type": `application/json` })
      res.end(JSON.stringify(body))
    }
    if (url.pathname === `/.well-known/openid-configuration`) {
      return json({
        issuer: origin,
        authorization_endpoint: `${origin}/authorize`,
        token_endpoint: `${origin}/token`,
        userinfo_endpoint: `${origin}/userinfo`,
        jwks_uri: `${origin}/jwks`,
        response_types_supported: [`code`],
        subject_types_supported: [`public`],
        id_token_signing_alg_values_supported: [`RS256`],
        ...(opts.s256 ? { code_challenge_methods_supported: [`S256`] } : {}),
      })
    }
    if (url.pathname === `/jwks`) return json({ keys: [jwk] })
    if (url.pathname === `/userinfo`) return json({ ...profile, ...says })
    if (url.pathname === `/token`) {
      let body = ``
      for await (const chunk of req) body += chunk
      const form = new URLSearchParams(body)
      seen.redirectUris.push(form.get(`redirect_uri`) ?? ``)
      const verifier = form.get(`code_verifier`)
      seen.verifiers.push(verifier)
      // A real IdP refuses any callback but the registered (1.6) one.
      if (form.get(`redirect_uri`) !== `${BASE}/api/auth/oauth2/callback/${providerId}`) {
        return json({ error: `invalid_grant`, error_description: `redirect_uri mismatch` }, 400)
      }
      // PKCE (RFC 7636): the verifier must hash to the authorize request's
      // challenge (the test hands it over); no challenge, no verifier.
      if (seen.challenge ? !verifier || b64url(sha256(verifier)) !== seen.challenge : verifier !== null) {
        return json({ error: `invalid_grant`, error_description: `PKCE mismatch` }, 400)
      }
      // A real IdP echoes the authorize request's nonce (the test hands it over).
      const idToken = await new SignJWT({ email: profile.email, ...says, name: profile.name, ...(seen.nonce ? { nonce: seen.nonce } : {}) })
        .setProtectedHeader({ alg: `RS256`, kid: `k1` })
        .setIssuer(origin)
        .setSubject(profile.sub)
        .setAudience(`mock-client`)
        .setIssuedAt()
        .setExpirationTime(`5m`)
        .sign(privateKey)
      return json({ access_token: `idp-at`, token_type: `Bearer`, expires_in: 300, id_token: idToken })
    }
    res.writeHead(404).end()
  })
  await new Promise<void>((resolve) => server.listen(0, `127.0.0.1`, resolve))
  const origin = `http://127.0.0.1:${(server.address() as { port: number }).port}`
  return { providerId, server, origin, seen, profile, says }
}
const idp = await mockIdp(`mockidp`, { s256: false })
const pkceIdp = await mockIdp(`pkceidp`, { s256: true })
const trustedIdp = await mockIdp(`trustedidp`, { s256: true })

process.env.BETTER_AUTH_URL = BASE
process.env.BETTER_AUTH_SECRET ||= `real-db-auth-flows-secret-0123456789abcdef`
process.env.AUTH_RATE_LIMIT_ENABLED = `false`
process.env.AUTH_SIGNUP_ENABLED = `true`
process.env.OIDC_PROVIDERS = JSON.stringify([
  { id: `mockidp`, name: `Mock IdP`, clientId: `mock-client`, clientSecret: `mock-secret`, discoveryUrl: `${idp.origin}/.well-known/openid-configuration` },
  { id: `pkceidp`, name: `PKCE IdP`, clientId: `mock-client`, clientSecret: `mock-secret`, discoveryUrl: `${pkceIdp.origin}/.well-known/openid-configuration` },
  { id: `trustedidp`, name: `Trusted IdP`, clientId: `mock-client`, clientSecret: `mock-secret`, discoveryUrl: `${trustedIdp.origin}/.well-known/openid-configuration`, trustEmail: true },
])

const ready = await probeRealDb(`
  SELECT EXISTS (SELECT 1 FROM information_schema.tables WHERE table_name = 'oauth2_clients') AS ok
`)
if (!ready.ok) console.info(`[auth-flows.real-db] skipped: ${ready.reason}`)

// #NEW-141: the metadata documents, in place of the internet (Claude Code's
// own document, on a test host).
const CIMD_CLIENT = `https://client.example/oauth/claude-code-client-metadata`
const cimdFetches: string[] = []
// #EXP-1153: ChatGPT's document: it prefers the signed method and lists `none`;
// and the same client without that list.
const CHATGPT_CLIENT = `https://chat.example/oauth/abc/client.json`
const SIGNED_ONLY_CLIENT = `https://chat.example/oauth/signed/client.json`
const CHATGPT_CALLBACK = `https://chat.example/connector/callback`
const CHATGPT_JWKS = `https://chat.example/oauth/jwks.json`
const chatgptKeys = await generateKeyPair(`RS256`)
const chatgptDocument = (clientId: string, methods?: string[]) => ({
  client_id: clientId,
  client_name: `ChatGPT`,
  redirect_uris: [CHATGPT_CALLBACK, `http://127.0.0.1/callback`],
  grant_types: [`authorization_code`, `refresh_token`],
  response_types: [`code`],
  token_endpoint_auth_method: `private_key_jwt`,
  ...(methods ? { token_endpoint_auth_methods_supported: methods } : {}),
  jwks_uri: CHATGPT_JWKS,
})
vi.mock(`./client-metadata-fetch`, () => ({
  clientMetadataFetch: () => async (input: string | URL) => {
    const url = String(input)
    if (url === CHATGPT_CLIENT) return Response.json(chatgptDocument(url, [`none`, `private_key_jwt`]))
    if (url === SIGNED_ONLY_CLIENT) return Response.json(chatgptDocument(url))
    if (url === CHATGPT_JWKS) return Response.json({ keys: [{ ...(await exportJWK(chatgptKeys.publicKey)), kid: `c1`, alg: `RS256`, use: `sig` }] })
    if (url !== CIMD_CLIENT) return new Response(`not found`, { status: 404 })
    cimdFetches.push(url)
    return Response.json({
      client_id: CIMD_CLIENT,
      client_name: `Claude Code`,
      client_uri: `https://client.example`,
      redirect_uris: [`http://localhost/callback`, `http://127.0.0.1/callback`],
      grant_types: [`authorization_code`, `refresh_token`],
      response_types: [`code`],
      token_endpoint_auth_method: `none`,
    })
  },
}))

const { db } = await import(`@/db/connection`)
const { sql } = await import(`drizzle-orm`)
const { auth } = await import(`@/lib/auth`)
const { Route: AuthRoute } = await import(`@/routes/api/auth/$`)
const { Route: MobileStart } = await import(`@/routes/api/mobile-oauth-start`)
const { Route: MobileReturn } = await import(`@/routes/api/mobile-oauth-return`)
const { mcpGrantsRouter } = await import(`@/lib/trpc/mcp-grants`)
const { authorizationServerMetadata } = await import(`@/lib/auth/mcp-metadata`)
const { resolveMcpTokenAccess } = await import(`@/lib/emcp/scope`)
const { revokeSignIn } = await import(`@/lib/emcp/revoke`)
const { oauthResumeUrlFor } = await import(`./oauth-resume`)
const { UNSIGNED_REFRESH } = await import(`./metadata-client-auth`)
const { hashOAuthToken } = await import(`./oauth-token-hash`)
const { fillLegacyMcpClientSecrets, sealerFor } = await import(`./legacy-mcp-oauth`)

type Handler = (ctx: { request: Request }) => Promise<Response>
const handlers = (route: unknown) => (route as { options: { server: { handlers: { GET: Handler; POST?: Handler } } } }).options.server.handlers

/** A browser's cookie store, enough for Better Auth's cookies. */
class Jar {
  private readonly cookies = new Map<string, string>()
  take(res: Response): Response {
    for (const line of res.headers.getSetCookie()) {
      const [pair] = line.split(`;`)
      const at = pair!.indexOf(`=`)
      const name = pair!.slice(0, at).trim()
      const value = pair!.slice(at + 1)
      if (!value || /max-age=0/i.test(line)) this.cookies.delete(name)
      else this.cookies.set(name, value)
    }
    return res
  }
  drop(name: string) {
    this.cookies.delete(name)
  }
  get header() {
    return [...this.cookies].map(([k, v]) => `${k}=${v}`).join(`; `)
  }
}

async function call(
  method: `GET` | `POST`,
  path: string,
  opts: { jar?: Jar; json?: unknown; form?: Record<string, string>; headers?: Record<string, string>; route?: unknown } = {}
): Promise<Response> {
  const headers = new Headers({ origin: BASE, ...opts.headers })
  if (opts.jar?.header) headers.set(`cookie`, opts.jar.header)
  let body: string | undefined
  if (opts.json !== undefined) {
    headers.set(`content-type`, `application/json`)
    body = JSON.stringify(opts.json)
  } else if (opts.form) {
    headers.set(`content-type`, `application/x-www-form-urlencoded`)
    body = new URLSearchParams(opts.form).toString()
  }
  const request = new Request(new URL(path, BASE), { method, headers, body, redirect: `manual` })
  const h = handlers(opts.route ?? AuthRoute)
  const res = await (method === `GET` ? h.GET : h.POST!)({ request })
  opts.jar?.take(res)
  return res
}

const made = { emails: [] as string[], clients: [] as string[], teams: [] as string[] }

async function signedUp(): Promise<{ jar: Jar; email: string; password: string; userId: string; token: string }> {
  const email = `flows-${id8()}@auth-flows.test`
  const password = `pw-${randomBytes(9).toString(`hex`)}`
  made.emails.push(email)
  const jar = new Jar()
  const res = await call(`POST`, `/api/auth/sign-up/email`, { jar, json: { email, password, name: `Flow Tester` } })
  expect(res.status).toBe(200)
  const body = (await res.json()) as { user: { id: string }; token: string }
  return { jar, email, password, userId: body.user.id, token: body.token }
}

async function sessionOf(jar: Jar): Promise<{ user: { id: string; email: string } } | null> {
  const res = await call(`GET`, `/api/auth/get-session`, { jar })
  return (await res.json()) as { user: { id: string; email: string } } | null
}

afterAll(async () => {
  idp.server.close()
  pkceIdp.server.close()
  trustedIdp.server.close()
  if (!ready.ok) return
  for (const email of [...made.emails, idp.profile.email, pkceIdp.profile.email]) {
    await db.execute(sql`DELETE FROM users WHERE email = ${email}`)
  }
  for (const id of made.teams) await db.execute(sql`DELETE FROM teams WHERE id = ${id}`)
  for (const clientId of made.clients) {
    await db.execute(sql`DELETE FROM oauth2_clients WHERE client_id = ${clientId}`)
    await db.execute(sql`DELETE FROM oauth_applications WHERE client_id = ${clientId}`)
  }
})

describe.skipIf(!ready.ok)(`sign-in and sessions (better-auth 1.7, production config)`, () => {
  it(`signs up, signs in with the password, refuses a wrong one, and honours the bearer token`, async () => {
    const { email, password, userId } = await signedUp()
    const jar = new Jar()
    const ok = await call(`POST`, `/api/auth/sign-in/email`, { jar, json: { email, password } })
    expect(ok.status).toBe(200)
    expect((await sessionOf(jar))?.user.id).toBe(userId)
    const bearer = ok.headers.get(`set-auth-token`)
    expect(bearer).toBeTruthy()
    const viaBearer = await call(`GET`, `/api/auth/get-session`, { headers: { authorization: `Bearer ${bearer}` } })
    expect(((await viaBearer.json()) as { user: { id: string } }).user.id).toBe(userId)
    const wrong = await call(`POST`, `/api/auth/sign-in/email`, { json: { email, password: `${password}x` } })
    expect(wrong.status).toBe(401)
  })

  it(`refreshes a session older than updateAge and ends an expired one`, async () => {
    const { jar, userId } = await signedUp()
    // Past the 1-day updateAge, one day left: the next read slides it to 60 days.
    await db.execute(sql`
      UPDATE auth_sessions SET expires_at = now() + interval '1 day', updated_at = now() - interval '2 days'
      WHERE user_id = ${userId}
    `)
    jar.drop(`better-auth.session_data`) // the 5-minute cookie cache would answer instead
    expect((await sessionOf(jar))?.user.id).toBe(userId)
    const { rows } = await db.execute<{ days: number }>(sql`
      SELECT extract(epoch FROM expires_at - now()) / 86400 AS days FROM auth_sessions WHERE user_id = ${userId}
    `)
    expect(Number(rows[0]!.days)).toBeGreaterThan(59)
    await db.execute(sql`UPDATE auth_sessions SET expires_at = now() - interval '1 minute' WHERE user_id = ${userId}`)
    jar.drop(`better-auth.session_data`)
    expect(await sessionOf(jar)).toBeNull()
  })

  it(`registers a passkey and signs in with it`, async () => {
    const { jar, email } = await signedUp()
    const authenticator = softwareAuthenticator()
    const optionsRes = await call(`GET`, `/api/auth/passkey/generate-register-options`, { jar })
    expect(optionsRes.status).toBe(200)
    const options = (await optionsRes.json()) as { challenge: string; rp: { id: string }; user: { id: string } }
    expect(options.rp.id).toBe(`localhost`)
    const registered = await call(`POST`, `/api/auth/passkey/verify-registration`, {
      jar,
      json: { response: authenticator.register(options.challenge), name: `Test key` },
    })
    expect(registered.status).toBe(200)

    const fresh = new Jar()
    const authOptionsRes = await call(`GET`, `/api/auth/passkey/generate-authenticate-options`, { jar: fresh })
    expect(authOptionsRes.status).toBe(200)
    const authOptions = (await authOptionsRes.json()) as { challenge: string }
    const signedIn = await call(`POST`, `/api/auth/passkey/verify-authentication`, {
      jar: fresh,
      json: { response: authenticator.assert(authOptions.challenge, options.user.id) },
    })
    expect(signedIn.status).toBe(200)
    expect((await sessionOf(fresh))?.user.email).toBe(email)
  })
})

describe.skipIf(!ready.ok)(`MCP OAuth (oauth-provider, the 1.6 paths aliased)`, () => {
  const pkce = () => {
    const verifier = b64url(randomBytes(32))
    return { verifier, challenge: b64url(sha256(verifier)) }
  }

  async function register(): Promise<string> {
    const res = await call(`POST`, `/api/auth/mcp/register`, {
      json: {
        client_name: `Claude Code`,
        redirect_uris: [REDIRECT],
        grant_types: [`authorization_code`, `refresh_token`],
        response_types: [`code`],
        token_endpoint_auth_method: `none`,
      },
    })
    expect(res.status).toBeLessThan(300)
    const { client_id } = (await res.json()) as { client_id: string }
    made.clients.push(client_id)
    return client_id
  }

  /** Authorize → login bounce → resume → consent; returns the consent URL. */
  async function toConsent(jar: Jar, clientId: string, challenge: string, resource = `${BASE}/api/mcp`, redirect = REDIRECT): Promise<URL> {
    const query = new URLSearchParams({
      response_type: `code`,
      client_id: clientId,
      redirect_uri: redirect,
      state: `st-1`,
      code_challenge: challenge,
      code_challenge_method: `S256`,
      scope: `openid profile email offline_access`,
      resource,
    })
    const bounce = await call(`GET`, `/api/auth/mcp/authorize?${query}`)
    expect(bounce.status).toBe(302)
    const login = new URL(bounce.headers.get(`location`)!, BASE)
    expect(login.pathname).toBe(`/auth/login`)
    expect(login.searchParams.get(`sig`)).toBeTruthy()
    const resume = oauthResumeUrlFor(login.search)!
    const consent = await call(`GET`, resume, { jar })
    expect(consent.status).toBe(302)
    const consentUrl = new URL(consent.headers.get(`location`)!, BASE)
    expect(consentUrl.pathname).toBe(`/auth/consent`)
    return consentUrl
  }

  async function consentAs(jar: Jar, consentUrl: URL, clientId: string, limits: { allTeams?: boolean; teamIds?: string[]; boardIds?: string[] } = { allTeams: true }): Promise<URL> {
    const headers = new Headers({ cookie: jar.header, origin: BASE })
    const session = await auth.api.getSession({ headers })
    const caller = mcpGrantsRouter.createCaller({ session, db, request: new Request(BASE, { headers }) } as never)
    const { redirectURI } = await caller.grantAndConsent({ clientId, oauthQuery: consentUrl.search, accept: true, ...limits })
    return new URL(redirectURI)
  }

  const token = (form: Record<string, string>, path = `/api/auth/mcp/token`, headers?: Record<string, string>) =>
    call(`POST`, path, { form, headers })

  it(`registers, consents, exchanges, refreshes and revokes`, async () => {
    const { jar, userId } = await signedUp()
    const clientId = await register()
    const { verifier, challenge } = pkce()
    const consentUrl = await toConsent(jar, clientId, challenge)
    const callback = await consentAs(jar, consentUrl, clientId)
    expect(callback.origin + callback.pathname).toBe(REDIRECT)
    expect(callback.searchParams.get(`state`)).toBe(`st-1`)

    const exchanged = await token({
      grant_type: `authorization_code`,
      code: callback.searchParams.get(`code`)!,
      redirect_uri: REDIRECT,
      client_id: clientId,
      code_verifier: verifier,
    })
    expect(exchanged.status).toBe(200)
    const first = (await exchanged.json()) as { access_token: string; refresh_token: string; expires_in: number }
    expect(first.refresh_token).toBeTruthy()
    expect(first.expires_in).toBe(60 * 60 * 24)
    // Opaque, and stored only as its hash.
    expect(first.access_token.split(`.`)).toHaveLength(1)
    const stored = await db.execute<{ n: number }>(sql`SELECT count(*)::int AS n FROM oauth2_access_tokens WHERE token = ${first.access_token}`)
    expect(stored.rows[0]!.n).toBe(0)

    const access = await resolveMcpTokenAccess(first.access_token)
    expect(access).toMatchObject({ userId, clientId })
    expect(access!.access.full).toBe(true)

    const refreshed = await token(
      { grant_type: `refresh_token`, refresh_token: first.refresh_token, client_id: clientId },
      `/api/auth/oauth2/token`
    )
    expect(refreshed.status).toBe(200)
    const second = (await refreshed.json()) as { access_token: string; refresh_token: string }
    expect(second.access_token).not.toBe(first.access_token)
    expect(await resolveMcpTokenAccess(second.access_token)).toMatchObject({ userId, clientId })

    expect(await revokeSignIn(db, userId, access!.signInId!)).toBe(true)
    expect(await resolveMcpTokenAccess(second.access_token)).toBeNull()
    const dead = await token({ grant_type: `refresh_token`, refresh_token: second.refresh_token, client_id: clientId })
    expect(dead.ok).toBe(false)
  })

  it(`#NEW-141: signs in a client named by its metadata document (Claude Code's own), from first contact`, async () => {
    const advertised = (await (await authorizationServerMetadata(new Request(`${BASE}/.well-known/oauth-authorization-server`))).json()) as Record<string, unknown>
    expect(advertised.client_id_metadata_document_supported).toBe(true)
    expect(advertised.registration_endpoint).toBeTruthy()

    const { jar, userId } = await signedUp()
    made.clients.push(CIMD_CLIENT)
    const { verifier, challenge } = pkce()
    const consentUrl = await toConsent(jar, CIMD_CLIENT, challenge)
    const headers = new Headers({ cookie: jar.header, origin: BASE })
    const caller = mcpGrantsRouter.createCaller({ session: await auth.api.getSession({ headers }), db, request: new Request(BASE, { headers }) } as never)
    expect(await caller.consentInfo({ clientId: CIMD_CLIENT, redirectUri: consentUrl.searchParams.get(`redirect_uri`)! })).toMatchObject({
      name: `Claude Code`,
      host: `client.example`,
      answersTo: `an app on this device`,
    })
    const callback = await consentAs(jar, consentUrl, CIMD_CLIENT)
    // The loopback callback keeps the port of THIS run (RFC 8252).
    expect(callback.origin + callback.pathname).toBe(REDIRECT)
    const exchanged = await token({ grant_type: `authorization_code`, code: callback.searchParams.get(`code`)!, redirect_uri: REDIRECT, client_id: CIMD_CLIENT, code_verifier: verifier })
    expect(exchanged.status).toBe(200)
    const tokens = (await exchanged.json()) as { access_token: string; refresh_token: string }
    expect(await resolveMcpTokenAccess(tokens.access_token)).toMatchObject({ userId, clientId: CIMD_CLIENT })
    const refreshed = await token({ grant_type: `refresh_token`, refresh_token: tokens.refresh_token, client_id: CIMD_CLIENT })
    expect(refreshed.status).toBe(200)
    // One fetch for the whole flow.
    expect(cimdFetches).toEqual([CIMD_CLIENT])

    // A callback the document does not name is refused, on no redirect.
    const evil = await call(`GET`, `/api/auth/oauth2/authorize?client_id=${encodeURIComponent(CIMD_CLIENT)}&response_type=code&code_challenge=${challenge}&code_challenge_method=S256&redirect_uri=${encodeURIComponent(`https://evil.test/cb`)}`)
    expect(evil.headers.get(`location`) ?? ``).not.toContain(`evil.test/cb?`)
    // A document that is not there registers nothing.
    const missing = `https://client.example/missing.json`
    await call(`GET`, `/api/auth/oauth2/authorize?client_id=${encodeURIComponent(missing)}&response_type=code&redirect_uri=${encodeURIComponent(REDIRECT)}`)
    const rows = await db.execute<{ n: number }>(sql`SELECT count(*)::int AS n FROM oauth2_clients WHERE client_id = ${missing}`)
    expect(rows.rows[0]!.n).toBe(0)
  })

  describe(`sign-ins of one client id`, () => {
    async function world() {
      const { jar, userId } = await signedUp()
      if (!made.clients.includes(CIMD_CLIENT)) made.clients.push(CIMD_CLIENT)
      const team = async (name: string) => {
        const slug = `flows-${id8()}`
        const { rows } = await db.execute<{ id: string }>(sql`INSERT INTO teams (name, slug) VALUES (${name}, ${slug}) RETURNING id`)
        made.teams.push(rows[0]!.id)
        await db.execute(sql`INSERT INTO team_members (team_id, user_id, role) VALUES (${rows[0]!.id}, ${userId}, 'owner')`)
        return rows[0]!.id
      }
      const [core, beta] = [await team(`Core`), await team(`Beta`)]
      const { rows } = await db.execute<{ id: string }>(sql`INSERT INTO boards (team_id, name, slug, prefix) VALUES (${core}, 'Web', ${`web-${id8()}`}, 'WEB') RETURNING id`)
      const signIn = async (limits: Parameters<typeof consentAs>[3]) => {
        const { verifier, challenge } = pkce()
        const callback = await consentAs(jar, await toConsent(jar, CIMD_CLIENT, challenge), CIMD_CLIENT, limits)
        const res = await token({ grant_type: `authorization_code`, code: callback.searchParams.get(`code`)!, redirect_uri: REDIRECT, client_id: CIMD_CLIENT, code_verifier: verifier })
        expect(res.status).toBe(200)
        return (await res.json()) as Tokens
      }
      return { userId, core, beta, web: rows[0]!.id, signIn }
    }
    type Tokens = { access_token: string; refresh_token: string }
    const refresh = (refresh_token: string) => token({ grant_type: `refresh_token`, refresh_token, client_id: CIMD_CLIENT })
    const refreshed = async (tokens: Tokens) => {
      const res = await refresh(tokens.refresh_token)
      expect(res.status).toBe(200)
      return (await res.json()) as Tokens
    }
    const reach = async (tokens: Tokens) => {
      const access = (await resolveMcpTokenAccess(tokens.access_token))?.access
      return access ? { full: access.full, teams: [...access.fullTeamIds], boards: [...access.grantedBoardIds] } : null
    }

    it(`each keeps the limit its own consent chose, through every refresh`, async () => {
      const w = await world()
      let onBoard = await w.signIn({ boardIds: [w.web] })
      let onTeam = await w.signIn({ teamIds: [w.beta] })
      let onAll = await w.signIn({ allTeams: true })
      for (let round = 0; round < 3; round++) {
        expect(await reach(onBoard)).toEqual({ full: false, teams: [], boards: [w.web] })
        expect(await reach(onTeam)).toEqual({ full: false, teams: [w.beta], boards: [] })
        expect(await reach(onAll)).toMatchObject({ full: true })
        ;[onBoard, onTeam, onAll] = [await refreshed(onBoard), await refreshed(onTeam), await refreshed(onAll)]
      }
    })

    it(`revoking one, or the client dropping its own token, leaves the other working`, async () => {
      const w = await world()
      const [first, second, third] = [await w.signIn({ boardIds: [w.web] }), await w.signIn({ teamIds: [w.beta] }), await w.signIn({ allTeams: true })]
      expect(await revokeSignIn(db, w.userId, (await resolveMcpTokenAccess(first.access_token))!.signInId!)).toBe(true)
      expect(await reach(first)).toBeNull()
      expect((await refresh(first.refresh_token)).ok).toBe(false)
      const dropped = await call(`POST`, `/api/auth/oauth2/revoke`, { form: { token: second.refresh_token, token_type_hint: `refresh_token`, client_id: CIMD_CLIENT } })
      expect(dropped.status).toBe(200)
      expect(await reach(second)).toBeNull()
      expect(await reach(await refreshed(third))).toMatchObject({ full: true })
    })

    it.each([`/api/auth/oauth2/token`, `/api/auth/oauth2/revoke`])(`a replayed refresh token at %s ends its own sign-in only`, async (path) => {
      const w = await world()
      const [first, second] = [await w.signIn({ boardIds: [w.web] }), await w.signIn({ teamIds: [w.beta] })]
      const renewed = await refreshed(first)
      // Past the provider's reuse window.
      await db.execute(sql`UPDATE oauth2_refresh_tokens SET rotation_replay_expires_at = now() - interval '1 day' WHERE user_id = ${w.userId} AND revoked IS NOT NULL`)
      const form: Record<string, string> = path.endsWith(`token`) ? { grant_type: `refresh_token`, refresh_token: first.refresh_token } : { token: first.refresh_token, token_type_hint: `refresh_token` }
      await call(`POST`, path, { form: { ...form, client_id: CIMD_CLIENT } })
      expect(await reach(renewed)).toBeNull()
      expect((await refresh(renewed.refresh_token)).ok).toBe(false)
      expect(await reach(second)).toEqual({ full: false, teams: [w.beta], boards: [] })
      expect(await reach(await refreshed(second))).toEqual({ full: false, teams: [w.beta], boards: [] })
    })

    it(`a token whose sign-in is gone answers like an unknown one, and its refresh token ends with it`, async () => {
      const w = await world()
      const tokens = await w.signIn({ allTeams: true })
      await db.execute(sql`DELETE FROM mcp_sign_ins WHERE user_id = ${w.userId}`)
      await db.execute(sql`INSERT INTO mcp_grants (user_id, client_id, kind, all_teams) VALUES (${w.userId}, ${CIMD_CLIENT}, 'builtin', true)`)
      const other = await w.signIn({ boardIds: [w.web] })
      expect(await reach(tokens)).toBeNull()
      // No endless 401 + refresh: the client has to sign in again.
      const res = await refresh(tokens.refresh_token)
      expect([res.status, ((await res.json()) as { error: string }).error]).toEqual([400, `invalid_grant`])
      expect(await reach(await refreshed(other))).toEqual({ full: false, teams: [], boards: [w.web] })
    })
  })

  describe(`#EXP-1153: a metadata client that prefers a signature`, () => {
    async function codeFor(clientId: string, redirect = CHATGPT_CALLBACK) {
      const { jar, userId } = await signedUp()
      if (!made.clients.includes(clientId)) made.clients.push(clientId)
      const { verifier, challenge } = pkce()
      const callback = await consentAs(jar, await toConsent(jar, clientId, challenge, `${BASE}/api/mcp/plugin`, redirect), clientId)
      return { userId, verifier, form: { grant_type: `authorization_code`, code: callback.searchParams.get(`code`)!, redirect_uri: redirect, client_id: clientId } }
    }
    const assertion = (clientId: string, key = chatgptKeys.privateKey) =>
      new SignJWT({ jti: id8() })
        .setProtectedHeader({ alg: `RS256`, kid: `c1` })
        .setIssuer(clientId)
        .setSubject(clientId)
        .setAudience(`${BASE}/api/auth/oauth2/token`)
        .setIssuedAt()
        .setExpirationTime(`2m`)
        .sign(key)
    const ASSERTION_TYPE = `urn:ietf:params:oauth:client-assertion-type:jwt-bearer`
    const refresh = (refresh_token: string, proof: Record<string, string> = {}) =>
      token({ grant_type: `refresh_token`, refresh_token, client_id: CHATGPT_CLIENT, ...proof })
    const storedMethod = async (clientId: string) =>
      (await db.execute<{ m: string }>(sql`SELECT token_endpoint_auth_method AS m FROM oauth2_clients WHERE client_id = ${clientId}`)).rows[0]!.m

    it(`signs in with none and PKCE when its document lists none, and refreshes`, async () => {
      const { userId, verifier, form } = await codeFor(CHATGPT_CLIENT)
      const exchanged = await token({ ...form, code_verifier: verifier })
      expect(exchanged.status).toBe(200)
      const first = (await exchanged.json()) as { access_token: string; refresh_token: string }
      expect(await resolveMcpTokenAccess(first.access_token)).toMatchObject({ userId, clientId: CHATGPT_CLIENT, resources: [`${BASE}/api/mcp/plugin`] })
      const refreshed = await token({ grant_type: `refresh_token`, refresh_token: first.refresh_token, client_id: CHATGPT_CLIENT })
      expect(refreshed.status).toBe(200)
      const second = (await refreshed.json()) as { refresh_token: string }
      expect((await refresh(second.refresh_token)).status).toBe(200)
      expect(await storedMethod(CHATGPT_CLIENT)).toBe(`private_key_jwt`)
    })

    it(`keeps the refresh token of a signed sign-in behind the signature`, async () => {
      const { verifier, form } = await codeFor(CHATGPT_CLIENT)
      const signed = await token({ ...form, code_verifier: verifier, client_assertion: await assertion(CHATGPT_CLIENT), client_assertion_type: ASSERTION_TYPE })
      expect(signed.status).toBe(200)
      const { refresh_token } = (await signed.json()) as { refresh_token: string }
      expect(refresh_token).not.toContain(UNSIGNED_REFRESH)
      const stolen = await refresh(refresh_token)
      expect([stolen.status, ((await stolen.json()) as { error: string }).error]).toEqual([400, `invalid_client`])
      // The mark can't be added: the whole token is what the row's hash covers.
      const forged = await refresh(`${UNSIGNED_REFRESH}${refresh_token}`)
      expect([forged.status, ((await forged.json()) as { error: string }).error]).toEqual([400, `invalid_grant`])
      const rotated = await refresh(refresh_token, { client_assertion: await assertion(CHATGPT_CLIENT), client_assertion_type: ASSERTION_TYPE })
      expect(rotated.status).toBe(200)
      expect(((await rotated.json()) as { refresh_token: string }).refresh_token).not.toContain(UNSIGNED_REFRESH)
    })

    it(`refuses none for a loopback callback`, async () => {
      const { verifier, form } = await codeFor(CHATGPT_CLIENT, REDIRECT)
      const refused = await token({ ...form, code_verifier: verifier })
      expect([refused.status, ((await refused.json()) as { error: string }).error]).toEqual([400, `invalid_client`])
    })

    it(`never reads a bad proof as none, and never skips PKCE`, async () => {
      const { verifier, form } = await codeFor(CHATGPT_CLIENT)
      const stranger = await generateKeyPair(`RS256`)
      const refused = [
        await token({ ...form, code_verifier: verifier, client_assertion: await assertion(CHATGPT_CLIENT, stranger.privateKey), client_assertion_type: ASSERTION_TYPE }),
        await token({ ...form, code_verifier: verifier, client_assertion: `junk` }),
        await token({ ...form, code_verifier: verifier, client_secret: `guess` }),
        await token({ ...form, code_verifier: verifier }, undefined, { authorization: `Basic ${btoa(`x:y`)}` }),
        await token(form),
      ]
      expect(refused.map((res) => res.ok)).toEqual(refused.map(() => false))
      const wrong = await token({ ...form, code_verifier: pkce().verifier })
      expect(((await wrong.json()) as { error: string }).error).toBe(`invalid_grant`)
    })

    it(`refuses none for a document that does not list it`, async () => {
      const { verifier, form } = await codeFor(SIGNED_ONLY_CLIENT)
      const refused = await token({ ...form, code_verifier: verifier })
      expect(refused.status).toBe(400)
      expect(((await refused.json()) as { error: string }).error).toBe(`invalid_client`)
      const signed = await token({ ...form, code_verifier: verifier, client_assertion: await assertion(SIGNED_ONLY_CLIENT), client_assertion_type: ASSERTION_TYPE })
      expect(signed.status).toBe(200)
    })
  })

  it(`keeps the apps resource on the consent page's signed query`, async () => {
    const { jar } = await signedUp()
    const clientId = await register()
    const consentUrl = await toConsent(jar, clientId, pkce().challenge, `${BASE}/api/mcp/apps`)
    expect(consentUrl.searchParams.get(`resource`)).toBe(`${BASE}/api/mcp/apps`)
  })

  it(`#EXP-1153: holds a token minted for the plugin's resource to the plugin's endpoint`, async () => {
    const { jar } = await signedUp()
    const clientId = await register()
    const { verifier, challenge } = pkce()
    const consentUrl = await toConsent(jar, clientId, challenge, `${BASE}/api/mcp/plugin`)
    const callback = await consentAs(jar, consentUrl, clientId)
    const exchanged = await token({ grant_type: `authorization_code`, code: callback.searchParams.get(`code`)!, redirect_uri: REDIRECT, client_id: clientId, code_verifier: verifier })
    expect(exchanged.status).toBe(200)
    const first = (await exchanged.json()) as { access_token: string; refresh_token: string }
    const { authenticateMcpRequest, pluginOnlyToken, PLUGIN_ONLY_TOKEN_MESSAGE } = await import(`@/lib/emcp/gate`)
    expect(pluginOnlyToken((await resolveMcpTokenAccess(first.access_token))!.resources)).toBe(true)
    const at = (path: string, bearer: string) => authenticateMcpRequest(new Request(`${BASE}${path}`, { method: `POST`, headers: { authorization: `Bearer ${bearer}` } }))
    expect(`caller` in (await at(`/api/mcp/plugin`, first.access_token))).toBe(true)
    for (const path of [`/api/mcp`, `/api/mcp/apps`]) {
      const refused = await at(path, first.access_token)
      expect(`response` in refused && refused.response.status).toBe(403)
      expect(`response` in refused && (await refused.response.json())).toEqual({ error: PLUGIN_ONLY_TOKEN_MESSAGE })
    }
    // A refresh keeps it the plugin's.
    const refreshed = await token({ grant_type: `refresh_token`, refresh_token: first.refresh_token, client_id: clientId })
    expect(refreshed.status).toBe(200)
    const second = (await refreshed.json()) as { access_token: string }
    expect(pluginOnlyToken((await resolveMcpTokenAccess(second.access_token))!.resources)).toBe(true)
  })

  it(`#EXP-1153: a sign-in started at the plugin's authorize hop is the plugin's, named resource or not`, async () => {
    const { jar } = await signedUp()
    const clientId = await register()
    const { verifier, challenge } = pkce()
    const { pluginAuthorizeUrl } = await import(`@/lib/emcp/plugin/authorize`)
    const { pluginOnlyToken } = await import(`@/lib/emcp/gate`)
    // The client asks for no resource at all (and once for the full endpoint): the hop pins it.
    for (const named of [null, `${BASE}/api/mcp`]) {
      const query = new URLSearchParams({ response_type: `code`, client_id: clientId, redirect_uri: REDIRECT, state: `st-1`, code_challenge: challenge, code_challenge_method: `S256`, scope: `openid profile email offline_access` })
      if (named) query.set(`resource`, named)
      const forwarded = new URL(pluginAuthorizeUrl(new Request(`${BASE}/api/mcp/plugin/authorize?${query}`), { BETTER_AUTH_URL: BASE } as NodeJS.ProcessEnv))
      const bounce = await call(`GET`, `${forwarded.pathname}${forwarded.search}`)
      expect(bounce.status).toBe(302)
      const login = new URL(bounce.headers.get(`location`)!, BASE)
      const consent = await call(`GET`, oauthResumeUrlFor(login.search)!, { jar })
      const consentUrl = new URL(consent.headers.get(`location`)!, BASE)
      expect(consentUrl.searchParams.get(`resource`)).toBe(`${BASE}/api/mcp/plugin`)
      const callback = await consentAs(jar, consentUrl, clientId)
      const exchanged = await token({ grant_type: `authorization_code`, code: callback.searchParams.get(`code`)!, redirect_uri: REDIRECT, client_id: clientId, code_verifier: verifier })
      expect(exchanged.status).toBe(200)
      const { access_token } = (await exchanged.json()) as { access_token: string }
      expect(pluginOnlyToken((await resolveMcpTokenAccess(access_token))!.resources)).toBe(true)
    }
  })

  it(`refuses an unknown client before the provider sees it`, async () => {
    const res = await call(`GET`, `/api/auth/oauth2/authorize?client_id=nope&response_type=code&redirect_uri=${encodeURIComponent(REDIRECT)}`)
    expect(res.status).toBe(400)
    expect(await res.text()).toContain(`isn't registered here`)
  })

  it(`carries the 1.6 rows over: hashed tokens keep working, a sealed secret refreshes`, async () => {
    const { userId } = await signedUp()
    const pub = `legacy-pub-${id8()}`
    const conf = `legacy-conf-${id8()}`
    made.clients.push(pub, conf)
    const at = `legacy-at-${randomBytes(12).toString(`hex`)}`
    const rt = `legacy-rt-${randomBytes(12).toString(`hex`)}`
    const rt2 = `legacy-rt2-${randomBytes(12).toString(`hex`)}`
    await db.execute(sql`
      INSERT INTO oauth_applications (id, name, client_id, client_secret, redirect_urls, type, disabled, user_id, created_at, updated_at) VALUES
        (${pub}, 'Claude Code', ${pub}, '', ${REDIRECT}, 'public', false, NULL, now(), now()),
        (${conf}, 'Server agent', ${conf}, 'conf-secret', ${REDIRECT}, 'web', false, NULL, now(), now())
    `)
    await db.execute(sql`
      INSERT INTO oauth_access_tokens (id, access_token, refresh_token, access_token_expires_at, refresh_token_expires_at, client_id, user_id, scopes, created_at, updated_at) VALUES
        (${`lat-${id8()}`}, ${at}, ${rt}, now() + interval '1 hour', now() + interval '30 days', ${pub}, ${userId}, 'openid profile email offline_access', now(), now()),
        (${`lat-${id8()}`}, ${`legacy-at2-${id8()}`}, ${rt2}, now() + interval '1 hour', now() + interval '30 days', ${conf}, ${userId}, 'openid offline_access', now(), now())
    `)
    await db.execute(sql`
      INSERT INTO oauth_consents (id, client_id, user_id, scopes, consent_given, created_at, updated_at)
      VALUES (${`lc-${id8()}`}, ${pub}, ${userId}, 'openid profile email offline_access', true, now(), now())
    `)

    // Migration 0267's copy, verbatim (idempotent: ON CONFLICT DO NOTHING).
    for (const statement of legacyCopyStatements()) await db.execute(sql.raw(statement))
    await db.execute(sql`
      INSERT INTO mcp_grants (user_id, client_id, kind, all_teams) VALUES (${userId}, ${pub}, 'builtin', true), (${userId}, ${conf}, 'builtin', true)
    `)
    await adoptGrants(userId)

    const { rows } = await db.execute<{ token: string }>(sql`SELECT token FROM oauth2_refresh_tokens WHERE client_id = ${pub}`)
    expect(rows[0]!.token).toBe(hashOAuthToken(rt))
    expect(await resolveMcpTokenAccess(at)).toMatchObject({ userId, clientId: pub })

    const viaAlias = await token({ grant_type: `refresh_token`, refresh_token: rt, client_id: pub })
    expect(viaAlias.status).toBe(200)
    const renewed = (await viaAlias.json()) as { access_token: string }
    expect(await resolveMcpTokenAccess(renewed.access_token)).toMatchObject({ userId, clientId: pub })

    const ctx = await auth.$context
    const seal = sealerFor(ctx.secretConfig)
    expect(await fillLegacyMcpClientSecrets(db, seal)).toBeGreaterThanOrEqual(1)
    expect(await fillLegacyMcpClientSecrets(db, seal)).toBe(0)
    const basic = (secret: string) => ({ authorization: `Basic ${Buffer.from(`${conf}:${secret}`).toString(`base64`)}` })
    const wrong = await token({ grant_type: `refresh_token`, refresh_token: rt2 }, `/api/auth/mcp/token`, basic(`not-it`))
    expect(wrong.ok).toBe(false)
    const right = await token({ grant_type: `refresh_token`, refresh_token: rt2 }, `/api/auth/mcp/token`, basic(`conf-secret`))
    expect(right.status).toBe(200)
  })
})

describe.skipIf(!ready.ok)(`generic OIDC sign-in (the 1.6 callback URI kept, PKCE when discovery lists S256)`, () => {
  type Idp = typeof idp
  /** Hands the authorize request's nonce + challenge to the mock, as a browser round trip would. */
  function authorized(target: Idp, location: string): URL {
    const authorize = new URL(location)
    expect(authorize.origin).toBe(target.origin)
    expect(authorize.searchParams.get(`redirect_uri`)).toBe(`${BASE}/api/auth/oauth2/callback/${target.providerId}`)
    target.seen.nonce = authorize.searchParams.get(`nonce`)
    target.seen.challenge = authorize.searchParams.get(`code_challenge`)
    return authorize
  }

  function expectPkce(target: Idp, authorize: URL, s256: boolean) {
    if (s256) {
      expect(authorize.searchParams.get(`code_challenge_method`)).toBe(`S256`)
      expect(authorize.searchParams.get(`code_challenge`)).toMatch(/^[A-Za-z0-9_-]{43}$/)
      expect(target.seen.verifiers.at(-1)).toBeTruthy()
    } else {
      expect(authorize.searchParams.get(`code_challenge`)).toBeNull()
      expect(authorize.searchParams.get(`code_challenge_method`)).toBeNull()
      expect(target.seen.verifiers.at(-1)).toBeNull()
    }
  }

  for (const [target, s256] of [[idp, false], [pkceIdp, true]] as const) {
    it(`signs in on the web through the 1.6 callback path (${target.providerId}, PKCE ${s256 ? `on` : `off`})`, async () => {
      const jar = new Jar()
      const start = await call(`POST`, `/api/auth/sign-in/social`, { jar, json: { provider: target.providerId, callbackURL: `/after` } })
      expect(start.status).toBe(200)
      const authorize = authorized(target, ((await start.json()) as { url: string }).url)
      const back = await call(`GET`, `/api/auth/oauth2/callback/${target.providerId}?code=c1&state=${authorize.searchParams.get(`state`)}`, { jar })
      expect(back.status).toBe(302)
      expect(new URL(back.headers.get(`location`)!, BASE).pathname).toBe(`/after`)
      expectPkce(target, authorize, s256)
      expect((await sessionOf(jar))?.user.email).toBe(target.profile.email)
    })

    it(`signs a native in through mobile-oauth-start / -return (${target.providerId}, PKCE ${s256 ? `on` : `off`})`, async () => {
      const jar = new Jar()
      const verifier = b64url(randomBytes(32))
      const challenge = b64url(sha256(verifier))
      const start = await call(`GET`, `/api/mobile-oauth-start?providerId=${target.providerId}&code_challenge=${challenge}&code_challenge_method=S256`, {
        jar,
        route: MobileStart,
      })
      expect(start.status).toBe(302)
      const authorize = authorized(target, start.headers.get(`location`)!)
      // The IdP-side challenge is the server's own, never the native's handoff one.
      expect(authorize.searchParams.get(`code_challenge`)).not.toBe(challenge)
      const back = await call(`GET`, `/api/auth/oauth2/callback/${target.providerId}?code=c2&state=${authorize.searchParams.get(`state`)}`, { jar })
      expect(back.status).toBe(302)
      expectPkce(target, authorize, s256)
      const returnUrl = new URL(back.headers.get(`location`)!, BASE)
      expect(returnUrl.pathname).toBe(`/api/mobile-oauth-return`)
      const handoff = await call(`GET`, `${returnUrl.pathname}${returnUrl.search}`, { jar, route: MobileReturn })
      const location = handoff.headers.get(`location`) ?? (await handoff.text())
      expect(location).toContain(`exponential://oauth-return`)
      expect(location).toContain(`code=`)
      expect(location).not.toContain(`error=`)
    })
  }

  describe(`an account that already has the address`, () => {
    /** An account with a confirmed address; the provider now has it too. */
    async function known(target: Idp) {
      const account = await signedUp()
      await db.execute(sql`UPDATE users SET email_verified = true WHERE id = ${account.userId}`)
      Object.assign(target.profile, { sub: `idp-${id8()}`, email: account.email })
      return account
    }
    async function through(target: Idp, path: string, jar: Jar) {
      const start = await call(`POST`, path, { jar, json: { provider: target.providerId, callbackURL: `/after` } })
      expect(start.status).toBe(200)
      const authorize = authorized(target, ((await start.json()) as { url: string }).url)
      const back = await call(`GET`, `/api/auth/oauth2/callback/${target.providerId}?code=c3&state=${authorize.searchParams.get(`state`)}`, { jar })
      expect(back.status).toBe(302)
      return back.headers.get(`location`)!
    }
    const signIn = async (target: Idp) => {
      const jar = new Jar()
      const location = await through(target, `/api/auth/sign-in/social`, jar)
      return { location, userId: (await sessionOf(jar))?.user.id ?? null }
    }
    const says = (target: Idp, email_verified?: unknown) => {
      delete target.says.email_verified
      if (email_verified !== undefined) target.says.email_verified = email_verified
    }

    it(`is joined when the provider confirms the address, and only then`, async () => {
      const warn = vi.spyOn(console, `warn`).mockImplementation(() => {})
      for (const word of [false, undefined, `false`]) {
        await known(pkceIdp)
        says(pkceIdp, word)
        expect(await signIn(pkceIdp)).toMatchObject({ location: expect.stringContaining(`error=account_not_linked`), userId: null })
        expect(warn.mock.lastCall?.[0]).toContain(`"trustEmail": true in the "pkceidp" entry of OIDC_PROVIDERS`)
        warn.mockClear()
      }
      for (const word of [true, `true`]) {
        const { userId } = await known(pkceIdp)
        says(pkceIdp, word)
        expect((await signIn(pkceIdp)).userId).toBe(userId)
      }
      expect(warn).not.toHaveBeenCalled()
      warn.mockRestore()
    })

    it(`is joined through a provider the admin trusts`, async () => {
      const { userId } = await known(trustedIdp)
      says(trustedIdp, false)
      expect((await signIn(trustedIdp)).userId).toBe(userId)
    })

    it(`links any provider while signed in, and then signs in with it`, async () => {
      const { userId, jar } = await known(pkceIdp)
      says(pkceIdp, false)
      expect(await through(pkceIdp, `/api/auth/link-social`, jar)).not.toContain(`error=`)
      expect((await signIn(pkceIdp)).userId).toBe(userId)
      // For that account only.
      await known(pkceIdp)
      expect((await signIn(pkceIdp)).userId).toBeNull()
    })

    it(`a new address makes a new account either way`, async () => {
      const email = `new-${id8()}@auth-flows.test`
      made.emails.push(email)
      Object.assign(pkceIdp.profile, { sub: `idp-${id8()}`, email })
      says(pkceIdp, false)
      expect((await signIn(pkceIdp)).userId).toBeTruthy()
      // Confirmed only through a provider the admin trusts.
      const other = `new-${id8()}@auth-flows.test`
      made.emails.push(other)
      Object.assign(trustedIdp.profile, { sub: `idp-${id8()}`, email: other })
      says(trustedIdp, false)
      expect((await signIn(trustedIdp)).userId).toBeTruthy()
      const verified = async (address: string) => (await db.execute(sql`SELECT email_verified FROM users WHERE email = ${address}`)) as unknown
      expect(JSON.stringify(await verified(email))).toContain(`"email_verified":false`)
      expect(JSON.stringify(await verified(other))).toContain(`"email_verified":true`)
    })
  })
})

/** What migration 0366 does for a pair with one consent, for `userId` alone
 *  (the whole of it is replayed in mcp-sign-ins-migration.real-db.test.ts). */
async function adoptGrants(userId: string) {
  for (const table of [`oauth2_refresh_tokens`, `oauth2_access_tokens`]) {
    await db.execute(sql`UPDATE ${sql.identifier(table)} t SET authorization_code_id = 'imported-' || g.id FROM mcp_grants g WHERE g.user_id = ${userId} AND t.user_id = g.user_id AND t.client_id = g.client_id`)
  }
  await db.execute(sql`INSERT INTO mcp_sign_ins (user_id, client_id, authorization_code_id, all_teams) SELECT user_id, client_id, 'imported-' || id, all_teams FROM mcp_grants WHERE user_id = ${userId}`)
}

/** Migration 0267's statements that copy the 1.6 clients, consents and tokens. */
function legacyCopyStatements(): string[] {
  const file = join(dirname(fileURLToPath(import.meta.url)), `..`, `..`, `db`, `out`, `0267_mcp_oauth_provider.sql`)
  return readFileSync(file, `utf8`)
    .split(`--> statement-breakpoint`)
    .map((s) => s.replace(/^\s*--.*$/gm, ``).trim())
    .filter((s) => /^INSERT INTO "oauth2_(clients|consents|refresh_tokens|access_tokens)"/.test(s))
}

// ── A software WebAuthn authenticator (ES256, "none" attestation) ──────────

function cbor(value: unknown): Buffer {
  const head = (major: number, n: number) => {
    if (n < 24) return Buffer.from([(major << 5) | n])
    if (n < 256) return Buffer.from([(major << 5) | 24, n])
    if (n < 65536) return Buffer.from([(major << 5) | 25, n >> 8, n & 255])
    const b = Buffer.alloc(5)
    b[0] = (major << 5) | 26
    b.writeUInt32BE(n, 1)
    return b
  }
  if (typeof value === `number`) return value >= 0 ? head(0, value) : head(1, -1 - value)
  if (typeof value === `string`) return Buffer.concat([head(3, Buffer.byteLength(value)), Buffer.from(value)])
  if (value instanceof Uint8Array) return Buffer.concat([head(2, value.length), Buffer.from(value)])
  if (value instanceof Map) {
    return Buffer.concat([head(5, value.size), ...[...value].flatMap(([k, v]) => [cbor(k), cbor(v)])])
  }
  throw new Error(`cbor: unsupported ${typeof value}`)
}

function softwareAuthenticator() {
  const { privateKey, publicKey } = generateKeyPairSync(`ec`, { namedCurve: `P-256` }) as { privateKey: KeyObject; publicKey: KeyObject }
  const jwk = publicKey.export({ format: `jwk` }) as { x: string; y: string }
  const credentialId = randomBytes(16)
  const rpIdHash = sha256(`localhost`)
  const clientData = (type: string, challenge: string) =>
    Buffer.from(JSON.stringify({ type, challenge, origin: BASE, crossOrigin: false }))
  return {
    register(challenge: string) {
      const coseKey = cbor(new Map<number, unknown>([[1, 2], [3, -7], [-1, 1], [-2, Buffer.from(jwk.x, `base64url`)], [-3, Buffer.from(jwk.y, `base64url`)]]))
      const idLength = Buffer.alloc(2)
      idLength.writeUInt16BE(credentialId.length)
      const authData = Buffer.concat([rpIdHash, Buffer.from([0x45]), Buffer.alloc(4), Buffer.alloc(16), idLength, credentialId, coseKey])
      const attestationObject = cbor(new Map<string, unknown>([[`fmt`, `none`], [`attStmt`, new Map()], [`authData`, authData]]))
      return {
        id: b64url(credentialId),
        rawId: b64url(credentialId),
        type: `public-key`,
        authenticatorAttachment: `platform`,
        clientExtensionResults: {},
        response: {
          clientDataJSON: b64url(clientData(`webauthn.create`, challenge)),
          attestationObject: b64url(attestationObject),
          transports: [`internal`],
        },
      }
    },
    assert(challenge: string, userHandle: string) {
      const counter = Buffer.alloc(4)
      counter.writeUInt32BE(1)
      const authData = Buffer.concat([rpIdHash, Buffer.from([0x05]), counter])
      const clientDataJSON = clientData(`webauthn.get`, challenge)
      const signature = signData(`sha256`, Buffer.concat([authData, sha256(clientDataJSON)]), privateKey)
      return {
        id: b64url(credentialId),
        rawId: b64url(credentialId),
        type: `public-key`,
        authenticatorAttachment: `platform`,
        clientExtensionResults: {},
        response: {
          clientDataJSON: b64url(clientDataJSON),
          authenticatorData: b64url(authData),
          signature: b64url(signature),
          userHandle,
        },
      }
    },
  }
}

beforeAll(() => {
  if (ready.ok) expect(process.env.BETTER_AUTH_URL).toBe(BASE)
})
