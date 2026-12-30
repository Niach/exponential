// @vitest-environment node
// Who may delete a file: an issue's any member; the rest whoever uploaded it
// or a team owner, and only a file they can read.
import { randomBytes } from "node:crypto"
import { afterAll, describe, expect, it, vi } from "vitest"
import { eq, sql } from "drizzle-orm"
import { probeRealDb } from "@/test/real-db"

vi.mock(`@/lib/storage/issue-attachment-cleanup`, async (original) => ({ ...(await original<object>()), deleteStorageObjects: async () => {} }))

const ready = await probeRealDb(`SELECT to_regclass('attachments') IS NOT NULL AS ok`)
if (!ready.ok) console.info(`[attachments.real-db] skipped: ${ready.reason}`)

const { db } = await import(`@/db/connection`)
const { agents, attachments, messages, sessions, teamMembers, teams, users } = await import(`@/db/schema`)
const { attachmentsRouter } = await import(`@/lib/trpc/attachments`)

const made = { teams: [] as string[], users: [] as string[] }
afterAll(async () => {
  if (!ready.ok) return
  for (const id of made.teams) await db.delete(teams).where(eq(teams.id, id))
  for (const id of made.users) await db.delete(users).where(eq(users.id, id))
})

async function world() {
  const slug = `files-${randomBytes(5).toString(`hex`)}`
  const [team] = await db.insert(teams).values({ name: slug, slug }).returning({ id: teams.id })
  const teamId = team!.id
  made.teams.push(teamId)
  const person = async (role: `owner` | `member`) => {
    const id = `u-${crypto.randomUUID()}`
    await db.insert(users).values({ id, name: role, email: `${id}@example.com` })
    made.users.push(id)
    await db.insert(teamMembers).values({ teamId, userId: id, role })
    const caller = attachmentsRouter.createCaller({ session: { user: { id }, session: { id: `s-${id}` } }, db, request: new Request(`http://localhost:3000`) } as never)
    return { id, remove: (file: string) => caller.delete({ id: file }) }
  }
  const [owner, author, mate] = [await person(`owner`), await person(`member`), await person(`member`)]
  const file = async (values: Partial<typeof attachments.$inferInsert> = {}) => {
    const id = crypto.randomUUID()
    await db.insert(attachments).values({ id, teamId, uploaderId: author.id, filename: `a.txt`, contentType: `text/plain`, sizeBytes: 1, storageKey: `k/${id}`, url: `/api/attachments/${id}`, ...values })
    return id
  }
  const sent = async (shared: boolean) => {
    const id = crypto.randomUUID()
    await db.insert(sessions).values({ id, rootId: id, teamId, userId: author.id, shared, title: `t`, deviceId: `dev`, status: `ended` } as never)
    const [message] = await db
      .insert(messages)
      .values({ conversationId: sql`(SELECT id FROM conversations WHERE session_id = ${id})`, sessionId: id, rootId: id, teamId, authorKind: `user`, authorId: author.id, ownerId: author.id, shared, body: `x` } as never)
      .returning({ id: messages.id })
    return file({ messageId: message!.id })
  }
  return { teamId, owner, author, mate, file, sent }
}
const there = async (id: string) => (await db.select({ id: attachments.id }).from(attachments).where(eq(attachments.id, id))).length === 1

describe.skipIf(!ready.ok)(`attachments.delete outside issues`, () => {
  it(`the uploader and a team owner may, another member may not`, async () => {
    const w = await world()
    for (const make of [() => w.file(), () => w.sent(true)]) {
      const [a, b] = [await make(), await make()]
      await expect(w.mate.remove(a)).rejects.toMatchObject({ code: `FORBIDDEN` })
      expect(await there(a)).toBe(true)
      await w.author.remove(a)
      await w.owner.remove(b)
      expect([await there(a), await there(b)]).toEqual([false, false])
    }
  })

  it(`a private session's file and a voice clip are their person's alone, a team owner included`, async () => {
    const w = await world()
    const clip = await w.file()
    await db.insert(agents).values({ teamId: w.teamId, ownerId: w.author.id, name: `A`, slug: `a-${randomBytes(3).toString(`hex`)}`, role: `assistant`, voice: { clipId: clip } } as never)
    for (const id of [await w.sent(false), clip]) {
      for (const other of [w.owner, w.mate]) await expect(other.remove(id)).rejects.toMatchObject({ code: `NOT_FOUND` })
      expect(await there(id)).toBe(true)
      await w.author.remove(id)
      expect(await there(id)).toBe(false)
    }
  })
})
