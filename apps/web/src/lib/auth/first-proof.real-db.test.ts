// @vitest-environment node
// The first proof of a mailbox (first-proof.ts), against the REAL migrated
// Postgres and the PRODUCTION auth config.
import { randomBytes } from "node:crypto"
import { afterAll, describe, expect, it, vi } from "vitest"
import { probeRealDb } from "@/test/real-db"

const BASE = `http://localhost:3000`
process.env.BETTER_AUTH_URL = BASE
process.env.BETTER_AUTH_SECRET ||= `real-db-first-proof-secret-012345678`
process.env.AUTH_RATE_LIMIT_ENABLED = `false`
process.env.AUTH_SIGNUP_ENABLED = `true`
process.env.SMTP_HOST = `127.0.0.1`
vi.mock(`@/lib/conversion/events`, () => ({ recordConversionEvent: async () => {} }))
const codes = vi.hoisted(() => new Map<string, string>())
vi.mock(`@/lib/email`, async (original) => {
  const sent = { delivered: true, suppressed: false, provider: `smtp`, messageId: null, subject: `` }
  return {
    ...(await original<Record<string, unknown>>()),
    sendSignInCodeEmail: async (mail: { to: string; code: string }) => (codes.set(mail.to, mail.code), sent),
    sendVerificationEmail: async () => sent,
    sendPasswordResetEmail: async () => sent,
  }
})

const ready = await probeRealDb(`SELECT to_regclass('access_ends') IS NOT NULL AS ok`)
if (!ready.ok) console.info(`[first-proof.real-db] skipped: ${ready.reason}`)

const { db } = await import(`@/db/connection`)
const { sql } = await import(`drizzle-orm`)
const { auth } = await import(`@/lib/auth`)
const { invalidateSessionCache, resolveSession } = await import(`./resolve-bearer`)
const { assertProven } = await import(`./first-proof`)
const endAccessModule = await import(`./end-access`)
const { Route: AuthRoute } = await import(`@/routes/api/auth/$`)
const { Route: TrpcRoute } = await import(`@/routes/api/trpc/$`)

type Handlers = { options: { server: { handlers: { POST: (ctx: { request: Request }) => Promise<Response> } } } }
const send = (route: unknown, path: string, json: unknown, headers: Record<string, string> = {}) =>
  (route as Handlers).options.server.handlers.POST({
    request: new Request(`${BASE}${path}`, { method: `POST`, headers: { origin: BASE, "content-type": `application/json`, ...headers }, body: JSON.stringify(json) }),
  })
const post = (path: string, json: unknown, headers?: Record<string, string>) => send(AuthRoute, `/api/auth${path}`, json, headers)
const cookiesOf = (res: Response) => res.headers.getSetCookie().map((line) => line.split(`;`)[0]!).join(`; `)
const users: string[] = []

/** Somebody registered with an address and set up every way in. */
async function registered(verified = false) {
  const email = `proof-${crypto.randomUUID().slice(0, 8)}@first-proof.test`
  const password = `pw-${randomBytes(9).toString(`hex`)}`
  const up = await post(`/sign-up/email`, { email, password, name: `Tester` })
  const userId = ((await up.json()) as { user: { id: string } }).user.id
  users.push(userId)
  const cookie = cookiesOf(up)
  await send(TrpcRoute, `/api/trpc/users.mintPersonalApiKey`, { name: `Script` }, { cookie })
  await db.execute(sql`INSERT INTO passkeys (id, name, public_key, user_id, credential_id, counter, device_type, backed_up) VALUES (${userId}, 'k', 'k', ${userId}, ${userId}, 0, 'singleDevice', false)`)
  await db.execute(sql`INSERT INTO accounts (id, account_id, provider_id, user_id, created_at, updated_at) VALUES (${`google-${userId}`}, ${userId}, 'google', ${userId}, now(), now())`)
  if (verified) await db.execute(sql`UPDATE users SET email_verified = true WHERE id = ${userId}`)
  const signedIn = async (at: string) => {
    invalidateSessionCache()
    return (await resolveSession(new Request(`${BASE}/api/trpc/x`, { headers: { cookie: at } })))?.user?.id === userId
  }
  const stands = async () => {
    const { rows } = await db.execute<Record<string, unknown>>(sql`SELECT email_verified AS proven,
      (SELECT count(*)::int FROM passkeys WHERE user_id = u.id) AS passkeys, (SELECT count(*)::int FROM apikeys WHERE reference_id = u.id) AS keys,
      (SELECT coalesce(string_agg(provider_id, ',' ORDER BY provider_id), '') FROM accounts WHERE user_id = u.id) AS logins FROM users u WHERE id = ${userId}`)
    return { ...rows[0]!, first: await signedIn(cookie) }
  }
  const withCode = async () => {
    await post(`/email-otp/send-verification-otp`, { email, type: `sign-in` })
    return post(`/sign-in/email-otp`, { email, otp: codes.get(email) })
  }
  const reset = async (newPassword: string) => {
    const token = randomBytes(12).toString(`hex`)
    await (await auth.$context).internalAdapter.createVerificationValue({ value: userId, identifier: `reset-password:${token}`, expiresAt: new Date(Date.now() + 600_000) })
    return post(`/reset-password`, { newPassword, token })
  }
  return { userId, email, password, signedIn, stands, withCode, reset }
}

const ALL = { passkeys: 1, keys: 1, logins: `credential,google`, first: true }
const NONE = { proven: true, passkeys: 0, keys: 0, logins: ``, first: false }

afterAll(async () => {
  if (ready.ok) for (const id of users) await db.execute(sql`DELETE FROM users WHERE id = ${id}`)
})

describe.skipIf(!ready.ok)(`the first proof of a mailbox`, () => {
  it(`a code ends all from before it, and signs in`, async () => {
    const [w, other] = [await registered(), await registered()]
    expect(await w.stands()).toEqual({ proven: false, ...ALL })
    const res = await w.withCode()
    expect(res.status).toBe(200)
    expect(await w.stands()).toEqual(NONE)
    expect(await w.signedIn(cookiesOf(res))).toBe(true)
    expect(await other.stands()).toEqual({ proven: false, ...ALL })
    // From now on a code is just a sign-in.
    expect((await w.withCode()).status).toBe(200)
    expect(await w.signedIn(cookiesOf(res))).toBe(true)
  })

  it(`a reset by the mailed link ends them too, and confirms the address`, async () => {
    const w = await registered()
    expect((await w.reset(`${w.password}-2`)).status).toBe(200)
    expect(await w.stands()).toEqual({ ...NONE, logins: `credential` })
    expect((await post(`/sign-in/email`, { email: w.email, password: `${w.password}-2` })).status).toBe(200)
  })

  it(`whoever is confirmed already keeps passkeys and linked logins`, async () => {
    const [code, reset] = [await registered(true), await registered(true)]
    expect((await code.withCode()).status).toBe(200)
    expect(await code.stands()).toEqual({ proven: true, ...ALL })
    expect((await reset.reset(`${reset.password}-2`)).status).toBe(200)
    expect(await reset.stands()).toEqual({ proven: true, passkeys: 1, keys: 0, logins: `credential,google`, first: false })
  })

  it(`a login linked between the drop and the end goes too`, async () => {
    const real = endAccessModule.endAccess
    for (const how of [`code`, `reset`] as const) {
      const w = await registered()
      const spy = vi.spyOn(endAccessModule, `endAccess`).mockImplementationOnce(async (...args) => {
        await db.execute(sql`INSERT INTO accounts (id, account_id, provider_id, user_id, created_at, updated_at) VALUES (${`late-${w.userId}`}, ${w.userId}, 'google', ${w.userId}, now(), now())`)
        return real(...args)
      })
      expect((await (how === `code` ? w.withCode() : w.reset(`${w.password}-2`))).status).toBe(200)
      expect(spy.mock.calls.length).toBe(2)
      spy.mockRestore()
      expect(await w.stands()).toEqual({ ...NONE, logins: how === `code` ? `` : `credential` })
    }
  })

  it(`a code signs nobody in to an account whose address moved, or that is not confirmed`, async () => {
    const [early, late, unconfirmed] = [await registered(), await registered(), await registered()]
    const real = endAccessModule.endAccess
    const move = (userId: string) => db.execute(sql`UPDATE users SET email = 'moved-' || email WHERE id = ${userId}`)
    // While what stands ends.
    const spy = vi.spyOn(endAccessModule, `endAccess`).mockImplementationOnce(async (...args) => {
      await move(late.userId)
      return real(...args)
    })
    expect((await late.withCode()).status).toBe(401)
    spy.mockRestore()
    // Between the endpoint's look at the account and ours.
    const { internalAdapter } = await auth.$context
    const find = internalAdapter.findUserById
    const look = vi.spyOn(internalAdapter, `findUserById`).mockImplementationOnce(async (id) => {
      const user = await find(id)
      await move(early.userId)
      return user
    })
    expect((await early.withCode()).status).toBe(401)
    look.mockRestore()
    // A second code that waited for the first one's end, which failed.
    const session = (await internalAdapter.createSession(unconfirmed.userId))!
    await expect(assertProven(db, session, { path: `/sign-in/email-otp`, body: { email: unconfirmed.email } })).rejects.toMatchObject({ status: `UNAUTHORIZED` })
    for (const [w, sessions] of [[early, 0], [late, 0], [unconfirmed, 1]] as const) {
      const { rows } = await db.execute<{ n: number }>(sql`SELECT count(*)::int AS n FROM auth_sessions WHERE user_id = ${w.userId}`)
      expect(rows[0]!.n).toBe(sessions)
    }
  })

  it(`what could not end leaves the address unconfirmed, and the next proof does it`, async () => {
    const [code, reset] = [await registered(), await registered()]
    const broken = vi.spyOn(endAccessModule, `endAccess`).mockRejectedValue(new Error(`down`))
    try {
      expect((await code.withCode()).status).toBeGreaterThanOrEqual(500)
      expect((await reset.reset(`${reset.password}-2`)).status).toBe(200)
      for (const w of [code, reset]) expect(await w.stands()).toMatchObject({ proven: false, passkeys: 0, keys: 1 })
    } finally {
      broken.mockRestore()
    }
    for (const w of [code, reset]) {
      expect((await w.withCode()).status).toBe(200)
      expect(await w.stands()).toEqual(NONE)
    }
  })
})
