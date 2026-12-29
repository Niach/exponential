// #EXP-2919: one computer, two installs: the desktop app's own device and
// the background service's. Against the REAL migrated Postgres: what
// `devices.merge` moves, what it leaves, who it refuses.
import { generateKeyPairSync, sign, type KeyObject } from "node:crypto"
import { readFileSync } from "node:fs"
import { join } from "node:path"
import { afterAll, describe, expect, it, vi } from "vitest"
import { eq, inArray, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { apikeys, authSessions } from "@/db/auth-schema"
import { agents, deviceKeys, devices, deviceSignIns, installApprovals, installs, mcpServers, notifications, sessions, teamMembers, teams, userVoiceSettings } from "@/db/schema"
import { agentDefaultsWrite } from "@/lib/agents/runner"
import { ensureAssistant } from "@/lib/agents/assistant"
import { conversationInTx } from "@/lib/agents/conversation"
import { deviceKeyMessage } from "@/lib/device-keys"
import { deviceMergeMessage, type DeviceMergeResult } from "@/lib/device-merge"
import { probeRealDb } from "@/test/real-db"

// The callers here have no sign-in row.
vi.mock(`@/lib/auth/sign-in-row`, async (original) => ({ ...(await original<object>()), assertCredentialStands: async () => {} }))
vi.mock(`@/lib/steer`, async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/steer")>()),
  getSteerRelayConfig: () => null,
}))

const ready = await probeRealDb(`
  SELECT EXISTS (SELECT 1 FROM pg_proc WHERE proname = 'propagate_device_shared_team') AS ok
`)
if (!ready.ok) console.info(`[device-merge.real-db] skipped: ${ready.reason}`)

const { devicesRouter } = await import(`@/lib/trpc/devices`)

const id8 = () => crypto.randomUUID().slice(0, 8)
const made = { teams: [] as string[], users: [] as string[] }
const HOUR = 60 * 60 * 1000

function keys() {
  const { publicKey, privateKey } = generateKeyPairSync(`ed25519`)
  return { hex: Buffer.from(publicKey.export({ format: `jwk` }).x!, `base64url`).toString(`hex`), privateKey }
}
const signHex = (message: string, key: KeyObject) => sign(null, Buffer.from(message), key).toString(`hex`)

async function user(): Promise<string> {
  const id = `dmerge-${id8()}`
  await db.execute(sql`
    INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
    VALUES (${id}, 'Tester', ${`${id}@merge.test`}, true, false, now(), now())
  `)
  made.users.push(id)
  return id
}
async function team(owner: string, mates: string[] = []): Promise<string> {
  const [row] = await db.insert(teams).values({ name: `Merge`, slug: `merge-${id8()}` }).returning({ id: teams.id })
  made.teams.push(row!.id)
  await db.insert(teamMembers).values([
    { teamId: row!.id, userId: owner, role: `owner` },
    ...mates.map((userId) => ({ teamId: row!.id, userId, role: `member` as const })),
  ])
  return row!.id
}
const ctx = (userId: string, client?: string, signIn?: string) =>
  ({
    session: { user: { id: userId }, ...(signIn ? { session: { id: signIn } } : {}) },
    db,
    request: new Request(`http://x.test`, client ? { headers: { "x-client-version": client } } : undefined),
  }) as never

/** One computer: the app's device (offline since the app stopped being one)
 *  and the service's, each with its proven key. */
async function computer(owner: string, over: { from?: object; into?: object } = {}) {
  const machine = keys()
  const app = keys()
  const from = `app-${id8()}`
  const into = `service-${id8()}`
  const [fromRow] = await db
    .insert(devices)
    .values({ userId: owner, deviceId: from, label: `mint`, kind: `desktop`, platform: `linux`, lastSeenAt: new Date(Date.now() - HOUR), ...over.from })
    .returning()
  const [intoRow] = await db
    .insert(devices)
    .values({ userId: owner, deviceId: into, label: `niach-mint`, kind: `server`, platform: `linux`, caps: [`desktop-app`], publicKey: machine.hex, ...over.into })
    .returning()
  await db.insert(deviceKeys).values({ deviceId: into, publicKey: machine.hex, userId: owner })
  await db.insert(installs).values({ userId: owner, kind: `desktop`, deviceId: fromRow!.id, endpointId: app.hex, x25519Public: `A`.repeat(43) })
  const call = (opts: { as?: string; dryRun?: boolean; machineKey?: KeyObject; appKey?: KeyObject; signedAt?: string; from?: string } = {}) => {
    const input = {
      from: opts.from ?? from,
      into,
      signedAt: opts.signedAt ?? new Date().toISOString(),
      machine: { publicKey: machine.hex },
      install: { endpointId: app.hex },
    }
    const as = opts.as ?? owner
    const message = deviceMergeMessage(as, input)
    return devicesRouter.createCaller(ctx(as)).merge({
      ...input,
      machine: { ...input.machine, signature: signHex(message, opts.machineKey ?? machine.privateKey) },
      install: { ...input.install, signature: signHex(message, opts.appKey ?? app.privateKey) },
      dryRun: opts.dryRun,
    }) as Promise<DeviceMergeResult>
  }
  /** The service registers, as the program `client` names. */
  const register = (client: string, signIn?: string, caps = [`desktop-app`]) => {
    const signedAt = new Date().toISOString()
    const signature = signHex(deviceKeyMessage(owner, into, machine.hex, signedAt), machine.privateKey)
    return devicesRouter.createCaller(ctx(owner, client, signIn)).register({
      deviceId: into, label: `niach-mint`, kind: `server`, platform: `linux`, caps, doctor: { checkedAt: signedAt, items: [] } as never,
      key: { publicKey: machine.hex, signedAt, signature },
    })
  }
  return { from, into, fromRow: fromRow!, intoRow: intoRow!, call, register }
}
async function session(userId: string, teamId: string, deviceId: string, status: `running` | `ended` = `running`, over: object = {}): Promise<string> {
  const id = crypto.randomUUID()
  await db.insert(sessions).values({ id, rootId: id, teamId, userId, deviceId, status, ...over } as never)
  return id
}
async function agent(ownerId: string, teamId: string, deviceId: string): Promise<string> {
  const [row] = await db
    .insert(agents)
    .values({ teamId, ownerId, name: `Agent ${id8()}`, instructions: ``, triggers: [], defaults: agentDefaultsWrite(null, { deviceId, account: `4aa18f80` }), sortOrder: 0 } as never)
    .returning({ id: agents.id })
  return row!.id
}
const deviceOf = async (id: string) => (await db.select({ d: sessions.deviceId }).from(sessions).where(eq(sessions.id, id)))[0]!.d
const defaultsOf = async (id: string) => (await db.select({ d: agents.defaults }).from(agents).where(eq(agents.id, id)))[0]!.d
const row = async (id: string) => (await db.select().from(devices).where(eq(devices.id, id)))[0]!

afterAll(async () => {
  if (!ready.ok) return
  if (made.users.length) await db.execute(sql`DELETE FROM teams WHERE owner_id IN ${sql.raw(`('${made.users.join(`','`)}')`)}`)
  if (made.teams.length) await db.execute(sql`DELETE FROM teams WHERE id IN ${sql.raw(`('${made.teams.join(`','`)}')`)}`)
  if (made.users.length) await db.execute(sql`DELETE FROM users WHERE id IN ${sql.raw(`('${made.users.join(`','`)}')`)}`)
})

describe.skipIf(!ready.ok)(`one computer, two installs (#EXP-2919)`, () => {
  it(`moves sessions, agents, the Assistant with the voice, MCP servers and the default flag; then finds nothing`, async () => {
    const owner = await user()
    const teamId = await team(owner)
    const pc = await computer(owner, { from: { isDefault: true } })
    const live = await session(owner, teamId, pc.from)
    const ended = await session(owner, teamId, pc.from, `ended`)
    const elsewhere = await session(owner, teamId, `other-device`)
    const teamAgent = await agent(owner, teamId, pc.from)
    const assistant = await ensureAssistant(owner, null, db, pc.from)
    // Its conversation, opened here: a schedule tick of another suite on this
    // database opens it too, at any moment (#EXP-2925).
    const talk = (await db.transaction((tx) => conversationInTx(tx, assistant!, owner))).session.id
    await db.insert(userVoiceSettings).values({ userId: owner, agentId: assistant!.id, voiceDeviceId: pc.from, wakeWord: true })
      .onConflictDoUpdate({ target: userVoiceSettings.userId, set: { voiceDeviceId: pc.from, wakeWord: true } })
    const [server] = await db.insert(mcpServers).values({ teamId, name: `local-${id8()}`, transport: `stdio`, command: `x`, deviceId: pc.fromRow.id } as never).returning({ id: mcpServers.id })

    // The dry run names everything and touches nothing.
    const plan = await pc.call({ dryRun: true })
    expect(plan.status).toBe(`planned`)
    if (plan.status !== `planned`) return
    expect(new Set(plan.moved.sessions)).toEqual(new Set([live, ended, talk]))
    expect(new Set(plan.moved.agents)).toEqual(new Set([teamAgent, assistant!.id]))
    expect(plan.moved).toMatchObject({ mcpServers: [server!.id], isDefault: true })
    expect(await deviceOf(live)).toBe(pc.from)
    expect((await row(pc.fromRow.id)).isDefault).toBe(true)

    const merged = await pc.call()
    expect(merged).toMatchObject({ status: `merged`, moved: { isDefault: true } })
    for (const id of [live, ended, talk]) expect(await deviceOf(id)).toBe(pc.into)
    expect(await deviceOf(elsewhere)).toBe(`other-device`)
    // The login the agent runs on is the computer's: it stays.
    expect(await defaultsOf(teamAgent)).toMatchObject({ deviceId: pc.into, account: `4aa18f80` })
    expect((await defaultsOf(assistant!.id)).deviceId).toBe(pc.into)
    const [voice] = await db.select().from(userVoiceSettings).where(eq(userVoiceSettings.userId, owner))
    expect(voice).toMatchObject({ voiceDeviceId: pc.into, wakeWord: true })
    const [moved] = await db.select().from(mcpServers).where(eq(mcpServers.id, server!.id))
    expect(moved!.deviceId).toBe(pc.intoRow.id)
    expect((await row(pc.intoRow.id)).isDefault).toBe(true)
    // The leftover device is empty and still there.
    expect(await row(pc.fromRow.id)).toMatchObject({ deviceId: pc.from, isDefault: false })

    const again = await pc.call()
    expect(again).toMatchObject({ status: `merged`, moved: { sessions: [], agents: [], mcpServers: [], isDefault: false } })
    expect((await row(pc.intoRow.id)).isDefault).toBe(true)
  })

  it(`never widens access: shares stay, and what only a share reached stays with them`, async () => {
    const owner = await user()
    const mate = await user()
    const boss = await user()
    const shared = await team(boss, [owner, mate])
    const both = await team(boss, [owner, mate])
    const pc = await computer(owner, {
      from: { sharedTeamIds: [shared, both], runnerTeamIds: [shared] },
      into: { sharedTeamIds: [both] },
    })
    const mateOnly = await session(mate, shared, pc.from)
    const mateBoth = await session(mate, both, pc.from)
    const own = await session(owner, shared, pc.from)
    // The team steers a shared session, also its private child's tree.
    const ownShared = await session(owner, shared, pc.from, `running`, { shared: true })
    const child = await session(owner, shared, pc.from, `running`, { rootId: ownShared, parentId: ownShared, depth: 1 })
    const ownBoth = await session(owner, both, pc.from, `running`, { shared: true })
    const agentOnly = await agent(boss, shared, pc.from)
    const agentBoth = await agent(boss, both, pc.from)
    // The owner's own agent of that team reached its members by the share too.
    const ownAgent = await agent(owner, shared, pc.from)
    // Its conversation is where the agent is.
    const talk = await session(owner, shared, pc.from, `running`, { agentId: ownAgent })
    // A server of a team the caller does not own is its owner's to move.
    const [server] = await db.insert(mcpServers).values({ teamId: both, name: `local-${id8()}`, transport: `stdio`, command: `x`, deviceId: pc.fromRow.id } as never).returning({ id: mcpServers.id })
    const result = await pc.call()
    expect(result.status).toBe(`merged`)
    if (result.status !== `merged`) return
    expect(result.leftOut.mcpServers).toEqual([server!.id])
    expect(new Set(result.leftOut.sessions)).toEqual(new Set([mateOnly, ownShared, child, talk]))
    expect(new Set(result.leftOut.agents)).toEqual(new Set([agentOnly, ownAgent]))
    expect(result.leftOut).toMatchObject({
      sharedTeamIds: [shared],
      runnerTeamIds: [shared],
    })
    expect(new Set(result.moved.sessions)).toEqual(new Set([mateBoth, own, ownBoth]))
    expect(result.moved.agents).toEqual([agentBoth])
    for (const id of [mateOnly, ownShared, child, talk]) expect(await deviceOf(id)).toBe(pc.from)
    expect((await defaultsOf(agentOnly)).deviceId).toBe(pc.from)
    const into = await row(pc.intoRow.id)
    expect([into.sharedTeamIds, into.runnerTeamIds]).toEqual([[both], []])
    // One of the two is shared with a team.
    expect((await row(pc.fromRow.id)).sharedTeamIds).toEqual([shared])
  })

  it(`tells the owner once per team whose CI stayed on the app's device (#EXP-2945)`, async () => {
    const owner = await user()
    const mate = await user()
    const left = await team(owner, [mate])
    const other = await team(owner)
    const served = await team(owner)
    await db.update(teams).set({ name: `Acme` }).where(eq(teams.id, left))
    await db.update(teams).set({ name: `Beta` }).where(eq(teams.id, other))
    const pc = await computer(owner, {
      from: { runnerTeamIds: [left, other, served] },
      into: { runnerTeamIds: [served] },
    })
    const told = () =>
      db.select({ userId: notifications.userId, teamId: notifications.teamId, title: notifications.title, body: notifications.body })
        .from(notifications).where(inArray(notifications.teamId, [left, other, served]))
    await pc.call({ dryRun: true })
    await new Promise((done) => setTimeout(done, 300))
    expect(await told()).toEqual([])

    expect(await pc.call()).toMatchObject({ status: `merged`, leftOut: { runnerTeamIds: [left, other] } })
    await vi.waitFor(async () => expect(await told()).toHaveLength(2), { timeout: 5000 })
    const rows = await told()
    expect(new Set(rows.map((row) => row.teamId))).toEqual(new Set([left, other]))
    for (const row of rows) {
      expect(row).toMatchObject({ userId: owner, title: `CI is off on niach-mint` })
      expect(row.body).toContain(`pick ${row.teamId === left ? `Acme` : `Beta`} under Teams > CI`)
    }
    // Nothing was switched on for the service.
    expect((await row(pc.intoRow.id)).runnerTeamIds).toEqual([served])

    // Asked again much later (past the 30 s dedupe): still told once.
    await db.update(notifications).set({ createdAt: new Date(Date.now() - HOUR) }).where(inArray(notifications.teamId, [left, other]))
    await pc.call()
    await new Promise((done) => setTimeout(done, 500))
    expect(await told()).toHaveLength(2)
  })

  /** A team device: a boss's team with a mate, shared from the app's device,
   *  with a shared chat, a mate's chat and the team's agent on it. */
  async function shared(over: { from?: object; into?: object } = {}) {
    const [owner, mate, boss] = [await user(), await user(), await user()]
    const teamId = await team(boss, [owner, mate])
    const pc = await computer(owner, { from: { sharedTeamIds: [teamId], sandbox: true, sandboxDecidedAt: new Date(Date.now() - 9 * HOUR), ...over.from }, into: { caps: [`desktop-app`, `app-service`], ...over.into } })
    const chat = await session(owner, teamId, pc.from, `ended`, { shared: true })
    const mates = await session(mate, teamId, pc.from)
    const teamAgent = await agent(boss, teamId, pc.from)
    return { owner, mate, boss, teamId, pc, chat, mates, teamAgent }
  }
  type Shared = Awaited<ReturnType<typeof shared>>
  const expectAt = async (it: Shared, side: `from` | `into`) => {
    expect(await deviceOf(it.chat)).toBe(it.pc[side])
    expect(await deviceOf(it.mates)).toBe(it.pc[side])
    expect((await defaultsOf(it.teamAgent)).deviceId).toBe(it.pc[side])
    expect((await row(it.pc.intoRow.id)).sharedTeamIds ?? []).toEqual(side === `into` ? [it.teamId] : [])
  }
  const toldOf = (teamId: string) =>
    db.select({ userId: notifications.userId, title: notifications.title, body: notifications.body }).from(notifications).where(eq(notifications.teamId, teamId))
  const settle = () => new Promise((done) => setTimeout(done, 400))

  it(`takes shares, shared chats and team agents along to a service the app brought (#EXP-2956)`, async () => {
    const one = await shared({ from: { runnerTeamIds: [], sandboxHosts: [`nas.lan:22`] } })
    await db.update(devices).set({ runnerTeamIds: [one.teamId] }).where(eq(devices.id, one.pc.fromRow.id))
    const plan = await one.pc.call({ dryRun: true })
    expect(plan).toMatchObject({ status: `planned`, moved: { sharedTeamIds: [one.teamId], agents: [one.teamAgent] }, leftOut: { sharedTeamIds: [], sessions: [], agents: [], runnerTeamIds: [one.teamId] } })
    await expectAt(one, `from`)
    expect((await row(one.pc.intoRow.id)).sandboxDecidedAt).toBeNull()
    await settle()
    expect(await toldOf(one.teamId)).toEqual([])

    expect(await one.pc.call()).toMatchObject({ status: `merged`, moved: { sharedTeamIds: [one.teamId] } })
    await expectAt(one, `into`)
    const into = await row(one.pc.intoRow.id)
    // The same sandbox; CI stays the owner's to choose, and only that is told.
    expect(into).toMatchObject({ sandbox: true, sandboxHosts: [`nas.lan:22`], runnerTeamIds: [] })
    expect(into.sandboxDecidedAt).not.toBeNull()
    await vi.waitFor(async () => expect(await toldOf(one.teamId)).toHaveLength(1), { timeout: 5000 })
    expect((await toldOf(one.teamId))[0]!.title).toBe(`CI is off on niach-mint`)

    expect(await one.pc.call()).toMatchObject({ status: `merged`, moved: { sharedTeamIds: [], sessions: [], agents: [] } })
    // Withdrawn by its owner: no repeat, no register and no app that is the
    // device again brings it back.
    expect((await row(one.pc.fromRow.id)).sharedTeamIds).toEqual([])
    await devicesRouter.createCaller(ctx(one.owner)).setShared({ deviceId: one.pc.into, teamId: one.teamId, shared: false })
    await signedIn(one)
    expect(await one.pc.call()).toMatchObject({ moved: { sharedTeamIds: [] } })
    await one.pc.register(`desktop/0.14.222`)
    expect((await row(one.pc.intoRow.id)).sharedTeamIds).toEqual([])
    // Without the service's row too.
    await db.delete(devices).where(eq(devices.id, one.pc.intoRow.id))
    await one.pc.register(`desktop/0.14.222`)
    expect(await one.pc.call()).toMatchObject({ moved: { sharedTeamIds: [] } })
    await settle()
  })

  it(`leaves the shares, and says so once, wherever the service may have stood there unshared`, async () => {
    const old = new Date(Date.now() - 5 * HOUR)
    // A service a person installed; one that stood beside the app's device;
    // one whose sharing its owner decided.
    const installed = await shared({ into: { caps: [`desktop-app`] } })
    const beside = await shared({ into: { createdAt: old } })
    const decided = await shared({ into: { sandboxDecidedAt: old } })
    for (const one of [installed, beside, decided]) {
      expect(await one.pc.call()).toMatchObject({ status: `merged`, moved: { sharedTeamIds: [], agents: [] }, leftOut: { sharedTeamIds: [one.teamId], agents: [one.teamAgent] } })
      await expectAt(one, `from`)
    }
    await vi.waitFor(async () => expect(await toldOf(installed.teamId)).toHaveLength(1), { timeout: 5000 })
    const [told] = await toldOf(installed.teamId)
    expect(told).toMatchObject({ userId: installed.owner, title: `niach-mint is no longer shared` })
    expect(told!.body).toContain(`under Teams > Sessions`)
    await db.update(notifications).set({ createdAt: old }).where(eq(notifications.teamId, installed.teamId))
    await installed.pc.call()
    await settle()
    expect(await toldOf(installed.teamId)).toHaveLength(1)
  })

  /** The service's name and icon, then the app's former device's. */
  const looks = async (pc: Shared[`pc`]) => {
    const [into, from] = [await row(pc.intoRow.id), await row(pc.fromRow.id)]
    return [into.label, into.icon, from.label, from.icon]
  }
  /** The service's install, named as the computer names itself. */
  const named = (one: Shared, label = `niach-mint`) =>
    db.insert(installs).values({ userId: one.owner, kind: `daemon`, deviceId: one.pc.intoRow.id, label, endpointId: keys().hex, x25519Public: `A`.repeat(43) })

  it(`takes the name and the icon along to a service the app brought (#EXP-2956)`, async () => {
    const one = await shared({ from: { label: `studio`, icon: `laptop` } })
    await db.update(devices).set({ runnerTeamIds: [one.teamId] }).where(eq(devices.id, one.pc.fromRow.id))
    await named(one)
    const [space] = await db.insert(devices).values({ userId: one.owner, deviceId: `space:${id8()}`, label: `niach-mint`, kind: `server`, spaceHostId: one.pc.intoRow.id } as never).returning({ id: devices.id })
    const look = { label: { was: `niach-mint`, now: `studio` }, icon: `laptop` }
    expect(await one.pc.call({ dryRun: true })).toMatchObject({ status: `planned`, moved: look })
    expect(await looks(one.pc)).toEqual([`niach-mint`, null, `studio`, `laptop`])

    expect(await one.pc.call()).toMatchObject({ status: `merged`, moved: look })
    expect(await looks(one.pc)).toEqual([`studio`, `laptop`, `niach-mint`, null])
    expect((await row(space!.id)).label).toBe(`studio`)
    // What its owner is told names the device they know.
    await vi.waitFor(async () => expect(await toldOf(one.teamId)).toHaveLength(1), { timeout: 5000 })
    expect((await toldOf(one.teamId))[0]!.title).toBe(`CI is off on studio`)

    // Nothing to do twice, and what the owner chooses afterwards stays.
    const again = await one.pc.call()
    expect(again.status === `merged` && [again.moved.label, again.moved.icon]).toEqual([undefined, undefined])
    const mine = devicesRouter.createCaller(ctx(one.owner))
    await mine.rename({ deviceId: one.pc.into, label: `niach-mint` })
    await mine.setIcon({ deviceId: one.pc.into, icon: null })
    await signedIn(one)
    await db.update(installs).set({ deviceId: null }).where(eq(installs.deviceId, one.pc.fromRow.id))
    await one.pc.register(`desktop/0.14.222`)
    expect(await looks(one.pc)).toEqual([`niach-mint`, null, `niach-mint`, null])
    await settle()
  })

  it(`leaves a name and an icon their owner chose, and a service the app did not bring`, async () => {
    const look = { label: `studio`, icon: `laptop` }
    const renamed = await shared({ from: look, into: { label: `Büro` } })
    const pictured = await shared({ from: look, into: { icon: `server` } })
    const installed = await shared({ from: look, into: { caps: [`desktop-app`] } })
    const beside = await shared({ from: look, into: { createdAt: new Date(Date.now() - 5 * HOUR) } })
    for (const one of [renamed, pictured, installed, beside]) {
      await named(one)
      expect((await one.pc.call()).status).toBe(`merged`)
    }
    expect(await looks(renamed.pc)).toEqual([`Büro`, `laptop`, `studio`, null])
    expect(await looks(pictured.pc)).toEqual([`studio`, `server`, `niach-mint`, `laptop`])
    for (const one of [installed, beside]) expect(await looks(one.pc)).toEqual([`niach-mint`, null, `studio`, `laptop`])
    await settle()
  })

  it(`a computer that merged before gets its name and icon once, by the migration`, async () => {
    /** Merged by a server that did not carry them; its app is no device any more. */
    const before = async (over: { into?: object } = {}, { signIns = [], machine = `niach-mint`, merged = true }: { signIns?: [string, string] | []; machine?: string; merged?: boolean } = {}) => {
      const one = await shared({ from: { sharedTeamIds: [] }, ...over })
      await one.pc.call()
      await db.update(devices).set({ label: `studio`, icon: `laptop` }).where(eq(devices.id, one.pc.fromRow.id))
      await signedIn(one, ...signIns)
      await named(one, machine)
      if (merged) await db.update(installs).set({ deviceId: null }).where(eq(installs.deviceId, one.pc.fromRow.id))
      return one
    }
    const second = (one: Shared, kind: `desktop` | `server`) => {
      const deviceId = `second-${one.pc.from}`
      return Promise.all([
        db.insert(devices).values({ userId: one.owner, deviceId, label: `x`, kind, lastSeenAt: new Date(Date.now() - HOUR) }),
        db.insert(deviceSignIns).values({ userId: one.owner, deviceId, signInId: `s-${one.pc.into}` }),
      ])
    }
    const one = await before()
    const [space] = await db.insert(devices).values({ userId: one.owner, deviceId: `space:${id8()}`, label: `niach-mint`, kind: `server`, spaceHostId: one.pc.intoRow.id } as never).returning({ id: devices.id })
    const kept = [`niach-mint`, null, `studio`, `laptop`]
    const expected = new Map<Shared, unknown[]>([[one, [`studio`, `laptop`, `niach-mint`, null]]])
    // Another sign-in; not merged yet; not brought by the app; it stood beside.
    expected.set(await before({}, { signIns: [`a-${id8()}`, `b-${id8()}`] }), kept)
    expected.set(await before({}, { merged: false }), kept)
    expected.set(await before({ into: { caps: [`desktop-app`] } }), kept)
    expected.set(await before({ into: { createdAt: new Date(Date.now() - 5 * HOUR) } }), kept)
    // Two former devices, or two services, on one sign-in: a guess.
    for (const kind of [`desktop`, `server`] as const) {
      const two = await before()
      await second(two, kind)
      expected.set(two, kept)
    }
    // A name or an icon its owner chose.
    expected.set(await before({ into: { label: `Büro` } }), [`Büro`, null, `studio`, `laptop`])
    const pictured = await before()
    await db.update(devices).set({ icon: `server` }).where(eq(devices.id, pictured.pc.intoRow.id))
    expected.set(pictured, [`niach-mint`, `server`, `studio`, `laptop`])

    const MIGRATION = readFileSync(join(__dirname, `../db/out/0365_exp2956_merged_device_names.sql`), `utf8`).split(`--> statement-breakpoint`)
    const undo = new Error(`undo`)
    await db.transaction(async (tx) => {
      const labelled = async (id: string) => (await tx.select().from(devices).where(eq(devices.id, id)))[0]!
      const check = async () => {
        for (const [each, look] of expected) {
          const [into, from] = [await labelled(each.pc.intoRow.id), await labelled(each.pc.fromRow.id)]
          expect([into.label, into.icon, from.label, from.icon]).toEqual(look)
        }
        expect((await labelled(space!.id)).label).toBe(`studio`)
      }
      // A second run finds nothing.
      for (let run = 0; run < 2; run++) {
        for (const statement of MIGRATION) await tx.execute(sql.raw(statement))
        await check()
      }
      throw undo
    }).catch((err: unknown) => { if (err !== undo) throw err })
    await settle()
  })

  it(`carries no share of a team its owner left, nor one another account holds on that machine`, async () => {
    const gone = await shared()
    await db.delete(teamMembers).where(eq(teamMembers.userId, gone.owner))
    expect(await gone.pc.call()).toMatchObject({ status: `merged`, moved: { sharedTeamIds: [] } })
    expect((await row(gone.pc.intoRow.id)).sharedTeamIds ?? []).toEqual([])
    const held = await shared()
    await db.insert(devices).values({ userId: held.mate, deviceId: held.pc.into, label: `theirs`, kind: `server`, sharedTeamIds: [held.teamId] })
    expect(await held.pc.call()).toMatchObject({ status: `merged`, moved: { sharedTeamIds: [] }, leftOut: { sharedTeamIds: [held.teamId] } })
    await expectAt(held, `from`)
    await settle()
  })

  it(`the server alone says whose service it is, from the id's first register on`, async () => {
    const one = await shared()
    const capsNow = async () => (await db.select({ caps: devices.caps }).from(devices).where(eq(devices.deviceId, one.pc.into)))[0]!.caps
    const again = () => db.delete(devices).where(eq(devices.deviceId, one.pc.into))
    // Never seen before, by the app's program: the app brought it.
    await again()
    await one.pc.register(`desktop/0.14.222`)
    expect(await capsNow()).toEqual([`desktop-app`, `app-service`])
    await one.pc.register(`desktop/0.14.223`)
    expect(await capsNow()).toEqual([`desktop-app`, `app-service`])
    // A CLI's service once: the app's program there does not make it new, nor
    // does a claim, nor a Remove.
    await one.pc.register(`cli/0.14.222`, undefined, [`desktop-app`, `app-service`])
    expect(await capsNow()).toEqual([`desktop-app`])
    await one.pc.register(`desktop/0.14.222`)
    expect(await capsNow()).toEqual([`desktop-app`])
    await again()
    await one.pc.register(`desktop/0.14.222`)
    expect(await capsNow()).toEqual([`desktop-app`])
    expect(await one.pc.call()).toMatchObject({ status: `merged`, moved: { sharedTeamIds: [] }, leftOut: { sharedTeamIds: [one.teamId] } })
    await settle()
  })

  /** Both devices used a sign-in (`a`, `b`), the service's install stands. */
  async function signedIn(one: Shared, a = `s-${one.pc.into}`, b = a) {
    const now = new Date()
    await db.insert(installs).values({ userId: one.owner, kind: `daemon`, deviceId: one.pc.intoRow.id, endpointId: keys().hex, x25519Public: `A`.repeat(43) })
    await db.insert(authSessions).values([...new Set([a, b])].map((id) => ({ id, token: id, userId: one.owner, expiresAt: new Date(Date.now() + HOUR), createdAt: now, updatedAt: now })))
    await db.insert(deviceSignIns).values([{ userId: one.owner, deviceId: one.pc.from, signInId: a }, { userId: one.owner, deviceId: one.pc.into, signInId: b }])
  }

  /** Merged before the rule: the shares and what needs them stayed. */
  async function leftBehind(signIns: (it: Shared) => [string, string] = (it) => [`s-${it.pc.into}`, `s-${it.pc.into}`]) {
    const one = await shared({ into: { caps: [`desktop-app`] } })
    expect((await one.pc.call()).status).toBe(`merged`)
    await signedIn(one, ...signIns(one))
    return one
  }

  const share = (one: Shared, teamId = one.teamId) =>
    devicesRouter.createCaller(ctx(one.owner)).setShared({ deviceId: one.pc.into, teamId, shared: true })

  it(`tells the owner of a computer that merged before what stayed, once, and moves nothing by itself`, async () => {
    const one = await leftBehind()
    await settle()
    await db.delete(notifications).where(eq(notifications.teamId, one.teamId))
    // Its app still is a device of its own, as far as anyone knows.
    await one.pc.register(`desktop/0.14.222`)
    expect(await toldOf(one.teamId)).toEqual([])
    await db.update(installs).set({ deviceId: null }).where(eq(installs.deviceId, one.pc.fromRow.id))
    await db.update(devices).set({ label: `Studio` }).where(eq(devices.id, one.pc.intoRow.id))
    await one.pc.register(`desktop/0.14.222`)
    await one.pc.register(`desktop/0.14.222`)
    expect((await toldOf(one.teamId)).map((told) => told.title)).toEqual([`Studio is no longer shared`])
    await expectAt(one, `from`)
  })

  it(`takes no other computer for the former device: another sign-in, an API key, a revoked install, a device in use`, async () => {
    const other = await leftBehind((it) => [`a-${it.pc.into}`, `b-${it.pc.into}`])
    const keyed = await leftBehind()
    const now = new Date()
    await db.delete(authSessions).where(eq(authSessions.id, `s-${keyed.pc.into}`))
    await db.insert(apikeys).values({ id: `s-${keyed.pc.into}`, configId: `default`, referenceId: keyed.owner, key: id8(), createdAt: now, updatedAt: now })
    const revoked = await leftBehind()
    await db.update(installs).set({ revokedAt: new Date() }).where(eq(installs.deviceId, revoked.pc.intoRow.id))
    // Two former devices on one sign-in: neither.
    const two = await leftBehind()
    await db.insert(devices).values({ userId: two.owner, deviceId: `second-${two.pc.from}`, label: `x`, kind: `desktop`, sharedTeamIds: [two.teamId], lastSeenAt: new Date(Date.now() - HOUR) })
    await db.insert(deviceSignIns).values({ userId: two.owner, deviceId: `second-${two.pc.from}`, signInId: `s-${two.pc.into}` })
    const busy = await leftBehind()
    await db.update(devices).set({ lastSeenAt: new Date() }).where(eq(devices.id, busy.pc.fromRow.id))
    // The app's own merge comes first: it writes the undo list.
    const early = await leftBehind()
    await session(early.owner, early.teamId, early.pc.from)
    for (const one of [other, keyed, revoked, two, busy, early]) {
      await share(one)
      expect(await deviceOf(one.chat)).toBe(one.pc.from)
      expect((await row(one.pc.fromRow.id)).sharedTeamIds).toEqual([one.teamId])
    }
    await settle()
  })

  it(`brings the chats left behind once the owner shares the service with that team`, async () => {
    const one = await leftBehind()
    const second = await team(one.boss, [one.owner])
    await db.update(devices).set({ sharedTeamIds: [one.teamId, second] }).where(eq(devices.id, one.pc.fromRow.id))
    const stays = await session(one.owner, second, one.pc.from, `ended`, { shared: true })
    await share(one)
    await expectAt(one, `into`)
    expect((await row(one.pc.fromRow.id)).sharedTeamIds).toEqual([second])
    expect(await deviceOf(stays)).toBe(one.pc.from)
    await settle()
  })

  it(`leaves a team's agent alone when the caller only registered the id`, async () => {
    const boss = await user()
    const squatter = await user()
    const teamId = await team(boss, [squatter])
    const real = await computer(boss)
    const target = await agent(boss, teamId, real.from)
    const theirs = await session(boss, teamId, real.from)
    const pc = await computer(squatter, { from: { deviceId: real.from } })
    const result = await pc.call({ from: real.from })
    expect(result).toMatchObject({ status: `merged`, moved: { sessions: [], agents: [] }, leftOut: { sessions: [], agents: [] } })
    expect((await defaultsOf(target)).deviceId).toBe(real.from)
    expect(await deviceOf(theirs)).toBe(real.from)
  })

  it(`needs both keys, fresh, and the owner's own two devices`, async () => {
    const owner = await user()
    const mate = await user()
    const teamId = await team(owner, [mate])
    const pc = await computer(owner)
    const held = await session(owner, teamId, pc.from)
    const stranger = keys().privateKey
    await expect(pc.call({ machineKey: stranger })).rejects.toThrow(/same computer/)
    await expect(pc.call({ appKey: stranger })).rejects.toThrow(/same computer/)
    await expect(pc.call({ signedAt: new Date(Date.now() - HOUR).toISOString() })).rejects.toThrow(/same computer/)
    // Another account sees no device of its own, whatever it signs.
    expect(await pc.call({ as: mate })).toEqual({ status: `nothing` })
    // Another of the owner's computers: its app's key proves only itself.
    const other = await computer(owner)
    await expect(pc.call({ from: other.from })).rejects.toThrow(/same computer/)
    // A revoked install proves nothing.
    await db.update(installs).set({ revokedAt: new Date() }).where(eq(installs.deviceId, pc.fromRow.id))
    await expect(pc.call()).rejects.toThrow(/same computer/)
    expect(await deviceOf(held)).toBe(pc.from)
  })

  it(`waits while the app still is a device, or the service has not seen the app`, async () => {
    const owner = await user()
    const busy = await computer(owner, { from: { lastSeenAt: new Date() } })
    expect(await busy.call()).toEqual({ status: `waiting`, reason: `busy` })
    const old = await computer(owner, { into: { caps: [] } })
    expect(await old.call()).toEqual({ status: `waiting`, reason: `target` })
    // Neither side has registered its key yet: later, not never.
    const fresh = await computer(owner)
    await db.delete(installs).where(eq(installs.deviceId, fresh.fromRow.id))
    expect(await fresh.call()).toEqual({ status: `waiting`, reason: `install` })
    const unpinned = await computer(owner)
    await db.delete(deviceKeys).where(eq(deviceKeys.deviceId, unpinned.into))
    expect(await unpinned.call()).toEqual({ status: `waiting`, reason: `target` })
    await db.delete(devices).where(eq(devices.id, old.fromRow.id))
    expect(await old.call()).toEqual({ status: `nothing` })
  })

  it(`takes no unapproved install's word where the account approves its installs`, async () => {
    const owner = await user()
    const teamId = await team(owner)
    const pc = await computer(owner)
    const held = await session(owner, teamId, pc.from)
    const endpoint = keys().hex
    const [phone] = await db.insert(installs).values({ userId: owner, kind: `ios`, endpointId: endpoint, x25519Public: `A`.repeat(43) }).returning()
    const approve = (subject: { id: string; endpointId: string }, kind: `root` | `approve`) =>
      db.insert(installApprovals).values({ kind, subjectInstallId: subject.id, subjectEndpointId: subject.endpointId, approverInstallId: phone!.id, approverEndpointId: endpoint, signature: `A`.repeat(86) } as never)
    await approve(phone!, `root`)
    expect(await pc.call()).toEqual({ status: `waiting`, reason: `install` })
    expect(await deviceOf(held)).toBe(pc.from)
    const [app] = await db.select().from(installs).where(eq(installs.deviceId, pc.fromRow.id))
    await approve(app!, `approve`)
    expect((await pc.call()).status).toBe(`merged`)
    expect(await deviceOf(held)).toBe(pc.into)
  })
})
