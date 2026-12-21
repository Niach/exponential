// @vitest-environment node
// #EXP-2870 against the REAL migrated Postgres and the PRODUCTION auth config:
// a sign-in counts while it has its row, on every entry.
import { randomBytes } from "node:crypto"
import { inspect } from "node:util"
import { afterAll, afterEach, describe, expect, it, vi } from "vitest"
import { probeRealDb } from "@/test/real-db"

const BASE = `http://localhost:3000`
process.env.BETTER_AUTH_URL = BASE
process.env.BETTER_AUTH_SECRET ||= `real-db-sign-ins-secret-0123456789`
process.env.AUTH_RATE_LIMIT_ENABLED = `false`
process.env.AUTH_SIGNUP_ENABLED = `true`

const ready = await probeRealDb(`SELECT EXISTS (SELECT 1 FROM information_schema.tables WHERE table_name = 'cli_install_tokens') AS ok`)
if (!ready.ok) console.info(`[sign-outs.real-db] skipped: ${ready.reason}`)

const { db, pool } = await import(`@/db/connection`)
const { sql } = await import(`drizzle-orm`)
const { auth } = await import(`@/lib/auth`)
const { Route: AuthRoute } = await import(`@/routes/api/auth/$`)
const { Route: TrpcRoute } = await import(`@/routes/api/trpc/$`)
const { Route: McpRoute } = await import(`@/routes/api/mcp`)
const { invalidateSessionCache, resolveSession, SessionResolveError } = await import(`./resolve-bearer`)

type Headers_ = Record<string, string>
type Handler = (ctx: { request: Request }) => Promise<Response>
type Handlers = { options: { server: { handlers: { GET: Handler; POST: Handler } } } }
const authRoute = (AuthRoute as unknown as Handlers).options.server.handlers
const trpcRoute = (TrpcRoute as unknown as Handlers).options.server.handlers
const request = (path: string, headers: Headers_, json?: unknown) =>
  new Request(`${BASE}${path}`, {
    method: json === undefined ? `GET` : `POST`,
    headers: { origin: BASE, "content-type": `application/json`, ...headers },
    ...(json === undefined ? {} : { body: JSON.stringify(json) }),
  })
const get = (path: string, headers: Headers_) => authRoute.GET({ request: request(`/api/auth${path}`, headers) })
const post = (path: string, json: unknown, headers: Headers_ = {}) => authRoute.POST({ request: request(`/api/auth${path}`, headers, json) })
const mutate = (name: string, json: unknown, headers: Headers_) => trpcRoute.POST({ request: request(`/api/trpc/${name}`, headers, json) })
const cookiesOf = (res: Response) => res.headers.getSetCookie().map((line) => line.split(`;`)[0]!).join(`; `)
const who = async (headers: Headers_) => (await resolveSession(request(`/api/trpc/x`, headers)))?.user?.id ?? null
const keysOf = async (userId: string) =>
  Number((await db.execute<{ n: string }>(sql`SELECT count(*) AS n FROM apikeys WHERE reference_id = ${userId}`)).rows[0]!.n)
const endSignIn = (token: string) => db.execute(sql`DELETE FROM auth_sessions WHERE token = ${token}`)

const emails: string[] = []
async function signedUp() {
  const email = `outs-${crypto.randomUUID().slice(0, 8)}@sign-ins.test`
  const password = `pw-${randomBytes(9).toString(`hex`)}`
  emails.push(email)
  const res = await post(`/sign-up/email`, { email, password, name: `Out Tester` })
  const body = (await res.json()) as { user: { id: string }; token: string }
  const cookie = cookiesOf(res)
  expect(cookie).toContain(`session_data=`)
  return { email, password, userId: body.user.id, token: body.token, cookie }
}
async function signedInAgain(email: string, password: string) {
  const res = await post(`/sign-in/email`, { email, password })
  return { cookie: cookiesOf(res), token: ((await res.json()) as { token: string }).token }
}

/** The account routes and what gives lasting access refuse at once. */
async function expectEnded(cookie: string, userId: string) {
  const before = await keysOf(userId)
  const session = await get(`/get-session`, { cookie })
  expect(await session.json()).toBeNull()
  expect(cookiesOf(session)).not.toMatch(/session_(token|data)=[^;]/)
  expect((await get(`/list-sessions`, { cookie })).status).toBe(401)
  for (const [path, json] of [[`/update-user`, { name: `Ida` }], [`/api-key/create`, { name: `k` }]] as const) {
    const res = await post(path, json, { cookie })
    expect(res.status, path).toBe(401)
    expect(cookiesOf(res), path).not.toMatch(/session_(token|data)=[^;]/)
  }
  for (const [name, json] of [[`users.mintPersonalApiKey`, { name: `k` }], [`devices.createInstallToken`, undefined]] as const) {
    expect((await mutate(name, json ?? {}, { cookie })).status, name).toBe(401)
  }
  expect(await keysOf(userId)).toBe(before)
}

afterEach(() => {
  vi.useRealTimers()
  vi.restoreAllMocks()
  invalidateSessionCache()
})
afterAll(async () => {
  if (!ready.ok) return
  for (const email of emails) await db.execute(sql`DELETE FROM users WHERE email = ${email}`)
})

describe.skipIf(!ready.ok)(`an ended sign-in`, () => {
  it(`ends at once on the account routes, within 30 s elsewhere`, async () => {
    const { userId, token, cookie } = await signedUp()
    vi.useFakeTimers({ toFake: [`Date`] })
    const start = Date.now()
    invalidateSessionCache()
    expect(await who({ cookie })).toBe(userId)
    await endSignIn(token)
    for (const second of [0, 29]) {
      vi.setSystemTime(start + second * 1000)
      await expectEnded(cookie, userId)
      expect(await who({ cookie }), `${second} s`).toBe(userId)
    }
    vi.setSystemTime(start + 31_000)
    await expectEnded(cookie, userId)
    expect(await who({ cookie })).toBeNull()
  })

  it(`signing out ends the sign-in`, async () => {
    const { userId, cookie } = await signedUp()
    expect((await post(`/sign-out`, {}, { cookie })).status).toBe(200)
    await expectEnded(cookie, userId)
  })

  it(`two tabs share one sign-in: either one's sign-out ends both`, async () => {
    const { userId, cookie } = await signedUp()
    const otherTab = cookiesOf(await post(`/update-user`, { name: `Tab` }, { cookie }))
    const second = cookie.split(`; `).filter((c) => !c.includes(`session_data`)).concat(otherTab.split(`; `).filter((c) => c.includes(`session_data`))).join(`; `)
    expect(await who({ cookie: second })).toBe(userId)
    await post(`/sign-out`, {}, { cookie })
    await expectEnded(second, userId)
  })

  it(`ending one sign-in leaves the person's others`, async () => {
    const { userId, email, password, cookie, token } = await signedUp()
    const other = await signedInAgain(email, password)
    expect((await post(`/revoke-session`, { token }, { cookie: other.cookie })).status).toBe(200)
    await expectEnded(cookie, userId)
    expect((await get(`/list-sessions`, { cookie: other.cookie })).status).toBe(200)
    invalidateSessionCache()
    expect(await who({ cookie })).toBeNull()
    expect(await who({ cookie: other.cookie })).toBe(userId)
  })

  it(`changing the password with "end the others" ends the others`, async () => {
    const { userId, email, password, cookie } = await signedUp()
    const other = await signedInAgain(email, password)
    const changed = await post(`/change-password`, { currentPassword: password, newPassword: `${password}-2`, revokeOtherSessions: true }, { cookie: other.cookie })
    expect(changed.status).toBe(200)
    await expectEnded(cookie, userId)
    await expectEnded(other.cookie, userId)
    expect(cookiesOf(changed)).toContain(`session_token=`)
  })

  it(`changing the password without "end the others" keeps them`, async () => {
    const { email, password, cookie } = await signedUp()
    const other = await signedInAgain(email, password)
    expect((await post(`/change-password`, { currentPassword: password, newPassword: `${password}-2` }, { cookie: other.cookie })).status).toBe(200)
    expect((await get(`/list-sessions`, { cookie })).status).toBe(200)
  })

  it(`a password reset by email ends every sign-in`, async () => {
    const { email, password, userId, cookie } = await signedUp()
    const other = await signedInAgain(email, password)
    const token = randomBytes(12).toString(`hex`)
    await (await auth.$context).internalAdapter.createVerificationValue({ value: userId, identifier: `reset-password:${token}`, expiresAt: new Date(Date.now() + 600_000) })
    expect((await post(`/reset-password`, { newPassword: `${password}-3`, token }, {})).status).toBe(200)
    await expectEnded(cookie, userId)
    await expectEnded(other.cookie, userId)
    invalidateSessionCache()
    expect(await who({ cookie: other.cookie })).toBeNull()
    expect((await signedInAgain(email, `${password}-3`)).cookie).toContain(`session_token=`)
  })

  it(`deleting an account ends its sign-ins`, async () => {
    const { userId, cookie } = await signedUp()
    await db.execute(sql`DELETE FROM users WHERE id = ${userId}`)
    await expectEnded(cookie, userId)
    invalidateSessionCache()
    expect(await who({ cookie })).toBeNull()
  })

  it(`each sign-in is answered for itself`, async () => {
    const [a, b] = [await signedUp(), await signedUp()]
    expect(await who({ cookie: b.cookie })).toBe(b.userId)
    await endSignIn(a.token)
    expect(await who({ cookie: a.cookie })).toBeNull()
    expect(await who({ cookie: b.cookie })).toBe(b.userId)
  })
})

describe.skipIf(!ready.ok)(`the sign-in row's lookup`, () => {
  const signInReads = (spy: { mock: { calls: unknown[][] } }) =>
    spy.mock.calls.filter(([q]) => /from "auth_sessions"/.test(String((q as { text?: string })?.text ?? q))).length

  it(`is one per sign-in and 30 s, and none without a cookie`, async () => {
    const { userId, cookie } = await signedUp()
    invalidateSessionCache()
    const query = vi.spyOn(pool, `query`)
    for (let i = 0; i < 5; i++) expect(await who({ cookie })).toBe(userId)
    expect(signInReads(query)).toBe(1)
    query.mockClear()
    expect(await who({})).toBeNull()
    expect(query).not.toHaveBeenCalled()
  })

  it(`that fails is "try again", with the cookie untouched and logged without the token; the next request works`, async () => {
    const { userId, cookie, token } = await signedUp()
    invalidateSessionCache()
    const logged = vi.spyOn(console, `error`).mockImplementation(() => {})
    const written: string[] = []
    vi.spyOn(process.stderr, `write`).mockImplementation(((chunk: unknown) => (written.push(String(chunk)), true)) as never)
    for (const level of [`warn`, `info`, `log`] as const) vi.spyOn(console, level).mockImplementation((...args) => void written.push(inspect(args, { depth: 9 })))
    const down = () => {
      const fail = () => Promise.reject(new Error(`connection refused`))
      return [vi.spyOn(pool, `query`).mockImplementation(fail as never), vi.spyOn(pool, `connect`).mockImplementation(fail as never)]
    }
    const spies = down()
    await expect(who({ cookie })).rejects.toBeInstanceOf(SessionResolveError)
    const answers: [string, Response][] = [
      [`get-session`, await get(`/get-session`, { cookie })],
      [`list-sessions`, await get(`/list-sessions`, { cookie })],
      [`update-user`, await post(`/update-user`, { name: `Ida` }, { cookie })],
      [`sign-out`, await post(`/sign-out`, {}, { cookie })],
      [`mcp`, await (McpRoute as unknown as Handlers).options.server.handlers.POST({ request: request(`/api/mcp`, { cookie }, { jsonrpc: `2.0`, id: 1, method: `tools/list` }) })],
      [`mintPersonalApiKey`, await mutate(`users.mintPersonalApiKey`, { name: `k` }, { cookie })],
    ]
    for (const [name, res] of answers) {
      expect(res.status, name).toBe(503)
      expect(res.headers.getSetCookie(), name).toEqual([])
    }
    expect(written.length + logged.mock.calls.length).toBeGreaterThan(0)
    expect(written.join(``) + inspect(logged.mock.calls, { depth: 9 })).not.toContain(token)
    for (const spy of spies) spy.mockRestore()
    expect(await who({ cookie })).toBe(userId)
    expect(((await (await get(`/get-session`, { cookie })).json()) as { user: { id: string } }).user.id).toBe(userId)
  })
})
