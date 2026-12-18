// #EDE-358 (docs/diff-graph-contract.md §1–§2): the framework-free painting
// helpers Diff and Graph share on web (React and Solid call the SAME
// functions, so their DOM stays equal). The rules themselves (the patch
// model, the note, the path halves, the graph layout) are the core's
// (src/diff.ts, src/graph.ts); this file only turns them into what a
// painter places: the phase, the colouring language, the per-row tokens,
// the reader's words and the edge path.

import { codeBlockLanguage, tokenizeCode, type DiffModel, type DiffRowKind, type GraphLayoutEdge } from "@exponential_app/eui"

export type DiffPhase = `ready` | `pending` | `done` | `failed`

/** Past this many rows a Diff paints its code in the kind colours only
 *  (the app's `HIGHLIGHT_LIMIT`). */
export const DIFF_HIGHLIGHT_LIMIT = 1500

/** The dash of a `dashed` Graph edge (4 on, 3 off). */
export const GRAPH_DASH = `4 3`

/** The strings.json id the reader hears before an add / del row's text (§1.4). */
export const DIFF_ROW_READS: Readonly<Partial<Record<DiffRowKind, `diffLineAdded` | `diffLineRemoved`>>> = { add: `diffLineAdded`, del: `diffLineRemoved` }

/** An unknown or missing phase reads `ready`. */
export function diffPhaseOf(value: unknown): DiffPhase {
  return value === `pending` || value === `done` || value === `failed` ? value : `ready`
}

/** The language a Diff colours its code in: `language`, else the path's;
 *  null = none (`plain`), the rows keep their kind colours. */
export function diffLanguage(language: unknown, path: unknown): string | null {
  const lang = codeBlockLanguage(language, path)
  return lang === `plain` ? null : lang
}

export interface DiffToken {
  kind: string
  text: string
}

/** Every row's tokens (each line tokenized ON ITS OWN), or null per row
 *  when the Diff paints kind colours: no language, past the limit, or a
 *  row that is not code (gap, hunk, meta). */
export function diffTokens(model: DiffModel, language: string | null): (DiffToken[] | null)[] {
  const code = language !== null && model.rows.length <= DIFF_HIGHLIGHT_LIMIT
  return model.rows.map((row) => (code && (row.kind === `add` || row.kind === `del` || row.kind === `context`) ? ((tokenizeCode(row.text, language!)[0] ?? []) as DiffToken[]) : null))
}

/** A Graph edge's cubic as an SVG path. */
export function graphEdgePath(e: Pick<GraphLayoutEdge, `start` | `c1` | `c2` | `end`>): string {
  return `M${e.start[0]} ${e.start[1]}C${e.c1[0]} ${e.c1[1]} ${e.c2[0]} ${e.c2[1]} ${e.end[0]} ${e.end[1]}`
}

/** A Graph node's accessible name: `identifier title`, the title alone without one. */
export function graphNodeLabel(n: { identifier: string | null; title: string }): string {
  return n.identifier ? `${n.identifier} ${n.title}` : n.title
}
