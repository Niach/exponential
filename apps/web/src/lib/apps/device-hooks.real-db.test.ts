// @vitest-environment node
// What the watchdog keeps of the device webhook deliveries.
import { afterAll, expect, it } from "vitest"
import { eq } from "drizzle-orm"
import { probeRealDb } from "@/test/real-db"

const ready = await probeRealDb(`SELECT to_regclass('device_hook_deliveries') IS NOT NULL AS ok`)
if (!ready.ok) console.info(`[device-hooks.real-db] skipped: ${ready.reason}`)

const { db } = await import(`@/db/connection`)
const { deviceHookDeliveries, devices, users } = await import(`@/db/schema`)
const { dbDeviceHookStore, pruneDeviceHookDeliveries } = await import(`@/lib/apps/device-hooks`)

const userId = `u-${crypto.randomUUID()}`
afterAll(async () => {
  if (ready.ok) await db.delete(users).where(eq(users.id, userId))
})

it.skipIf(!ready.ok)(`the last delivery taken per token outlives the day, for takenDays; the rest goes`, async () => {
  await db.insert(users).values({ id: userId, name: `H`, email: `${userId}@example.com` })
  const [device] = await db.insert(devices).values({ userId, deviceId: `dev-${userId}`, label: `d`, kind: `desktop`, platform: `linux`, caps: [], lastSeenAt: new Date() } as never).returning({ id: devices.id })
  const deviceId = device!.id
  const now = new Date()
  const ago = (days: number) => new Date(now.getTime() - days * 86_400_000)
  const row = async (tokenDigest: string, days: number, status: number | null) =>
    (await db.insert(deviceHookDeliveries).values({ deviceId, tokenDigest, bytes: 1, status, createdAt: ago(days) }).returning({ id: deviceHookDeliveries.id }))[0]!.id
  const kept = [await row(`weekly`, 7, 200), await row(`busy`, 0.1, 202), await row(`fresh`, 0.5, 404)]
  await row(`weekly`, 14, 200)
  await row(`weekly`, 2, 404)
  await row(`busy`, 3, 200)
  await row(`never`, 3, 404)
  await row(`never`, 2, null)
  await row(`old`, 91, 200)
  await pruneDeviceHookDeliveries(now)
  const left = await db.select({ id: deviceHookDeliveries.id }).from(deviceHookDeliveries).where(eq(deviceHookDeliveries.deviceId, deviceId))
  expect(left.map((r) => r.id).sort()).toEqual([...kept].sort())
  const store = dbDeviceHookStore()
  expect(await store.taken(deviceId, `weekly`, ago(90))).toBe(true)
  expect(await store.taken(deviceId, `fresh`, ago(90))).toBe(false)
})
