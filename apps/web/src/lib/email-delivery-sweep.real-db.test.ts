// @vitest-environment node
import { readFileSync } from "node:fs"
import { describe, expect, it, vi } from "vitest"
import { eq, inArray, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { boards, comments, emailBounces, emailDeliveries, issues, teams } from "@/db/schema"
import { inRollback, probeRealDb } from "@/test/real-db"

const ready = await probeRealDb(`SELECT EXISTS (SELECT 1 FROM pg_trigger WHERE tgname = 'bump_issue_updated_at_from_comment') AS ok`)
if (!ready.ok) console.info(`[email-delivery-sweep.real-db] skipped: ${ready.reason}`)

const { EMAIL_DELIVERY_RETENTION_DAYS, INITIAL_DELAY_MS, runEmailDeliverySweep, startEmailDeliverySweepScheduler } = await import(`@/lib/email-delivery-sweep`)

type Tx = Parameters<Parameters<typeof inRollback>[0]>[0]
const DAY = 864e5
const realTimeout = globalThis.setTimeout
const now = new Date(`2030-06-01T12:00:00Z`)
const ago = (days: number) => new Date(now.getTime() - days * DAY)
const address = () => `${crypto.randomUUID()}@mail.test`

const mail = async (on: Pick<Tx, `insert`>, createdAt: Date, over: Partial<typeof emailDeliveries.$inferInsert> = {}) =>
  (await on.insert(emailDeliveries).values({ toEmail: address(), kind: `team_invite`, status: `sent`, sentAt: createdAt, createdAt, ...over }).returning({ id: emailDeliveries.id }))[0]!.id

describe.skipIf(!ready.ok)(`old mail records`, () => {
  it(`a record goes after 90 days, whatever its kind and status; the address list stays`, async () => {
    expect(EMAIL_DELIVERY_RETENTION_DAYS).toBe(90)
    await inRollback(async (tx) => {
      // Only this test's rows count.
      await tx.delete(emailDeliveries)
      const day89 = [await mail(tx, ago(89)), await mail(tx, ago(89), { kind: `digest`, status: `bounced` }), await mail(tx, ago(0))]
      await mail(tx, ago(91))
      await mail(tx, ago(91), { kind: `digest`, status: `queued`, sentAt: null })
      // A late change to the record doesn't start its time again.
      await mail(tx, ago(91), { kind: `reporter_reply`, status: `bounced`, updatedAt: ago(1) })
      await tx.insert(emailBounces).values([
        { email: address(), kind: `bounce`, lastEventAt: ago(400), suppressedAt: ago(400), createdAt: ago(400), updatedAt: ago(400) },
        { email: address(), kind: `complaint`, lastEventAt: ago(91), createdAt: ago(91), updatedAt: ago(91) },
      ])
      const list = () => tx.select().from(emailBounces).orderBy(emailBounces.id)
      const before = await list()

      expect(await runEmailDeliverySweep(now, tx)).toEqual({ recordsDeleted: 3 })
      expect(new Set((await tx.select({ id: emailDeliveries.id }).from(emailDeliveries)).map((row) => row.id))).toEqual(new Set(day89))
      expect(await list()).toEqual(before)
      expect(await runEmailDeliverySweep(now, tx)).toEqual({ recordsDeleted: 0 })
    })
  })

  it(`works through more than one batch`, async () => {
    await inRollback(async (tx) => {
      await tx.delete(emailDeliveries)
      await tx.insert(emailDeliveries).values(Array.from({ length: 1001 }, () => ({ toEmail: address(), kind: `digest`, createdAt: ago(91) })))
      expect(await runEmailDeliverySweep(now, tx)).toEqual({ recordsDeleted: 1001 })
    })
  })

  it(`a mailed comment and its issue only lose the reference, not their dates`, async () => {
    await inRollback(async (tx) => {
      const slug = `mail-${crypto.randomUUID().slice(0, 8)}`
      const [team] = await tx.insert(teams).values({ name: `Mail`, slug }).returning({ id: teams.id })
      const teamId = team!.id
      const [board] = await tx.insert(boards).values({ teamId, name: `Core`, slug: `core`, prefix: `ML` }).returning({ id: boards.id })
      const boardId = board!.id
      const userId = slug
      await tx.execute(sql`
        INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
        VALUES (${userId}, 'Tester', ${`${userId}@mail.test`}, true, false, now(), now())`)
      await tx.execute(sql`SELECT set_config('exponential.preserve_timestamps', 'on', true)`)
      const [issue] = await tx
        .insert(issues)
        .values({ teamId, boardId, number: 1, identifier: `ML-1`, title: `Report`, createdAt: ago(100), updatedAt: ago(100) })
        .returning({ id: issues.id })
      const record = await mail(tx, ago(95), { kind: `reporter_reply` })
      const [comment] = await tx
        .insert(comments)
        .values({ teamId, boardId, issueId: issue!.id, authorId: userId, body: `Hello`, audience: `reporter`, emailDeliveryId: record, createdAt: ago(95), updatedAt: ago(95) })
        .returning()
      const issueBefore = await tx.select().from(issues).where(eq(issues.id, issue!.id))
      await tx.execute(sql`SELECT set_config('exponential.preserve_timestamps', 'off', true)`)

      await runEmailDeliverySweep(now, tx)

      expect(await tx.select().from(comments).where(eq(comments.id, comment!.id))).toEqual([{ ...comment, emailDeliveryId: null }])
      expect(await tx.select().from(issues).where(eq(issues.id, issue!.id))).toEqual(issueBefore)
    })
  })

  it(`the server's own start runs it, first after five minutes, then every hour, and each run says its number`, async () => {
    // Committed rows on the real clock: the job opens its own connection.
    const made: string[] = []
    const add = async (days: number) => {
      const id = await mail(db, new Date(Date.now() - days * DAY))
      made.push(id)
      return id
    }
    const left = async () => (await db.select({ id: emailDeliveries.id }).from(emailDeliveries).where(inArray(emailDeliveries.id, made))).map((row) => row.id)
    const lines: string[] = []
    const log = vi.spyOn(console, `log`).mockImplementation((line: unknown) => void lines.push(String(line)))
    let first: (() => void) | null = null
    let hourly: { fn: () => void; ms: number } | null = null
    // The job's two timers, run by hand; the database driver keeps its own.
    const timeouts = vi.spyOn(globalThis, `setTimeout`).mockImplementation(((fn: () => void, ms?: number) => {
      if (ms !== INITIAL_DELAY_MS) return realTimeout(fn, ms)
      first = fn
      return 0
    }) as unknown as typeof setTimeout)
    const intervals = vi.spyOn(globalThis, `setInterval`).mockImplementation(((fn: () => void, ms: number) => {
      hourly = { fn, ms }
      return 0
    }) as unknown as typeof setInterval)
    const ran = () => lines.filter((line) => line.startsWith(`[email-delivery-sweep] deleted `))
    try {
      const keep = await add(89)
      await add(91)
      startEmailDeliverySweepScheduler()
      startEmailDeliverySweepScheduler()
      timeouts.mockRestore()
      intervals.mockRestore()
      expect(INITIAL_DELAY_MS).toBe(5 * 60 * 1000)
      expect(await left()).toHaveLength(2)
      first!()
      await vi.waitFor(() => expect(ran()).toHaveLength(1), { timeout: 5000 })
      expect(await left()).toEqual([keep])
      expect(hourly!.ms).toBe(60 * 60 * 1000)
      // Nothing is due any more, and the run still says so.
      hourly!.fn()
      await vi.waitFor(() => expect(ran()).toHaveLength(2), { timeout: 5000 })
      expect(ran()[1]).toBe(`[email-delivery-sweep] deleted 0 mail record(s) older than 90 days`)
    } finally {
      timeouts.mockRestore()
      intervals.mockRestore()
      log.mockRestore()
      await db.delete(emailDeliveries).where(inArray(emailDeliveries.id, made))
    }
  })

  it(`the server starts it at boot`, () => {
    expect(readFileSync(new URL(`../server-bun.ts`, import.meta.url), `utf8`)).toMatch(/^startEmailDeliverySweepScheduler\(\)$/m)
  })
})
