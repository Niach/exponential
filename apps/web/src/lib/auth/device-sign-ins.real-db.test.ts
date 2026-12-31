// @vitest-environment node
// #EXP-2934 against the REAL migrated Postgres, the production auth config
// and the real routes: removing a computer ends its sign-in and its keys, it
// comes back only after a new sign-in, and the app it is removed in stays
// signed in (#EXP-2919).
import { generateKeyPairSync, randomBytes, sign } from "node:crypto"
import { afterAll, beforeEach, describe, expect, it, vi } from "vitest"
import { probeRealDb } from "@/test/real-db"

const BASE = `http://localhost:3000`
process.env.BETTER_AUTH_URL = BASE
process.env.BETTER_AUTH_SECRET ||= `real-db-sign-ins-secret-0123456789`
process.env.AUTH_RATE_LIMIT_ENABLED = `false`
process.env.AUTH_SIGNUP_ENABLED = `true`

vi.mock(`@/lib/steer`, async (original) => ({ ...(await original<object>()), relayPostNudge: async () => {}, relayPostKill: async () => {} }))

const ready = await probeRealDb(`SELECT EXISTS (SELECT 1 FROM information_schema.tables WHERE table_name = 'device_sign_ins') AS ok`)
if (!ready.ok) console.info(`[device-sign-ins.real-db] skipped: ${ready.reason}`)

const { db } = await import(`@/db/connection`)
const { and, eq, sql } = await import(`drizzle-orm`)
const { apikeys, authSessions } = await import(`@/db/auth-schema`)
const { cloudDevices, deviceRemovals, devices, deviceSignIns, installs, sessions, teams, teamMembers } = await import(`@/db/schema`)
const { Route: AuthRoute } = await import(`@/routes/api/auth/$`)
const { Route: TrpcRoute } = await import(`@/routes/api/trpc/$`)
const { invalidateSessionCache } = await import(`./resolve-bearer`)
const { installMessage } = await import(`@/lib/trpc/installs`)
const { clearDeviceSignInMemory, holdSignInInTx, learnKeySignIn, noteMergedSignInInTx, noteSignedInAgain, signedOutText, tieKeyToSignIn } = await import(`./device-sign-ins`)

type Handler = (ctx: { request: Request }) => Promise<Response>
type Handlers = { options: { server: { handlers: { GET: Handler; POST: Handler } } } }
const authRoute = (AuthRoute as unknown as Handlers).options.server.handlers
const trpcRoute = (TrpcRoute as unknown as Handlers).options.server.handlers
const post = (path: string, json: unknown) =>
  authRoute.POST({ request: new Request(`${BASE}/api/auth${path}`, { method: `POST`, headers: { origin: BASE, "content-type": `application/json` }, body: JSON.stringify(json) }) })
async function call(name: string, json: unknown, bearer: string) {
  const res = await trpcRoute.POST({
    request: new Request(`${BASE}/api/trpc/${name}`, { method: `POST`, headers: { origin: BASE, "content-type": `application/json`, authorization: `Bearer ${bearer}` }, body: JSON.stringify(json) }),
  })
  const body = (await res.json()) as { result?: { data: Record<string, unknown> } }
  return { status: res.status, data: body.result?.data ?? {} }
}
const trpcGet = (name: string, json: unknown, bearer: string) =>
  trpcRoute.GET({ request: new Request(`${BASE}/api/trpc/${name}?input=${encodeURIComponent(JSON.stringify(json))}`, { headers: { origin: BASE, authorization: `Bearer ${bearer}` } }) })

async function team(owner: string): Promise<string> {
  const [row] = await db.insert(teams).values({ name: `Cut`, slug: `cut-${crypto.randomUUID().slice(0, 8)}` }).returning({ id: teams.id })
  made.teams.push(row!.id)
  await db.insert(teamMembers).values({ teamId: row!.id, userId: owner, role: `owner` })
  return row!.id
}

const made: { emails: string[]; teams: string[] } = { emails: [], teams: [] }
type Person = { email: string; password: string; userId: string }
type SignIn = { token: string; id: string }

async function signIn(person: Pick<Person, `email` | `password`>): Promise<SignIn> {
  const { token } = (await (await post(`/sign-in/email`, person)).json()) as { token: string }
  const [row] = await db.select({ id: authSessions.id }).from(authSessions).where(eq(authSessions.token, token))
  return { token, id: row!.id }
}
/** A person and the browser they click Remove in. */
async function person(): Promise<Person & { browser: SignIn }> {
  const email = `cut-${crypto.randomUUID().slice(0, 8)}@sign-ins.test`
  const password = `pw-${randomBytes(9).toString(`hex`)}`
  made.emails.push(email)
  const body = (await (await post(`/sign-up/email`, { email, password, name: `Cut Tester` })).json()) as { user: { id: string } }
  return { email, password, userId: body.user.id, browser: await signIn({ email, password }) }
}
const box = () => `box-${crypto.randomUUID().slice(0, 12)}`
const register = (deviceId: string, bearer: string, launch = true) =>
  call(`devices.register`, { deviceId, label: `box`, kind: `server`, doctor: { checkedAt: new Date().toISOString(), items: [] }, ...(launch ? { launch } : {}) }, bearer)
const heartbeat = (deviceId: string, bearer: string) =>
  call(`devices.heartbeat`, { deviceId, activeSessions: 0, defaultsSyncedAt: null }, bearer)
const remove = (deviceId: string, bearer: string) => call(`devices.remove`, { deviceId }, bearer)
const rename = (deviceId: string, label: string) => db.update(devices).set({ label }).where(eq(devices.deviceId, deviceId))
async function mint(bearer: string, input: Record<string, unknown> = {}) {
  const { status, data } = await call(`users.mintPersonalApiKey`, { name: `Device: box`, purpose: `agent`, ...input }, bearer)
  expect(status).toBe(200)
  return { id: data.id as string, key: data.key as string }
}
const keyStands = async (id: string) => (await db.select({ id: apikeys.id }).from(apikeys).where(eq(apikeys.id, id))).length === 1
const signInStands = async (id: string) => (await db.select({ id: authSessions.id }).from(authSessions).where(eq(authSessions.id, id))).length === 1
const listed = async (userId: string, deviceId: string) =>
  (await db.select({ id: devices.id }).from(devices).where(and(eq(devices.userId, userId), eq(devices.deviceId, deviceId))))[0]?.id ?? null
/** An install as an older build left it (no sign-in), or registered on one. */
async function install(userId: string, deviceRowId: string | null, signInId: string | null = null) {
  const [row] = await db
    .insert(installs)
    .values({ userId, kind: `desktop`, deviceId: deviceRowId, signInId, endpointId: randomBytes(32).toString(`hex`), x25519Public: randomBytes(32).toString(`base64url`) })
    .returning({ id: installs.id })
  return async () => (await db.select({ at: installs.revokedAt }).from(installs).where(eq(installs.id, row!.id)))[0]!.at !== null
}
/** The machine was last seen `minutes` ago. */
const seen = (deviceId: string, minutes: number) =>
  db.update(devices).set({ lastSeenAt: new Date(Date.now() - minutes * 60_000) }).where(eq(devices.deviceId, deviceId))
/** `installs.register` as an app calls it, on its own fresh identity. */
async function sendInstall(userId: string, bearer: string) {
  const { publicKey, privateKey } = generateKeyPairSync(`ed25519`)
  const endpointId = Buffer.from(publicKey.export({ format: `jwk` }).x!, `base64url`).toString(`hex`)
  const x25519Public = randomBytes(32).toString(`base64url`)
  const signedAt = new Date().toISOString()
  const signature = sign(null, Buffer.from(installMessage(userId, endpointId, x25519Public, signedAt)), privateKey).toString(`base64url`)
  const { status } = await call(`installs.register`, { kind: `desktop`, endpointId, x25519Public, signedAt, signature }, bearer)
  return { status, endpointId }
}
async function registerInstall(userId: string, bearer: string) {
  const { status, endpointId } = await sendInstall(userId, bearer)
  expect(status).toBe(200)
  return async () => (await db.select({ at: installs.revokedAt }).from(installs).where(eq(installs.endpointId, endpointId)))[0]!.at !== null
}

beforeEach(() => {
  invalidateSessionCache()
  clearDeviceSignInMemory()
})
afterAll(async () => {
  if (!ready.ok) return
  for (const id of made.teams) await db.delete(teams).where(eq(teams.id, id))
  for (const email of made.emails) await db.execute(sql`DELETE FROM users WHERE email = ${email}`)
})

describe.skipIf(!ready.ok)(`removing a computer`, () => {
  it(`ends its sign-in, its keys and its install, and nobody else's`, async () => {
    const me = await person()
    const pc = await signIn(me)
    const id = box()
    expect((await register(id, pc.token)).data).toMatchObject({ ok: true })
    const [agentKey, ownKey, browserKey] = [await mint(pc.token), await mint(pc.token, { purpose: `personal` }), await mint(me.browser.token)]
    const keysKey = await mint(agentKey.key).catch(() => null)
    const revoked = await install(me.userId, (await listed(me.userId, id))!)
    // The computer's app, a viewer beside the service, and the browser's.
    const [viewerRevoked, browserRevoked] = [await registerInstall(me.userId, pc.token), await registerInstall(me.userId, me.browser.token)]
    expect((await remove(id, me.browser.token)).status).toBe(200)
    expect([await viewerRevoked(), await browserRevoked()]).toEqual([true, false])
    expect([await signInStands(pc.id), await keyStands(agentKey.id), await keyStands(ownKey.id)]).toEqual([false, false, false])
    expect(keysKey).toBeNull()
    expect(await revoked()).toBe(true)
    expect([await signInStands(me.browser.id), await keyStands(browserKey.id)]).toEqual([true, true])
    for (const bearer of [pc.token, agentKey.key, ownKey.key]) {
      expect((await heartbeat(id, bearer)).status).toBe(401)
      expect((await register(id, bearer)).status).toBe(401)
    }
    expect(await listed(me.userId, id)).toBeNull()
  })

  it(`a computer that lost its last sign-in is marked, until it beats on a new one (#EXP-2873)`, async () => {
    const me = await person()
    const id = box()
    const marked = async () => (await db.select({ out: devices.signedOut }).from(devices).where(eq(devices.deviceId, id)))[0]!.out
    const revoke = (key: { id: string }) => call(`users.revokePersonalApiKey`, { id: key.id }, me.browser.token)
    // An expired sign-in from long ago holds nothing.
    const old = await signIn(me)
    await register(id, old.token)
    await db.update(authSessions).set({ expiresAt: new Date(Date.now() - 1000) }).where(eq(authSessions.id, old.id))
    const [one, two] = [await mint(me.browser.token), await mint(me.browser.token)]
    await db.insert(deviceSignIns).values([one, two].map((key) => ({ userId: me.userId, deviceId: id, signInId: key.id })))
    await revoke(one)
    expect(await marked()).toBe(false)
    await revoke(two)
    expect(await marked()).toBe(true)
    // Both at once: one of the two sees that nothing is left.
    const [three, four] = [await mint(me.browser.token), await mint(me.browser.token)]
    await db.insert(deviceSignIns).values([three, four].map((key) => ({ userId: me.userId, deviceId: id, signInId: key.id })))
    await db.update(devices).set({ signedOut: false }).where(eq(devices.deviceId, id))
    await Promise.all([revoke(three), revoke(four)])
    expect(await marked()).toBe(true)
    // The beat that clears it leaves the link its end is found by.
    const again = await signIn(me)
    await noteSignedInAgain(db, { userId: me.userId, deviceId: id }, again.id)
    expect(await marked()).toBe(false)
    expect(await db.select().from(deviceSignIns).where(and(eq(deviceSignIns.deviceId, id), eq(deviceSignIns.signInId, again.id)))).toHaveLength(1)
    // An ended one clears nothing.
    await db.update(devices).set({ signedOut: true }).where(eq(devices.deviceId, id))
    await db.delete(authSessions).where(eq(authSessions.id, again.id))
    await noteSignedInAgain(db, { userId: me.userId, deviceId: id }, again.id)
    expect(await marked()).toBe(true)
  })

  it(`comes back after a new sign-in, also without a restart`, async () => {
    const me = await person()
    const id = box()
    await register(id, (await signIn(me)).token)
    await remove(id, me.browser.token)
    const again = await signIn(me)
    expect((await register(id, again.token, false)).data).toMatchObject({ ok: true, removed: false })
    expect(await listed(me.userId, id)).not.toBeNull()
    expect((await heartbeat(id, again.token)).data).toMatchObject({ ok: true })
  })

  it(`the leftover device of one computer goes in its own app, which stays signed in (#EXP-2919)`, async () => {
    const me = await person()
    const shared = await signIn(me)
    const [app, service] = [box(), box()]
    await register(app, shared.token)
    await register(service, shared.token)
    const key = await mint(shared.token)
    const revoked = await install(me.userId, (await listed(me.userId, app))!)
    expect((await remove(app, shared.token)).status).toBe(200)
    expect([await signInStands(shared.id), await keyStands(key.id), await revoked()]).toEqual([true, true, false])
    expect((await heartbeat(service, shared.token)).data).toMatchObject({ ok: true })
    // The leftover doesn't return on the same sign-in, and asking ends nothing.
    expect((await register(app, shared.token)).data).toMatchObject({ ok: false, removed: true })
    expect(await signInStands(shared.id)).toBe(true)
    // The last device on it takes it along, the key an earlier sign-in made too.
    const later = await signIn(me)
    await heartbeat(service, later.token)
    await remove(service, me.browser.token)
    expect([await signInStands(shared.id), await signInStands(later.id), await keyStands(key.id)]).toEqual([false, false, false])
  })

  it(`removed from anywhere else, its sign-in ends though another device in use has it too`, async () => {
    const me = await person()
    const shared = await signIn(me)
    const [gone, other] = [box(), box()]
    await register(gone, shared.token)
    await register(other, shared.token)
    const key = await mint(shared.token)
    const revoked = await install(me.userId, (await listed(me.userId, gone))!)
    expect((await remove(gone, me.browser.token)).status).toBe(200)
    expect([await signInStands(shared.id), await keyStands(key.id), await revoked()]).toEqual([false, false, true])
    expect((await heartbeat(other, shared.token)).status).toBe(401)
    // The other device is still listed and goes on after a new sign-in.
    const again = await signIn(me)
    expect((await register(other, again.token)).data).toMatchObject({ ok: true })
    expect((await register(gone, again.token)).data).toMatchObject({ ok: true })
  })

  it(`only the sign-in that asks stays, and only beside a device in use`, async () => {
    const me = await person()
    const [asks, second] = [await signIn(me), await signIn(me)]
    const [gone, other] = [box(), box()]
    for (const { token } of [asks, second]) {
      await register(gone, token)
      await register(other, token)
    }
    await remove(gone, asks.token)
    expect([await signInStands(asks.id), await signInStands(second.id)]).toEqual([true, false])
    const last = box()
    await register(last, asks.token)
    await seen(other, 60 * 24)
    await remove(last, asks.token)
    expect(await signInStands(asks.id)).toBe(false)
  })

  it(`an install that registered again on a key made there ends too, at any depth`, async () => {
    const me = await person()
    const pc = await signIn(me)
    const id = box()
    await register(id, pc.token)
    const key = await mint(pc.token, { purpose: `personal` })
    const [under] = await db.insert(apikeys).values({ id: crypto.randomUUID(), configId: `default`, referenceId: me.userId, name: `Under`, key: randomBytes(16).toString(`hex`), mintedByKeyId: key.id, createdAt: new Date(), updatedAt: new Date() }).returning({ id: apikeys.id })
    const [onKey, below, browsers] = [await install(me.userId, null, key.id), await install(me.userId, null, under!.id), await registerInstall(me.userId, me.browser.token)]
    await remove(id, me.browser.token)
    expect([await onKey(), await below(), await browsers()]).toEqual([true, true, false])
    expect([await keyStands(key.id), await keyStands(under!.id)]).toEqual([false, false])
  })

  it(`a revoked key takes its installs along`, async () => {
    const me = await person()
    const pc = await signIn(me)
    const key = await mint(pc.token, { purpose: `personal` })
    const [onKey, onSignIn] = [await install(me.userId, null, key.id), await install(me.userId, null, pc.id)]
    expect((await call(`users.revokePersonalApiKey`, { id: key.id }, me.browser.token)).status).toBe(200)
    expect([await onKey(), await onSignIn(), await keyStands(key.id)]).toEqual([true, false, false])
    // Only a key: a sign-in's id does nothing here.
    expect((await call(`users.revokePersonalApiKey`, { id: pc.id }, me.browser.token)).status).toBe(200)
    expect(await signInStands(pc.id)).toBe(true)
  })

  it(`the confirm names the other devices it signs out`, async () => {
    const me = await person()
    const [shared, own] = [await signIn(me), await signIn(me)]
    const key = await mint(shared.token)
    const [old, desk, keyed, laptop] = [box(), box(), box(), box()]
    await register(old, shared.token)
    await register(desk, shared.token)
    await register(keyed, key.key)
    await register(laptop, own.token)
    await rename(keyed, `Server`)
    await rename(laptop, `Laptop`)
    const said = async (deviceId: string, bearer: string) =>
      (await (await trpcGet(`devices.removeSignsOut`, { deviceId }, bearer)).json()).result.data.devices as string | null
    expect((await said(old, me.browser.token))?.split(` and `).sort()).toEqual([`Server`, `the other box`])
    expect(await said(laptop, me.browser.token)).toBeNull()
    // A key that ran out signs nobody out any more.
    await db.update(apikeys).set({ expiresAt: new Date(Date.now() - 60_000) }).where(eq(apikeys.id, key.id))
    expect(await said(old, me.browser.token)).toBe(`the other box`)
    await db.update(apikeys).set({ expiresAt: null }).where(eq(apikeys.id, key.id))
    // Asked in the app that stays signed in (#EXP-2919): nothing to say.
    expect(await said(old, shared.token)).toBeNull()
    // Nobody else's devices answer.
    expect(await said(old, (await person()).browser.token)).toBeNull()
    expect((await remove(old, me.browser.token)).status).toBe(200)
    expect([await signInStands(shared.id), await keyStands(key.id), await signInStands(own.id)]).toEqual([false, false, true])
  })

  it(`words them as a list`, () => {
    expect(signedOutText(`A`, [])).toBeNull()
    expect(signedOutText(`A`, [`B`])).toBe(`B`)
    expect(signedOutText(`A`, [`A`, `B`, `B`, `C`])).toBe(`the other A, B and C`)
  })

  it(`any number of keys ends with the computer`, async () => {
    const me = await person()
    const pc = await signIn(me)
    const id = box()
    await register(id, pc.token)
    await db.execute(sql`INSERT INTO apikeys (id, config_id, reference_id, name, key, minted_by_sign_in_id, enabled, rate_limit_enabled, request_count, created_at, updated_at)
      SELECT gen_random_uuid()::text, 'default', ${me.userId}, 'Many', gen_random_uuid()::text, ${pc.id}, true, false, 0, now(), now() FROM generate_series(1, 40000)`)
    await db.execute(sql`INSERT INTO device_sign_ins (user_id, device_id, sign_in_id)
      SELECT ${me.userId}, ${id}, gen_random_uuid()::text FROM generate_series(1, 70000)`)
    // As autovacuum does: a connection that deleted keys while the table was
    // tiny else keeps scanning all of it, once per key.
    await db.execute(sql`ANALYZE apikeys, device_sign_ins`)
    expect((await remove(id, me.browser.token)).status).toBe(200)
    expect(await signInStands(pc.id)).toBe(false)
    expect(await db.$count(apikeys, eq(apikeys.referenceId, me.userId))).toBe(0)
  }, 30_000)

  it(`the computer itself goes while its leftover is still listed: signed out all the same`, async () => {
    const me = await person()
    const shared = await signIn(me)
    const [leftover, computer] = [box(), box()]
    await register(leftover, shared.token)
    await register(computer, shared.token)
    await seen(leftover, 60 * 24)
    const key = await mint(shared.token)
    const [bound, viewer] = [await install(me.userId, await listed(me.userId, computer)), await registerInstall(me.userId, shared.token)]
    expect((await remove(computer, me.browser.token)).status).toBe(200)
    expect([await signInStands(shared.id), await keyStands(key.id), await bound(), await viewer()]).toEqual([false, false, true, true])
    expect((await register(computer, shared.token)).status).toBe(401)
  })

  it(`the same for a computer whose sign-in was not known when it was removed`, async () => {
    const me = await person()
    const shared = await signIn(me)
    const [leftover, computer] = [box(), box()]
    await register(leftover, shared.token)
    await register(computer, shared.token)
    await seen(leftover, 60 * 24)
    await db.delete(deviceSignIns).where(eq(deviceSignIns.deviceId, computer))
    await remove(computer, me.browser.token)
    expect(await signInStands(shared.id)).toBe(true)
    expect((await register(computer, shared.token)).data).toMatchObject({ ok: false, removed: true })
    expect(await signInStands(shared.id)).toBe(false)
  })

  it(`the leftover goes before the computer's service is back: the sign-in waits for it`, async () => {
    const me = await person()
    const shared = await signIn(me)
    const [leftover, computer] = [box(), box()]
    await register(leftover, shared.token)
    await register(computer, shared.token)
    // Both off for a day; the app's last beat a little after the service's.
    await seen(leftover, 60 * 24 - 5)
    await seen(computer, 60 * 24)
    await remove(leftover, shared.token)
    expect(await signInStands(shared.id)).toBe(true)
    // Back on, the old app asks before the service does.
    expect((await register(leftover, shared.token)).data).toMatchObject({ ok: false, removed: true })
    expect((await heartbeat(computer, shared.token)).data).toMatchObject({ ok: true })
  })

  it(`a computer that was away since before the links is signed out when it returns`, async () => {
    const me = await person()
    const pc = await signIn(me)
    const id = box()
    await register(id, pc.token)
    const key = await mint(pc.token)
    await db.delete(deviceSignIns).where(eq(deviceSignIns.userId, me.userId))
    const [old, later] = [await install(me.userId, await listed(me.userId, id)), await install(me.userId, null, pc.id)]
    await remove(id, me.browser.token)
    // Its install goes at once: no new tree key is wrapped for it.
    expect([await signInStands(pc.id), await old(), await later()]).toEqual([true, true, false])
    expect((await register(id, pc.token)).data).toMatchObject({ ok: false, removed: true })
    expect([await signInStands(pc.id), await keyStands(key.id), await later()]).toEqual([false, false, true])
    expect((await register(id, pc.token)).status).toBe(401)
  })

  it(`a heartbeat links a computer that has been running, and signs out a removed one`, async () => {
    const me = await person()
    const pc = await signIn(me)
    const id = box()
    await register(id, pc.token)
    await db.delete(deviceSignIns).where(eq(deviceSignIns.userId, me.userId))
    await heartbeat(id, pc.token)
    expect(await db.select({ id: deviceSignIns.signInId }).from(deviceSignIns).where(eq(deviceSignIns.deviceId, id))).toEqual([{ id: pc.id }])
    await db.delete(deviceSignIns).where(eq(deviceSignIns.userId, me.userId))
    await remove(id, me.browser.token)
    expect((await heartbeat(id, pc.token)).data).toMatchObject({ ok: false, removed: true })
    expect(await signInStands(pc.id)).toBe(false)
  })

  it(`a computer that removes itself is signed out like any other`, async () => {
    const me = await person()
    const pc = await signIn(me)
    const id = box()
    await register(id, pc.token)
    expect((await remove(id, pc.token)).status).toBe(200)
    expect(await signInStands(pc.id)).toBe(false)
    expect((await register(id, pc.token)).status).toBe(401)
  })

  it(`two devices on one sign-in, removed at the same moment, take it along`, async () => {
    const me = await person()
    const pc = await signIn(me)
    const [one, two] = [box(), box()]
    await register(one, pc.token)
    await register(two, pc.token)
    const answers = await Promise.all([one, two].map((id) => remove(id, pc.token)))
    expect(answers.map((answer) => answer.status)).toEqual([200, 200])
    expect(await signInStands(pc.id)).toBe(false)
  })

  it(`after a merge the app's sign-in outlives the leftover and ends with the computer`, async () => {
    const me = await person()
    const [app, service] = [await signIn(me), await signIn(me)]
    const [from, into] = [box(), box()]
    await register(from, app.token)
    await register(into, service.token)
    await db.transaction((tx) => noteMergedSignInInTx(tx, me.userId, [from, into], app.id))
    await remove(from, app.token)
    expect(await signInStands(app.id)).toBe(true)
    await remove(into, me.browser.token)
    expect([await signInStands(app.id), await signInStands(service.id)]).toEqual([false, false])
  })

  it(`a removal from before this rule still ends with the next launch`, async () => {
    const me = await person()
    const pc = await signIn(me)
    const id = box()
    await db.insert(deviceRemovals).values({ userId: me.userId, deviceId: id })
    expect((await register(id, pc.token)).data).toMatchObject({ ok: true })
  })

  it(`a cloud device is deleted, not removed`, async () => {
    const me = await person()
    const pc = await signIn(me)
    const id = box()
    await register(id, pc.token)
    await db.insert(cloudDevices).values({ userId: me.userId, teamId: await team(me.userId), tier: `s`, deviceRowId: await listed(me.userId, id), authSessionId: pc.id } as never)
    expect((await remove(id, me.browser.token)).status).toBe(400)
    expect(await listed(me.userId, id)).not.toBeNull()
    expect((await heartbeat(id, pc.token)).data).toMatchObject({ ok: true })
  })

  it(`a computer signed in with an API key loses that key`, async () => {
    const me = await person()
    const token = await mint(me.browser.token, { purpose: `personal` })
    const id = box()
    expect((await register(id, token.key)).data).toMatchObject({ ok: true })
    const child = await mint(token.key)
    await remove(id, me.browser.token)
    expect([await keyStands(token.id), await keyStands(child.id), await signInStands(me.browser.id)]).toEqual([false, false, true])
  })

  it(`an older key learns its computer from the session it speaks for`, async () => {
    const me = await person()
    const pc = await signIn(me)
    const id = box()
    await register(id, pc.token)
    const [old, bound] = [await mint(pc.token), await mint(pc.token)]
    const sessionId = crypto.randomUUID()
    await db.insert(sessions).values({ id: sessionId, rootId: sessionId, teamId: await team(me.userId), userId: me.userId, deviceId: id } as never)
    await db.update(apikeys).set({ mintedBySignInId: null }).where(eq(apikeys.referenceId, me.userId))
    await db.update(apikeys).set({ metadata: JSON.stringify({ kind: `agent`, sessionId }) }).where(eq(apikeys.id, bound.id))
    await learnKeySignIn(db, me.userId, old.id, sessionId)
    const [row] = await db.select({ by: apikeys.mintedBySignInId }).from(apikeys).where(eq(apikeys.id, old.id))
    expect(row!.by).toBe(pc.id)
    await remove(id, me.browser.token)
    expect([await keyStands(old.id), await keyStands(bound.id)]).toEqual([false, false])
  })

  it(`a key made while its sign-in ends is not handed out`, async () => {
    const me = await person()
    const pc = await signIn(me)
    const key = await mint(me.browser.token)
    let tied: Promise<boolean> | undefined
    await db.transaction(async (tx) => {
      await tx.delete(authSessions).where(eq(authSessions.id, pc.id))
      tied = tieKeyToSignIn(db, me.userId, key.id, pc.id)
      await new Promise((resolve) => setTimeout(resolve, 100))
    })
    expect(await tied).toBe(false)
  })

  it(`an install registered while its sign-in ends is refused`, async () => {
    const me = await person()
    const pc = await signIn(me)
    // The request is let in, then waits for the Remove that is under way.
    let sent: ReturnType<typeof sendInstall> | undefined
    await db.transaction(async (tx) => {
      await tx.delete(authSessions).where(eq(authSessions.id, pc.id))
      sent = sendInstall(me.userId, pc.token)
      await new Promise((resolve) => setTimeout(resolve, 300))
    })
    const { status, endpointId } = await sent!
    expect(status).toBe(401)
    expect(await db.select({ id: installs.id }).from(installs).where(eq(installs.endpointId, endpointId))).toEqual([])
  })

  it(`an install registered just before its sign-in ends is revoked with it`, async () => {
    const me = await person()
    const pc = await signIn(me)
    const id = box()
    await register(id, pc.token)
    let removed: ReturnType<typeof remove> | undefined
    const endpointId = randomBytes(32).toString(`hex`)
    await db.transaction(async (tx) => {
      expect(await holdSignInInTx(tx, me.userId, pc.id)).toBe(true)
      removed = remove(id, me.browser.token)
      await new Promise((resolve) => setTimeout(resolve, 300))
      await tx.insert(installs).values({ userId: me.userId, kind: `desktop`, signInId: pc.id, endpointId, x25519Public: randomBytes(32).toString(`base64url`) })
    })
    expect((await removed!).status).toBe(200)
    const [row] = await db.select({ at: installs.revokedAt }).from(installs).where(eq(installs.endpointId, endpointId))
    expect(row!.at).not.toBeNull()
  })
})
