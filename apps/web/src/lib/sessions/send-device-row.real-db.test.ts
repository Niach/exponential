// @vitest-environment node
import { afterAll, describe, expect, it, vi } from "vitest"
import { eq, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { boards, devices, sessions, teamMembers, teams } from "@/db/schema"
import { probeRealDb } from "@/test/real-db"

// #VAPP-341 (send-device.json): an app's device picker hands `sessions.send`
// the devices ROW id; the start runs on that row's device. Against the REAL
// migrated Postgres.

process.env.BETTER_AUTH_SECRET ||= `send-device-row-test-secret-0123456789abcdef`

vi.mock(`@/lib/integrations/notifications`, () => ({
  fireAndForgetSessionMessageNotify: () => {},
  fireAndForgetPrNotify: () => {},
  notifySessionBlocked: async () => {},
  notifySessionAsk: async () => {},
}))
vi.mock(`@/lib/steer`, async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/steer")>()),
  relayPostNudge: async () => ({ delivered: false }),
  relayPostKill: async () => ({ delivered: false }),
  relayPostInterrupt: async () => ({ delivered: false }),
}))

const ready = await probeRealDb(`SELECT EXISTS (SELECT 1 FROM information_schema.tables WHERE table_name = 'devices') AS ok`)
if (!ready.ok) console.info(`[send-device-row.real-db] skipped: ${ready.reason}`)

const { sendSession, DEVICE_NOT_SHARED_MESSAGE } = await import(`@/lib/sessions/send`)

const id8 = () => crypto.randomUUID().slice(0, 8)
const made = { teams: [] as string[], users: [] as string[] }

async function user(teamId: string) {
  const id = `send-device-row-${id8()}`
  await db.execute(sql`
    INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
    VALUES (${id}, 'Tester', ${`${id}@device-row.test`}, true, false, now(), now())
  `)
  made.users.push(id)
  await db.insert(teamMembers).values({ teamId, userId: id, role: `owner` })
  return id
}

async function world() {
  const [team] = await db.insert(teams).values({ name: `Rows`, slug: `rows-${id8()}` }).returning({ id: teams.id })
  const teamId = team!.id
  made.teams.push(teamId)
  await db.insert(boards).values({ teamId, name: `Core`, slug: `core-${id8()}`, prefix: `DR` })
  const owner = await user(teamId)
  const device = async (userId: string, sharedTeamIds: string[] = []) => {
    const deviceId = `steer-${id8()}`
    const [row] = await db.insert(devices).values({ userId, deviceId, label: `box`, kind: `desktop`, sharedTeamIds }).returning({ id: devices.id })
    return { rowId: row!.id, deviceId }
  }
  return { teamId, owner, device }
}

afterAll(async () => {
  if (!ready.ok) return
  if (made.teams.length) await db.execute(sql`DELETE FROM teams WHERE id IN ${sql.raw(`('${made.teams.join(`','`)}')`)}`)
  if (made.users.length) await db.execute(sql`DELETE FROM users WHERE id IN ${sql.raw(`('${made.users.join(`','`)}')`)}`)
})

const deviceOf = async (sessionId: string) => (await db.select({ d: sessions.deviceId }).from(sessions).where(eq(sessions.id, sessionId)))[0]?.d

describe.skipIf(!ready.ok)(`sessions.send names a device by its row id (#VAPP-341)`, () => {
  it(`the caller's own row id starts on that row's device`, async () => {
    const w = await world()
    const mac = await w.device(w.owner)
    const started = await sendSession({ userId: w.owner, viaMcp: true, input: { teamId: w.teamId, deviceId: mac.rowId, text: `Sync Linear now` } as never })
    expect(await deviceOf(started.sessionId)).toBe(mac.deviceId)
  })

  it(`a device id still works, and a teammate's shared row id resolves`, async () => {
    const w = await world()
    const mac = await w.device(w.owner)
    const byDeviceId = await sendSession({ userId: w.owner, input: { teamId: w.teamId, deviceId: mac.deviceId, text: `Hi` } as never })
    expect(await deviceOf(byDeviceId.sessionId)).toBe(mac.deviceId)
    const mate = await user(w.teamId)
    const server = await w.device(mate, [w.teamId])
    const shared = await sendSession({ userId: w.owner, input: { teamId: w.teamId, deviceId: server.rowId, text: `Hi` } as never })
    expect(await deviceOf(shared.sessionId)).toBe(server.deviceId)
  })

  it(`a teammate's private row id is refused as before`, async () => {
    const w = await world()
    const mate = await user(w.teamId)
    const theirs = await w.device(mate)
    await expect(
      sendSession({ userId: w.owner, input: { teamId: w.teamId, deviceId: theirs.rowId, text: `Hi` } as never })
    ).rejects.toThrow(DEVICE_NOT_SHARED_MESSAGE)
  })
})
