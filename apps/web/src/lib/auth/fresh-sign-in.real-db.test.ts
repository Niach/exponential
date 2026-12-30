// @vitest-environment node
// "Confirm it's you" against the real migrated Postgres and the production
// auth config: adding or changing a way into the account asks for a fresh
// sign-in (lib/auth/fresh-sign-in.ts), a sign-in made from another one is not
// fresh by itself, and the step-up sheet's proof opens the same sign-in.
import { createHmac, randomBytes } from "node:crypto"
import { afterAll, beforeEach, describe, expect, it, vi } from "vitest"
import { probeRealDb } from "@/test/real-db"

const BASE = `http://localhost:3000`
process.env.BETTER_AUTH_URL = BASE
process.env.BETTER_AUTH_SECRET ||= `real-db-fresh-secret-0123456789abcdef`
process.env.AUTH_RATE_LIMIT_ENABLED = `false`
process.env.SMTP_HOST = `127.0.0.1`
process.env.GOOGLE_CLIENT_ID = `test-google`
process.env.GOOGLE_CLIENT_SECRET = `test-google-secret`
process.env.GOOGLE_LOGIN_ENABLED = `true`

const ready = await probeRealDb(`SELECT 1 AS ok`)
if (!ready.ok) console.info(`[fresh-sign-in.real-db] skipped: ${ready.reason}`)

const codes = vi.hoisted(() => ({ current: [] as { to: string; code: string }[], notices: [] as string[] }))
vi.mock(`@/lib/email`, async (original) => {
  const sent = { delivered: true, suppressed: false, provider: `smtp`, messageId: null, subject: `` }
  const take = async (mail: { to: string; code: string }) => (codes.current.push(mail), sent)
  return {
    ...(await original<Record<string, unknown>>()),
    sendSignInCodeEmail: take,
    sendEmailChangeCodeEmail: take,
    sendEmailChangedNoticeEmail: async (mail: { to: string }) => (codes.notices.push(mail.to), sent),
    sendPasswordResetEmail: async () => sent,
  }
})

const { db } = await import(`@/db/connection`)
const { and, eq, like, sql } = await import(`drizzle-orm`)
const { authSessions, users, verifications } = await import(`@/db/auth-schema`)
const { auth } = await import(`@/lib/auth`)
const { startedFlow } = await import(`@/lib/auth/fresh-sign-in`)
const endAccessModule = await import(`./end-access`)
const { runEndAccessRetry } = await import(`./end-access-retry`)
const { usersRouter } = await import(`@/lib/trpc/users`)
const { createInstallToken } = await import(`@/lib/auth/cli-install-token`)
const { redeemInstallTokenRequest } = await import(`@/lib/auth/cli-install-token-redeem`)
const { Route: AuthRoute } = await import(`@/routes/api/auth/$`)

type Handler = (ctx: { request: Request }) => Promise<Response>
const { GET, POST } = (AuthRoute as unknown as { options: { server: { handlers: { GET: Handler; POST: Handler } } } }).options.server.handlers

async function call(method: `GET` | `POST`, path: string, token: string | null, json?: unknown, cookie?: string) {
  const response = await (method === `GET` ? GET : POST)({
    request: new Request(`${BASE}/api/auth${path}`, {
      method,
      headers: {
        origin: BASE,
        ...(json === undefined ? {} : { "content-type": `application/json` }),
        ...(token ? { authorization: `Bearer ${token}` } : {}),
        ...(cookie ? { cookie } : {}),
      },
      body: json === undefined ? undefined : JSON.stringify(json),
    }),
  })
  const text = await response.text()
  return { status: response.status, json: (text.startsWith(`{`) ? JSON.parse(text) : {}) as Record<string, unknown> }
}

async function person() {
  const { internalAdapter } = await auth.$context
  const email = `fresh-${randomBytes(6).toString(`hex`)}@fresh.test`
  const user = await internalAdapter.createUser({ email, name: `Fresh Tester`, emailVerified: true }, { method: `email-otp` })
  const { id, token } = await internalAdapter.createSession(user.id)
  return { userId: user.id, email, signInId: id, token }
}
const age = (signInId: string, hours: number) =>
  db.update(authSessions).set({ createdAt: new Date(Date.now() - hours * 3_600_000) }).where(eq(authSessions.id, signInId))
const emailOf = async (userId: string) => (await db.select({ email: users.email }).from(users).where(eq(users.id, userId)))[0]!.email
const confirm = async (token: string) => {
  expect((await call(`POST`, `/step-up/email/send`, token, {})).status).toBe(200)
  expect((await call(`POST`, `/step-up/email/verify`, token, { code: codes.current.at(-1)!.code })).json).toEqual({ fresh: true })
}
const idOf = async (token: string) => ((await call(`GET`, `/get-session`, token)).json.session as { id: string }).id

const REFUSED = { status: 403, json: { code: `SESSION_NOT_FRESH` } }
/** Every way to add or change a way in, as one account's sign-in meets it. */
async function expectRefusedEverywhere(token: string, newEmail: string) {
  expect(await call(`POST`, `/email-otp/request-email-change`, token, { newEmail })).toMatchObject(REFUSED)
  expect(await call(`POST`, `/email-otp/change-email`, token, { newEmail, otp: `000000` })).toMatchObject(REFUSED)
  expect(await call(`GET`, `/passkey/generate-register-options`, token)).toMatchObject(REFUSED)
  expect(await call(`POST`, `/link-social`, token, { provider: `google`, callbackURL: `/` })).toMatchObject(REFUSED)
}

beforeEach(() => void (codes.current = []))
afterAll(async () => {
  if (ready.ok) await db.execute(sql`DELETE FROM users WHERE email LIKE '%@fresh.test'`)
})

describe.skipIf(!ready.ok)(`a fresh sign-in where a way in is added or changed`, () => {
  it(`a day-old sign-in is asked to confirm, then changes the email; no code was mailed before`, async () => {
    const { userId, email, signInId, token } = await person()
    const newEmail = `new-${email}`
    await age(signInId, 25)
    await expectRefusedEverywhere(token, newEmail)
    expect(codes.current).toEqual([])

    await confirm(token)
    expect(codes.current[0]!.to).toBe(email)
    expect((await call(`POST`, `/email-otp/request-email-change`, token, { newEmail })).status).toBe(200)
    const { to, code } = codes.current.at(-1)!
    expect(to).toBe(newEmail)
    // Between the two steps the sign-in may turn a day old: asked again.
    await age(signInId, 25)
    expect(await call(`POST`, `/email-otp/change-email`, token, { newEmail, otp: code })).toMatchObject(REFUSED)
    expect(await emailOf(userId)).toBe(email)
    await confirm(token)
    expect((await call(`POST`, `/email-otp/change-email`, token, { newEmail, otp: code })).status).toBe(200)
    expect(await emailOf(userId)).toBe(newEmail)
    expect(codes.notices).toEqual([email])
  })

  it(`the sign-in that counts is the one the endpoint acts for: a token before a cookie, a row before a cached cookie`, async () => {
    const [me, other] = [await person(), await person()]
    const context = await auth.$context
    const signed = async (token: string) => {
      const { name } = context.authCookies.sessionToken
      return `${name}=${encodeURIComponent(`${token}.${createHmac(`sha256`, context.secret).update(token).digest(`base64`)}`)}`
    }
    const newEmail = `new-${me.email}`
    const seen = await GET({ request: new Request(`${BASE}/api/auth/get-session`, { headers: { cookie: await signed(me.token) } }) })
    expect(((await seen.clone().json()) as { user: { id: string } }).user.id).toBe(me.userId)
    const cached = [await signed(me.token), ...seen.headers.getSetCookie().map((line) => line.split(`;`)[0]!).filter((c) => c.includes(`session_data`))].join(`; `)
    expect(cached).toContain(`session_data`)
    await age(me.signInId, 25)
    // Someone else's fresh cookie beside my day-old token.
    expect(await call(`POST`, `/email-otp/request-email-change`, me.token, { newEmail }, await signed(other.token))).toMatchObject(REFUSED)
    expect(await call(`POST`, `/link-social`, me.token, { provider: `google`, callbackURL: `/` }, await signed(other.token))).toMatchObject(REFUSED)
    // My own cookie, cached while the sign-in was fresh.
    for (const [method, path, body] of [
      [`POST`, `/email-otp/request-email-change`, { newEmail }],
      [`POST`, `/link-social`, { provider: `google`, callbackURL: `/` }],
      [`GET`, `/passkey/generate-register-options`, undefined],
    ] as const) {
      expect(await call(method, path, null, body, cached), path).toMatchObject(REFUSED)
    }
  })

  it(`a new sign-in changes the email at once; reset links to the old address end, other people's stay`, async () => {
    const [me, other] = [await person(), await person()]
    const link = (userId: string) => and(eq(verifications.value, userId), like(verifications.identifier, `reset-password:%`))
    for (const { userId } of [me, other]) {
      await (await auth.$context).internalAdapter.createVerificationValue({
        identifier: `reset-password:${randomBytes(12).toString(`hex`)}`,
        value: userId,
        expiresAt: new Date(Date.now() + 3_600_000),
      })
    }
    const newEmail = `new-${me.email}`
    expect((await call(`POST`, `/email-otp/request-email-change`, me.token, { newEmail })).status).toBe(200)
    // A wrong code changes nothing.
    const wrong = codes.current.at(-1)!.code === `000000` ? `111111` : `000000`
    expect((await call(`POST`, `/email-otp/change-email`, me.token, { newEmail, otp: wrong })).status).toBe(400)
    expect(await db.select().from(verifications).where(link(me.userId))).toHaveLength(1)
    expect((await call(`POST`, `/email-otp/change-email`, me.token, { newEmail, otp: codes.current.at(-1)!.code })).status).toBe(200)
    expect(await db.select().from(verifications).where(link(me.userId))).toEqual([])
    expect(await db.select().from(verifications).where(link(other.userId))).toHaveLength(1)
  })

  it(`a change of the email ends every other sign-in and key, now or by the retry; a wrong code ends none`, async () => {
    for (const broken of [false, true]) {
      const { userId, email, signInId, token } = await person()
      await (await auth.$context).internalAdapter.createSession(userId)
      await db.execute(sql`INSERT INTO apikeys (id, config_id, reference_id, key, enabled, rate_limit_enabled, request_count, created_at, updated_at) VALUES (${`key-${signInId}`}, 'default', ${userId}, ${signInId}, true, false, 0, now(), now())`)
      const stands = async () =>
        (await db.execute(sql`SELECT (SELECT array_agg(id) FROM auth_sessions WHERE user_id = ${userId}) AS sign_ins, (SELECT count(*)::int FROM apikeys WHERE reference_id = ${userId}) AS keys, (SELECT count(*)::int FROM access_ends WHERE user_id = ${userId} AND due_at IS NOT NULL) AS due`)).rows[0]
      const newEmail = `new-${email}`
      await call(`POST`, `/email-otp/request-email-change`, token, { newEmail })
      const { code } = codes.current.at(-1)!
      expect((await call(`POST`, `/email-otp/change-email`, token, { newEmail, otp: code === `000000` ? `111111` : `000000` })).status).toBe(400)
      expect(await stands()).toMatchObject({ sign_ins: { length: 2 }, keys: 1, due: 0 })
      const spy = broken ? vi.spyOn(endAccessModule, `endAccess`).mockRejectedValue(new Error(`down`)) : null
      expect((await call(`POST`, `/email-otp/change-email`, token, { newEmail, otp: code })).status).toBe(200)
      spy?.mockRestore()
      expect(await emailOf(userId)).toBe(newEmail)
      if (broken) {
        expect(await stands()).toMatchObject({ sign_ins: { length: 2 }, keys: 1, due: 1 })
        // Only this one is old enough: other test files share the database.
        await db.execute(sql`UPDATE access_ends SET due_at = due_at - interval '61 seconds' WHERE user_id = ${userId}`)
        await runEndAccessRetry()
      }
      expect(await stands()).toEqual({ sign_ins: [signInId], keys: 0, due: 0 })
      expect(await idOf(token)).toBe(signInId)
    }
  })

  it(`a change that could not be written tells nobody, and an end that was due keeps whom it kept`, async () => {
    const { userId, email, token } = await person()
    const other = (await (await auth.$context).internalAdapter.createSession(userId)).id
    const newEmail = `new-${email}`
    await call(`POST`, `/email-otp/request-email-change`, token, { newEmail })
    await db.execute(sql`INSERT INTO access_ends (user_id, due_at, keep_sign_in_id) VALUES (${userId}, now(), ${other})`)
    const real = db.transaction.bind(db)
    const spy = vi.spyOn(db, `transaction`).mockImplementation(((run: Parameters<typeof real>[0], opts: Parameters<typeof real>[1]) =>
      String(run).includes(`write(tx)`) ? Promise.reject(new Error(`connection lost`)) : real(run, opts)) as typeof real)
    const res = await call(`POST`, `/email-otp/change-email`, token, { newEmail, otp: codes.current.at(-1)!.code })
    spy.mockRestore()
    expect(res.status).toBeGreaterThanOrEqual(500)
    expect(await emailOf(userId)).toBe(email)
    expect(codes.notices).not.toContain(email)
    expect((await db.execute(sql`SELECT keep_sign_in_id AS keep, due_at IS NOT NULL AS due FROM access_ends WHERE user_id = ${userId}`)).rows).toEqual([{ keep: other, due: true }])
  })

  it(`a sign-in approved from another one is not fresh until it is confirmed`, async () => {
    const { email, signInId, token } = await person()
    await age(signInId, 24 * 30)
    const start = await call(`POST`, `/device/code`, null, { client_id: `exponential-cli` })
    expect(start.status, JSON.stringify(start.json)).toBe(200)
    const { device_code, user_code } = start.json as { device_code: string; user_code: string }
    expect((await call(`GET`, `/device?user_code=${user_code}`, token)).status).toBe(200)
    expect((await call(`POST`, `/device/approve`, token, { userCode: user_code })).status).toBe(200)
    const made = await call(`POST`, `/device/token`, null, {
      grant_type: `urn:ietf:params:oauth:grant-type:device_code`,
      device_code,
      client_id: `exponential-cli`,
    })
    expect(made.status, JSON.stringify(made.json)).toBe(200)
    const derived = made.json.access_token as string
    await expectRefusedEverywhere(derived, `new-${email}`)
    await confirm(derived)
    expect((await call(`GET`, `/passkey/generate-register-options`, derived)).status).toBe(200)
  })

  it(`neither is a sign-in made with an install link`, async () => {
    const { userId, email } = await person()
    const { token: install } = await createInstallToken(db, userId, null)
    const made = await redeemInstallTokenRequest(
      new Request(`${BASE}/api/cli/install-token/redeem`, { method: `POST`, body: JSON.stringify({ token: install }) })
    )
    expect(made.status).toBe(200)
    await expectRefusedEverywhere(((await made.json()) as { access_token: string }).access_token, `new-${email}`)
  })

  it(`the apps' link ticket follows the same rule`, async () => {
    const { token, signInId } = await person()
    const mint = async () => {
      const headers = new Headers({ authorization: `Bearer ${token}` })
      const caller = usersRouter.createCaller({ session: await auth.api.getSession({ headers }), db, request: new Request(BASE, { headers }) } as never)
      return caller.mintSignInLinkTicket({ provider: `google` })
    }
    expect(await idOf(token)).toBe(signInId)
    expect((await mint()).ticket).toBeTruthy()
    await age(signInId, 25)
    await expect(mint()).rejects.toMatchObject({ code: `FORBIDDEN`, message: expect.stringContaining(`Sign in again`) })
  })

  it(`a flow remembers its provider, started on the web or by an app`, async () => {
    const { token } = await person()
    const { Route } = await import(`@/routes/api/mobile-oauth-start`)
    const start = (Route as unknown as { options: { server: { handlers: { GET: Handler } } } }).options.server.handlers.GET
    const { json } = await call(`POST`, `/link-social`, token, { provider: `google`, callbackURL: `/`, disableRedirect: true })
    const app = await start({ request: new Request(`${BASE}/api/mobile-oauth-start?provider=google&code_challenge=${`a`.repeat(43)}`) })
    for (const url of [json.url as string, app.headers.get(`location`)!]) {
      const state = new URL(url).searchParams.get(`state`)
      expect(await startedFlow((await auth.$context) as never, state), url).toMatchObject({ provider: `google` })
    }
  })
})
