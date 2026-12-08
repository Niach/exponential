// #EXP-2578: the open issues nearest to one about to be filed, for the
// duplicate guard on MCP's issues create and report_bug
// (packages/emcp/fixtures/duplicates.json is the spec). Null = no embedder
// (off, no model, unreachable, no pgvector, too slow): the caller files as
// before. Never throws.
import { inArray, sql } from "drizzle-orm"
import { DUPLICATE_EMBED_BUDGET_MS, DUPLICATE_SIMILAR_MAX, DUPLICATE_SIMILAR_MAX_DISTANCE } from "@exp/emcp/duplicates"
import { db } from "@/db/connection"
import { issues } from "@/db/schema"
import { ISSUE_SEARCH_CLOSED_STATUSES } from "@/lib/issue-search"
import type { IssueSearchScope } from "@/lib/issue-search-sql"
import { embedText, embedderConfigured } from "./embedder"
import { buildIssueEmbeddingInput } from "./input"
import { issueEmbeddingsAvailable, nearestIssueIds } from "./store"

export interface SimilarIssue {
  id: string
  identifier: string
  title: string
  distance: number
}

export interface SimilarIssuesBackend {
  available(): Promise<boolean>
  embed(passage: string): Promise<Float32Array | null>
  nearest: typeof nearestIssueIds
  rows(ids: readonly string[]): Promise<Array<{ id: string; identifier: string; title: string }>>
}

const realBackend: SimilarIssuesBackend = {
  available: async () => embedderConfigured() && (await issueEmbeddingsAvailable()),
  embed: (passage) => embedText(`passage`, passage),
  nearest: nearestIssueIds,
  rows: async (ids) =>
    ids.length === 0
      ? []
      : db.select({ id: issues.id, identifier: issues.identifier, title: issues.title }).from(issues).where(inArray(issues.id, [...ids])),
}

function within<T>(promise: Promise<T>, ms: number): Promise<T | null> {
  return new Promise((resolve) => {
    const timer = setTimeout(() => resolve(null), ms)
    timer.unref?.()
    promise.then(
      (value) => {
        clearTimeout(timer)
        resolve(value)
      },
      () => {
        clearTimeout(timer)
        resolve(null)
      }
    )
  })
}

/** The open issues in `scope` nearest to the passage `title` + `description`
 *  would embed as, nearest first (at most `similarMax`), `exclude` left out. */
export async function similarOpenIssues(
  input: { scope: IssueSearchScope; title: string; description?: string | null; exclude?: readonly string[] },
  backend: SimilarIssuesBackend = realBackend,
  budgetMs: number = DUPLICATE_EMBED_BUDGET_MS
): Promise<SimilarIssue[] | null> {
  try {
    if (!(await backend.available())) return null
    const passage = buildIssueEmbeddingInput({ title: input.title, description: input.description ?? null, comments: [] })
    const vector = await within(backend.embed(passage), budgetMs)
    if (!vector) return null
    const open = sql`i.status not in (${sql.join(
      ISSUE_SEARCH_CLOSED_STATUSES.map((status) => sql`${status}`),
      sql`, `
    )})`
    const exclude = input.exclude?.length
      ? sql` and i.id not in (${sql.join(
          input.exclude.map((id) => sql`${id}::uuid`),
          sql`, `
        )})`
      : sql``
    const hits = await backend.nearest(vector, input.scope, {
      k: DUPLICATE_SIMILAR_MAX,
      maxDistance: DUPLICATE_SIMILAR_MAX_DISTANCE,
      filter: sql`${open}${exclude}`,
    })
    const byId = new Map((await backend.rows(hits.map((hit) => hit.issueId))).map((row) => [row.id, row]))
    return hits.flatMap((hit) => {
      const row = byId.get(hit.issueId)
      return row ? [{ ...row, distance: hit.distance }] : []
    })
  } catch (error) {
    console.error(`[issue-duplicates] similar issues failed, filing unguarded: ${error instanceof Error ? error.message : String(error)}`)
    return null
  }
}
