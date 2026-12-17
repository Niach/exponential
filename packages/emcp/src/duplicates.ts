// #EXP-2578: the duplicate guard on filing an issue over MCP (issues create,
// report_bug). Pure (no node: modules) and locked by
// `fixtures/duplicates.json` (its `$comment` is the spec).

import fixture from "../fixtures/duplicates.json" with { type: "json" }

export const DUPLICATE_SIMILAR_MAX: number = fixture.similarMax
export const DUPLICATE_SIMILAR_MAX_DISTANCE: number = fixture.similarMaxDistance
export const DUPLICATE_MAX_DISTANCE: number = fixture.duplicateMaxDistance
export const DUPLICATE_EMBED_BUDGET_MS: number = fixture.embedBudgetMs

export interface DuplicateNeighbour {
  identifier: string
  distance: number
}

export type DuplicateAction = `file` | `refuse` | `comment`

/** The neighbours worth showing: within `similarMaxDistance`, nearest first,
 *  at most `similarMax`. */
export function similarNeighbours<T extends DuplicateNeighbour>(neighbours: readonly T[]): T[] {
  return neighbours
    .filter((n) => n.distance <= DUPLICATE_SIMILAR_MAX_DISTANCE)
    .sort((a, b) => a.distance - b.distance)
    .slice(0, DUPLICATE_SIMILAR_MAX)
}

/** What a filing call does. `neighbours: null` = no embedder (file as before). */
export function duplicateVerdict<T extends DuplicateNeighbour>(input: {
  neighbours: readonly T[] | null
  force: boolean
  duplicateOf: string | null
}): { action: DuplicateAction; similar: T[] | null } {
  const similar = input.neighbours === null ? null : similarNeighbours(input.neighbours)
  if (input.duplicateOf) return { action: `comment`, similar }
  if (input.force || similar === null) return { action: `file`, similar }
  const likely = similar.some((n) => n.distance <= DUPLICATE_MAX_DISTANCE)
  return { action: likely ? `refuse` : `file`, similar }
}

/** The refusal's error text. */
export function duplicateRefusal(neighbours: readonly (DuplicateNeighbour & { title: string })[]): string {
  const lines = neighbours
    .map((n) =>
      fixture.refusalLine
        .replace(`{identifier}`, () => n.identifier)
        .replace(`{title}`, () => n.title)
        .replace(`{distance}`, () => n.distance.toFixed(2))
    )
    .join(`\n`)
  // Replacer functions: a title is text, never a `$&` pattern.
  return fixture.refusal.replace(`{lines}`, () => lines)
}

/** The comment a `duplicateOf` call leaves on that issue. */
export function duplicateCommentBody(title: string, description: string | null | undefined): string {
  const body = description?.trim()
  if (!body) return fixture.commentBody.replace(`{title}`, title).replace(/\n\n\{description\}$/, ``)
  return fixture.commentBody.replace(`{title}`, title).replace(`{description}`, body)
}
