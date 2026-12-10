// @vitest-environment node
import { describe, expect, it, vi } from "vitest"
import { eq, sql } from "drizzle-orm"
import { attachments, boards, composerDrafts, issues, teamMembers, teams } from "@/db/schema"
import { inRollback, probeRealDb } from "@/test/real-db"

// #EXP-2696 (composer-draft.json `state.attachmentIds`): the New composer
// uploads a file when it is picked (an owner-less team upload). Against the
// real migrated Postgres:
//   * the orphan sweep keeps an upload its uploader's draft still names,
//     however old, and takes the one no draft names;
//   * `issues.create({attachmentIds})` claims the caller's own owner-less
//     uploads of the board's team as the issue's Files, and refuses anything
//     else (another uploader's, another team's, one already sent).

vi.mock(`@/lib/auth`, () => ({ auth: {} }))

const ready = await probeRealDb(`
  SELECT EXISTS (
    SELECT 1 FROM information_schema.columns WHERE table_name = 'composer_drafts' AND column_name = 'state'
  ) AS ok
`)
if (!ready.ok) console.info(`[composer-draft-files.real-db] skipped: ${ready.reason}`)

const { reclaimOrphanSessionAttachmentsInTx } = await import(`@/lib/session-attachment-sweep`)
const { claimUploadsAsIssueFilesInTx } = await import(`@/lib/trpc/issues`)
const id8 = () => crypto.randomUUID().slice(0, 8)

type Tx = Parameters<Parameters<typeof inRollback>[0]>[0]

async function world(tx: Tx) {
  const user = async () => {
    const id = `draft-files-${id8()}`
    await tx.execute(sql`
      INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
      VALUES (${id}, 'Tester', ${`${id}@draft.test`}, true, false, now(), now())`)
    return id
  }
  const me = await user()
  const other = await user()
  const team = async () => {
    const [row] = await tx.insert(teams).values({ name: `Drafts`, slug: `drafts-${id8()}` }).returning({ id: teams.id })
    await tx.insert(teamMembers).values({ teamId: row!.id, userId: me, role: `owner` })
    await tx.insert(teamMembers).values({ teamId: row!.id, userId: other, role: `member` })
    return row!.id
  }
  const teamId = await team()
  const otherTeamId = await team()
  const [board] = await tx
    .insert(boards)
    .values({ teamId, name: `Core`, slug: `core-${id8()}`, prefix: `DF` })
    .returning({ id: boards.id })
  const upload = async (name: string, over: Partial<typeof attachments.$inferInsert> = {}) => {
    const id = crypto.randomUUID()
    await tx.insert(attachments).values({
      id,
      teamId,
      uploaderId: me,
      filename: `${name}.png`,
      contentType: `image/png`,
      sizeBytes: 1,
      storageKey: `${name}-${id}`,
      url: `/api/attachments/${id}`,
      // Older than the sweep's grace window.
      createdAt: new Date(Date.now() - 30 * 864e5),
      ...over,
    })
    return id
  }
  const exists = async (id: string) => (await tx.select({ id: attachments.id }).from(attachments).where(eq(attachments.id, id))).length === 1
  return { me, other, teamId, otherTeamId, boardId: board!.id, upload, exists }
}

describe.skipIf(!ready.ok)(`the New composer's early uploads on real rows`, () => {
  it(`the sweep keeps what a kept draft names and takes the rest`, async () => {
    await inRollback(async (tx) => {
      const w = await world(tx)
      const kept = await w.upload(`kept`)
      const dropped = await w.upload(`dropped`)
      // Another person's draft naming an upload of mine keeps nothing.
      const foreign = await w.upload(`foreign`)
      await tx.insert(composerDrafts).values({
        userId: w.me,
        teamId: w.teamId,
        key: `new:${w.me}`,
        text: `see [Image #1]`,
        state: { tab: null, teams: `all`, issue: null, picks: {}, attachmentIds: [kept], expanded: false },
      })
      await tx.insert(composerDrafts).values({
        userId: w.other,
        teamId: w.teamId,
        key: `new:${w.other}`,
        text: `x`,
        state: { tab: null, teams: `all`, issue: null, picks: {}, attachmentIds: [foreign], expanded: false },
      })
      await reclaimOrphanSessionAttachmentsInTx(tx, new Date(Date.now() - 7 * 864e5))
      expect(await w.exists(kept)).toBe(true)
      expect(await w.exists(dropped)).toBe(false)
      expect(await w.exists(foreign)).toBe(false)
    })
  })

  it(`issues.create's claim: my own owner-less uploads of the team become the issue's Files`, async () => {
    await inRollback(async (tx) => {
      const w = await world(tx)
      const [issue] = await tx
        .insert(issues)
        .values({ boardId: w.boardId, teamId: w.teamId, title: `I`, creatorId: w.me })
        .returning({ id: issues.id })
      const mine = await w.upload(`mine`)
      const claimed = await claimUploadsAsIssueFilesInTx(tx, {
        ids: [mine, mine],
        issueId: issue!.id,
        boardId: w.boardId,
        teamId: w.teamId,
        uploaderId: w.me,
      })
      expect(claimed).toEqual([mine])
      const [row] = await tx
        .select({ issueId: attachments.issueId, boardId: attachments.boardId, asFile: attachments.asFile })
        .from(attachments)
        .where(eq(attachments.id, mine))
      expect(row).toEqual({ issueId: issue!.id, boardId: w.boardId, asFile: true })
    })
  })

  it(`refuses another uploader's, another team's or an already claimed upload`, async () => {
    for (const make of [
      (w: Awaited<ReturnType<typeof world>>) => w.upload(`theirs`, { uploaderId: w.other }),
      (w: Awaited<ReturnType<typeof world>>) => w.upload(`elsewhere`, { teamId: w.otherTeamId }),
      async (w: Awaited<ReturnType<typeof world>>, issueId: string) => w.upload(`taken`, { issueId, boardId: w.boardId }),
    ]) {
      await inRollback(async (tx) => {
        const w = await world(tx)
        const [issue] = await tx
          .insert(issues)
          .values({ boardId: w.boardId, teamId: w.teamId, title: `I`, creatorId: w.me })
          .returning({ id: issues.id })
        const id = await make(w, issue!.id)
        await expect(
          claimUploadsAsIssueFilesInTx(tx, { ids: [id], issueId: issue!.id, boardId: w.boardId, teamId: w.teamId, uploaderId: w.me })
        ).rejects.toThrow(/uploaded to this team/)
      })
    }
  })
})
