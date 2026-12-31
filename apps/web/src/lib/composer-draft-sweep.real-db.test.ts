// @vitest-environment node
import { readFileSync } from "node:fs"
import { describe, expect, it, vi } from "vitest"
import { eq, inArray, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { attachments, boards, composerDrafts, issueDrafts, teamMembers, teams } from "@/db/schema"
import { inRollback, probeRealDb } from "@/test/real-db"

vi.mock(`@/lib/auth`, () => ({ auth: {} }))

const ready = await probeRealDb(`SELECT to_regclass('composer_drafts') IS NOT NULL AS ok`)
if (!ready.ok) console.info(`[composer-draft-sweep.real-db] skipped: ${ready.reason}`)

const { COMPOSER_DRAFT_RETENTION_DAYS, INITIAL_DELAY_MS, runComposerDraftSweep, startComposerDraftSweepScheduler } = await import(`@/lib/composer-draft-sweep`)
const { reclaimOrphanSessionAttachmentsInTx } = await import(`@/lib/session-attachment-sweep`)

type Tx = Parameters<Parameters<typeof inRollback>[0]>[0]
const DAY = 864e5
const realTimeout = globalThis.setTimeout
const now = new Date(`2030-06-01T12:00:00Z`)
const ago = (days: number) => new Date(now.getTime() - days * DAY)

async function world(tx: Tx) {
  // Only this test's rows count.
  await tx.delete(composerDrafts)
  const userId = `draft-sweep-${crypto.randomUUID().slice(0, 8)}`
  await tx.execute(sql`
    INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
    VALUES (${userId}, 'Tester', ${`${userId}@draft.test`}, true, false, now(), now())`)
  const [team] = await tx.insert(teams).values({ name: `Drafts`, slug: userId }).returning({ id: teams.id })
  const teamId = team!.id
  await tx.insert(teamMembers).values({ teamId, userId, role: `owner` })
  const draft = async (editedDaysAgo: number, over: Partial<typeof composerDrafts.$inferInsert> = {}) => {
    const [row] = await tx
      .insert(composerDrafts)
      .values({
        userId,
        teamId,
        key: `comment:${crypto.randomUUID()}`,
        text: `half a thought`,
        createdAt: ago(editedDaysAgo + 300),
        updatedAt: ago(editedDaysAgo),
        ...over,
      })
      .returning({ id: composerDrafts.id })
    return row!.id
  }
  const left = async (ids: string[]) =>
    new Set((await tx.select({ id: composerDrafts.id }).from(composerDrafts).where(inArray(composerDrafts.id, ids))).map((r) => r.id))
  return { userId, teamId, draft, left }
}

describe.skipIf(!ready.ok)(`old unsent messages`, () => {
  it(`an untouched draft goes after 90 days, counted from the last edit and not from the creation`, async () => {
    expect(COMPOSER_DRAFT_RETENTION_DAYS).toBe(90)
    await inRollback(async (tx) => {
      const w = await world(tx)
      const day91 = await w.draft(91)
      const day89 = await w.draft(89)
      const oldButEdited = await w.draft(1, { createdAt: ago(1000) })
      const [board] = await tx
        .insert(boards)
        .values({ teamId: w.teamId, name: `Core`, slug: `core`, prefix: `DS` })
        .returning({ id: boards.id })
      const [saved] = await tx
        .insert(issueDrafts)
        .values({ userId: w.userId, teamId: w.teamId, boardId: board!.id, title: `Saved`, createdAt: ago(400), updatedAt: ago(400) })
        .returning({ id: issueDrafts.id })
      expect(await runComposerDraftSweep(now, tx)).toEqual({ draftsDeleted: 1 })
      expect(await w.left([day91, day89, oldButEdited])).toEqual(new Set([day89, oldButEdited]))
      expect(await tx.select({ id: issueDrafts.id }).from(issueDrafts).where(eq(issueDrafts.id, saved!.id))).toHaveLength(1)
    })
  })

  it(`an edit starts the time again`, async () => {
    await inRollback(async (tx) => {
      const w = await world(tx)
      const id = await w.draft(91)
      // The trigger stamps the edit, as it does for the router's upsert.
      await tx.update(composerDrafts).set({ text: `more` }).where(eq(composerDrafts.id, id))
      const [row] = await tx.select({ at: composerDrafts.updatedAt }).from(composerDrafts).where(eq(composerDrafts.id, id))
      expect(await runComposerDraftSweep(new Date(row!.at.getTime() + 89 * DAY), tx)).toEqual({ draftsDeleted: 0 })
      expect(await runComposerDraftSweep(new Date(row!.at.getTime() + 91 * DAY), tx)).toEqual({ draftsDeleted: 1 })
    })
  })

  it(`works through more than one batch`, async () => {
    await inRollback(async (tx) => {
      const w = await world(tx)
      await tx.insert(composerDrafts).values(
        Array.from({ length: 1001 }, () => ({
          userId: w.userId,
          teamId: w.teamId,
          key: `comment:${crypto.randomUUID()}`,
          text: `x`,
          updatedAt: ago(91),
        }))
      )
      expect(await runComposerDraftSweep(now, tx)).toEqual({ draftsDeleted: 1001 })
    })
  })

  it(`a draft's files go with it and stay while it stays`, async () => {
    await inRollback(async (tx) => {
      const w = await world(tx)
      const file = crypto.randomUUID()
      await tx.insert(attachments).values({
        id: file,
        teamId: w.teamId,
        uploaderId: w.userId,
        filename: `a.png`,
        contentType: `image/png`,
        sizeBytes: 1,
        storageKey: file,
        url: `/api/attachments/${file}`,
        createdAt: ago(100),
      })
      const exists = async () => (await tx.select({ id: attachments.id }).from(attachments).where(eq(attachments.id, file))).length === 1
      const id = await w.draft(89, { key: `new:${w.userId}`, state: { attachmentIds: [file] } })
      await runComposerDraftSweep(now, tx)
      await reclaimOrphanSessionAttachmentsInTx(tx, ago(7))
      expect(await w.left([id])).toEqual(new Set([id]))
      expect(await exists()).toBe(true)
      await runComposerDraftSweep(new Date(now.getTime() + 2 * DAY), tx)
      await reclaimOrphanSessionAttachmentsInTx(tx, ago(7))
      expect(await w.left([id])).toEqual(new Set())
      expect(await exists()).toBe(false)
    })
  })

  it(`the server's own start deletes them: its first pass, then every hour`, async () => {
    // Committed rows on the real clock: the job opens its own connection.
    const userId = `draft-sweep-${crypto.randomUUID().slice(0, 8)}`
    const real = Date.now()
    await db.execute(sql`
      INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
      VALUES (${userId}, 'Tester', ${`${userId}@draft.test`}, true, false, now(), now())`)
    const [team] = await db.insert(teams).values({ name: `Drafts`, slug: userId }).returning({ id: teams.id })
    const add = async (days: number) => {
      const [row] = await db
        .insert(composerDrafts)
        .values({ userId, teamId: team!.id, key: `comment:${crypto.randomUUID()}`, text: `x`, updatedAt: new Date(real - days * DAY) })
        .returning({ id: composerDrafts.id })
      return row!.id
    }
    const mine = async () => (await db.select({ id: composerDrafts.id }).from(composerDrafts).where(eq(composerDrafts.userId, userId))).map((r) => r.id)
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
    let first: (() => void) | null = null
    let hourly: { fn: () => void; ms: number } | null = null
    try {
      const keep = await add(89)
      await add(91)
      startComposerDraftSweepScheduler()
      startComposerDraftSweepScheduler()
      timeouts.mockRestore()
      intervals.mockRestore()
      expect(first).not.toBeNull()
      expect(await mine()).toHaveLength(2)
      first!()
      await vi.waitFor(async () => expect(await mine()).toEqual([keep]), { timeout: 5000 })
      await add(92)
      expect(hourly!.ms).toBe(60 * 60 * 1000)
      // The pass before may still be closing its transaction.
      await vi.waitFor(async () => {
        hourly!.fn()
        expect(await mine()).toEqual([keep])
      }, { timeout: 5000 })
    } finally {
      timeouts.mockRestore()
      intervals.mockRestore()
      await db.execute(sql`DELETE FROM teams WHERE id = ${team!.id}`)
      await db.execute(sql`DELETE FROM users WHERE id = ${userId}`)
    }
  })

  it(`the server starts it at boot`, () => {
    expect(readFileSync(new URL(`../server-bun.ts`, import.meta.url), `utf8`)).toMatch(/^startComposerDraftSweepScheduler\(\)$/m)
  })
})
