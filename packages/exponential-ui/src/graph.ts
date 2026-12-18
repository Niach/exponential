// #EDE-358 (docs/diff-graph-contract.md §2): the Graph layout, the same in
// the Rust core (`eui-core` `graph.rs`), Swift (`GraphLayout.swift`) and
// Kotlin (`GraphLayout.kt`), all replaying fixtures/graph.json. The grid is
// the app's wave graph (web `@exp/ui` WaveGraph, the issue blocks graph,
// packages/domain-contract fixtures/issue-graph-geometry.json): every node
// arrives with its `wave` and `lane`, so nothing here decides an order. No
// catalog import (src/tree-key.ts's rule): the geometry is style.json
// `graph`, copied below and gated equal by src/graph.test.ts.

/** style.json `graph` (px). */
export interface GraphGeometry {
  nodeWidth: number
  compactNodeWidth: number
  nodeHeight: number
  waveGap: number
  laneGap: number
  inset: number
  edgeWidth: number
  ringWidth: number
}

export const GRAPH: Readonly<GraphGeometry> = {
  nodeWidth: 176,
  compactNodeWidth: 112,
  nodeHeight: 28,
  waveGap: 24,
  laneGap: 12,
  inset: 4,
  edgeWidth: 1.25,
  ringWidth: 1,
}

export type GraphOrientation = `vertical` | `horizontal`
export type GraphRing = `primary` | `destructive`
const TONES = [`neutral`, `primary`, `success`, `warning`, `danger`, `info`] as const
export type GraphTone = (typeof TONES)[number]

export interface GraphLayoutNode {
  id: string
  title: string
  identifier: string | null
  icon: string | null
  iconColor: string | null
  ring: GraphRing | null
  wave: number
  lane: number
  x: number
  y: number
  width: number
  height: number
}

export interface GraphLayoutEdge {
  from: string
  to: string
  tone: GraphTone
  dashed: boolean
  start: [number, number]
  c1: [number, number]
  c2: [number, number]
  end: [number, number]
}

export interface GraphLayout {
  orientation: GraphOrientation
  width: number
  height: number
  nodes: GraphLayoutNode[]
  edges: GraphLayoutEdge[]
}

const str = (v: unknown): string | null => (typeof v === `string` && v !== `` ? v : null)

/** A wave or lane: a finite number floored, below 0 = 0; anything else = 0. */
function slot(v: unknown): number {
  return typeof v === `number` && Number.isFinite(v) ? Math.max(0, Math.floor(v)) : 0
}

export function graphOrientationOf(value: unknown): GraphOrientation {
  return value === `horizontal` ? `horizontal` : `vertical`
}

/**
 * Nodes and edges → boxes and cubics. Dropped: a node without a non-empty
 * string `id` or with a repeated one; an edge naming an unknown node, a self
 * edge, a repeated (from, to). Order = input order. `vertical` (default):
 * waves are rows, lanes columns, x = inset + lane × (w + laneGap), y = inset
 * + wave × (h + waveGap); `horizontal` transposes (waves columns, x uses
 * waveGap, y laneGap). w = `compactNodeWidth` when `compact`. The box =
 * the grid + inset on every side; no nodes = 0 × 0. Edge (vertical): from the
 * upstream's bottom-middle to the node's top-middle, bend = dy / 2 forward,
 * else max(waveGap / 2, |dy| / 2) (a backward edge bows), c1 = start + bend
 * down, c2 = end − bend up; horizontal: right-middle → left-middle on x.
 */
export function graphLayout(nodes: unknown, edges: unknown, options: { orientation?: unknown; compact?: boolean } = {}): GraphLayout {
  const g = GRAPH
  const orientation = graphOrientationOf(options.orientation)
  const vertical = orientation === `vertical`
  const w = options.compact ? g.compactNodeWidth : g.nodeWidth
  const h = g.nodeHeight
  const out: GraphLayoutNode[] = []
  const seen = new Set<string>()
  for (const raw of Array.isArray(nodes) ? nodes : []) {
    if (!raw || typeof raw !== `object`) continue
    const n = raw as Record<string, unknown>
    const id = str(n.id)
    if (id === null || seen.has(id)) continue
    seen.add(id)
    const wave = slot(n.wave)
    const lane = slot(n.lane)
    const col = vertical ? lane : wave
    const row = vertical ? wave : lane
    const colGap = vertical ? g.laneGap : g.waveGap
    const rowGap = vertical ? g.waveGap : g.laneGap
    out.push({
      id,
      title: str(n.title) ?? id,
      identifier: str(n.identifier),
      icon: str(n.icon),
      iconColor: str(n.iconColor),
      ring: n.ring === `primary` || n.ring === `destructive` ? n.ring : null,
      wave,
      lane,
      x: g.inset + col * (w + colGap),
      y: g.inset + row * (h + rowGap),
      width: w,
      height: h,
    })
  }
  let width = 0
  let height = 0
  for (const n of out) {
    width = Math.max(width, n.x + n.width + g.inset)
    height = Math.max(height, n.y + n.height + g.inset)
  }
  const byId = new Map(out.map((n) => [n.id, n]))
  const pairs = new Set<string>()
  const outEdges: GraphLayoutEdge[] = []
  for (const raw of Array.isArray(edges) ? edges : []) {
    if (!raw || typeof raw !== `object`) continue
    const e = raw as Record<string, unknown>
    const from = str(e.from)
    const to = str(e.to)
    if (from === null || to === null || from === to) continue
    const a = byId.get(from)
    const b = byId.get(to)
    if (!a || !b) continue
    const key = JSON.stringify([from, to])
    if (pairs.has(key)) continue
    pairs.add(key)
    const tone = (TONES as readonly unknown[]).includes(e.tone) ? (e.tone as GraphTone) : `neutral`
    let start: [number, number]
    let end: [number, number]
    let c1: [number, number]
    let c2: [number, number]
    if (vertical) {
      start = [a.x + a.width / 2, a.y + a.height]
      end = [b.x + b.width / 2, b.y]
      const dy = end[1] - start[1]
      const bend = dy > 0 ? dy / 2 : Math.max(g.waveGap / 2, Math.abs(dy) / 2)
      c1 = [start[0], start[1] + bend]
      c2 = [end[0], end[1] - bend]
    } else {
      start = [a.x + a.width, a.y + a.height / 2]
      end = [b.x, b.y + b.height / 2]
      const dx = end[0] - start[0]
      const bend = dx > 0 ? dx / 2 : Math.max(g.waveGap / 2, Math.abs(dx) / 2)
      c1 = [start[0] + bend, start[1]]
      c2 = [end[0] - bend, end[1]]
    }
    outEdges.push({ from, to, tone, dashed: e.dashed === true, start, c1, c2, end })
  }
  return { orientation, width, height, nodes: out, edges: outEdges }
}
