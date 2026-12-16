// @vitest-environment node
// #EXP-2805 (c) against the REAL migrated Postgres with the custom
// triggers: `devices.computer_use_grandfathered` (a device whose Computer
// use switch was on before its build held the switch) is set only by its
// migration; no write sets it, and the first write that leaves
// `launch_defaults.computerUse` not true (the off, from anywhere) spends it.
import { afterAll, describe, expect, it } from "vitest"
import { eq, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { devices } from "@/db/schema"
import { probeRealDb } from "@/test/real-db"

const ready = await probeRealDb(`
  SELECT EXISTS (SELECT 1 FROM pg_trigger WHERE tgname = 'devices_computer_use_grandfathered') AS ok
`)
if (!ready.ok) console.info(`[devices-grandfather.real-db] skipped: ${ready.reason}`)

const users: string[] = []

async function device(computerUse: boolean) {
  const userId = `grandfather-test-${crypto.randomUUID().slice(0, 8)}`
  await db.execute(sql`
    INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
    VALUES (${userId}, 'Tester', ${`${userId}@grandfather.test`}, true, false, now(), now())
  `)
  users.push(userId)
  const [row] = await db
    .insert(devices)
    .values({ userId, deviceId: `mac-${userId}`, label: `Mac`, kind: `desktop`, launchDefaults: { computerUse }, computerUseGrandfathered: true })
    .returning()
  return row!
}

/** What the migration does, outside the trigger (it runs before it exists). */
async function grandfather(id: string) {
  await db.execute(sql`ALTER TABLE devices DISABLE TRIGGER devices_computer_use_grandfathered`)
  try {
    await db.execute(sql`UPDATE devices SET computer_use_grandfathered = true WHERE id = ${id}`)
  } finally {
    await db.execute(sql`ALTER TABLE devices ENABLE TRIGGER devices_computer_use_grandfathered`)
  }
}

const fact = async (id: string) =>
  (await db.select({ value: devices.computerUseGrandfathered }).from(devices).where(eq(devices.id, id)))[0]!.value

afterAll(async () => {
  if (!ready.ok || !users.length) return
  await db.execute(sql`DELETE FROM users WHERE id IN ${sql.raw(`('${users.join(`','`)}')`)}`)
})

describe.skipIf(!ready.ok)(`devices.computer_use_grandfathered (#EXP-2805)`, () => {
  it(`no insert or update sets it`, async () => {
    const row = await device(true)
    expect(await fact(row.id)).toBe(false)
    await db.update(devices).set({ computerUseGrandfathered: true }).where(eq(devices.id, row.id))
    expect(await fact(row.id)).toBe(false)
  })

  it(`holds through other writes and is spent by the first off`, async () => {
    const row = await device(true)
    await grandfather(row.id)
    expect(await fact(row.id)).toBe(true)
    await db.update(devices).set({ label: `Renamed`, launchDefaults: { computerUse: true, computerUseModel: `opus` } }).where(eq(devices.id, row.id))
    expect(await fact(row.id)).toBe(true)
    await db.update(devices).set({ launchDefaults: { computerUseModel: `opus` } }).where(eq(devices.id, row.id))
    expect(await fact(row.id)).toBe(false)
    await db.update(devices).set({ launchDefaults: { computerUse: true } }).where(eq(devices.id, row.id))
    expect(await fact(row.id)).toBe(false)
  })
})
