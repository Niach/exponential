// @vitest-environment node
// What stands for a person ends together (end-access.ts), against the REAL
// migrated Postgres and the PRODUCTION auth config.
import { randomBytes } from "node:crypto"
import { afterAll, describe, expect, it, vi } from "vitest"
import { probeRealDb } from "@/test/real-db"

const BASE = `http://localhost:3000`
process.env.BETTER_AUTH_URL = BASE
process.env.BETTER_AUTH_SECRET ||= `real-db-end-access-secret-0123456789`
process.env.AUTH_RATE_LIMIT_ENABLED = `false`
process.env.AUTH_SIGNUP_ENABLED = `true`
process.env.GITHUB_APP_CLIENT_ID = `client`
process.env.GITHUB_APP_CLIENT_SECRET = `secret`
vi.mock(`@/lib/conversion/events`, () => ({ recordConversionEvent: async () => {} }))

const ready = await probeRealDb(`SELECT EXISTS (SELECT 1 FROM information_schema.tables WHERE table_name = 'mcp_sign_ins') AS ok`)
if (!ready.ok) console.info(`[end-access.real-db] skipped: ${ready.reason}`)

const { db } = await import(`@/db/connection`)
const { sql } = await import(`drizzle-orm`)
const { auth } = await import(`@/lib/auth`)
const { hashOAuthToken } = await import(`@/lib/auth/oauth-token-hash`)
const { hashInstallToken } = await import(`@/lib/auth/cli-install-token`)
const { mintRepoToken, verifyRepoToken } = await import(`@/lib/ecode/repo-token`)
const { assertLinkStands, assertSignInStands } = await import(`./end-access-plugin`)
const { runEndAccessRetry } = await import(`./end-access-retry`)
const endAccessModule = await import(`./end-access`)
const { noteSignedInAgain } = await import(`./device-sign-ins`)
const { handleGitRequest } = await import(`@/lib/ecode/git-routes`)
const { invalidateSessionCache, resolveSession } = await import(`./resolve-bearer`)
const { Route: AuthRoute } = await import(`@/routes/api/auth/$`)
const { Route: TrpcRoute } = await import(`@/routes/api/trpc/$`)
const { Route: McpRoute } = await import(`@/routes/api/mcp`)

type Headers_ = Record<string, string>
type Handlers = { options: { server: { handlers: { POST: (ctx: { request: Request }) => Promise<Response> } } } }
const handler = (route: unknown) => (route as Handlers).options.server.handlers.POST
const request = (path: string, headers: Headers_, json: unknown) =>
  new Request(`${BASE}${path}`, {
    method: `POST`,
    headers: { origin: BASE, "content-type": `application/json`, accept: `application/json, text/event-stream`, ...headers },
    body: JSON.stringify(json),
  })
const post = (path: string, json: unknown, headers: Headers_ = {}) => handler(AuthRoute)({ request: request(`/api/auth${path}`, headers, json) })
const mutate = async (name: string, json: unknown, headers: Headers_) => {
  const res = await handler(TrpcRoute)({ request: request(`/api/trpc/${name}`, headers, json) })
  return { status: res.status, data: ((await res.json()) as { result?: { data: Record<string, string> } }).result?.data }
}
const cookiesOf = (res: Response) => res.headers.getSetCookie().map((line) => line.split(`;`)[0]!).join(`; `)
const id8 = () => crypto.randomUUID().slice(0, 8)
const made = { users: [] as string[], clients: [] as string[] }

const count = async (query: ReturnType<typeof sql>) => Number((await db.execute<{ n: string }>(query)).rows[0]!.n)

/** A person with one of everything, made from `computer`. */
async function world() {
  const email = `access-${id8()}@sign-ins.test`
  const password = `pw-${randomBytes(9).toString(`hex`)}`
  const up = await post(`/sign-up/email`, { email, password, name: `Tester` })
  const userId = ((await up.json()) as { user: { id: string } }).user.id
  made.users.push(userId)
  const signIn = async (pw = password) => {
    const res = await post(`/sign-in/email`, { email, password: pw })
    return { status: res.status, cookie: cookiesOf(res) }
  }
  const here = { cookie: cookiesOf(up) }
  const computer = await signIn()
  const agentKey = (await mutate(`users.mintPersonalApiKey`, { name: `Computer`, purpose: `agent` }, { cookie: computer.cookie })).data!.key!
  const ownKey = (await mutate(`users.mintPersonalApiKey`, { name: `Script` }, { cookie: here.cookie })).data!.key!
  const client = `client-${id8()}`
  made.clients.push(client)
  const mcpToken = `tok-${crypto.randomUUID()}`
  await db.execute(sql`INSERT INTO oauth2_clients (id, name, client_id, redirect_uris, token_endpoint_auth_method, disabled, created_at, updated_at)
    VALUES (${client}, 'Client', ${client}, ARRAY['http://localhost/cb'], 'none', false, now(), now())`)
  await db.execute(sql`INSERT INTO mcp_sign_ins (user_id, client_id, authorization_code_id, all_teams) VALUES (${userId}, ${client}, ${client}, true)`)
  await db.execute(sql`INSERT INTO oauth2_access_tokens (id, token, client_id, authorization_code_id, user_id, scopes, expires_at, created_at)
    VALUES (${client}, ${hashOAuthToken(mcpToken)}, ${client}, ${client}, ${userId}, ARRAY['openid'], (now() AT TIME ZONE 'UTC') + interval '1 hour', now())`)
  await db.execute(sql`INSERT INTO installs (user_id, kind, sign_in_id, endpoint_id, x25519_public)
    SELECT user_id, 'daemon', id, md5(id) || md5(id), 'x' FROM auth_sessions WHERE user_id = ${userId}`)
  await db.execute(sql`INSERT INTO device_sign_ins (user_id, device_id, sign_in_id) SELECT user_id, 'pc', id FROM auth_sessions WHERE user_id = ${userId}`)
  const link = (await mutate(`devices.createInstallToken`, undefined, { cookie: here.cookie })).data!.token!
  await db.execute(sql`INSERT INTO fcm_tokens (user_id, token, platform) VALUES (${userId}, ${client}, 'ios')`)
  await db.execute(sql`INSERT INTO event_webhook_subscriptions (public_id, user_id, name, arguments_key, url, secret_ciphertext, position_tx_id, position_seq)
    VALUES (${client}, ${userId}, 'issue.created', '{}', 'https://hooks.test', 's', '1', 1)`)

  const signedIn = async (headers: Headers_) => {
    invalidateSessionCache()
    return (await resolveSession(request(`/api/trpc/x`, headers, {})))?.user?.id === userId
  }
  const mcp = async (token: string) => {
    const message = { jsonrpc: `2.0`, id: 1, method: `tools/list`, params: {} }
    return (await handler(McpRoute)({ request: request(`/api/mcp`, { authorization: `Bearer ${token}` }, message) })).status
  }
  const stands = async () => ({
    here: await signedIn({ cookie: here.cookie }),
    computer: await signedIn({ cookie: computer.cookie }),
    agentKey: await mcp(agentKey),
    ownKey: await mcp(ownKey),
    ownKeyApi: await signedIn({ "x-api-key": ownKey }),
    mcpClient: await mcp(mcpToken),
    installs: await count(sql`SELECT count(*) AS n FROM installs WHERE user_id = ${userId} AND revoked_at IS NULL`),
    link: await count(sql`SELECT count(*) AS n FROM cli_install_tokens WHERE token_hash = ${hashInstallToken(link)} AND expires_at > now()`),
    phones: await count(sql`SELECT count(*) AS n FROM fcm_tokens WHERE user_id = ${userId}`),
    webhooks: await count(sql`SELECT count(*) AS n FROM event_webhook_subscriptions WHERE user_id = ${userId} AND terminated_at IS NULL`),
    webhooksTold: await count(sql`SELECT count(*) AS n FROM event_webhook_deliveries d JOIN event_webhook_subscriptions s ON s.id = d.subscription_id WHERE s.user_id = ${userId} AND d.kind = 'terminated'`),
  })
  return { userId, email, password, here, signIn, stands, signedIn, mcp }
}

const ALL = { here: true, computer: true, agentKey: 200, ownKey: 200, ownKeyApi: true, mcpClient: 200, installs: 2, link: 1, phones: 1, webhooks: 1, webhooksTold: 0 }
const NOTHING = { here: false, computer: false, agentKey: 401, ownKey: 401, ownKeyApi: false, mcpClient: 401, installs: 0, link: 0, phones: 0, webhooks: 0, webhooksTold: 1 }

async function resetByLink(userId: string, newPassword: string) {
  const token = randomBytes(12).toString(`hex`)
  await (await auth.$context).internalAdapter.createVerificationValue({ value: userId, identifier: `reset-password:${token}`, expiresAt: new Date(Date.now() + 600_000) })
  return () => post(`/reset-password`, { newPassword, token })
}

afterAll(async () => {
  if (!ready.ok) return
  for (const id of made.users) await db.execute(sql`DELETE FROM users WHERE id = ${id}`)
  for (const id of made.clients) await db.execute(sql`DELETE FROM oauth2_clients WHERE client_id = ${id}`)
})

describe.skipIf(!ready.ok)(`what stands for a person ends together`, () => {
  it(`a password reset ends all of it, and nobody else's; a computer that signs in again works`, async () => {
    const [w, other] = [await world(), await world()]
    expect(await w.stands()).toEqual(ALL)
    const [use, second] = [await resetByLink(w.userId, `${w.password}-2`), await resetByLink(w.userId, `${w.password}-3`)]
    expect((await use()).status).toBe(200)
    expect(await w.stands()).toEqual(NOTHING)
    expect(await other.stands()).toEqual(ALL)
    // An earlier link in the mailbox is spent too.
    expect((await second()).status).toBe(400)

    expect((await w.signIn()).status).toBe(401)
    const again = await w.signIn(`${w.password}-2`)
    expect(await w.signedIn({ cookie: again.cookie })).toBe(true)
    const key = (await mutate(`users.mintPersonalApiKey`, { name: `Computer`, purpose: `agent` }, { cookie: again.cookie })).data!.key!
    expect(await w.mcp(key)).toBe(200)
  })

  it(`a plain password change ends nothing`, async () => {
    const w = await world()
    expect((await post(`/change-password`, { currentPassword: w.password, newPassword: `${w.password}-2` }, w.here)).status).toBe(200)
    expect(await w.stands()).toEqual(ALL)
  })

  it(`a password change that ends the others leaves the sign-in it answers with`, async () => {
    const w = await world()
    const res = await post(`/change-password`, { currentPassword: w.password, newPassword: `${w.password}-2`, revokeOtherSessions: true }, w.here)
    expect(res.status).toBe(200)
    expect(await w.stands()).toEqual(NOTHING)
    expect(await w.signedIn({ cookie: cookiesOf(res) })).toBe(true)
  })

  it(`ending the other sign-ins leaves the one that asked, ending every one leaves none`, async () => {
    const [w, all] = [await world(), await world()]
    expect((await post(`/revoke-other-sessions`, {}, w.here)).status).toBe(200)
    expect(await w.stands()).toEqual({ ...NOTHING, here: true, installs: 1 })
    expect((await post(`/revoke-sessions`, {}, all.here)).status).toBe(200)
    expect(await all.stands()).toEqual(NOTHING)
  })

  it(`a computer that was signed out says so until it is back on a sign-in that stands`, async () => {
    const [w, other] = [await world(), await world()]
    await db.execute(sql`INSERT INTO devices (user_id, device_id, label, kind)
      VALUES (${w.userId}, 'pc', 'pc', 'server'), (${w.userId}, 'laptop', 'laptop', 'desktop'), (${other.userId}, 'pc', 'pc', 'server')`)
    const out = async (userId = w.userId) =>
      (await db.execute<{ id: string }>(sql`SELECT device_id AS id FROM devices WHERE user_id = ${userId} AND signed_out ORDER BY 1`)).rows.map((row) => row.id)
    // The computer of the sign-in that stays is known by its link, or by its install alone.
    const [me] = (await db.execute<{ id: string }>(sql`SELECT id FROM auth_sessions WHERE user_id = ${w.userId} ORDER BY created_at LIMIT 1`)).rows
    await endAccessModule.endAccess(db, w.userId, me!.id)
    expect(await out()).toEqual([`laptop`])
    await db.execute(sql`UPDATE installs SET device_id = (SELECT id FROM devices WHERE user_id = ${w.userId} AND device_id = 'laptop') WHERE sign_in_id = ${me!.id}`)
    await db.execute(sql`UPDATE devices SET signed_out = false WHERE user_id = ${w.userId}`)
    await endAccessModule.endAccess(db, w.userId, me!.id)
    expect(await out()).toEqual([])

    await endAccessModule.endAccess(db, w.userId)
    expect(await out()).toEqual([`laptop`, `pc`])
    expect(await out(other.userId)).toEqual([])

    const again = await w.signIn()
    const beat = await mutate(`devices.heartbeat`, { deviceId: `pc`, activeSessions: 0, defaultsSyncedAt: null }, { cookie: again.cookie })
    expect(beat.status).toBe(200)
    expect(await out()).toEqual([`laptop`])
    const registered = await mutate(`devices.register`, { deviceId: `laptop`, label: `laptop`, agents: [], kind: `desktop`, doctor: { checkedAt: new Date().toISOString(), items: [] }, launch: true }, { cookie: again.cookie })
    expect(registered.status).toBe(200)
    expect(await out()).toEqual([])
    // A beat that began on a sign-in that has ended changes nothing.
    await endAccessModule.endAccess(db, w.userId)
    await noteSignedInAgain(db, { userId: w.userId, deviceId: `pc` }, me!.id)
    expect(await out()).toEqual([`laptop`, `pc`])
  })

  it(`a team whose computer was signed out is told: its owners and the member, not the others`, async () => {
    const [w, owner, mate] = [await world(), await world(), await world()]
    const { rows } = await db.execute<{ id: string }>(sql`INSERT INTO teams (name, slug) VALUES ('Core', ${`access-${id8()}`}) RETURNING id`)
    const teamId = rows[0]!.id
    try {
      await db.execute(sql`INSERT INTO team_members (team_id, user_id, role) VALUES (${teamId}, ${owner.userId}, 'owner'), (${teamId}, ${w.userId}, 'member'), (${teamId}, ${mate.userId}, 'member')`)
      const device = (deviceId: string, seen: string, team: string | null) =>
        db.execute(sql`INSERT INTO devices (user_id, device_id, label, kind, last_seen_at, runner_team_ids)
          VALUES (${w.userId}, ${deviceId}, ${deviceId}, 'server', now() - ${seen}::interval, ${team ? sql`ARRAY[${team}]::uuid[]` : sql`'{}'::uuid[]`})`)
      await device(`builder`, `1 minute`, teamId)
      await device(`old builder`, `30 days`, teamId)
      await device(`laptop`, `1 minute`, null)
      expect((await (await resetByLink(w.userId, `${w.password}-2`))()).status).toBe(200)
      const told = await db.execute<{ who: string; title: string; body: string }>(sql`SELECT user_id AS who, title, body FROM notifications WHERE team_id = ${teamId}`)
      expect(told.rows.map((row) => row.who).sort()).toEqual([w.userId, owner.userId].sort())
      expect(new Set(told.rows.map((row) => `${row.title}: ${row.body}`))).toEqual(new Set([`builder was signed out: It takes no work for Core until Tester signs in on it again.`]))
    } finally {
      await db.execute(sql`DELETE FROM teams WHERE id = ${teamId}`)
    }
  })

  it(`ends what belongs to the bearer that asked, not to a cookie sent beside it`, async () => {
    const [w, other] = [await world(), await world()]
    const signedInAs = async () => {
      const res = await post(`/sign-in/email`, { email: w.email, password: w.password })
      return { authorization: `Bearer ${((await res.json()) as { token: string }).token}` }
    }
    const [alone, beside] = [await signedInAs(), await signedInAs()]
    expect((await post(`/revoke-other-sessions`, {}, alone)).status).toBe(200)
    expect(await w.stands()).toEqual(NOTHING)
    expect(await w.signedIn(alone)).toBe(true)
    expect(await w.signedIn(beside)).toBe(false)
    expect((await post(`/revoke-sessions`, {}, { ...alone, cookie: other.here.cookie })).status).toBe(200)
    expect(await w.signedIn(alone)).toBe(false)
    expect(await other.stands()).toEqual(ALL)
  })

  /** `end` instead of the transaction that ends everything. */
  const insteadOfEnd = (end: () => Promise<never>) => {
    const real = db.transaction.bind(db)
    const spy = vi.spyOn(db, `transaction`).mockImplementation(((run: Parameters<typeof real>[0], opts: Parameters<typeof real>[1]) =>
      String(run).includes(`endAccessInTx`) ? end() : real(run, opts)) as typeof real)
    return () => spy.mockRestore()
  }
  const due = (userId: string) => count(sql`SELECT count(*) AS n FROM access_ends WHERE user_id = ${userId} AND due_at IS NOT NULL`)

  it(`what could not end at once was due before the password, and is ended by the retry`, async () => {
    const w = await world()
    const use = await resetByLink(w.userId, `${w.password}-2`)
    const dueAtEnd: number[] = []
    const restore = insteadOfEnd(async () => {
      dueAtEnd.push(await due(w.userId))
      throw new Error(`connection lost`)
    })
    expect((await use()).status).toBe(200)
    restore()
    expect(dueAtEnd).toEqual([1, 1, 1])
    expect((await w.stands()).ownKey).toBe(200)
    await runEndAccessRetry()
    expect(await due(w.userId)).toBe(1)
    // Only this one is old enough: other test files share the database.
    await db.execute(sql`UPDATE access_ends SET due_at = due_at - interval '61 seconds' WHERE user_id = ${w.userId}`)
    await runEndAccessRetry()
    expect(await w.stands()).toEqual(NOTHING)
    expect(await due(w.userId)).toBe(0)
  })

  it(`a password change that ends the others is due before the password too`, async () => {
    const w = await world()
    let dueAtEnd = 0
    const restore = insteadOfEnd(async () => {
      dueAtEnd = await due(w.userId)
      throw new Error(`connection lost`)
    })
    await post(`/change-password`, { currentPassword: w.password, newPassword: `${w.password}-2`, revokeOtherSessions: true }, w.here)
    restore()
    expect(dueAtEnd).toBe(1)
  })

  it.each([false, true])(`a password change that a reset overtakes writes nothing (ends the others: %s)`, async (revokeOtherSessions) => {
    const w = await world()
    const { password } = await auth.$context
    const verify = password.verify
    // The old password was right; then the reset goes through, and the person signs in.
    let back = { cookie: `` }
    const spy = vi.spyOn(password, `verify`).mockImplementationOnce(async (input) => {
      const right = await verify(input)
      expect((await (await resetByLink(w.userId, `${w.password}-reset`))()).status).toBe(200)
      back = await w.signIn(`${w.password}-reset`)
      return right
    })
    const res = await post(`/change-password`, { currentPassword: w.password, newPassword: `${w.password}-late`, revokeOtherSessions }, w.here)
    spy.mockRestore()
    expect(res.status).toBe(401)
    expect(await w.signedIn({ cookie: back.cookie })).toBe(true)
    expect((await w.signIn(`${w.password}-late`)).status).toBe(401)
    expect((await w.signIn(`${w.password}-reset`)).status).toBe(200)
  })

  it(`many password changes at once leave connections for everybody else`, async () => {
    // Several people: one sign-in may try its password ten times in a row.
    const [other, ...people] = [await world(), await world(), await world(), await world()]
    const { password } = await auth.$context
    const verify = password.verify
    const N = 25
    // All of them write at the same moment.
    let arrived = 0
    let go = () => {}
    const all = new Promise<void>((done) => (go = done))
    const spy = vi.spyOn(password, `verify`).mockImplementation(async (input) => {
      const right = await verify(input)
      if (++arrived === N) go()
      await all
      return right
    })
    const changes = Promise.all(Array.from({ length: N }, (_, i) => {
      const w = people[i % people.length]!
      return post(`/change-password`, { currentPassword: w.password, newPassword: w.password }, w.here)
    }))
    await all
    const started = Date.now()
    expect(await other.signedIn({ cookie: other.here.cookie })).toBe(true)
    expect((await changes).map((res) => res.status)).toEqual(Array.from({ length: N }, () => 200))
    spy.mockRestore()
    // A checkout that found none free gives up after 5 s.
    expect(Date.now() - started).toBeLessThan(4000)
  })

  it(`a password that could not be written leaves nothing due`, async () => {
    const w = await world()
    const real = db.transaction.bind(db)
    const spy = vi.spyOn(db, `transaction`).mockImplementation(((run: Parameters<typeof real>[0], opts: Parameters<typeof real>[1]) =>
      String(run).includes(`write(tx)`) ? Promise.reject(new Error(`connection lost`)) : real(run, opts)) as typeof real)
    const res = await post(`/change-password`, { currentPassword: w.password, newPassword: `${w.password}-2`, revokeOtherSessions: true }, w.here)
    spy.mockRestore()
    expect(res.ok).toBe(false)
    expect(await due(w.userId)).toBe(0)
    expect((await w.signIn()).status).toBe(200)
  })

  it(`a sign-in with the old password that a reset overtakes is refused`, async () => {
    const w = await world()
    const { password } = await auth.$context
    const verify = password.verify
    const spy = vi.spyOn(password, `verify`).mockImplementationOnce(async (input) => {
      const right = await verify(input)
      expect((await (await resetByLink(w.userId, `${w.password}-reset`))()).status).toBe(200)
      return right
    })
    expect((await w.signIn()).status).toBe(401)
    spy.mockRestore()
    expect(await count(sql`SELECT count(*) AS n FROM auth_sessions WHERE user_id = ${w.userId}`)).toBe(0)
  })

  it(`an install link that is redeemed while everything ends signs nothing in`, async () => {
    const w = await world()
    const token = (await mutate(`devices.createInstallToken`, undefined, { cookie: w.here.cookie })).data!.token!
    const { redeemInstallTokenRequest } = await import(`./cli-install-token-redeem`)
    const spaces = await import(`@/lib/spaces/end`)
    const real = spaces.spaceIdsOf
    let signedInBetween = false
    let signedOut = () => {}
    const between = new Promise<void>((done) => (signedOut = done))
    // Its own request, not a part of the reset's.
    const late = between.then(() => redeemInstallTokenRequest(request(`/api/cli/install-token/redeem`, { "user-agent": `late` }, { token })))
    // The sign-ins are gone, the links are not yet.
    const spy = vi.spyOn(spaces, `spaceIdsOf`).mockImplementationOnce(async (...args) => {
      await new Promise((done) => setTimeout(done, 20))
      signedOut()
      await vi.waitFor(async () => expect(await count(sql`SELECT count(*) AS n FROM auth_sessions WHERE user_id = ${w.userId} AND user_agent = 'late'`)).toBe(1))
      signedInBetween = true
      return real(...args)
    })
    expect((await (await resetByLink(w.userId, `${w.password}-2`))()).status).toBe(200)
    spy.mockRestore()
    expect(signedInBetween).toBe(true)
    expect((await late).status).toBe(400)
    expect(await count(sql`SELECT count(*) AS n FROM auth_sessions WHERE user_id = ${w.userId}`)).toBe(0)
  })

  it(`a request whose body came after the end is refused: the API and MCP`, async () => {
    const w = await world()
    const held = (path: string, headers: Headers_, json: unknown) => {
      let send = () => {}
      const body = new ReadableStream<Uint8Array>({
        start: (controller) => {
          send = () => {
            controller.enqueue(new TextEncoder().encode(JSON.stringify(json)))
            controller.close()
          }
        },
      })
      const init = { method: `POST`, headers: { origin: BASE, "content-type": `application/json`, accept: `application/json, text/event-stream`, ...headers }, body, duplex: `half` }
      return { request: new Request(`${BASE}${path}`, init as RequestInit), send: () => send() }
    }
    const api = held(`/api/trpc/users.mintPersonalApiKey`, { cookie: w.here.cookie }, { name: `Late` })
    const own = (await mutate(`users.mintPersonalApiKey`, { name: `Script 2` }, { cookie: w.here.cookie })).data!.key!
    const mcp = held(`/api/mcp`, { authorization: `Bearer ${own}` }, { jsonrpc: `2.0`, id: 1, method: `tools/list`, params: {} })
    const answers = [handler(TrpcRoute)({ request: api.request }), handler(McpRoute)({ request: mcp.request })]
    await new Promise((done) => setTimeout(done, 1100))
    expect((await (await resetByLink(w.userId, `${w.password}-2`))()).status).toBe(200)
    api.send()
    mcp.send()
    expect((await Promise.all(answers)).map((res) => res.status)).toEqual([401, 401])
  })

  it(`an open event stream closes with the access it was opened with`, async () => {
    const [w, other] = [await world(), await world()]
    const { serveEventsStream } = await import(`@/lib/emcp/events-mcp`)
    const { rows } = await db.execute<{ id: string }>(sql`INSERT INTO teams (name, slug) VALUES ('Core', ${`access-${id8()}`}) RETURNING id`)
    const teamId = rows[0]!.id
    const stop = new AbortController()
    try {
      const open = async (userId: string) => {
        await db.execute(sql`INSERT INTO team_members (team_id, user_id, role) VALUES (${teamId}, ${userId}, 'member')`)
        const { FULL_ACCESS } = await import(`@/lib/emcp/scope`)
        const res = await serveEventsStream(
          { userId, access: FULL_ACCESS, since: Date.now() },
          { id: 1, params: { name: `issue.created`, heartbeatMs: 1000 } },
          { signal: stop.signal }
        )
        expect(res.headers.get(`content-type`)).toBe(`text/event-stream`)
        const state = { text: ``, closed: false }
        void (async () => {
          for await (const part of res.body as unknown as AsyncIterable<Uint8Array>) state.text += new TextDecoder().decode(part)
          state.closed = true
        })()
        return state
      }
      const [mine, theirs] = [await open(w.userId), await open(other.userId)]
      expect((await (await resetByLink(w.userId, `${w.password}-2`))()).status).toBe(200)
      await vi.waitFor(() => expect(mine.closed).toBe(true), { timeout: 20_000, interval: 200 })
      expect(mine.text).toContain(`Access was revoked`)
      expect(theirs.closed).toBe(false)
    } finally {
      stop.abort()
      await db.execute(sql`DELETE FROM teams WHERE id = ${teamId}`)
    }
  }, 40_000)

  it(`what runs on a computer that was signed out is stopped there; its row and the asking computer's stay`, async () => {
    const [w, other] = [await world(), await world()]
    const { rows } = await db.execute<{ id: string }>(sql`INSERT INTO teams (name, slug) VALUES ('Core', ${`stop-${id8()}`}) RETURNING id`)
    const teamId = rows[0]!.id
    const lifecycle = await import(`@/lib/sessions/lifecycle`)
    try {
      const run = async (userId: string, label: string) => {
        const [id, deviceId] = [crypto.randomUUID(), `${label}-${id8()}`]
        await db.execute(sql`INSERT INTO devices (user_id, device_id, label, kind) VALUES (${userId}, ${deviceId}, ${label}, 'desktop')`)
        await db.execute(sql`INSERT INTO sessions (id, root_id, team_id, user_id, device_id, status) VALUES (${id}, ${id}, ${teamId}, ${userId}, ${deviceId}, 'running')`)
        return { id, deviceId }
      }
      const [away, asks] = [await run(w.userId, `away`), await run(w.userId, `asks`)]
      await run(other.userId, `theirs`)
      const [me] = (await db.execute<{ id: string }>(sql`SELECT id FROM auth_sessions WHERE user_id = ${w.userId} ORDER BY created_at LIMIT 1`)).rows
      await db.execute(sql`INSERT INTO device_sign_ins (user_id, device_id, sign_in_id) VALUES (${w.userId}, ${asks.deviceId}, ${me!.id})`)
      const kept = await db.transaction((tx) => lifecycle.signedOutKillTargets(tx, w.userId, me!.id))
      expect(kept.map((target) => [target.id, target.deviceId, target.hostUserId])).toEqual([[away.id, away.deviceId, w.userId]])
      // Known by its install alone.
      await db.execute(sql`DELETE FROM device_sign_ins WHERE device_id = ${asks.deviceId}`)
      await db.execute(sql`UPDATE installs SET device_id = (SELECT id FROM devices WHERE device_id = ${asks.deviceId}) WHERE sign_in_id = ${me!.id}`)
      expect((await db.transaction((tx) => lifecycle.signedOutKillTargets(tx, w.userId, me!.id))).map((target) => target.id)).toEqual([away.id])
      const all = await db.transaction((tx) => lifecycle.signedOutKillTargets(tx, w.userId, null))
      expect(all.map((target) => target.id).sort()).toEqual([away.id, asks.id].sort())
      const sent = vi.spyOn(lifecycle, `relayKillTargets`)
      const cut = vi.spyOn(await import(`@/lib/steer`), `relayDisconnect`)
      await endAccessModule.endAccess(db, w.userId)
      await vi.waitFor(() => expect(cut.mock.calls).toEqual([[w.userId]]))
      expect(cut.mock.invocationCallOrder[0]).toBeGreaterThan(sent.mock.invocationCallOrder[0]!)
      expect(sent.mock.calls.map(([targets, reason]) => [targets.map((target) => target.id).sort(), reason])).toEqual([[[away.id, asks.id].sort(), `host-signed-out`]])
      expect(await count(sql`SELECT count(*) AS n FROM sessions WHERE team_id = ${teamId} AND status = 'running'`)).toBe(3)
    } finally {
      vi.restoreAllMocks()
      await db.execute(sql`DELETE FROM teams WHERE id = ${teamId}`)
    }
  })

  it(`two transactions that waited for each other: tried again`, async () => {
    const w = await world()
    const fail = vi.spyOn(db, `transaction`).mockRejectedValueOnce(Object.assign(new Error(`x`), { cause: Object.assign(new Error(`deadlock`), { code: `40P01` }) }))
    await endAccessModule.endAccess(db, w.userId)
    fail.mockRestore()
    expect(await w.stands()).toEqual(NOTHING)
  })

  it(`what a request from before the end signs in or links is taken back, a later one's stays`, async () => {
    const w = await world()
    const before = Date.now()
    expect((await (await resetByLink(w.userId, `${w.password}-2`))()).status).toBe(200)
    const make = async () => {
      const session = (await (await auth.$context).internalAdapter.createSession(w.userId))!
      const linkId = crypto.randomUUID()
      await db.execute(sql`INSERT INTO accounts (id, account_id, provider_id, user_id, created_at, updated_at) VALUES (${linkId}, ${linkId}, 'google', ${w.userId}, now(), now())`)
      return { session, link: { id: linkId, userId: w.userId } }
    }
    const at = (path: string, start: number) => {
      const headers = new Headers()
      return { ctx: { path, headers }, note: () => vi.spyOn(Date, `now`).mockReturnValueOnce(start) }
    }
    const { noteStart, startOf } = await import(`./access-ends`)
    for (const [start, stays] of [[before, false], [Date.now() + 1, true]] as const) {
      const { session, link } = await make()
      const { ctx, note } = at(`/link-social`, start)
      note()
      noteStart(ctx)
      const taken = [await assertSignInStands(db, session, startOf(ctx)).then(() => true, () => false), await assertLinkStands(db, link, ctx).then(() => true, () => false)]
      expect(taken).toEqual([stays, stays])
      expect(await count(sql`SELECT count(*) AS n FROM auth_sessions WHERE id = ${session.id}`)).toBe(stays ? 1 : 0)
      expect(await count(sql`SELECT count(*) AS n FROM accounts WHERE id = ${link.id}`)).toBe(stays ? 1 : 0)
    }
  })

  it(`a login linked by a sign-in that is gone is taken back`, async () => {
    const w = await world()
    const { noteStart } = await import(`./access-ends`)
    const session = (await (await auth.$context).internalAdapter.createSession(w.userId))!
    for (const [id, stays] of [[session.id, true], [`gone`, false]] as const) {
      const link = { id: crypto.randomUUID(), userId: w.userId }
      await db.execute(sql`INSERT INTO accounts (id, account_id, provider_id, user_id, created_at, updated_at) VALUES (${link.id}, ${link.id}, 'google', ${w.userId}, now(), now())`)
      const ctx = { path: `/link-social`, headers: new Headers(), context: { session: { session: { id } } } }
      noteStart(ctx)
      expect(await assertLinkStands(db, link, ctx).then(() => true, () => false)).toBe(stays)
      expect(await count(sql`SELECT count(*) AS n FROM accounts WHERE id = ${link.id}`)).toBe(stays ? 1 : 0)
    }
  })

  it(`a login whose linking began before the end is not linked, one that began after is`, async () => {
    const w = await world()
    const real = globalThis.fetch
    const github = { id: Math.floor(Math.random() * 1e9), login: `someone`, name: `Someone`, avatar_url: `` }
    vi.stubGlobal(`fetch`, async (input: Parameters<typeof fetch>[0], init?: RequestInit) => {
      const url = String(input instanceof Request ? input.url : input)
      if (url.includes(`/login/oauth/access_token`)) return Response.json({ access_token: `t`, token_type: `bearer`, scope: `` })
      if (url.endsWith(`/user/emails`)) return Response.json([{ email: `someone@else.test`, primary: true, verified: true }])
      if (url.includes(`api.github.com/user`)) return Response.json(github)
      return real(input, init)
    })
    try {
      const begin = async (cookie: string) => {
        const res = await post(`/link-social`, { provider: `github`, callbackURL: `/settings/account`, disableRedirect: true }, { cookie })
        const state = new URL(((await res.json()) as { url: string }).url).searchParams.get(`state`)!
        const get = (AuthRoute as unknown as { options: { server: { handlers: { GET: (ctx: { request: Request }) => Promise<Response> } } } }).options.server.handlers.GET
        return () => get({ request: new Request(`${BASE}/api/auth/callback/github?code=c&state=${state}`, { headers: { cookie: cookiesOf(res) } }) })
      }
      const linked = () => count(sql`SELECT count(*) AS n FROM accounts WHERE user_id = ${w.userId} AND provider_id = 'github'`)
      const finish = await begin(w.here.cookie)
      expect((await (await resetByLink(w.userId, `${w.password}-2`))()).status).toBe(200)
      await finish()
      expect(await linked()).toBe(0)
      await (await begin((await w.signIn(`${w.password}-2`)).cookie))()
      expect(await linked()).toBe(1)
    } finally {
      vi.stubGlobal(`fetch`, real)
    }
  })

  it(`a sign-in made while the access ends waits for it`, async () => {
    const w = await world()
    const start = Date.now()
    const ending = endAccessModule.endAccess(db, w.userId)
    const session = await (await auth.$context).internalAdapter.createSession(w.userId)
    const stood = await assertSignInStands(db, session!, start).then(() => true, () => false)
    await ending
    expect(stood && (await count(sql`SELECT count(*) AS n FROM auth_sessions WHERE id = ${session!.id}`)) > 0).toBe(false)
  })

  /** Runs `during` while an end is held up where it deletes from `table`. */
  async function whileEnding(userId: string, table: `apikeys` | `fcm_tokens`, during: () => Promise<void>) {
    let ending: Promise<unknown> = Promise.resolve()
    await db.transaction(async (tx) => {
      await tx.execute(sql`SELECT 1 FROM ${sql.identifier(table)} WHERE ${sql.identifier(table === `apikeys` ? `reference_id` : `user_id`)} = ${userId} FOR UPDATE`)
      ending = endAccessModule.endAccess(db, userId)
      await vi.waitFor(async () => {
        const waits = await count(sql`SELECT count(*) AS n FROM pg_stat_activity WHERE datname = current_database() AND wait_event_type = 'Lock' AND query ILIKE ${`delete from "${table}"%`}`)
        expect(waits).toBeGreaterThan(0)
      }, 10_000)
      await during()
    })
    await ending
  }

  it(`a key asked for while the access ends waits for it`, async () => {
    const w = await world()
    let asked: Promise<{ status: number }> | undefined
    await whileEnding(w.userId, `apikeys`, async () => {
      asked = mutate(`users.mintPersonalApiKey`, { name: `Late` }, w.here)
      await new Promise((done) => setTimeout(done, 300))
    })
    expect((await asked!).status).toBe(401)
    expect(await count(sql`SELECT count(*) AS n FROM apikeys WHERE reference_id = ${w.userId}`)).toBe(0)
  })

  it(`a computer approved, or signing in, while the access ends waits for it`, async () => {
    const grant_type = `urn:ietf:params:oauth:grant-type:device_code`
    const get = (AuthRoute as unknown as { options: { server: { handlers: { GET: (ctx: { request: Request }) => Promise<Response> } } } }).options.server.handlers.GET
    const begin = async (cookie: string) => {
      const code = (await (await post(`/device/code`, { client_id: `exponential-cli` })).json()) as { device_code: string; user_code: string }
      const claim = () => get({ request: new Request(`${BASE}/api/auth/device?user_code=${code.user_code}`, { headers: { cookie } }) })
      const token = () => post(`/device/token`, { grant_type, device_code: code.device_code, client_id: `exponential-cli` })
      return { claim, approve: () => post(`/device/approve`, { userCode: code.user_code }, { cookie }), token }
    }
    const signIns = (userId: string) => count(sql`SELECT count(*) AS n FROM auth_sessions WHERE user_id = ${userId}`)

    // Its codes are gone already, this one is claimed after that.
    const w = await world()
    const late = await begin(w.here.cookie)
    let approved: Promise<Response> | undefined
    await whileEnding(w.userId, `fcm_tokens`, async () => {
      expect((await late.claim()).status).toBe(200)
      approved = late.approve()
      await new Promise((done) => setTimeout(done, 300))
    })
    expect((await approved!).status).toBe(401)
    expect((await late.token()).ok).toBe(false)
    expect(await signIns(w.userId)).toBe(0)

    // Approved before the end, used up while it runs.
    const v = await world()
    const early = await begin(v.here.cookie)
    await early.claim()
    expect((await early.approve()).status).toBe(200)
    let token: Promise<Response> | undefined
    await whileEnding(v.userId, `apikeys`, async () => {
      token = early.token()
      await vi.waitFor(async () => expect(await count(sql`SELECT count(*) AS n FROM device_codes WHERE user_id = ${v.userId}`)).toBe(0), 10_000)
      await new Promise((done) => setTimeout(done, 300))
    })
    expect((await token!).ok).toBe(false)
    expect(await signIns(v.userId)).toBe(0)
  })

  it(`a git token from before the end is refused, one from after it works`, async () => {
    const w = await world()
    const { rows } = await db.execute<{ id: string }>(sql`INSERT INTO teams (name, slug) VALUES ('Core', ${`access-${id8()}`}) RETURNING id`)
    const teamId = rows[0]!.id
    try {
      await db.execute(sql`INSERT INTO team_members (team_id, user_id, role) VALUES (${teamId}, ${w.userId}, 'owner')`)
      const repo = await db.execute<{ id: string }>(sql`INSERT INTO repositories (team_id, full_name, provider) VALUES (${teamId}, ${`t/${id8()}`}, 'ecode') RETURNING id`)
      const refs = async (token: string) => (await handleGitRequest(new Request(`${BASE}/api/ecode/git/refs`, { headers: { authorization: `Bearer ${token}` } }), `refs`)).status
      const mint = () => mintRepoToken({ repositoryId: repo.rows[0]!.id, userId: w.userId }).token
      const old = mint()
      expect(verifyRepoToken(old)!.iat).toBeLessThanOrEqual(Date.now())
      expect(await refs(old)).toBe(200)
      expect((await (await resetByLink(w.userId, `${w.password}-2`))()).status).toBe(200)
      expect(await refs(old)).toBe(401)
      await new Promise((done) => setTimeout(done, 5))
      expect(await refs(mint())).toBe(200)
    } finally {
      await db.execute(sql`DELETE FROM teams WHERE id = ${teamId}`)
    }
  })

  it(`a request that is refused ends nothing`, async () => {
    const w = await world()
    expect((await post(`/change-password`, { currentPassword: `wrong-one`, newPassword: `${w.password}-2`, revokeOtherSessions: true }, w.here)).status).toBe(400)
    expect((await post(`/reset-password`, { newPassword: `${w.password}-2`, token: `unknown` })).status).toBe(400)
    expect((await post(`/revoke-sessions`, {})).status).toBe(401)
    expect(await w.stands()).toEqual(ALL)
  })
})
