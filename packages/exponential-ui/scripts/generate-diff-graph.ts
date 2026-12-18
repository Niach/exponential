// #EDE-358 (docs/diff-graph-contract.md): the Diff and Graph half of the
// generator (scripts/generate.ts merges it): the specimens' demo data and the
// two rule fixtures every port replays:
//   fixtures/diff.json   diffModel (rows, counts, binary), diffNote, diffPathParts
//   fixtures/graph.json  graphLayout (vertical, horizontal, compact)
// Demo data only (no real repository, person or issue).

import { DIFF_VIEW, diffCountLabels, diffModel, diffNote, diffPathParts } from "../src/diff"
import { GRAPH, graphLayout } from "../src/graph"
import type { NestedNode } from "../src/types"

// ---------------------------------------------------------------------------
// Specimens
// ---------------------------------------------------------------------------

const TTL_PATCH = [
  `@@ -4,6 +4,8 @@ import { db } from "./db"`,
  ` export function ttl(key: string): number {`,
  `-  return 60`,
  `+  const row = db.get(key)`,
  `+  // a missing row keeps the default`,
  `+  return row?.ttl ?? 300`,
  ` }`,
  ` `,
  ` export function clear() {`,
  `@@ -31,3 +33,3 @@ export function sweep() {`,
  `   for (const key of db.keys()) {`,
  `-    if (expired(key)) db.delete(key)`,
  `+    if (expired(key, Date.now())) db.delete(key)`,
  `   }`,
].join(`\n`)

const NEW_FILE_PATCH = [`@@ -0,0 +1,3 @@`, `+# Cache`, `+`, `+Rows expire after \`ttl\` seconds.`].join(`\n`)

const diff = (id: string, props: Record<string, unknown>): NestedNode => ({ id, component: `Diff`, props, on: { change: { event: { name: `fold` } } } })

const issueNode = (id: string, identifier: string, title: string, icon: string, wave: number, lane: number, ring?: string) => ({ id, identifier, title, icon, wave, lane, ...(ring ? { ring } : {}) })

/** The blocks graph of a demo issue: two blockers, the subject, what it blocks. */
const BLOCKS_NODES = [
  issueNode(`parser`, `EXP-12`, `Ship the patch parser`, `status-done`, 0, 0),
  issueNode(`tokens`, `EXP-14`, `Diff colours as tokens`, `status-in-progress`, 0, 1),
  issueNode(`view`, `EXP-15`, `Diff view in the shell`, `status-in-progress`, 1, 0, `primary`),
  issueNode(`release`, `EXP-20`, `Release 0.4`, `status-backlog`, 2, 0),
]
const BLOCKS_EDGES = [
  { from: `parser`, to: `view` },
  { from: `tokens`, to: `view` },
  { from: `view`, to: `release` },
]
const CYCLE_NODES = [
  issueNode(`a`, `EXP-31`, `Sync the inbox`, `status-todo`, 0, 0, `destructive`),
  issueNode(`b`, `EXP-32`, `Mark read on open`, `status-todo`, 1, 0, `destructive`),
]
const CYCLE_EDGES = [
  { from: `a`, to: `b`, tone: `danger` },
  { from: `b`, to: `a`, tone: `danger` },
]
const WORKFLOW_NODES = [
  { id: `plan`, title: `Plan`, icon: `status-done`, wave: 0, lane: 0 },
  { id: `api`, title: `API`, icon: `status-done`, wave: 1, lane: 0 },
  { id: `ui`, title: `UI`, icon: `status-in-progress`, wave: 1, lane: 1 },
  { id: `ship`, title: `Ship`, icon: `status-backlog`, wave: 2, lane: 0 },
]
const WORKFLOW_EDGES = [
  { from: `plan`, to: `api`, tone: `success` },
  { from: `plan`, to: `ui`, tone: `success` },
  { from: `api`, to: `ship` },
  { from: `ui`, to: `ship`, dashed: true },
]

const graph = (id: string, props: Record<string, unknown>): NestedNode => ({ id, component: `Graph`, props, on: { select: { event: { name: `open_issue` } } } })

/** The hand-written specimens (scripts/generate.ts SPECIMEN_OVERRIDES). */
export const DIFF_GRAPH_SPECIMENS: Record<string, { label: string; node: NestedNode }[]> = {
  Diff: [
    { label: `modified · two hunks`, node: diff(`ttl_diff`, { path: `src/cache/ttl.ts`, patch: TTL_PATCH }) },
    { label: `added`, node: diff(`readme_diff`, { path: `docs/cache/README.md`, status: `added`, patch: NEW_FILE_PATCH }) },
    { label: `closed`, node: diff(`closed_diff`, { path: `src/cache/ttl.ts`, patch: TTL_PATCH, open: false }) },
    { label: `renamed · no changes`, node: diff(`moved_diff`, { path: `src/cache/sweep.ts`, previousPath: `src/sweep.ts`, status: `renamed`, patch: `` }) },
    { label: `pending`, node: diff(`pending_diff`, { path: `src/cache/index.ts`, patch: ``, phase: `pending` }) },
    { label: `failed`, node: diff(`failed_diff`, { path: `src/cache/index.ts`, patch: ``, phase: `failed` }) },
  ],
  Graph: [
    { label: `blockers · the subject selected`, node: graph(`blocks_graph`, { nodes: BLOCKS_NODES, edges: BLOCKS_EDGES, value: `view` }) },
    { label: `compact`, node: graph(`compact_graph`, { nodes: BLOCKS_NODES, edges: BLOCKS_EDGES, compact: true }) },
    { label: `a cycle`, node: graph(`cycle_graph`, { nodes: CYCLE_NODES, edges: CYCLE_EDGES }) },
    { label: `horizontal · edge tones`, node: graph(`workflow_graph`, { nodes: WORKFLOW_NODES, edges: WORKFLOW_EDGES, orientation: `horizontal` }) },
  ],
}

// ---------------------------------------------------------------------------
// Fixtures
// ---------------------------------------------------------------------------

const DIFF_CASES: { name: string; patch: unknown; status?: string; path?: string }[] = [
  { name: `two hunks: gaps before and between`, patch: TTL_PATCH, path: `src/cache/ttl.ts` },
  { name: `a new file from line 1: no gap`, patch: NEW_FILE_PATCH, status: `added`, path: `README.md` },
  { name: `a header without counts is one line each side`, patch: `@@ -3 +3 @@\n-a\n+b` },
  { name: `no newline notes never count`, patch: `@@ -1,1 +1,1 @@\n-old\n\\ No newline at end of file\n+new\n\\ No newline at end of file` },
  { name: `an empty context line inside the counts`, patch: `@@ -1,3 +1,3 @@\n a\n\n-b\n+c` },
  { name: `a line past the counts ends the hunk`, patch: `@@ -1,1 +1,1 @@\n-a\n+b\n stray\n+ignored` },
  { name: `a malformed header is skipped with its body`, patch: `@@ nonsense @@\n+lost\n@@ -10,2 +10,2 @@\n x\n-y\n+z` },
  { name: `binary before any hunk`, patch: `Binary files a/logo.png and b/logo.png differ`, status: `modified` },
  { name: `empty patch, renamed`, patch: ``, status: `renamed`, path: `lib/a.ts` },
  { name: `empty patch, removed`, patch: ``, status: `removed`, path: `old.ts` },
  { name: `not a string`, patch: 42 },
  { name: `numbers saturate at i32::MAX`, patch: `@@ -2147483647,2 +99999999999,2 @@\n a\n+b\n-c` },
  { name: `a path without a directory`, patch: `@@ -1 +1 @@\n-x\n+y`, path: `Makefile` },
]

export function diffFixture(header: string) {
  return {
    $comment: `${header} #EDE-358 (docs/diff-graph-contract.md §1): the Diff model (src/diff.ts; eui-core diff_view.rs, Swift DiffModel.swift, Kotlin DiffModel.kt replay this file byte for byte). \`geometry\` = style.json diff. Per case: diffModel(patch) → \`model\` (counts, binary, rows: gap/hunk/add/del/context/meta with old/new numbers and the gap count), diffNote(model, status) → \`note\` (the strings.json id a Diff without rows shows), diffPathParts(path) → \`path\` and diffCountLabels(model) → \`labels\`.`,
    geometry: DIFF_VIEW,
    cases: DIFF_CASES.map((c) => {
      const model = diffModel(c.patch)
      return {
        name: c.name,
        patch: c.patch,
        status: c.status ?? null,
        pathInput: c.path ?? ``,
        model,
        note: diffNote(model, c.status),
        path: diffPathParts(c.path ?? ``),
        labels: diffCountLabels(model),
      }
    }),
  }
}

const GRAPH_CASES: { name: string; nodes: unknown; edges: unknown }[] = [
  { name: `no nodes`, nodes: [], edges: [] },
  { name: `one node`, nodes: [{ id: `a`, wave: 0, lane: 0 }], edges: [] },
  { name: `blockers over the subject`, nodes: BLOCKS_NODES, edges: BLOCKS_EDGES },
  { name: `a cycle bows backwards`, nodes: CYCLE_NODES, edges: CYCLE_EDGES },
  { name: `a workflow: tones and a dashed edge`, nodes: WORKFLOW_NODES, edges: WORKFLOW_EDGES },
  {
    name: `dropped: no id, a repeated id, unknown ends, self, repeated pairs, a bad tone`,
    nodes: [{ id: `a`, wave: 0, lane: 0 }, { wave: 1, lane: 0 }, { id: `` }, { id: `a`, wave: 3, lane: 3 }, { id: `b`, wave: 1, lane: 0, ring: `glow` }, `x`, null],
    edges: [{ from: `a`, to: `b`, tone: `purple` }, { from: `a`, to: `b`, tone: `danger` }, { from: `a`, to: `a` }, { from: `a`, to: `zz` }, { to: `b` }, 7],
  },
  {
    name: `waves and lanes: floored, negatives and junk = 0`,
    nodes: [{ id: `a`, wave: 1.7, lane: 2.2 }, { id: `b`, wave: -3, lane: `1` }, { id: `c`, title: `C`, identifier: `X-1`, icon: `status-done`, iconColor: `#22c55e` }],
    edges: [{ from: `b`, to: `a` }, { from: `c`, to: `a`, dashed: `yes` }],
  },
  { name: `not arrays`, nodes: { id: `a` }, edges: `a>b` },
]

export function graphFixture(header: string) {
  return {
    $comment: `${header} #EDE-358 (docs/diff-graph-contract.md §2): the Graph layout (src/graph.ts; eui-core graph.rs, Swift GraphLayout.swift, Kotlin GraphLayout.kt replay this file byte for byte). \`geometry\` = style.json graph. Per case: graphLayout(nodes, edges, {orientation: vertical}) → \`vertical\`, {orientation: horizontal} → \`horizontal\`, {compact: true} (vertical) → \`compact\`.`,
    geometry: GRAPH,
    cases: GRAPH_CASES.map((c) => ({
      name: c.name,
      nodes: c.nodes,
      edges: c.edges,
      vertical: graphLayout(c.nodes, c.edges, { orientation: `vertical` }),
      horizontal: graphLayout(c.nodes, c.edges, { orientation: `horizontal` }),
      compact: graphLayout(c.nodes, c.edges, { compact: true }),
    })),
  }
}
