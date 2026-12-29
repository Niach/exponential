// @vitest-environment node
// #AOS-4 (model-jobs.json STORAGE) against the REAL migrated Postgres: one
// row per person, a save of one job keeps the others, a computer's push loses
// to a newer copy, and an untouched computer creates nothing.
import { afterAll, beforeAll, describe, expect, it, vi } from "vitest"
import { eq, inArray } from "drizzle-orm"
import { db } from "@/db/connection"
import { devices, userModelJobs } from "@/db/schema"
import { users } from "@/db/auth-schema"
import { probeRealDb } from "@/test/real-db"

const relayPostNudge = vi.hoisted(() => vi.fn(async (..._args: unknown[]) => ({ delivered: true })))
vi.mock(`@/lib/steer`, async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/steer")>()),
  getSteerRelayConfig: () => ({ url: `https://relay.example`, secret: `relay-secret` }),
  relayPostNudge,
}))

const ready = await probeRealDb(`
  SELECT to_regclass('public.user_model_jobs') IS NOT NULL
     AND EXISTS (SELECT 1 FROM pg_trigger WHERE tgrelid = to_regclass('public.user_model_jobs') AND tgname = 'update_updated_at') AS ok
`)
if (!ready.ok) console.info(`[model-jobs.real-db] skipped: ${ready.reason}`)

const { modelJobsRouter } = await import(`@/lib/trpc/model-jobs`)

const made: string[] = []
async function person() {
  const id = `mj-${crypto.randomUUID().slice(0, 8)}`
  await db.insert(users).values({ id, name: id, email: `${id}@example.com`, emailVerified: true, createdAt: new Date(), updatedAt: new Date() })
  made.push(id)
  const call = modelJobsRouter.createCaller({ session: { user: { id } }, db, request: new Request(`http://x.test`) } as never)
  return { id, call }
}

const OFF = { kind: `off` } as const
const HAIKU = { kind: `account`, agent: `claude`, model: `haiku` } as const
const OPUS = { kind: `account`, agent: `claude`, email: `sam@example.com`, model: `opus` } as const

describe.skipIf(!ready.ok)(`modelJobs`, () => {
  beforeAll(() => relayPostNudge.mockClear())
  afterAll(async () => {
    if (made.length > 0) await db.delete(users).where(inArray(users.id, made))
  })

  it(`starts with no row; a client's save makes it and keeps the other jobs`, async () => {
    const { call } = await person()
    expect(await call.get()).toBeNull()
    const first = await call.update({ jobs: { interface: OPUS } })
    expect(first).toMatchObject({ conflict: false, current: { jobs: { interface: OPUS } } })
    const second = await call.update({ jobs: { computerUse: HAIKU, fallback: OFF } })
    expect(second.current?.jobs).toEqual({ interface: OPUS, computerUse: HAIKU, fallback: OFF })
    expect(second.current?.updatedAt).not.toBe(first.current?.updatedAt)
    expect(await call.get()).toEqual(second.current)
  })

  it(`an untouched computer creates no row, nor does an unknown pick`, async () => {
    const { id, call } = await person()
    expect(await call.update({ jobs: {}, expectedUpdatedAt: null })).toEqual({ conflict: false, current: null })
    expect(await call.update({ jobs: { interface: { kind: `cloud` }, voice: OFF } })).toEqual({ conflict: false, current: null })
    expect(await db.select().from(userModelJobs).where(eq(userModelJobs.userId, id))).toEqual([])
  })

  it(`the first computer wins; a push on an old stamp gets the server's copy`, async () => {
    const { call } = await person()
    const first = await call.update({ jobs: { interface: OPUS }, expectedUpdatedAt: null })
    expect(first.conflict).toBe(false)
    expect(await call.update({ jobs: { interface: OFF }, expectedUpdatedAt: null })).toEqual({ conflict: true, current: first.current })
    const newer = await call.update({ jobs: { fallback: OFF } })
    expect(await call.update({ jobs: { fallback: HAIKU }, expectedUpdatedAt: first.current!.updatedAt })).toEqual({
      conflict: true,
      current: newer.current,
    })
    const taken = await call.update({ jobs: { interface: OFF }, expectedUpdatedAt: newer.current!.updatedAt })
    expect(taken).toMatchObject({ conflict: false, current: { jobs: { interface: OFF, fallback: OFF } } })
  })

  it(`two first pushes at once: one makes the row, the other gets it`, async () => {
    const { call } = await person()
    const both = await Promise.all([
      call.update({ jobs: { interface: OPUS }, expectedUpdatedAt: null }),
      call.update({ jobs: { interface: OFF }, expectedUpdatedAt: null }),
    ])
    expect(both.map((r) => r.conflict).sort()).toEqual([false, true])
    expect(both[0].current).toEqual(both[1].current)
  })

  it(`a person sees only their own, and only their computers that are on are nudged`, async () => {
    const [a, b] = [await person(), await person()]
    const device = (userId: string, deviceId: string, lastSeenAt: Date) =>
      db.insert(devices).values({ userId, deviceId, label: deviceId, kind: `desktop`, lastSeenAt })
    await device(a.id, `${a.id}-on`, new Date())
    await device(a.id, `${a.id}-off`, new Date(0))
    await device(b.id, `${b.id}-on`, new Date())
    relayPostNudge.mockClear()
    await a.call.update({ jobs: { interface: OPUS } })
    expect(relayPostNudge.mock.calls.map(([, user, id]) => [user, id])).toEqual([[a.id, `${a.id}-on`]])
    expect(await b.call.get()).toBeNull()
  })
})
