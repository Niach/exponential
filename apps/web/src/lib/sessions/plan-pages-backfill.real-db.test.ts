// @vitest-environment node
import { describe, expect, it } from "vitest"
import { sql } from "drizzle-orm"
import { conversationDigest, type ConversationDigest } from "@exp/domain-contract/chats"
import { planMarkdown, planPages, type AskCardLike } from "@exp/domain-contract/plan-card"
import type { TreeMessage } from "@exp/domain-contract/session-tree"
import { inRollback, probeRealDb, type RealDbTx } from "@/test/real-db"
import { backfillPlanPages, countLegacyPlanCards, pagesOnlyCard } from "./plan-pages-backfill"

// #EXP-2296: the one-shot backfill of plaintext plan cards to pages only,
// on a throwaway Postgres (the gate skips real-DB suites).

const ready = await probeRealDb(`SELECT EXISTS (SELECT 1 FROM pg_proc WHERE proname = 'conversation_digest_plan') AS ok`)
if (!ready.ok) console.info(`[plan-pages-backfill.real-db] skipped: ${ready.reason}`)

const id8 = () => crypto.randomUUID().slice(0, 8)
const at = (s: number) => new Date(Date.UTC(2026, 11, 4, 12, 0, s)).toISOString()

const legacy = {
  kind: `plan`,
  plan: `Intro.\n\n## Layout\n\nThe card.\n\n\`\`\`md\n## not a page\n\`\`\`\n\n## Schema\nPages.`,
  questions: [{ id: `layout`, prompt: `Which layout?`, options: [{ label: `Pinned` }, { label: `Inline`, description: `In the chat` }] }],
  pictures: [{ label: `web-a`, attachmentId: null, width: null, height: null }],
  decision: `approved`,
  fresh: false,
  answers: { layout: [`Pinned`] },
}
const page = (title: string | null, text: string | null, question: unknown = null) => ({ title, text, pictures: [], question })
const paged = {
  kind: `plan`,
  title: `Paged`,
  plan: `## One\n\nFirst.`,
  questions: [{ id: `q`, prompt: `Go?`, multi: false, custom: true, options: [] }],
  pages: [page(`One`, `First.`), page(null, null, { id: `q`, prompt: `Go?`, multi: false, custom: true, options: [] })],
  pictures: [],
  decision: null,
}
const sealed = { kind: `plan`, sealed: `v1:1:AAAA`, pictures: [] }
const question = { kind: `question`, question: `Which?`, options: [`A`] }
const already = { kind: `plan`, pages: [page(`Done`, `Already pages.`)], pictures: [] }

async function seed(tx: RealDbTx, cards: unknown[]) {
  const userId = `plan-pages-${id8()}`
  await tx.execute(sql`
    INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
    VALUES (${userId}, 'Tester', ${`${userId}@plan-pages.test`}, true, false, now(), now())`)
  const team = await tx.execute<{ id: string }>(sql`INSERT INTO teams (name, slug) VALUES ('Plans', ${`plans-${id8()}`}) RETURNING id`)
  const teamId = team.rows[0]!.id
  const sessionId = crypto.randomUUID()
  await tx.execute(sql`
    INSERT INTO sessions (id, team_id, root_id, user_id, device_id)
    VALUES (${sessionId}, ${teamId}, ${sessionId}, ${userId}, 'dev')`)
  const conv = await tx.execute<{ id: string }>(sql`SELECT id FROM conversations WHERE session_id = ${sessionId}`)
  const conversationId = conv.rows[0]!.id
  const ids: string[] = []
  for (const [index, card] of cards.entries()) {
    const id = crypto.randomUUID()
    ids.push(id)
    await tx.execute(sql`
      INSERT INTO messages (id, root_id, team_id, conversation_id, author_kind, body, card, created_at)
      VALUES (${id}, ${sessionId}, ${teamId}, ${conversationId}, 'agent', '', ${JSON.stringify(card)}::jsonb, ${at(index + 1)}::timestamptz)`)
  }
  const cardOf = async (id: string) =>
    (await tx.execute<{ card: Record<string, unknown> }>(sql`SELECT card FROM messages WHERE id = ${id}`)).rows[0]!.card
  const digest = async () =>
    (await tx.execute<{ digest: ConversationDigest }>(sql`SELECT digest FROM conversations WHERE id = ${conversationId}`)).rows[0]!.digest
  const treeMessages = async (): Promise<TreeMessage[]> => {
    const out: TreeMessage[] = []
    for (const [index, id] of ids.entries()) {
      out.push({
        id, sessionId, authorKind: `agent`, authorId: null, authorSessionId: null, body: ``, card: (await cardOf(id)) as never,
        answeredAt: null, consumedAt: null, createdAt: at(index + 1),
      })
    }
    return out
  }
  return { ids, cardOf, digest, treeMessages }
}

describe(`pagesOnlyCard`, () => {
  it(`splits a legacy card exactly as clients read it, keeping every other field`, () => {
    const { card, split } = pagesOnlyCard(legacy)
    expect(split).toBe(true)
    expect(card).not.toHaveProperty(`plan`)
    expect(card).not.toHaveProperty(`questions`)
    expect(card).toMatchObject({ decision: `approved`, answers: { layout: [`Pinned`] }, pictures: legacy.pictures })
    // The reader sees the same pages before and after.
    expect(planPages(card as unknown as AskCardLike)).toEqual(planPages(legacy as unknown as AskCardLike))
    expect((card.pages as unknown[]).length).toBe(4)
  })
  it(`drops the joined copy of a paged card, its pages untouched`, () => {
    const { card, split } = pagesOnlyCard(paged)
    expect(split).toBe(false)
    expect(card).toEqual({ kind: `plan`, title: `Paged`, pages: paged.pages, pictures: [], decision: null })
  })
})

describe.skipIf(!ready.ok)(`backfillPlanPages (real DB)`, () => {
  it(`dry run counts and writes nothing; apply converts plaintext plans only; a re-run touches nothing`, async () => {
    await inRollback(async (tx) => {
      const before = await countLegacyPlanCards(tx)
      const rows = await seed(tx, [legacy, paged, sealed, question, already, { kind: `plan`, plan: `  ` }])
      expect(await countLegacyPlanCards(tx)).toBe(before + 3)

      const dry = await backfillPlanPages(tx, { apply: false, batch: 2 })
      expect(dry.matched).toBe(before + 3)
      expect(dry.written).toBe(0)
      expect(await rows.cardOf(rows.ids[0]!)).toEqual(legacy)

      const applied = await backfillPlanPages(tx, { apply: true, batch: 2 })
      expect(applied.written).toBe(before + 3)
      expect(await countLegacyPlanCards(tx)).toBe(0)

      const [a, b, c, d, e, f] = (await rows.treeMessages()).map((m) => m.card)
      expect(a).toEqual(pagesOnlyCard(legacy).card)
      expect(planMarkdown(a as unknown as AskCardLike)).toBe(`Intro.\n\n![web-a](upload:web-a)\n\n## Layout\n\nThe card.\n\n\`\`\`md\n## not a page\n\`\`\`\n\n## Schema\n\nPages.`)
      expect(b).toEqual(pagesOnlyCard(paged).card)
      expect(c).toEqual(sealed)
      expect(d).toEqual(question)
      expect(e).toEqual(already)
      expect(f).toEqual({ kind: `plan`, pages: [] })

      // The digest refreshed from the pages, SQL = TS.
      const messages = await rows.treeMessages()
      expect(await rows.digest()).toEqual(conversationDigest(messages[0]!.sessionId, messages))

      const again = await backfillPlanPages(tx, { apply: true })
      expect(again).toEqual({ matched: 0, split: 0, copyDropped: 0, empty: 0, written: 0 })
    })
  })

  it(`a paged plan's digest text and question count: SQL = TS`, async () => {
    await inRollback(async (tx) => {
      const rows = await seed(tx, [
        {
          kind: `plan`,
          title: `  Fallback title `,
          pages: [
            page(`  Layout `, ` \n The card. \n`),
            page(null, `   `),
            page(null, null, { id: `q1`, prompt: `A?`, options: [] }),
            page(`Only a title`, null, { id: `q2`, prompt: `B?`, options: [] }),
            { title: null, text: null, pictures: [`web-a`], question: { prompt: `no id` } },
          ],
          pictures: [{ label: `web-a`, attachmentId: null, width: null, height: null }],
        },
        { kind: `plan`, title: ` Title only `, pages: [page(null, null, { id: `q`, prompt: `Go?`, options: [] })] },
      ])
      const messages = await rows.treeMessages()
      const digest = await rows.digest()
      expect(digest).toEqual(conversationDigest(messages[0]!.sessionId, messages))
      const waits = digest.waits as { card: { plan?: string; questionCount?: number; pageCount?: number } }[]
      expect(waits[0]!.card).toMatchObject({ plan: `Title only`, questionCount: 1, pageCount: 1 })
      expect(waits[1]!.card).toMatchObject({ plan: `## Layout\n\nThe card.\n\n## Only a title`, questionCount: 2, pageCount: 5 })
    })
  })
})
