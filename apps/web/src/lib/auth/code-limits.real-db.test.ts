// @vitest-environment node
// Codes by mail against the real migrated Postgres and the production auth
// config: how many go out, how often one can be tried, and that nobody is held
// up by what others do.
import { randomBytes } from "node:crypto"
import { afterAll, afterEach, beforeEach, describe, expect, it, vi } from "vitest"
import { probeRealDb } from "@/test/real-db"

const BASE = `http://localhost:3000`
process.env.BETTER_AUTH_URL = BASE
process.env.BETTER_AUTH_SECRET ||= `real-db-codes-secret-0123456789abcdef`
process.env.AUTH_RATE_LIMIT_ENABLED = `false`
process.env.AUTH_SIGNUP_ENABLED = `true`
process.env.SMTP_HOST = `127.0.0.1`

const ready = await probeRealDb(`SELECT 1 AS ok`)
if (!ready.ok) console.info(`[code-limits.real-db] skipped: ${ready.reason}`)

const mails = vi.hoisted(() => ({ codes: [] as { to: string; code: string }[] }))
vi.mock(`@/lib/email`, async (original) => {
  const sent = { delivered: true, suppressed: false, provider: `smtp`, messageId: null, subject: `` }
  const take = async (mail: { to: string; code: string }) => (mails.codes.push(mail), sent)
  return { ...(await original<Record<string, unknown>>()), sendSignInCodeEmail: take, sendEmailChangeCodeEmail: take, sendVerificationEmail: async () => sent }
})

const { db } = await import(`@/db/connection`)
const { sql } = await import(`drizzle-orm`)
const { auth } = await import(`@/lib/auth`)
const { countCodeTry, longerCode, networkOf, noteWrongTry, resetCodeLimitsForTest } = await import(`@/lib/auth/code-limits`)
const { signInOtpIdentifier } = await import(`@/lib/auth/ask-name`)
const { Route: AuthRoute } = await import(`@/routes/api/auth/$`)
type Handler = (ctx: { request: Request }) => Promise<Response>
const { POST } = (AuthRoute as unknown as { options: { server: { handlers: { POST: Handler } } } }).options.server.handlers

let hop = 0
const elsewhere = () => `10.8.${hop >> 8}.${hop++ & 255}`
async function post(path: string, json: unknown, ip = elsewhere(), token?: string, more: Record<string, string> = {}) {
  const response = await POST({
    request: new Request(`${BASE}/api/auth${path}`, {
      method: `POST`,
      headers: { origin: BASE, "content-type": `application/json`, "x-forwarded-for": ip, ...(token ? { authorization: `Bearer ${token}` } : {}), ...more },
      body: JSON.stringify(json),
    }),
  })
  const text = await response.text()
  return { status: response.status, json: (text.startsWith(`{`) ? JSON.parse(text) : {}) as Record<string, unknown> }
}
const address = () => `codes-${randomBytes(6).toString(`hex`)}@codes.test`
async function person(ip: string) {
  const { internalAdapter } = await auth.$context
  const email = address()
  const user = await internalAdapter.createUser({ email, name: `Codes`, emailVerified: true }, { method: `email-otp` })
  const { token } = await internalAdapter.createSession(user.id, false, { ipAddress: ip })
  return { email, token }
}
const ask = (email: string, ip?: string) => post(`/email-otp/send-verification-otp`, { email, type: `sign-in` }, ip)
/** Asks until refused; how many went out. */
async function drain(send: () => Promise<{ status: number }>) {
  for (let sent = 0; ; sent++) if ((await send()).status !== 200) return sent
}
/** Moves the clock ahead, for the limits in memory. Looking a code up then is
 *  refused: each lookup clears every row of `verifications` that looks
 *  expired, also those the files beside this one are using (#EXP-3054). */
async function clockAhead(ms: number) {
  const { internalAdapter } = await auth.$context
  vi.spyOn(internalAdapter, `findVerificationValue`).mockRejectedValue(new Error(`a code lookup with the clock ahead clears other tests' rows: use codeAged`))
  vi.useFakeTimers({ toFake: [`Date`], now: Date.now() + ms })
}
/** Makes the code a mailbox has older, and no other row. */
async function codeAged(email: string, minutes: number) {
  const { rowCount } = await db.execute(
    sql`UPDATE verifications SET expires_at = expires_at - make_interval(mins => ${minutes}) WHERE identifier = ${signInOtpIdentifier(email)}`
  )
  expect(rowCount).toBe(1)
}
const wrongFor = (code: string) => (code === `000000` ? `111111` : `000000`)

beforeEach(() => {
  resetCodeLimitsForTest()
  mails.codes = []
})
afterEach(() => {
  vi.useRealTimers()
  vi.restoreAllMocks()
})
afterAll(async () => {
  if (ready.ok) await db.execute(sql`DELETE FROM users WHERE email LIKE '%@codes.test'`)
})

describe.skipIf(!ready.ok)(`codes by mail`, () => {
  const HERE = `192.0.2.10`
  const signIn = (email: string, otp: string, ip?: string) => post(`/sign-in/email-otp`, { email, otp }, ip)

  it(`one network gets a few codes for a mailbox, another its own few`, async () => {
    const { email } = await person(HERE)
    expect(await drain(() => ask(email, `198.51.100.1`))).toBe(5)
    // The spelling of the address changes nothing.
    expect((await ask(email.toUpperCase(), `198.51.100.1`)).status).toBe(429)
    expect((await ask(address(), `198.51.100.1`)).status).toBe(200)
    expect(await drain(() => ask(email, HERE))).toBe(5)
    expect(mails.codes).toHaveLength(11)
  })

  it(`only a mail that goes out counts`, async () => {
    const { email } = await person(HERE)
    for (let i = 0; i < 50; i++) {
      expect((await ask(`${email} `, HERE)).status).toBe(400)
      expect((await ask(`${`x`.repeat(300)}@codes.test`, HERE)).status).toBe(400)
    }
    const me = await person(HERE)
    await drain(() => post(`/email-otp/request-email-change`, { newEmail: email }, elsewhere(), me.token))
    expect(mails.codes).toEqual([])
    expect(await drain(() => ask(email, HERE))).toBe(5)
  })

  it(`the refusal says what to do, sends nothing, and the latest code still signs in`, async () => {
    const { email } = await person(HERE)
    const sent = await drain(() => ask(email, HERE))
    expect(await ask(email, HERE)).toEqual({
      status: 429,
      json: { code: `TOO_MANY_CODES`, message: expect.stringMatching(/^We already sent several codes to this address\. Use the latest one, or try again in \d+ minutes?\.$/) },
    })
    expect(mails.codes).toHaveLength(sent)
    expect((await signIn(email, mails.codes.at(-1)!.code, HERE)).status).toBe(200)
  })

  it(`an address without an account reads the same, up to the widest allowance`, async () => {
    const { email } = await person(HERE)
    for (const to of [email, address()]) {
      expect(await drain(() => ask(to))).toBe(40)
      for (const ip of [HERE, elsewhere()]) expect((await ask(to, ip)).json.code).toBe(`TOO_MANY_CODES`)
    }
  })

  it(`minutes later the next code goes out`, async () => {
    const { email } = await person(HERE)
    await drain(() => ask(email, HERE))
    await clockAhead(11 * 60_000)
    expect((await ask(email, HERE)).status).toBe(200)
  })

  it(`wrong tries elsewhere leave the person's code as it is`, async () => {
    const { email } = await person(HERE)
    await ask(email, HERE)
    const { code } = mails.codes[0]!
    const answers = await Promise.all(Array.from({ length: 30 }, () => signIn(email, wrongFor(code), `198.51.100.1`)))
    expect(answers.filter(({ status }) => status === 429)).toHaveLength(24)
    expect(answers.find(({ status }) => status === 429)!.json).toEqual({ code: `TOO_MANY_TRIES`, message: expect.stringMatching(/^Too many attempts\. Try again in \d+ minutes?\.$/) })
    // The right code reads the same there.
    expect((await signIn(email, code, `198.51.100.1`)).status).toBe(429)
    expect((await signIn(email, code, HERE)).status).toBe(200)
  })

  it(`a new address asked for its name counts its tries too`, async () => {
    const email = address()
    await ask(email, HERE)
    const { code } = mails.codes[0]!
    const named = (otp: string) => post(`/sign-in/email-otp`, { email, otp }, HERE, undefined, { "x-exp-ask-name": `1` })
    for (let i = 0; i < 6; i++) expect((await named(wrongFor(code))).json.code).toBe(`INVALID_OTP`)
    expect((await named(code)).json.code).toBe(`TOO_MANY_TRIES`)
  })

  it(`after many wrong tries a mailbox gets longer codes, and signs in with them`, async () => {
    const [{ email }, other] = [await person(HERE), await person(HERE)]
    await ask(email)
    for (let i = 0; i < 20; i++) await signIn(email, wrongFor(mails.codes[0]!.code))
    await ask(email, HERE)
    await ask(other.email, HERE)
    expect(mails.codes.slice(1).map(({ code }) => code.length)).toEqual([8, 6])
    expect((await signIn(email, mails.codes[1]!.code, HERE)).status).toBe(200)
    await clockAhead(25 * 3_600_000)
    await ask(email, HERE)
    expect(mails.codes.at(-1)!.code).toHaveLength(6)
  })

  it(`many wrong tries on the whole server make every code longer for a day`, () => {
    const now = Date.now()
    const warn = vi.spyOn(console, `warn`).mockImplementation(() => {})
    for (let i = 0; i < 2000; i++) noteWrongTry(`someone-${i}@codes.test`, now)
    expect(longerCode(`else@codes.test`, `sign-in`, now)).toMatch(/^\d{8}$/)
    // The other fields hold six digits.
    expect(longerCode(`else@codes.test`, `change-email`, now)).toBeUndefined()
    expect(longerCode(`else@codes.test`, `sign-in`, now + 25 * 3_600_000)).toBeUndefined()
    expect(warn).toHaveBeenCalledTimes(1)
    warn.mockRestore()
  })

  it(`the email change and "Confirm it's you" have allowances of their own`, async () => {
    const { email, token } = await person(HERE)
    expect(await drain(() => post(`/email-otp/request-email-change`, { newEmail: address() }, elsewhere(), token))).toBe(5)
    expect(await drain(() => post(`/step-up/email/send`, {}, elsewhere(), token))).toBe(5)
    // They leave signing in alone.
    expect((await ask(email)).status).toBe(200)
  })

  it(`one IPv6 line is one network, and its provider's block has a wider allowance`, async () => {
    expect(networkOf(`2001:db8:1:ab12::7`)).toEqual({ line: `2001:db8:1:ab/56`, block: `2001:db8:1/48` })
    expect(networkOf(`2001:db8:1:12::7`).line).toBe(`2001:db8:1:0/56`)
    expect(networkOf(`::ffff:192.0.2.1`)).toEqual({ line: `192.0.2.1` })
    const { email } = await person(HERE)
    await ask(email, HERE)
    const { code } = mails.codes[0]!
    const wrong = (ip: string) => signIn(email, wrongFor(code), ip).then(({ status }) => status)
    for (let i = 0; i < 6; i++) expect(await wrong(`2001:db8:1:a${i}::1`.replace(`:a`, `:1`))).toBe(400)
    expect(await wrong(`2001:db8:1:19::1`)).toBe(429)
    let through = 6
    for (let i = 2; i < 60; i++) if ((await wrong(`2001:db8:1:${i.toString(16)}00::1`)) === 400) through++
    expect(through).toBeLessThanOrEqual(24)
    expect((await signIn(email, code, HERE)).status).toBe(200)
  })

  it(`without a network address only the mailbox counts`, async () => {
    const { email } = await person(HERE)
    expect(await drain(() => ask(email, ``))).toBe(40)
    const { code } = mails.codes.at(-1)!
    for (let i = 0; i < 10; i++) expect((await signIn(email, wrongFor(code), ``)).status).toBe(400)
    expect((await signIn(email, code, ``)).status).toBe(200)
  })

  it(`a usual code takes fifty wrong tries, five once codes are longer`, async () => {
    const [a, b] = [await person(HERE), await person(HERE)]
    await ask(a.email, HERE)
    for (let i = 0; i < 50; i++) expect((await signIn(a.email, wrongFor(mails.codes[0]!.code))).json.code).toBe(`INVALID_OTP`)
    expect((await signIn(a.email, mails.codes[0]!.code)).json.code).toBe(`TOO_MANY_ATTEMPTS`)
    await ask(a.email, HERE)
    for (let i = 0; i < 60; i++) await signIn(a.email, wrongFor(mails.codes[1]!.code))
    expect((await signIn(a.email, mails.codes[1]!.code)).status).toBe(200)

    await ask(b.email, HERE)
    for (let i = 0; i < 5; i++) await signIn(b.email, wrongFor(mails.codes[2]!.code))
    vi.spyOn(console, `warn`).mockImplementation(() => {})
    for (let i = 0; i < 2000; i++) noteWrongTry(`someone-${i}@codes.test`)
    vi.mocked(console.warn).mockRestore()
    expect((await signIn(b.email, mails.codes[2]!.code)).json.code).toBe(`TOO_MANY_ATTEMPTS`)
    await ask(b.email, HERE)
    expect((await signIn(b.email, mails.codes[3]!.code, HERE)).status).toBe(200)
  })

  it(`tries sent together count one by one, and a new code starts at nought`, async () => {
    const { email } = await person(HERE)
    await ask(email, HERE)
    const { code } = mails.codes[0]!
    const answers = await Promise.all(Array.from({ length: 120 }, () => signIn(email, wrongFor(code))))
    expect(answers.filter(({ json }) => json.code === `TOO_MANY_ATTEMPTS`).length).toBeGreaterThanOrEqual(70)
    expect((await signIn(email, code)).json.code).toBe(`TOO_MANY_ATTEMPTS`)
    await ask(email, HERE)
    expect((await signIn(email, mails.codes[1]!.code, HERE)).status).toBe(200)
  })

  it(`neither do tries a moment apart get past the count`, async () => {
    const { email } = await person(HERE)
    await ask(email, HERE)
    const { code } = mails.codes[0]!
    const tries: Promise<{ status: number }>[] = []
    for (let i = 0; i < 200; i++) {
      // From the 100th on with the right code.
      tries.push(signIn(email, i < 100 ? wrongFor(code) : code))
      await new Promise((resolve) => setTimeout(resolve, 2))
    }
    expect((await Promise.all(tries)).filter(({ status }) => status === 200)).toEqual([])
  })

  it(`an expired code says so`, async () => {
    const { email } = await person(HERE)
    await ask(email, HERE)
    const { code } = mails.codes[0]!
    await codeAged(email, 9)
    expect((await signIn(email, wrongFor(code), HERE)).json.code).toBe(`INVALID_OTP`)
    await codeAged(email, 2)
    expect((await signIn(email, code, HERE)).json.code).toBe(`OTP_EXPIRED`)
  })

  it(`a mailbox without a code answers like a wrong code, and counts`, async () => {
    const { email } = await person(HERE)
    for (let i = 0; i < 20; i++) expect(await signIn(email, `123456`)).toEqual({ status: 400, json: { message: `Invalid OTP`, code: `INVALID_OTP` } })
    await ask(email, HERE)
    expect(mails.codes[0]!.code).toHaveLength(8)
  })

  it(`where nobody new signs up, a used-up code reads like a wrong one`, async () => {
    const { email } = await person(HERE)
    await ask(email, HERE)
    const { internalAdapter } = await auth.$context
    const attempt = () => countCodeTry({ email }, new Headers(), internalAdapter, true)
    for (let i = 0; i < 50; i++) await attempt()
    await expect(attempt()).rejects.toMatchObject({ status: `BAD_REQUEST`, body: { code: `INVALID_OTP`, message: `Invalid OTP` } })
  })

  it(`one address gets a few change codes from all accounts together, and the answers read the same`, async () => {
    const target = address()
    for (let i = 0; i < 12; i++) {
      const { token } = await person(HERE)
      expect(await post(`/email-otp/request-email-change`, { newEmail: target }, elsewhere(), token)).toEqual({ status: 200, json: { success: true } })
    }
    expect(mails.codes).toHaveLength(8)
  })

  it(`password tries of a signed-in person count together`, async () => {
    const { token } = await person(HERE)
    const statuses: number[] = []
    for (let i = 0; i < 6; i++) {
      statuses.push((await post(`/change-password`, { currentPassword: `wrong-pass-${i}`, newPassword: `other-pass-1` }, elsewhere(), token)).status)
      statuses.push((await post(`/step-up/password`, { password: `wrong-pass-${i}` }, elsewhere(), token)).status)
    }
    expect(statuses.slice(0, 10)).not.toContain(429)
    expect(statuses.slice(10)).toEqual([429, 429])
  })

  it(`the endpoints the product does not use are not there`, async () => {
    const { email } = await person(`192.0.2.10`)
    for (const path of [
      `/email-otp/request-password-reset`,
      `/forget-password/email-otp`,
      `/email-otp/reset-password`,
      `/email-otp/verify-email`,
      `/email-otp/check-verification-otp`,
      `/verify-password`,
    ]) {
      for (const spelling of [path, `${path}/`, `/${path}`, path.replace(`email`, `%65mail`), path.toUpperCase()]) {
        const answer = await post(spelling, { email, otp: `000000`, password: `password-1234`, type: `sign-in` })
        expect(answer.status, spelling).toBe(404)
      }
    }
    for (const type of [`forget-password`, `email-verification`, `change-email`, undefined]) {
      expect((await post(`/email-otp/send-verification-otp`, { email, type })).status, String(type)).toBe(400)
    }
    const { rows } = await db.execute(sql`SELECT 1 FROM verifications WHERE identifier LIKE ${`%${email}`}`)
    expect(rows).toEqual([])
  })
})
