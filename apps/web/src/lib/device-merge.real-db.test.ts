// #EXP-2919: one computer, two installs: the desktop app's own device and
// the background service's. Against the REAL migrated Postgres: what
// `devices.merge` moves, what it leaves, who it refuses.
import { generateKeyPairSync, sign, type KeyObject } from "node:crypto"
import { afterAll, describe, expect, it, vi } from "vitest"
import { eq, inArray, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { agents, deviceKeys, devices, installApprovals, installs, mcpServers, notifications, sessions, teamMembers, teams, userVoiceSettings } from "@/db/schema"
import { agentDefaultsWrite } from "@/lib/agents/runner"
import { ensureAssistant } from "@/lib/agents/assistant"
import { conversationInTx } from "@/lib/agents/conversation"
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
const ctx = (userId: string) =>
  ({ session: { user: { id: userId } }, db, request: new Request(`http://x.test`) }) as never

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
  return { from, into, fromRow: fromRow!, intoRow: intoRow!, call }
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
    expect((await row(pc.fromRow.id)).sharedTeamIds).toEqual([shared, both])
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
