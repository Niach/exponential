// @vitest-environment node
import { afterAll, describe, expect, it, vi } from "vitest"
import { eq, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { apikeys, deviceKeys, devices, sessions, teamMembers, teams } from "@/db/schema"
import { probeRealDb } from "@/test/real-db"
import { DEVICE_SANDBOX_COPY, SANDBOX_DOCTOR_KEY } from "@exp/domain-contract/device-sandbox"

// The callers here have no sign-in row.
vi.mock(`@/lib/auth/sign-in-row`, async (original) => ({ ...(await original<object>()), assertCredentialStands: async () => {} }))

// #EXP-2231 (device-sandbox.json): the sandbox for shared team devices,
// against the REAL migrated Postgres: the first share's default, who may
// change it, the owner's hosts, and what every start stores (`sandboxed`,
// computer use) or refuses.

vi.mock(`@/lib/pull-requests`, () => ({ syncPullRequestBodies: async () => {} }))
vi.mock(`@/lib/integrations/notifications`, () => ({
  notifySessionAsk: async () => {},
  fireAndForgetSessionMessageNotify: () => {},
  notifySessionBlocked: async () => {},
  fireAndForgetAssignmentNotify: () => {},
  fireAndForgetIssueMentionNotify: () => {},
  notifyDeviceShareRemoved: async () => {},
  notifyAgentSignOuts: async () => {},
}))
vi.mock(`@/lib/steer`, async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/steer")>()),
  getSteerRelayConfig: () => null,
}))

const ready = await probeRealDb(`
  SELECT EXISTS (SELECT 1 FROM information_schema.columns
    WHERE table_name = 'sessions' AND column_name = 'sandboxed') AS ok
`)
if (!ready.ok) console.info(`[device-sandbox.real-db] skipped: ${ready.reason}`)

const { sendSession } = await import(`@/lib/sessions/send`)
const { configureSession } = await import(`@/lib/sessions/configure`)
const { devicesRouter } = await import(`@/lib/trpc/devices`)
const { COMPUTER_USE_SWITCH_CAP } = await import(`@/lib/sessions/computer-use`)

const id8 = () => crypto.randomUUID().slice(0, 8)
const made = { teams: [] as string[], users: [] as string[] }

async function user(): Promise<string> {
  const id = `sbx-test-${id8()}`
  await db.execute(sql`
    INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
    VALUES (${id}, 'Tester', ${`${id}@sandbox.test`}, true, false, now(), now())
  `)
  made.users.push(id)
  return id
}

const ctx = (userId: string, keyId?: string) =>
  ({
    session: { user: { id: userId }, ...(keyId ? { session: { id: keyId } } : {}) },
    db,
    request: new Request(`http://x.test`),
  }) as never
const devicesAs = (userId: string, keyId?: string) => devicesRouter.createCaller(ctx(userId, keyId))

const doctor = (state: string) => ({
  checkedAt: new Date().toISOString(),
  items: [{ key: SANDBOX_DOCTOR_KEY, group: `storage`, label: `Sandbox`, state }],
})

/** A team: `lead` owns it, `boxOwner` (a member) owns the server `deviceId`
 *  (its key pinned, so it may share), `mate` is a member. `shared` = the box
 *  is shared with the team already (written straight, the sandbox as given). */
async function world(opts: { shared?: boolean; sandbox?: boolean; available?: boolean; switchOn?: boolean } = {}) {
  const lead = await user()
  const boxOwner = await user()
  const mate = await user()
  const [team] = await db.insert(teams).values({ name: `Sbx`, slug: `sbx-${id8()}` }).returning({ id: teams.id })
  const teamId = team!.id
  made.teams.push(teamId)
  await db.insert(teamMembers).values([
    { teamId, userId: lead, role: `owner` },
    { teamId, userId: boxOwner, role: `member` },
    { teamId, userId: mate, role: `member` },
  ])
  const deviceId = `dev-${id8()}`
  const publicKey = `ab`.repeat(32)
  const [row] = await db
    .insert(devices)
    .values({
      userId: boxOwner,
      deviceId,
      label: `nas`,
      kind: `server`,
      platform: `linux`,
      publicKey,
      sharedTeamIds: opts.shared ? [teamId] : [],
      sandbox: opts.sandbox ?? false,
      ...(opts.sandbox !== undefined ? { sandboxDecidedAt: new Date() } : {}),
      doctor: doctor(opts.available === false ? `missing` : `ok`),
      caps: [COMPUTER_USE_SWITCH_CAP],
      launchDefaults: { computerUse: opts.switchOn ?? true },
    })
    .returning({ id: devices.id })
  await db.insert(deviceKeys).values({ deviceId, publicKey, userId: boxOwner })
  const start = async (userId: string, input: Record<string, unknown> = {}) =>
    (await sendSession({ userId, input: { teamId, deviceId, text: `go`, ...input } as never })).sessionId
  return { lead, boxOwner, mate, teamId, deviceId, rowId: row!.id, start }
}

const device = async (rowId: string) =>
  (
    await db
      .select({ sandbox: devices.sandbox, decidedAt: devices.sandboxDecidedAt, hosts: devices.sandboxHosts })
      .from(devices)
      .where(eq(devices.id, rowId))
  )[0]!

const session = async (id: string) =>
  (
    await db
      .select({ sandboxed: sessions.sandboxed, computerUse: sessions.computerUse })
      .from(sessions)
      .where(eq(sessions.id, id))
  )[0]!

afterAll(async () => {
  if (!ready.ok) return
  if (made.teams.length) {
    await db.execute(sql`DELETE FROM teams WHERE id IN ${sql.raw(`('${made.teams.join(`','`)}')`)}`)
  }
  if (made.users.length) {
    await db.execute(sql`DELETE FROM users WHERE id IN ${sql.raw(`('${made.users.join(`','`)}')`)}`)
  }
})

describe.skipIf(!ready.ok)(`device sandbox: the first share`, () => {
  it(`turns it on and stamps it; after the owner turns it off a later share keeps it off`, async () => {
    const w = await world()
    expect(await device(w.rowId)).toMatchObject({ sandbox: false, decidedAt: null })
    await devicesAs(w.boxOwner).setShared({ deviceId: w.deviceId, teamId: w.teamId, shared: true })
    const first = await device(w.rowId)
    expect(first.sandbox).toBe(true)
    expect(first.decidedAt).not.toBeNull()

    await devicesAs(w.boxOwner).setSandbox({ deviceId: w.deviceId, sandbox: false })
    await devicesAs(w.boxOwner).setShared({ deviceId: w.deviceId, teamId: w.teamId, shared: false })
    await devicesAs(w.boxOwner).setShared({ deviceId: w.deviceId, teamId: w.teamId, shared: true })
    expect((await device(w.rowId)).sandbox).toBe(false)
  }, 30_000)

  it(`an unshare decides nothing`, async () => {
    const w = await world()
    await devicesAs(w.boxOwner).setShared({ deviceId: w.deviceId, teamId: null, shared: false })
    expect(await device(w.rowId)).toMatchObject({ sandbox: false, decidedAt: null })
  })
})

describe.skipIf(!ready.ok)(`device sandbox: who may change it`, () => {
  it(`the owner turns it on and off and it is stamped`, async () => {
    const w = await world({ shared: true })
    const on = await devicesAs(w.boxOwner).setSandbox({ deviceId: w.deviceId, sandbox: true })
    expect(on.ok).toBe(true)
    expect(typeof on.txid).toBe(`number`)
    expect(await device(w.rowId)).toMatchObject({ sandbox: true })
    expect((await device(w.rowId)).decidedAt).not.toBeNull()
    await devicesAs(w.boxOwner).setSandbox({ deviceId: w.deviceId, sandbox: false })
    expect((await device(w.rowId)).sandbox).toBe(false)
  })

  it(`a team owner only turns it on; a member never; a stranger does not see it`, async () => {
    const w = await world({ shared: true, sandbox: false })
    await expect(devicesAs(w.lead).setSandbox({ deviceId: w.deviceId, sandbox: false })).rejects.toMatchObject({ code: `FORBIDDEN` })
    await expect(devicesAs(w.mate).setSandbox({ deviceId: w.deviceId, sandbox: true })).rejects.toMatchObject({ code: `FORBIDDEN` })
    const stranger = await user()
    await expect(devicesAs(stranger).setSandbox({ deviceId: w.deviceId, sandbox: true })).rejects.toMatchObject({ code: `NOT_FOUND` })
    expect((await device(w.rowId)).sandbox).toBe(false)
    await devicesAs(w.lead).setSandbox({ deviceId: w.deviceId, sandbox: true })
    expect((await device(w.rowId)).sandbox).toBe(true)
    // By the row id, like `dropShare`.
    await devicesAs(w.lead).setSandbox({ deviceId: w.deviceId, sandbox: true, id: w.rowId })
    await expect(devicesAs(w.lead).setSandbox({ deviceId: w.deviceId, sandbox: false, id: w.rowId })).rejects.toMatchObject({
      code: `FORBIDDEN`,
    })
  })

  it(`never an agent's key, not even the owner's`, async () => {
    const w = await world({ shared: true, sandbox: true })
    const keyId = `key-${id8()}${id8()}`
    await db.insert(apikeys).values({
      id: keyId,
      configId: `default`,
      referenceId: w.boxOwner,
      key: `hash-${keyId}`,
      createdAt: new Date(),
      updatedAt: new Date(),
      metadata: JSON.stringify({ kind: `agent` }),
    } as never)
    await expect(devicesAs(w.boxOwner, keyId).setSandbox({ deviceId: w.deviceId, sandbox: false })).rejects.toMatchObject({
      code: `FORBIDDEN`,
    })
    await expect(devicesAs(w.boxOwner, keyId).setSandboxHosts({ deviceId: w.deviceId, hosts: [] })).rejects.toMatchObject({
      code: `FORBIDDEN`,
    })
    expect((await device(w.rowId)).sandbox).toBe(true)
  })
})

describe.skipIf(!ready.ok)(`device sandbox: the owner's hosts`, () => {
  it(`stores them normalised and deduplicated; refuses an invalid one and anyone but the owner`, async () => {
    const w = await world({ shared: true, sandbox: true })
    const done = await devicesAs(w.boxOwner).setSandboxHosts({
      deviceId: w.deviceId,
      hosts: [`NAS.Home:443`, `192.168.1.20:5432`, `nas.home:443`],
    })
    expect(typeof done.txid).toBe(`number`)
    expect((await device(w.rowId)).hosts).toEqual([`nas.home:443`, `192.168.1.20:5432`])
    await expect(
      devicesAs(w.boxOwner).setSandboxHosts({ deviceId: w.deviceId, hosts: [`127.0.0.1:80`] })
    ).rejects.toMatchObject({ code: `BAD_REQUEST`, message: DEVICE_SANDBOX_COPY.hostInvalid })
    await expect(devicesAs(w.lead).setSandboxHosts({ deviceId: w.deviceId, hosts: [] })).rejects.toMatchObject({
      code: `NOT_FOUND`,
    })
    expect((await device(w.rowId)).hosts).toEqual([`nas.home:443`, `192.168.1.20:5432`])
  })
})

describe.skipIf(!ready.ok)(`device sandbox: starts`, () => {
  it(`a teammate's start where it is unavailable is refused and stores nothing`, async () => {
    const w = await world({ shared: true, sandbox: true, available: false })
    const before = await db.select({ id: sessions.id }).from(sessions).where(eq(sessions.teamId, w.teamId))
    await expect(w.start(w.mate)).rejects.toMatchObject({
      code: `PRECONDITION_FAILED`,
      message: DEVICE_SANDBOX_COPY.unavailable.replace(`{device}`, `nas`),
    })
    const after = await db.select({ id: sessions.id }).from(sessions).where(eq(sessions.teamId, w.teamId))
    expect(after).toHaveLength(before.length)
    // The owner's own starts never look at it.
    expect((await session(await w.start(w.boxOwner))).sandboxed).toBe(false)
  })

  it(`a teammate's start on an available sandbox is sandboxed with computer use off; the owner's is not`, async () => {
    const w = await world({ shared: true, sandbox: true, switchOn: true })
    const mates = await w.start(w.mate, { computerUse: true })
    expect(await session(mates)).toEqual({ sandboxed: true, computerUse: false })
    const owners = await w.start(w.boxOwner)
    expect(await session(owners)).toEqual({ sandboxed: false, computerUse: true })
    // A child of the teammate's tree runs sandboxed too.
    const child = await sendSession({ userId: w.mate, input: { parentId: mates, text: `part` } })
    expect(await session(child.sessionId)).toEqual({ sandboxed: true, computerUse: false })
  })

  it(`full access: a teammate's start is not sandboxed`, async () => {
    const w = await world({ shared: true, sandbox: false, available: false })
    expect((await session(await w.start(w.mate))).sandboxed).toBe(false)
  })

  it(`switching it later changes only later starts`, async () => {
    const w = await world({ shared: true, sandbox: false })
    const before = await w.start(w.mate)
    await devicesAs(w.boxOwner).setSandbox({ deviceId: w.deviceId, sandbox: true })
    const after = await w.start(w.mate)
    expect((await session(before)).sandboxed).toBe(false)
    expect((await session(after)).sandboxed).toBe(true)
  })
})

describe.skipIf(!ready.ok)(`device sandbox: computer use`, () => {
  it(`an explicit MCP request for a sandboxed session is FORBIDDEN, as is configure turning it on`, async () => {
    const w = await world({ shared: true, sandbox: true, switchOn: true })
    const root = await w.start(w.mate)
    await expect(
      sendSession({
        userId: w.mate,
        input: { parentId: root, text: `part`, computerUse: true } as never,
        viaMcp: true,
        callerSessionId: root,
      })
    ).rejects.toMatchObject({ code: `FORBIDDEN`, message: DEVICE_SANDBOX_COPY.computerUseOff })
    await expect(
      sendSession({ userId: w.mate, input: { sessionId: root, computerUse: true } as never, viaMcp: true, callerSessionId: root })
    ).rejects.toMatchObject({ code: `FORBIDDEN`, message: DEVICE_SANDBOX_COPY.computerUseOff })
    await expect(configureSession(w.mate, { sessionId: root, computerUse: true } as never)).rejects.toMatchObject({
      code: `FORBIDDEN`,
      message: DEVICE_SANDBOX_COPY.computerUseOff,
    })
    expect((await session(root)).computerUse).toBe(false)
  })
})
