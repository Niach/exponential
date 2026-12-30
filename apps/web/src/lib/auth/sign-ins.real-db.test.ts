// @vitest-environment node
// #EXP-2864 against the REAL migrated Postgres and the PRODUCTION auth config:
// web, app, CLI and daemon sign-ins work, renew and end; a key reads its identity.
import { createHmac, randomBytes } from "node:crypto"
import { afterAll, describe, expect, it, vi } from "vitest"
import { probeRealDb } from "@/test/real-db"

const BASE = `http://localhost:3000`
process.env.BETTER_AUTH_URL = BASE
process.env.BETTER_AUTH_SECRET ||= `real-db-sign-ins-secret-0123456789`
process.env.AUTH_RATE_LIMIT_ENABLED = `false`
process.env.AUTH_SIGNUP_ENABLED = `true`

const ready = await probeRealDb(`SELECT EXISTS (SELECT 1 FROM information_schema.tables WHERE table_name = 'cli_install_tokens') AS ok`)
if (!ready.ok) console.info(`[sign-ins.real-db] skipped: ${ready.reason}`)

const { db } = await import(`@/db/connection`)
const { sql, eq } = await import(`drizzle-orm`)
const { apikeys } = await import(`@/db/auth-schema`)
const { auth } = await import(`@/lib/auth`)
const { Route: AuthRoute } = await import(`@/routes/api/auth/$`)
const { invalidateSessionCache, resolveMcpCredential, resolveSession } = await import(`./resolve-bearer`)
const { devicesRouter } = await import(`@/lib/trpc/devices`)
const { usersRouter } = await import(`@/lib/trpc/users`)
const { cloudRouter } = await import(`@/lib/trpc/cloud`)
const { API_KEY_NOT_ACCEPTED_MESSAGE } = await import(`./api-key-kind`)
const { mcpGrantsRouter } = await import(`@/lib/trpc/mcp-grants`)
const { redeemInstallTokenRequest } = await import(`./cli-install-token-redeem`)
const { API_KEY_ALLOWED_PATHS } = await import(`./sign-in-methods`)

type Headers_ = Record<string, string>
type Handler = (ctx: { request: Request }) => Promise<Response>
const { GET, POST } = (AuthRoute as unknown as { options: { server: { handlers: { GET: Handler; POST: Handler } } } }).options.server.handlers
const get = (path: string, headers: Headers_) => GET({ request: new Request(`${BASE}/api/auth${path}`, { headers: { origin: BASE, ...headers } }) })
const post = (path: string, json: unknown, headers: Headers_ = {}) =>
  POST({ request: new Request(`${BASE}/api/auth${path}`, { method: `POST`, headers: { origin: BASE, "content-type": `application/json`, ...headers }, body: JSON.stringify(json) }) })
const cookiesOf = (res: Response) => res.headers.getSetCookie().map((line) => line.split(`;`)[0]!).join(`; `)
const who = async (headers: Headers_) => (await resolveSession(new Request(`${BASE}/api/trpc/x`, { headers })))?.user?.id ?? null

const emails: string[] = []
async function signedUp() {
  const email = `keys-${crypto.randomUUID().slice(0, 8)}@sign-ins.test`
  const password = `pw-${randomBytes(9).toString(`hex`)}`
  emails.push(email)
  const res = await post(`/sign-up/email`, { email, password, name: `Key Tester` })
  const body = (await res.json()) as { user: { id: string }; token: string }
  return { email, password, userId: body.user.id, token: body.token, cookie: cookiesOf(res) }
}

const KINDS: Record<string, Record<string, unknown>> = {
  unscoped: { kind: `personal` },
  agent: { kind: `agent` },
  teamScoped: { kind: `personal`, scope: { allTeams: false, teamIds: [crypto.randomUUID()], boardIds: [] } },
  sessionBound: { kind: `agent`, sessionId: crypto.randomUUID() },
}
async function mint(userId: string, metadata: Record<string, unknown>) {
  const { key, id } = await auth.api.createApiKey({ body: { userId, name: `k`, expiresIn: null, metadata } })
  return { key, id }
}

/** The cookies a browser holds for `session`. */
async function cookieFor(session: { id: string; token: string; userId: string }, email: string): Promise<string> {
  const ctx = await auth.$context
  const now = new Date()
  const later = new Date(Date.now() + 3_600_000)
  const mac = (text: string) => createHmac(`sha256`, ctx.secret).update(text)
  const data = {
    session: { ...session, createdAt: now, updatedAt: now, expiresAt: later, ipAddress: null, userAgent: null },
    user: { id: session.userId, email, name: `Key Tester`, emailVerified: false, createdAt: now, updatedAt: now },
    updatedAt: Date.now(),
    version: `1`,
  }
  const expiresAt = Date.now() + 300_000
  const signature = mac(JSON.stringify({ ...data, expiresAt })).digest(`base64url`)
  const cache = Buffer.from(JSON.stringify({ session: data, expiresAt, signature })).toString(`base64url`)
  const { sessionToken, sessionData } = ctx.authCookies
  return `${sessionToken.name}=${encodeURIComponent(`${session.token}.${mac(session.token).digest(`base64`)}`)}; ${sessionData.name}=${cache}`
}

afterAll(async () => {
  if (!ready.ok) return
  for (const email of emails) await db.execute(sql`DELETE FROM users WHERE email = ${email}`)
})

describe.skipIf(!ready.ok)(`an API key on the sign-in routes`, () => {
  const endpoints = Object.values(auth.api as unknown as Record<string, { path?: string; options?: { method?: string | string[] } }>).flatMap((endpoint) =>
    [endpoint.options?.method ?? `GET`].flat().map((method) => ({ method, path: endpoint.path }))
  )

  it.each(Object.keys(KINDS))(`%s: reads its identity, and every other mounted route refuses it without a cookie or token`, async (kind) => {
    const { userId, token } = await signedUp()
    const { key } = await mint(userId, KINDS[kind]!)
    for (const headers of [{ "x-api-key": key }, { authorization: `Bearer ${key}` }] as Headers_[]) {
      const own = await get(`/get-session`, headers)
      expect(((await own.json()) as { user: { id: string } }).user.id).toBe(userId)
      expect(own.headers.getSetCookie()).toEqual([])
    }
    let refused = 0
    for (const { method, path } of endpoints) {
      if (!path || (method !== `GET` && method !== `POST`) || API_KEY_ALLOWED_PATHS.includes(path as never)) continue
      const url = path.replace(/:\w+/g, `x`)
      const res = method === `GET` ? await get(url, { "x-api-key": key }) : await post(url, {}, { "x-api-key": key })
      // 404 = not served over HTTP, 415 = a form-only endpoint before its hooks.
      expect([method, path, [401, 403, 404, 415].includes(res.status)]).toEqual([method, path, true])
      expect(res.headers.getSetCookie()).toEqual([])
      expect(res.headers.get(`set-auth-token`)).toBeNull()
      expect((await res.text()).includes(token)).toBe(false)
      if (res.status === 401 || res.status === 403) refused++
    }
    expect(refused).toBeGreaterThan(40)
  })

  it.each([`/oauth2/authorize`, `/oauth2/token`, `/oauth2/consent`, `/oauth2/revoke`, `/oauth2/introspect`])(`%s refuses a key's form post`, async (path) => {
    const { userId } = await signedUp()
    const { key } = await mint(userId, KINDS.unscoped!)
    const request = new Request(`${BASE}/api/auth${path}`, {
      method: `POST`,
      headers: { origin: BASE, "x-api-key": key, "content-type": `application/x-www-form-urlencoded` },
      body: `client_id=x`,
    })
    const res = await POST({ request })
    expect([401, 403, 415]).toContain(res.status)
    expect(res.headers.getSetCookie()).toEqual([])
  })

  it.each(Object.keys(KINDS))(`%s: a sign-in needs its own row, while the key lives and after it is deleted`, async (kind) => {
    const { userId, email, token } = await signedUp()
    const { key, id } = await mint(userId, KINDS[kind]!)
    // The same cookie shape is good for a sign-in.
    expect(await who({ cookie: await cookieFor({ id: crypto.randomUUID(), token, userId }, email) })).toBe(userId)
    const cookie = await cookieFor({ id, token: key, userId }, email)
    for (const state of [`live`, `deleted`]) {
      if (state === `deleted`) await db.execute(sql`DELETE FROM apikeys WHERE id = ${id}`)
      invalidateSessionCache()
      expect([state, await who({ cookie })]).toEqual([state, null])
      expect((await resolveMcpCredential(new Request(`${BASE}/api/mcp`, { headers: { cookie } }))).session).toBeNull()
      expect(await (await get(`/get-session`, { cookie })).json()).toBeNull()
      const renewed = await post(`/update-user`, { name: `X` }, { cookie })
      expect(renewed.status).toBe(401)
      expect(cookiesOf(renewed)).not.toContain(`session_data=ey`)
      expect((await get(`/passkey/list-user-passkeys`, { cookie })).status).toBe(401)
      // As a bearer beside its own cache cookie, encoded or not.
      const signed = cookie.match(/session_token=([^;]+)/)![1]!
      for (const bearer of [signed, decodeURIComponent(signed), signed.replace(`_`, `%5F`)]) {
        expect((await post(`/update-user`, { name: `X` }, { cookie, authorization: `Bearer ${bearer}` })).status).toBe(403)
      }
    }
  })

  it.each(Object.keys(KINDS))(`%s: mints no install token and answers no consent`, async (kind) => {
    const { userId } = await signedUp()
    const { key } = await mint(userId, KINDS[kind]!)
    const headers = new Headers({ "x-api-key": key })
    const ctx = { session: await auth.api.getSession({ headers }), db, request: new Request(BASE, { headers }) } as never
    await expect(devicesRouter.createCaller(ctx).createInstallToken()).rejects.toMatchObject({ code: `FORBIDDEN` })
    const grants = mcpGrantsRouter.createCaller(ctx)
    await expect(grants.grantAndConsent({ clientId: `x`, oauthQuery: `client_id=x`, accept: true, allTeams: true })).rejects.toMatchObject({ code: `FORBIDDEN` })
    await expect(grants.grantAppsAndConsent({ clientId: `x`, oauthQuery: `client_id=x`, accept: false })).rejects.toMatchObject({ code: `FORBIDDEN` })
  })

  it.each(Object.keys(KINDS))(`%s: reads its own identity`, async (kind) => {
    const { userId } = await signedUp()
    const { key } = await mint(userId, KINDS[kind]!)
    for (const headers of [{ "x-api-key": key }, { authorization: `Bearer ${key}` }] as Headers_[]) {
      expect(((await (await get(`/get-session`, headers)).json()) as { user: { id: string } }).user.id).toBe(userId)
    }
  })

  it(`one key per request: the same one twice is fine, two different ones are nobody`, async () => {
    const { userId } = await signedUp()
    const [a, b] = [await mint(userId, KINDS.unscoped!), await mint(userId, KINDS.agent!)]
    expect(await who({ "x-api-key": a.key, authorization: `Bearer ${a.key}` })).toBe(userId)
    const two = { "x-api-key": a.key, authorization: `Bearer ${b.key}` }
    expect(await who(two)).toBeNull()
    expect((await get(`/get-session`, two)).status).toBe(401)
  })
})

describe.skipIf(!ready.ok)(`what an API key may do on the account`, () => {
  const ctxOf = async (headers: Headers_) => ({ session: await auth.api.getSession({ headers: new Headers(headers) }), db, request: new Request(BASE, { headers }) }) as never
  const codeOf = (promise: Promise<unknown>) =>
    promise.then(() => `ok`, (err: { code?: string; message?: string }) => (err.message === API_KEY_NOT_ACCEPTED_MESSAGE ? `key refused` : (err.code ?? `error`)))

  it(`a key mints agent keys only; a signed-in browser mints personal ones`, async () => {
    const { userId, cookie } = await signedUp()
    const { key } = await mint(userId, KINDS.unscoped!)
    const byKey = usersRouter.createCaller(await ctxOf({ "x-api-key": key }))
    expect(await codeOf(byKey.mintPersonalApiKey({ name: `p` }))).toBe(`key refused`)
    expect(await codeOf(byKey.mintPersonalApiKey({ name: `p`, purpose: `personal` }))).toBe(`key refused`)
    expect(await codeOf(byKey.mintPersonalApiKey({ name: `a`, purpose: `agent` }))).toBe(`ok`)
    expect(await codeOf(usersRouter.createCaller(await ctxOf({ cookie })).mintPersonalApiKey({ name: `p` }))).toBe(`ok`)
  })

  it(`an agent key a key mints goes with that key and carries its expiry`, async () => {
    const { userId, cookie } = await signedUp()
    const { key, id } = await mint(userId, KINDS.unscoped!)
    const expiresAt = new Date(Date.now() + 86_400_000)
    await db.update(apikeys).set({ expiresAt }).where(eq(apikeys.id, id))
    const agent = await usersRouter.createCaller(await ctxOf({ "x-api-key": key })).mintPersonalApiKey({ name: `a`, purpose: `agent` })
    const bySignIn = await usersRouter.createCaller(await ctxOf({ cookie })).mintPersonalApiKey({ name: `a`, purpose: `agent` })
    const rowOf = async (keyId: string) => (await db.select({ by: apikeys.mintedByKeyId, expiresAt: apikeys.expiresAt }).from(apikeys).where(eq(apikeys.id, keyId)))[0]
    expect(await rowOf(agent.id)).toEqual({ by: id, expiresAt })
    expect(await rowOf(bySignIn.id)).toEqual({ by: null, expiresAt: null })
    const userOf = (k: string) => auth.api.getSession({ headers: new Headers({ "x-api-key": k }) }).then((s) => s?.user.id ?? null, () => null)
    expect(await userOf(agent.key)).toBe(userId)
    await db.delete(apikeys).where(eq(apikeys.id, id))
    expect(await rowOf(agent.id)).toBeUndefined()
    expect(await userOf(agent.key)).toBeNull()
    expect(await userOf(bySignIn.key)).toBe(userId)
  })

  it(`a cloud device is made and reset from a signed-in browser or app`, async () => {
    const { userId, cookie } = await signedUp()
    const { key } = await mint(userId, KINDS.unscoped!)
    const byKey = cloudRouter.createCaller(await ctxOf({ "x-api-key": key }))
    expect(await codeOf(byKey.create())).toBe(`key refused`)
    expect(await codeOf(byKey.reset({ id: crypto.randomUUID() }))).toBe(`key refused`)
    expect(await codeOf(cloudRouter.createCaller(await ctxOf({ cookie })).reset({ id: crypto.randomUUID() }))).toBe(`NOT_FOUND`)
  })
})

describe.skipIf(!ready.ok)(`ordinary sign-ins`, () => {
  const age = (userId: string) =>
    db.execute(sql`UPDATE auth_sessions SET expires_at = now() + interval '1 day', updated_at = now() - interval '2 days' WHERE user_id = ${userId}`)
  const daysLeft = async (token: string) =>
    Number((await db.execute<{ days: number }>(sql`SELECT extract(epoch FROM expires_at - now()) / 86400 AS days FROM auth_sessions WHERE token = ${token}`)).rows[0]!.days)

  it(`web: the cookie resolves, renews and signs out`, async () => {
    const { userId, cookie, token } = await signedUp()
    expect(await who({ cookie })).toBe(userId)
    await age(userId)
    const onlyToken = cookie.split(`; `).filter((c) => !c.includes(`session_data`)).join(`; `)
    const renewed = await get(`/get-session`, { cookie: onlyToken })
    expect(cookiesOf(renewed)).toContain(`session_token=`)
    expect(await daysLeft(token)).toBeGreaterThan(59)
    expect((await post(`/sign-out`, {}, { cookie })).status).toBe(200)
  })

  it(`web: a cached cookie of an earlier version counts by its sign-in row only`, async () => {
    const { secret } = await auth.$context
    const earlier = (cookie: string) =>
      cookie.split(`; `).map((pair) => {
        const [name, value] = [pair.slice(0, pair.indexOf(`=`)), pair.slice(pair.indexOf(`=`) + 1)]
        if (!name.endsWith(`session_data`)) return pair
        const { session, expiresAt } = JSON.parse(Buffer.from(decodeURIComponent(value), `base64url`).toString()) as { session: object; expiresAt: number }
        const cached = { ...session, version: `1` }
        const signature = createHmac(`sha256`, secret).update(JSON.stringify({ ...cached, expiresAt })).digest(`base64url`)
        return `${name}=${Buffer.from(JSON.stringify({ session: cached, expiresAt, signature })).toString(`base64url`)}`
      }).join(`; `)

    const { userId, cookie, token } = await signedUp()
    expect(cookie).toContain(`session_data=`)
    const old = earlier(cookie)
    expect(old).not.toBe(cookie)
    expect(await who({ cookie: old })).toBe(userId)
    expect((await get(`/passkey/list-user-passkeys`, { cookie: old })).status).toBe(200)
    expect(cookiesOf(await get(`/get-session`, { cookie: old }))).toContain(`session_data=`)

    await db.execute(sql`DELETE FROM auth_sessions WHERE token = ${token}`)
    expect(await who({ cookie: old })).toBeNull()
    for (const path of [`/passkey/list-user-passkeys`, `/passkey/generate-register-options`]) {
      expect((await get(path, { cookie: old })).status, path).toBe(401)
    }
    for (const [path, json] of [[`/api-key/create`, { name: `k` }], [`/update-user`, { name: `Ida` }]] as const) {
      const res = await post(path, json, { cookie: old })
      expect(res.status, path).toBe(401)
      expect(cookiesOf(res), path).not.toMatch(/session_(token|data)=[^;]/)
    }
  })

  it(`apps: the bearer resolves, renews by any request, updates the name and signs out`, async () => {
    const { userId, token, email, password } = await signedUp()
    const bearer = { authorization: `Bearer ${token}`, "x-client-version": `ios/0.14.159` }
    await age(userId)
    invalidateSessionCache()
    expect(await who(bearer)).toBe(userId)
    expect(await daysLeft(token)).toBeGreaterThan(59)
    expect((await post(`/update-user`, { name: `Ida` }, bearer)).status).toBe(200)
    expect((await post(`/sign-in/email`, { email, password }, { "x-client-version": `android/0.14.183` })).status).toBe(200)
    expect((await post(`/sign-out`, {}, bearer)).status).toBe(200)
  })

  it(`CLI and daemon: the device code and the install token each make a sign-in, logged by ids only`, async () => {
    const { userId, cookie, token } = await signedUp()
    const info = vi.spyOn(console, `info`).mockImplementation(() => {})
    try {
      const code = (await (await post(`/device/code`, { client_id: `exponential-cli` })).json()) as { device_code: string; user_code: string }
      await get(`/device?user_code=${code.user_code}`, { cookie })
      expect((await post(`/device/approve`, { userCode: code.user_code }, { authorization: `Bearer ${token}` })).status).toBe(200)
      const polled = await post(`/device/token`, { grant_type: `urn:ietf:params:oauth:grant-type:device_code`, device_code: code.device_code, client_id: `exponential-cli` })
      const viaCode = ((await polled.json()) as { access_token: string }).access_token
      expect(await who({ authorization: `Bearer ${viaCode}` })).toBe(userId)

      const headers = new Headers({ cookie })
      const devices = devicesRouter.createCaller({ session: await auth.api.getSession({ headers }), db, request: new Request(BASE, { headers }) } as never)
      const install = await devices.createInstallToken()
      const redeemed = await redeemInstallTokenRequest(new Request(`${BASE}/api/cli/install-token/redeem`, { method: `POST`, body: JSON.stringify({ token: install.token }) }))
      const viaInstall = ((await redeemed.json()) as { access_token: string }).access_token
      expect(await who({ authorization: `Bearer ${viaInstall}` })).toBe(userId)

      const lines = info.mock.calls.map(([line]) => String(line)).filter((line) => line.startsWith(`[sign-in] `))
      expect(lines.map((line) => JSON.parse(line.slice(10)) as { kind: string; via?: string; userId: string }).map((e) => [e.kind, e.via ?? null, e.userId])).toEqual([
        [`sign-in`, `device-code`, userId],
        [`install-token-created`, null, userId],
        [`sign-in`, `install-token`, userId],
      ])
      for (const secret of [viaCode, viaInstall, install.token, token]) expect(lines.join(`\n`)).not.toContain(secret)
    } finally {
      info.mockRestore()
    }
  })

  it(`a refused key is logged once by its row id, never by the key`, async () => {
    const { userId } = await signedUp()
    const { key, id } = await mint(userId, KINDS.agent!)
    const info = vi.spyOn(console, `info`).mockImplementation(() => {})
    try {
      await post(`/sign-out`, {}, { "x-api-key": key })
      await post(`/sign-out`, {}, { "x-api-key": key })
      await vi.waitFor(() => expect(info).toHaveBeenCalled())
      const lines = info.mock.calls.map(([line]) => String(line))
      expect(lines).toHaveLength(1)
      expect(JSON.parse(lines[0]!.slice(10))).toMatchObject({ kind: `key-refused`, where: `/sign-out`, userId, keyId: id })
      expect(lines[0]).not.toContain(key)
    } finally {
      info.mockRestore()
    }
  })

  it(`a refused key that no longer exists is logged with no ids`, async () => {
    const { userId } = await signedUp()
    const { key, id } = await mint(userId, KINDS.agent!)
    await db.execute(sql`DELETE FROM apikeys WHERE id = ${id}`)
    const info = vi.spyOn(console, `info`).mockImplementation(() => {})
    try {
      await post(`/sign-out`, {}, { "x-api-key": key })
      await vi.waitFor(() => expect(info).toHaveBeenCalled())
      const lines = info.mock.calls.map(([line]) => String(line))
      expect(lines).toHaveLength(1)
      expect(JSON.parse(lines[0]!.slice(10))).toMatchObject({ kind: `key-refused`, where: `/sign-out`, userId: null, keyId: null })
      expect(lines[0]).not.toContain(key)
    } finally {
      info.mockRestore()
    }
  })
})
