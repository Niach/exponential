// @vitest-environment node
// #EXP-1153 against the REAL migrated Postgres and the PRODUCTION auth config
// of an instance with password sign-in OFF (as on app.exponential.at) and one
// address on AUTH_PASSWORD_ALLOWLIST: only that address signs in with a
// password, everyone else gets the answer of an instance without password
// sign-in, and nobody signs up with a password.
import { randomBytes } from "node:crypto"
import { afterAll, describe, expect, it, vi } from "vitest"
import { probeRealDb } from "@/test/real-db"

const BASE = `http://localhost:3000`
const LISTED = `review-${randomBytes(4).toString(`hex`)}@allowlist.test`
process.env.BETTER_AUTH_URL = BASE
process.env.BETTER_AUTH_SECRET ||= `real-db-allowlist-secret-0123456789`
process.env.AUTH_PASSWORD_ENABLED = `false`
process.env.AUTH_PASSWORD_ALLOWLIST = ` ${LISTED.toUpperCase()} , `
// Sign-up open for every other method: the list must still not open it for passwords.
process.env.AUTH_SIGNUP_ENABLED = `true`
process.env.AUTH_RATE_LIMIT_ENABLED = `true`

const ready = await probeRealDb(`SELECT 1 AS ok`)
if (!ready.ok) console.info(`[password-allowlist.real-db] skipped: ${ready.reason}`)

const resets = vi.hoisted(() => [] as string[])
vi.mock(`@/lib/email`, async (original) => ({
  ...(await original<Record<string, unknown>>()),
  sendPasswordResetEmail: async ({ to }: { to: string }) => (resets.push(to), { delivered: true, suppressed: false, provider: `smtp`, messageId: null, subject: `` }),
}))

const { db } = await import(`@/db/connection`)
const { eq, inArray, sql } = await import(`drizzle-orm`)
const { accounts, users } = await import(`@/db/auth-schema`)
const { auth } = await import(`@/lib/auth`)
const { buildAuthConfig } = await import(`@/lib/auth/config`)
const { Route: AuthRoute } = await import(`@/routes/api/auth/$`)

type Handler = (ctx: { request: Request }) => Promise<Response>
const { GET, POST } = (AuthRoute as unknown as { options: { server: { handlers: { GET: Handler; POST: Handler } } } }).options.server.handlers
let hop = 0
/** Each call from its own address unless `ip` is given: the limiter keys on it. */
const post = (path: string, json: unknown, headers: Record<string, string> = {}, ip = `10.9.${hop >> 8}.${hop++ & 255}`) =>
  POST({ request: new Request(`${BASE}/api/auth${path}`, { method: `POST`, headers: { origin: BASE, "content-type": `application/json`, "x-forwarded-for": ip, ...headers }, body: JSON.stringify(json) }) })
const get = (path: string, headers: Record<string, string>) => GET({ request: new Request(`${BASE}/api/auth${path}`, { headers: { origin: BASE, ...headers } }) })
const cookiesOf = (res: Response) => res.headers.getSetCookie().map((line) => line.split(`;`)[0]!).join(`; `)
const answer = async (res: Response) => ({ status: res.status, body: (await res.json()) as Record<string, unknown> })

const OFF = { status: 400, body: { code: `EMAIL_PASSWORD_DISABLED`, message: `Email and password is not enabled` } }
const NO_SIGNUP = { status: 400, body: { code: `EMAIL_PASSWORD_SIGN_UP_DISABLED`, message: `Email and password sign up is not enabled` } }

const emails: string[] = []
/** A user with a password, written directly: sign-up cannot make one here. */
async function withPassword(email: string) {
  const password = `pw-${randomBytes(12).toString(`hex`)}`
  const id = `allowlist-${randomBytes(6).toString(`hex`)}`
  const now = new Date()
  emails.push(email)
  await db.insert(users).values({ id, name: `Allowlist Tester`, email, emailVerified: true, onboardingCompletedAt: now, createdAt: now, updatedAt: now })
  await db.insert(accounts).values({ id: `${id}-credential`, accountId: id, providerId: `credential`, userId: id, password: await (await auth.$context).password.hash(password), createdAt: now, updatedAt: now })
  return { id, password }
}

afterAll(async () => {
  if (!ready.ok) return
  if (emails.length) await db.delete(users).where(inArray(users.email, emails))
  await db.execute(sql`DELETE FROM users WHERE email LIKE ${`%@allowlist.test`}`)
})

describe.skipIf(!ready.ok)(`password sign-in with AUTH_PASSWORD_ALLOWLIST`, () => {
  it(`the login page config still says password sign-in is off`, () => {
    const config = buildAuthConfig()
    expect(config.passwordEnabled).toBe(false)
    expect(config.signupEnabled).toBe(false)
    expect(config.passwordResetEnabled).toBe(false)
  })

  it(`a listed address signs in: an ordinary sign-in that sign-out ends`, async () => {
    const { id, password } = await withPassword(LISTED)
    const res = await post(`/sign-in/email`, { email: LISTED, password })
    expect(res.status, await res.clone().text()).toBe(200)
    const cookie = cookiesOf(res)
    const session = (await (await get(`/get-session`, { cookie })).json()) as { user: { id: string } }
    expect(session.user.id).toBe(id)
    const out = await post(`/sign-out`, {}, { cookie })
    expect(out.status, await out.clone().text()).toBe(200)
    expect(await (await get(`/get-session`, { cookie })).json()).toBeNull()
    // Case is the same address (Better Auth itself refuses surrounding spaces).
    const again = await answer(await post(`/sign-in/email`, { email: LISTED.toUpperCase(), password }))
    expect(again.status, JSON.stringify(again.body)).toBe(200)
  })

  it(`a listed address with a wrong password gets the usual refusal`, async () => {
    const wrong = await answer(await post(`/sign-in/email`, { email: LISTED, password: `wrong-password-123` }))
    expect(wrong.status).toBe(401)
    expect(wrong.body.code).toBe(`INVALID_EMAIL_OR_PASSWORD`)
  })

  it(`every other address gets the answer of an instance without password sign-in`, async () => {
    const other = `other-${randomBytes(4).toString(`hex`)}@allowlist.test`
    const { password } = await withPassword(other)
    const [user, domain] = LISTED.split(`@`) as [string, string]
    for (const email of [
      other, // an account with a real password
      `nobody-${randomBytes(4).toString(`hex`)}@allowlist.test`, // no account
      `${user}+x@${domain}`,
      `${user.slice(0, 3)}.${user.slice(3)}@${domain}`,
      LISTED.replace(`e`, `е`), // Cyrillic e
    ]) {
      expect(await answer(await post(`/sign-in/email`, { email, password }))).toEqual(OFF)
    }
    expect(await answer(await post(`/sign-in/email`, { password }))).toEqual(OFF)
  })

  it(`nobody signs up with a password, a listed address without an account neither`, async () => {
    await db.delete(users).where(eq(users.email, LISTED))
    emails.splice(emails.indexOf(LISTED), 1)
    for (const email of [LISTED, `new-${randomBytes(4).toString(`hex`)}@allowlist.test`]) {
      expect(await answer(await post(`/sign-up/email`, { email, password: `pw-${randomBytes(9).toString(`hex`)}`, name: `New` }))).toEqual(NO_SIGNUP)
      expect(await db.select({ id: users.id }).from(users).where(eq(users.email, email))).toEqual([])
    }
  })

  it(`the sign-in rate limit counts the listed address like any other`, async () => {
    const { password } = await withPassword(`limit-${randomBytes(4).toString(`hex`)}@allowlist.test`)
    process.env.AUTH_PASSWORD_ALLOWLIST = `${LISTED},${emails.at(-1)}`
    const ip = `10.99.0.${1 + Math.floor(Math.random() * 250)}`
    const statuses: number[] = []
    for (let i = 0; i < 11; i++) statuses.push((await post(`/sign-in/email`, { email: emails.at(-1), password: `wrong-${i}-password` }, {}, ip)).status)
    expect(statuses.slice(0, 10).every((s) => s === 401)).toBe(true)
    expect(statuses[10]).toBe(429)
    // The right password from the same address waits like everyone else.
    expect((await post(`/sign-in/email`, { email: emails.at(-1), password }, {}, ip)).status).toBe(429)
  })

  it(`a reset link goes to a listed address only; the answers read the same`, async () => {
    const other = `other-${randomBytes(4).toString(`hex`)}@allowlist.test`
    await withPassword(LISTED)
    await withPassword(other)
    const ask = async (email: string) => answer(await post(`/request-password-reset`, { email, redirectTo: `/auth/reset-password` }))
    const said = await ask(LISTED)
    expect(said.status).toBe(200)
    expect(await ask(other)).toEqual(said)
    expect(await ask(`nobody-${other}`)).toEqual(said)
    await vi.waitFor(() => expect(resets).toEqual([LISTED]))
    const listed = process.env.AUTH_PASSWORD_ALLOWLIST
    process.env.AUTH_PASSWORD_ALLOWLIST = ``
    try {
      expect(await ask(LISTED)).toEqual(said)
    } finally {
      process.env.AUTH_PASSWORD_ALLOWLIST = listed
    }
    expect(resets).toEqual([LISTED])
  })
})
