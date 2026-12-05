// #EXP-2296 (#EXP-2283 schema step 2): the ONE-SHOT backfill of stored
// PLAINTEXT plan cards to pages only (plan-card.json `pages.$comment`).
//
// A plan card written before #EXP-2294 holds only the markdown `plan` (+
// `questions`); one written since holds `pages` AND the joined `plan` +
// `questions` copy for old clients. Both become `{…, pages}` with `plan` and
// `questions` gone:
// - no (or an empty) `pages`: the pages = THE legacy split every client
//   reads today (`planPages`: the `plan` cut at its `## ` headings outside a
//   fence, then one page per question), stored in the normalized page form
//   the writer stores (`{title, text, pictures: [], question}`);
// - stored `pages`: kept as they are, the copy dropped.
// Every other field (answers keyed by question id, decision, pictures…) is
// kept. A SEALED card (`sealed` ciphertext) is never touched: the server
// cannot open it, so clients keep `planPages`' split for it (the permanent
// sealed fallback). Idempotent: a converted card no longer matches.
import { sql } from "drizzle-orm"
import { planPages, type AskCardLike, type StoredPlanPage } from "@exp/domain-contract/plan-card"
import type { Tx } from "@/lib/sessions/tx"

/** The database or a transaction (the real-DB test runs it in one). */
export type PlanPagesBackfillDb = Pick<Tx, `execute`>

/** A plaintext plan card still holding `plan` / `questions`. */
const LEGACY_PLAN_CARD = sql`m.card->>'kind' = 'plan' AND NOT (m.card ? 'sealed') AND (m.card ? 'plan' OR m.card ? 'questions')`

export interface PlanPagesBackfillCounts {
  /** Cards that matched (a legacy text card or a paged card with the copy). */
  matched: number
  /** Legacy text cards split into pages. */
  split: number
  /** Paged cards whose joined copy was dropped. */
  copyDropped: number
  /** Split cards left with no page at all (an empty plan, no questions). */
  empty: number
  /** Cards written (0 on a dry run; fewer when one changed under us). */
  written: number
}

/** THE conversion (pure): the card as pages only. */
export function pagesOnlyCard(card: Record<string, unknown>): { card: Record<string, unknown>; split: boolean } {
  const { plan, questions, ...rest } = card
  if (Array.isArray(card.pages) && card.pages.length > 0) return { card: rest, split: false }
  // No `pictures`: the stored pages hold only what the split reads (a picture
  // no page shows still joins the first page at read time, `planPages`).
  const pages: StoredPlanPage[] = planPages({
    kind: `plan`,
    plan: typeof plan === `string` ? plan : ``,
    questions: Array.isArray(questions) ? questions : null,
  } as AskCardLike).map((page) => ({ title: page.title, text: page.text, pictures: page.pictures, question: page.question }))
  return { card: { ...rest, pages }, split: true }
}

/** Walks every matching row by id in batches; `apply` writes each batch with
 *  ONE update that skips a row whose card changed since it was read (an
 *  answer landing meanwhile: a re-run picks it up). */
export async function backfillPlanPages(
  database: PlanPagesBackfillDb,
  options: { apply: boolean; batch?: number; log?: (line: string) => void }
): Promise<PlanPagesBackfillCounts> {
  const batch = options.batch ?? 500
  const counts: PlanPagesBackfillCounts = { matched: 0, split: 0, copyDropped: 0, empty: 0, written: 0 }
  let after = `00000000-0000-0000-0000-000000000000`
  for (;;) {
    const read = await database.execute<{ id: string; card: Record<string, unknown> }>(sql`
      SELECT m.id, m.card FROM messages m
      WHERE ${LEGACY_PLAN_CARD} AND m.id > ${after}::uuid
      ORDER BY m.id LIMIT ${batch}`)
    const rows = read.rows
    if (rows.length === 0) break
    after = rows[rows.length - 1]!.id
    const next = rows.map((row) => {
      const converted = pagesOnlyCard(row.card)
      counts.matched += 1
      if (converted.split) counts.split += 1
      else counts.copyDropped += 1
      if (converted.split && (converted.card.pages as unknown[]).length === 0) counts.empty += 1
      return { id: row.id, old: row.card, card: converted.card }
    })
    if (options.apply) {
      const written = await database.execute(sql`
        UPDATE messages m SET card = x.card
        FROM jsonb_to_recordset(${JSON.stringify(next)}::jsonb) AS x(id uuid, old jsonb, card jsonb)
        WHERE m.id = x.id AND m.card = x.old`)
      counts.written += written.rowCount ?? 0
    }
    options.log?.(`[plan-pages] ${counts.matched} matched so far (last ${after})`)
    if (rows.length < batch) break
  }
  return counts
}

/** How many plaintext plan cards still hold `plan` / `questions` (0 = done). */
export async function countLegacyPlanCards(database: PlanPagesBackfillDb): Promise<number> {
  const read = await database.execute<{ n: number }>(sql`SELECT count(*)::int AS n FROM messages m WHERE ${LEGACY_PLAN_CARD}`)
  return read.rows[0]!.n
}
