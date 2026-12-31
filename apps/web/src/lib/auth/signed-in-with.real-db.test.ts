// @vitest-environment node
// Removing a passkey or a linked login ends what was signed in with it, and
// the email after a reset lists them, against the REAL migrated Postgres and
// the PRODUCTION auth config.
import { randomBytes } from "node:crypto"
import { afterAll, beforeEach, describe, expect, it, vi } from "vitest"
import { probeRealDb } from "@/test/real-db"

const BASE = `http://localhost:3000`
process.env.BETTER_AUTH_URL = BASE
process.env.BETTER_AUTH_SECRET ||= `real-db-signed-in-with-secret-0123456789`
process.env.AUTH_RATE_LIMIT_ENABLED = `false`
process.env.AUTH_SIGNUP_ENABLED = `true`
process.env.GITHUB_APP_CLIENT_ID = `client`
process.env.GITHUB_APP_CLIENT_SECRET = `secret`
process.env.GITHUB_APP_ID = `1`
process.env.GITHUB_APP_PRIVATE_KEY = `x`
process.env.GITHUB_APP_SLUG = `x`
process.env.GITHUB_LOGIN_ENABLED = `true`
vi.mock(`@/lib/conversion/events`, () => ({ recordConversionEvent: async () => {} }))
const cut = vi.hoisted(() => [] as string[])
vi.mock(`@/lib/steer`, async (original) => ({ ...(await original<object>()), relayDisconnect: async (userId: string) => (cut.push(userId), true) }))
const mails = vi.hoisted(() => [] as { to: string; ways: string[]; url: string }[])
vi.mock(`@/lib/email`, async (original) => ({
  ...(await original<object>()),
  sendPasswordChangedEmail: async (mail: (typeof mails)[number]) => {
    mails.push(mail)
    return { delivered: true, provider: `smtp`, messageId: null, subject: `x` }
  },
}))

const ready = await probeRealDb(`SELECT EXISTS (SELECT 1 FROM information_schema.columns WHERE table_name = 'auth_sessions' AND column_name = 'signed_in_with') AS ok`)
if (!ready.ok) console.info(`[signed-in-with.real-db] skipped: ${ready.reason}`)

const { db } = await import(`@/db/connection`)
const { sql } = await import(`drizzle-orm`)
const { auth } = await import(`@/lib/auth`)
const { assertAskerStands, assertWayStands, passkeyWay, providerWay, wayOfRequest } = await import(`./signed-in-with`)
const { endSignInsInTx } = await import(`./device-sign-ins`)
const { lockRemovals } = await import(`./access-ends`)
const { remainingWaysIn, sendRemainingWaysIn } = await import(`./remaining-ways-in`)
const { redeemInstallTokenRequest } = await import(`@/lib/auth/cli-install-token-redeem`)
const { Route: AuthRoute } = await import(`@/routes/api/auth/$`)
const { Route: TrpcRoute } = await import(`@/routes/api/trpc/$`)

type Headers_ = Record<string, string>
type Handler = (ctx: { request: Request }) => Promise<Response>
const handlers = (route: unknown) => (route as { options: { server: { handlers: Record<`GET` | `POST`, Handler> } } }).options.server.handlers
const request = (path: string, headers: Headers_, json: unknown) =>
  new Request(`${BASE}${path}`, { method: `POST`, headers: { origin: BASE, "content-type": `application/json`, ...headers }, body: JSON.stringify(json) })
const post = (path: string, json: unknown, headers: Headers_ = {}) => handlers(AuthRoute).POST({ request: request(`/api/auth${path}`, headers, json) })
const get = (path: string, headers: Headers_ = {}) => handlers(AuthRoute).GET({ request: new Request(`${BASE}/api/auth${path}`, { headers }) })
const mutate = async (name: string, json: unknown, headers: Headers_) => {
  const res = await handlers(TrpcRoute).POST({ request: request(`/api/trpc/${name}`, headers, json) })
  return { status: res.status, data: ((await res.json()) as { result?: { data: Record<string, string> } }).result?.data }
}
const cookiesOf = (res: Response) => res.headers.getSetCookie().map((line) => line.split(`;`)[0]!).join(`; `)
const id8 = () => crypto.randomUUID().slice(0, 8)
const count = async (query: ReturnType<typeof sql>) => Number((await db.execute<{ n: string }>(query)).rows[0]!.n)
const users: string[] = []

async function person() {
  const email = `with-${id8()}@sign-ins.test`
  const password = `pw-${randomBytes(9).toString(`hex`)}`
  const up = await post(`/sign-up/email`, { email, password, name: `Tester` })
  const userId = ((await up.json()) as { user: { id: string } }).user.id
  users.push(userId)
  const passkey = async (name: string | null) => {
    const id = crypto.randomUUID()
    await db.execute(sql`INSERT INTO passkeys (id, name, public_key, user_id, credential_id, counter, device_type, backed_up, created_at)
      VALUES (${id}, ${name}, 'k', ${userId}, ${`cred-${id}`}, 0, 'x', false, '2026-12-03')`)
    return id
  }
  /** A bearer sign-in made with `way`. */
  const signIn = async (way: string | null) => {
    const session = (await (await auth.$context).internalAdapter.createSession(userId, false, { signedInWith: way }))!
    return { id: session.id, headers: { authorization: `Bearer ${session.token}` } }
  }
  const signedInWith = async (id: string) => (await db.execute<{ way: string | null }>(sql`SELECT signed_in_with AS way FROM auth_sessions WHERE id = ${id}`)).rows[0]?.way
  const standing = async () => (await db.execute<{ id: string }>(sql`SELECT id FROM auth_sessions WHERE user_id = ${userId}`)).rows.map((row) => row.id)
  const keys = async () => (await db.execute<{ name: string }>(sql`SELECT name FROM apikeys WHERE reference_id = ${userId} ORDER BY name`)).rows.map((row) => row.name)
  return { userId, email, password, here: { cookie: cookiesOf(up) }, passkey, signIn, signedInWith, standing, keys }
}

/** The CLI's sign-in, approved by `approver`; its session's id. */
async function deviceSignIn(approver: Headers_, typed = (code: string) => code): Promise<string> {
  const { device_code, user_code } = (await (await post(`/device/code`, { client_id: `exponential-cli` })).json()) as Record<string, string>
  await get(`/device?user_code=${user_code}`, approver)
  expect((await post(`/device/approve`, { userCode: typed(user_code!) }, approver)).status).toBe(200)
  const res = await post(`/device/token`, { grant_type: `urn:ietf:params:oauth:grant-type:device_code`, device_code, client_id: `exponential-cli` })
  return sessionOf(((await res.json()) as { access_token: string }).access_token)
}
const sessionOf = async (token: string) => (await db.execute<{ id: string }>(sql`SELECT id FROM auth_sessions WHERE token = ${token}`)).rows[0]!.id

async function reset(userId: string, newPassword: string) {
  const token = randomBytes(12).toString(`hex`)
  await (await auth.$context).internalAdapter.createVerificationValue({ value: userId, identifier: `reset-password:${token}`, expiresAt: new Date(Date.now() + 600_000) })
  expect((await post(`/reset-password`, { newPassword, token })).status).toBe(200)
}

beforeEach(() => {
  mails.length = 0
  cut.length = 0
})
afterAll(async () => {
  if (ready.ok) for (const id of users) await db.execute(sql`DELETE FROM users WHERE id = ${id}`)
})

describe.skipIf(!ready.ok)(`what a passkey or linked login let in`, () => {
  it(`a computer on a sign-in and on a key it made is signed out with the sign-in`, async () => {
    const p = await person()
    const by = await p.signIn(passkeyWay(await p.passkey(`Laptop`)))
    await mutate(`users.mintPersonalApiKey`, { name: `made` }, by.headers)
    const [made] = (await db.execute<{ id: string }>(sql`SELECT id FROM apikeys WHERE reference_id = ${p.userId} AND name = 'made'`)).rows
    await db.execute(sql`INSERT INTO devices (user_id, device_id, label, kind) VALUES (${p.userId}, 'pc', 'pc', 'server')`)
    await db.execute(sql`INSERT INTO device_sign_ins (user_id, device_id, sign_in_id) VALUES (${p.userId}, 'pc', ${by.id}), (${p.userId}, 'pc', ${made!.id})`)
    await db.transaction((tx) => endSignInsInTx(tx, p.userId, [by.id]))
    expect(await count(sql`SELECT count(*) AS n FROM devices WHERE user_id = ${p.userId} AND signed_out`)).toBe(1)
  })

  it(`is carried on by install links, device codes and keys, and ends with the passkey`, async () => {
    const p = await person()
    const [key, other] = [await p.passkey(`iPhone`), await p.passkey(`Old`)]
    const by = await p.signIn(passkeyWay(key))
    const byOther = await p.signIn(passkeyWay(other))
    const link = (await mutate(`devices.createInstallToken`, undefined, by.headers)).data!.token!
    const redeemed = await redeemInstallTokenRequest(request(`/api/cli/install-token/redeem`, {}, { token: link }))
    const linked = await sessionOf(((await redeemed.json()) as { access_token: string }).access_token)
    const cli = await deviceSignIn(by.headers)
    expect([await p.signedInWith(linked), await p.signedInWith(cli)]).toEqual([passkeyWay(key), passkeyWay(key)])
    const open = (await mutate(`devices.createInstallToken`, undefined, by.headers)).data!.token!
    expect(open).toBeTruthy()
    // A key outlives the sign-out of the sign-in that made it.
    const gone = await p.signIn(passkeyWay(key))
    await mutate(`users.mintPersonalApiKey`, { name: `left behind` }, gone.headers)
    await db.execute(sql`DELETE FROM auth_sessions WHERE id = ${gone.id}`)
    await mutate(`users.mintPersonalApiKey`, { name: `mine` }, p.here)
    await db.execute(sql`INSERT INTO oauth2_clients (id, name, client_id, redirect_uris, token_endpoint_auth_method, disabled, created_at, updated_at)
      VALUES (${key}, 'Client', ${key}, ARRAY['http://localhost/cb'], 'none', false, now(), now())`)
    await db.execute(sql`INSERT INTO mcp_sign_ins (user_id, client_id, authorization_code_id, all_teams, signed_in_with) VALUES (${p.userId}, ${key}, ${key}, true, ${passkeyWay(key)}), (${p.userId}, ${key}, ${other}, true, ${passkeyWay(other)})`)

    // Computers on it: one that has nothing else, one that has another sign-in, one on a token.
    await db.execute(sql`INSERT INTO devices (user_id, device_id, label, kind) SELECT ${p.userId}, d, d, 'server' FROM unnest(ARRAY['alone', 'both', 'token', 'elsewhere']) d`)
    const [token] = (await db.execute<{ id: string }>(sql`SELECT id FROM apikeys WHERE reference_id = ${p.userId} AND name = 'left behind'`)).rows
    await db.execute(sql`INSERT INTO device_sign_ins (user_id, device_id, sign_in_id) VALUES (${p.userId}, 'alone', ${cli}), (${p.userId}, 'alone', 'long-gone'),
      (${p.userId}, 'both', ${cli}), (${p.userId}, 'both', ${byOther.id}), (${p.userId}, 'token', ${token!.id}), (${p.userId}, 'elsewhere', ${byOther.id})`)
    // What registered on the token, and on the other passkey's sign-in.
    const endpoints = [token!.id, byOther.id].map((signInId) => ({ signInId, endpoint: randomBytes(32).toString(`hex`) }))
    for (const { signInId, endpoint } of endpoints)
      await db.execute(sql`INSERT INTO installs (user_id, kind, sign_in_id, endpoint_id, x25519_public) VALUES (${p.userId}, 'desktop', ${signInId}, ${endpoint}, ${randomBytes(32).toString(`base64url`)})`)

    expect((await mutate(`users.deletePasskey`, { id: key }, p.here)).status).toBe(200)
    const standing = await p.standing()
    expect(standing).toHaveLength(2)
    const out = await db.execute<{ id: string }>(sql`SELECT device_id AS id FROM devices WHERE user_id = ${p.userId} AND signed_out ORDER BY 1`)
    expect(out.rows.map((row) => row.id)).toEqual([`alone`, `token`])
    const revoked = await db.execute<{ id: string }>(sql`SELECT sign_in_id AS id FROM installs WHERE user_id = ${p.userId} AND revoked_at IS NOT NULL`)
    expect(revoked.rows.map((row) => row.id)).toEqual([token!.id])
    expect(standing).toContain(byOther.id)
    expect(await p.keys()).toEqual([`mine`])
    expect(await count(sql`SELECT count(*) AS n FROM mcp_sign_ins WHERE user_id = ${p.userId}`)).toBe(1)
    expect(await count(sql`SELECT count(*) AS n FROM cli_install_tokens WHERE user_id = ${p.userId} AND used_at IS NULL`)).toBe(0)
    await db.execute(sql`DELETE FROM oauth2_clients WHERE client_id = ${key}`)
  })

  it(`the sign-in that removes its own passkey stays, with its keys; the endpoint does the same`, async () => {
    const p = await person()
    const [one, two] = [await p.passkey(`One`), await p.passkey(`Two`)]
    for (const [key, remove] of [
      [one, (h: Headers_) => mutate(`users.deletePasskey`, { id: one }, h)],
      [two, (h: Headers_) => post(`/passkey/delete-passkey`, { id: two }, h)],
    ] as const) {
      const [asks, falls] = [await p.signIn(passkeyWay(key)), await p.signIn(passkeyWay(key))]
      await mutate(`users.mintPersonalApiKey`, { name: `kept ${key}` }, asks.headers)
      await mutate(`users.mintPersonalApiKey`, { name: `ended ${key}` }, falls.headers)
      cut.length = 0
      expect((await remove(asks.headers)).status).toBe(200)
      // What is open on the relay goes too.
      expect(cut).toEqual([p.userId])
      const standing = await p.standing()
      expect(standing).toContain(asks.id)
      expect(standing).not.toContain(falls.id)
      expect(await p.keys()).toContain(`kept ${key}`)
      expect(await p.keys()).not.toContain(`ended ${key}`)
    }
  })

  it(`nobody ends another person's sign-ins by naming their passkey`, async () => {
    const [p, stranger] = [await person(), await person()]
    const key = await p.passkey(`iPhone`)
    const by = await p.signIn(passkeyWay(key))
    expect((await post(`/passkey/delete-passkey`, { id: key }, stranger.here)).ok).toBe(false)
    expect((await mutate(`users.deletePasskey`, { id: key }, stranger.here)).status).toBe(404)
    expect(await p.standing()).toContain(by.id)
  })

  it(`a sign-in with a linked login is known by it, and ends when it is unlinked`, async () => {
    const p = await person()
    const github = { id: Math.floor(Math.random() * 1e9), login: `someone`, name: `Someone`, avatar_url: `` }
    await db.execute(sql`INSERT INTO accounts (id, account_id, provider_id, user_id, created_at, updated_at) VALUES (${id8()}, ${String(github.id)}, 'github', ${p.userId}, '2026-05-12', now())`)
    const real = globalThis.fetch
    vi.stubGlobal(`fetch`, async (input: Parameters<typeof fetch>[0], init?: RequestInit) => {
      const url = String(input instanceof Request ? input.url : input)
      if (url.includes(`/login/oauth/access_token`)) return Response.json({ access_token: `t`, token_type: `bearer`, scope: `` })
      if (url.endsWith(`/user/emails`)) return Response.json([{ email: p.email, primary: true, verified: true }])
      if (url.includes(`github.com`)) return Response.json(github)
      return real(input, init)
    })
    try {
      const begun = await post(`/sign-in/social`, { provider: `github`, callbackURL: `/`, disableRedirect: true })
      const state = new URL(((await begun.json()) as { url: string }).url).searchParams.get(`state`)!
      await get(`/callback/github?code=c&state=${state}`, { cookie: cookiesOf(begun) })
      const by = await count(sql`SELECT count(*) AS n FROM auth_sessions WHERE user_id = ${p.userId} AND signed_in_with = ${providerWay(`github`)}`)
      expect(by).toBe(1)
      expect((await mutate(`users.unlinkSignInMethod`, { providerId: `github` }, p.here)).status).toBe(200)
      expect(cut).toEqual([p.userId])
      expect(await p.standing()).toHaveLength(1)
    } finally {
      vi.stubGlobal(`fetch`, real)
    }
  })

  it(`reads the passkey from the request, and takes back a session whose passkey went meanwhile`, async () => {
    const p = await person()
    const key = await p.passkey(null)
    expect(await wayOfRequest(db, { path: `/passkey/verify-authentication`, body: { response: { id: `cred-${key}` } } })).toBe(passkeyWay(key))
    expect(await wayOfRequest(db, { path: `/sign-in/email`, body: {} })).toBeNull()
    const by = await p.signIn(null)
    const session = { id: by.id, userId: p.userId, signedInWith: passkeyWay(key) }
    await assertWayStands(db, session)
    await db.execute(sql`DELETE FROM passkeys WHERE id = ${key}`)
    await expect(assertWayStands(db, session)).rejects.toThrow()
    expect(await p.standing()).not.toContain(by.id)
  })

  it(`a device code counts however it is typed`, async () => {
    const p = await person()
    const key = await p.passkey(`iPhone`)
    const by = await p.signIn(passkeyWay(key))
    const spaced = (code: string) => `${code.slice(0, 4)} ${code.slice(4)}`.toLowerCase()
    expect(await p.signedInWith(await deviceSignIn(by.headers, spaced))).toBe(passkeyWay(key))
    expect(await p.signedInWith(await deviceSignIn(p.here, spaced))).toBeNull()
  })

  it(`a code approved while it is polled carries the way; an approval whose sign-in just went is refused`, async () => {
    const p = await person()
    const key = await p.passkey(`iPhone`)
    const by = await p.signIn(passkeyWay(key))
    const { adapter } = await auth.$context
    // The adapter's own, below its wrappers.
    const find = Object.getOwnPropertyDescriptor(adapter, `findOne`)!.value as typeof adapter.findOne
    /** Runs `first` right before the endpoint looks the code up. */
    const beforeLookup = (first: () => Promise<unknown>) => {
      let done = false
      adapter.findOne = (async (arg: Parameters<typeof find>[0]) => {
        if (arg.model === `deviceCode` && !done) {
          done = true
          await first()
        }
        return find(arg)
      }) as typeof find
      return () => expect(done).toBe(true)
    }
    const begin = async () => {
      const code = (await (await post(`/device/code`, { client_id: `exponential-cli` })).json()) as Record<string, string>
      await get(`/device?user_code=${code.user_code}`, by.headers)
      return { approve: () => post(`/device/approve`, { userCode: code.user_code }, by.headers), poll: () => post(`/device/token`, { grant_type: `urn:ietf:params:oauth:grant-type:device_code`, device_code: code.device_code, client_id: `exponential-cli` }) }
    }
    try {
      const one = await begin()
      const ran = beforeLookup(async () => expect((await one.approve()).status).toBe(200))
      const token = ((await (await one.poll()).json()) as { access_token: string }).access_token
      ran()
      expect(await p.signedInWith(await sessionOf(token))).toBe(passkeyWay(key))

      adapter.findOne = find
      const two = await begin()
      const ranToo = beforeLookup(async () => expect((await mutate(`users.deletePasskey`, { id: key }, p.here)).status).toBe(200))
      expect((await two.approve()).ok).toBe(false)
      ranToo()
      adapter.findOne = find
      expect((await two.poll()).ok).toBe(false)
      expect(await p.standing()).toHaveLength(1)
    } finally {
      adapter.findOne = find
    }
  })

  it(`a session made beside a new passkey goes with the sign-in that asked`, async () => {
    const p = await person()
    const [asker, made] = [await p.signIn(null), await p.signIn(null)]
    const ctx = { path: `/passkey/verify-registration`, context: { session: { session: { id: asker.id } } } }
    await assertAskerStands(db, { id: made.id, userId: p.userId }, ctx)
    expect(await p.standing()).toContain(made.id)
    await db.execute(sql`DELETE FROM auth_sessions WHERE id = ${asker.id}`)
    await expect(assertAskerStands(db, { id: made.id, userId: p.userId }, ctx)).rejects.toThrow()
    expect(await p.standing()).not.toContain(made.id)
  })

  it(`a passkey removed while it signs in lets nobody in; a new one is let in by the sign-in that adds it`, async () => {
    const p = await person()
    const key = await p.passkey(`iPhone`)
    const by = await p.signIn(passkeyWay(key))
    expect(await wayOfRequest(db, { path: `/passkey/verify-registration`, body: {}, context: { session: { session: { id: by.id } } } })).toBe(passkeyWay(key))
    await expect(wayOfRequest(db, { path: `/passkey/verify-registration`, body: {} })).rejects.toThrow()
    await db.execute(sql`DELETE FROM passkeys WHERE id = ${key}`)
    await expect(wayOfRequest(db, { path: `/passkey/verify-authentication`, body: { response: { id: `cred-${key}` } } })).rejects.toThrow()
  })

  it(`a removal waits for a password change before it touches the row`, async () => {
    const p = await person()
    const [spare, key] = [await p.passkey(`Spare`), await p.passkey(`iPhone`)]
    for (const [name, json, rows] of [
      [`users.deletePasskey`, { id: key }, sql`UPDATE passkeys SET counter = 1 WHERE id = ${key}`],
      [`users.unlinkSignInMethod`, { providerId: `credential` }, sql`UPDATE accounts SET updated_at = now() WHERE user_id = ${p.userId}`],
    ] as const) {
      // What a password change does: the person's lock, then the row.
      const removal = await db.transaction(async (tx) => {
        await lockRemovals(tx, p.userId)
        const { rows: [me] } = await tx.execute<{ pid: number }>(sql`SELECT pg_backend_pid() AS pid`)
        const asked = mutate(name, json, p.here)
        await vi.waitFor(async () => expect(await count(sql`SELECT count(*) AS n FROM pg_stat_activity WHERE ${me!.pid} = ANY(pg_blocking_pids(pid))`)).toBe(1))
        await tx.execute(sql`SET LOCAL lock_timeout = '500ms'`)
        await tx.execute(rows)
        return { asked }
      })
      expect((await removal.asked).status).toBe(200)
    }
    expect(await count(sql`SELECT count(*) AS n FROM passkeys WHERE id = ${spare}`)).toBe(1)
  })

  it(`webhooks, open streams and push registrations end with it too`, async () => {
    const p = await person()
    const [key, other] = [await p.passkey(`iPhone`), await p.passkey(`Old`)]
    const [by, byOther] = [await p.signIn(passkeyWay(key)), await p.signIn(passkeyWay(other))]
    for (const [signIn, way] of [[by.id, passkeyWay(key)], [byOther.id, passkeyWay(other)]] as const) {
      await db.execute(sql`INSERT INTO event_webhook_subscriptions (public_id, user_id, name, arguments_key, url, secret_ciphertext, position_tx_id, position_seq, signed_in_with)
        VALUES (${`sub_${id8()}`}, ${p.userId}, 'issue.created', '{}', ${`https://${id8()}.test`}, 'x', '1', 1, ${way})`)
      await db.execute(sql`INSERT INTO fcm_tokens (user_id, token, platform, sign_in_id) VALUES (${p.userId}, ${id8()}, 'ios', ${signIn})`)
    }
    const { serveEventsStream } = await import(`@/lib/emcp/events-mcp`)
    const { FULL_ACCESS } = await import(`@/lib/emcp/scope`)
    const { rows } = await db.execute<{ id: string }>(sql`INSERT INTO teams (name, slug) VALUES ('Core', ${`way-${id8()}`}) RETURNING id`)
    const teamId = rows[0]!.id
    await db.execute(sql`INSERT INTO team_members (team_id, user_id, role) VALUES (${teamId}, ${p.userId}, 'member')`)
    const stop = new AbortController()
    try {
      const open = async (credentialId: string) => {
        const res = await serveEventsStream({ userId: p.userId, access: FULL_ACCESS, since: Date.now(), credentialId }, { id: 1, params: { name: `issue.created`, heartbeatMs: 1000 } }, { signal: stop.signal })
        expect(res.headers.get(`content-type`)).toBe(`text/event-stream`)
        const state = { closed: false }
        void (async () => {
          for await (const _ of res.body as unknown as AsyncIterable<Uint8Array>);
          state.closed = true
        })()
        return state
      }
      const [ends, stays] = [await open(by.id), await open(byOther.id)]
      expect((await mutate(`users.deletePasskey`, { id: key }, p.here)).status).toBe(200)
      const left = await db.execute<{ way: string }>(sql`SELECT signed_in_with AS way FROM event_webhook_subscriptions WHERE user_id = ${p.userId} AND terminated_at IS NULL`)
      expect(left.rows.map((row) => row.way)).toEqual([passkeyWay(other)])
      const phones = await db.execute<{ id: string }>(sql`SELECT sign_in_id AS id FROM fcm_tokens WHERE user_id = ${p.userId}`)
      expect(phones.rows.map((row) => row.id)).toEqual([byOther.id])
      await vi.waitFor(() => expect(ends.closed).toBe(true), { timeout: 20_000, interval: 200 })
      expect(stays.closed).toBe(false)
    } finally {
      stop.abort()
      await db.execute(sql`DELETE FROM teams WHERE id = ${teamId}`)
    }
  }, 40_000)

  it(`the way is not sent to clients`, async () => {
    const p = await person()
    const by = await p.signIn(passkeyWay(await p.passkey(`iPhone`)))
    expect(await (await get(`/get-session`, by.headers)).text()).not.toContain(`signedInWith`)
  })

  it(`a reset mails the passkeys and linked logins that are left, and nothing when there are none`, async () => {
    const [p, plain] = [await person(), await person()]
    await p.passkey(`iPhone`)
    await db.execute(sql`INSERT INTO accounts (id, account_id, provider_id, user_id, created_at, updated_at) VALUES (${id8()}, ${id8()}, 'github', ${p.userId}, '2026-05-12', now())`)
    await reset(plain.userId, `${plain.password}-2`)
    // A reset that is the first proof of the address leaves none (first-proof.ts).
    await db.execute(sql`UPDATE users SET email_verified = true WHERE id = ${p.userId}`)
    expect(mails).toEqual([])
    await reset(p.userId, `${p.password}-2`)
    await vi.waitFor(() => expect(mails).toHaveLength(1))
    expect(mails).toEqual([{ to: p.email, ways: [`Passkey "iPhone", added 3 December 2026`, `GitHub, linked 12 May 2026`], url: `${BASE}/settings/account` }])
    await vi.waitFor(async () => expect(await count(sql`SELECT count(*) AS n FROM email_deliveries WHERE user_id = ${p.userId} AND kind = 'password_changed'`)).toBe(1))
  })

  it(`the mail waits for an end that is still due`, async () => {
    const p = await person()
    await p.passkey(`iPhone`)
    const mine = () => mails.filter((mail) => mail.to === p.email).length
    await db.execute(sql`INSERT INTO access_ends (user_id, due_at) VALUES (${p.userId}, now()) ON CONFLICT (user_id) DO UPDATE SET due_at = now()`)
    const sent = sendRemainingWaysIn(db, p.userId, 20)
    await new Promise((done) => setTimeout(done, 100))
    expect(mine()).toBe(0)
    await db.execute(sql`UPDATE access_ends SET due_at = NULL WHERE user_id = ${p.userId}`)
    await sent
    expect(mine()).toBe(1)
  })

  it(`a passkey's name in the mail is a name, never a link or a second line`, () => {
    const line = (name: string | null) => remainingWaysIn({ passkeyEnabled: true, passkeys: [{ id: `1`, name, createdAt: null }], providers: [] } as never)[0]
    expect(line(` My\n\u202EiPhone `)).toBe(`Passkey "My iPhone"`)
    for (const name of [null, ``, `Go to evil.example`, `https://evil`, `a@b`, `x`.repeat(61)]) expect(line(name)).toBe(`Passkey`)
  })
})
