// #EDE-358 (docs/diff-graph-contract.md §1–§2): Diff (the header: letter,
// the path halves, counts, the chevron, a press flips a bound `open` +
// `change`; the phases; the rows: gaps, hunks, numbered lines, notes, the
// tokens vs the kind colours; the empty notes; maxLines; a11y) and Graph
// (the layout's boxes and edges, rings, tones, dashes, compact, a press
// selects: bound `value` + `select {id}`; a11y).

import { afterEach, describe, expect, it } from "vitest"
import { cleanup, fireEvent, render } from "@testing-library/react"
import type { NestedNode } from "@exponential_app/eui"
import type { SurfaceActionEvent } from "@exponential_app/eui/web"
import { ExponentialSurface } from "../surface"
import { useSurface, type SurfaceState } from "../use-surface"

afterEach(cleanup)

function mount(tree: NestedNode, data: Record<string, unknown> = {}) {
  const events: { event: string; payload?: Record<string, unknown> }[] = []
  const state: { s: SurfaceState | null } = { s: null }
  function App() {
    const surface = useSurface({ surfaceId: `dg`, initial: tree, data })
    state.s = surface
    return <ExponentialSurface surface={surface} host={{ onAction: (e: SurfaceActionEvent) => void events.push({ event: e.event, payload: e.payload }) }} theme="neutral" id="dg" />
  }
  const r = render(<App />)
  return { ...r, events, data: () => state.s!.data as Record<string, unknown>, q: (sel: string) => r.container.querySelector(sel) as HTMLElement, qa: (sel: string) => [...r.container.querySelectorAll(sel)] as HTMLElement[] }
}

const PATCH = `@@ -4,4 +4,5 @@ import { db } from "./db"\n export function ttl(key: string) {\n-  return 60\n+  const row = db.get(key)\n+  return row?.ttl ?? 300\n }\n\\ No newline at end of file\n@@ -20,2 +21,2 @@\n-a\n+b\n x`
const diff = (props: Record<string, unknown> = {}) => ({ id: `d`, component: `Diff`, props: { path: `src/cache/ttl.ts`, patch: PATCH, ...props }, on: { change: { event: { name: `fold` } } } }) as unknown as NestedNode

describe(`Diff`, () => {
  it(`the header: letter, dir + base, counts, the chevron; a11y names`, () => {
    const m = mount(diff({ status: `added` }))
    const root = m.q(`[data-xui-id="d"]`)
    expect(root.getAttribute(`role`)).toBe(`group`)
    expect(root.getAttribute(`aria-label`)).toBe(`src/cache/ttl.ts`)
    const header = m.q(`[data-xui-id="d.header"]`)
    expect(header.tagName).toBe(`BUTTON`)
    expect(header.getAttribute(`aria-expanded`)).toBe(`true`)
    expect(header.getAttribute(`aria-label`)).toBe(`src/cache/ttl.ts +3 −2`)
    expect(header.hasAttribute(`data-xui-open`)).toBe(true)
    expect(m.q(`.xui-Diff-letter`).textContent).toBe(`A`)
    expect(m.q(`.xui-Diff-letter`).dataset.rStatus).toBe(`added`)
    expect(m.q(`.xui-Diff-dir`).textContent).toBe(`src/cache/`)
    expect(m.q(`.xui-Diff-base`).textContent).toBe(`ttl.ts`)
    expect(m.q(`.xui-Diff-additions`).textContent).toBe(`+3`)
    expect(m.q(`.xui-Diff-deletions`).textContent).toBe(`−2`)
    expect(m.q(`.xui-Diff-chevron svg`).getAttribute(`data-icon`)).toBe(`ui-chevron-down`)
    expect(m.q(`.xui-Diff-chevron`).dataset.rOpen).toBe(`true`)
    expect(m.q(`.xui-Diff-failed`)).toBeNull()
    expect(m.q(`.xui-Diff-previousPath`)).toBeNull()
  })
  it(`the rows: a gap before the first hunk, the hunk verbatim, numbered lines, the note, the gap between hunks`, () => {
    const m = mount(diff())
    const kinds = m.qa(`.xui-diff-rows > *`).map((r) => r.className.match(/xui-Diff-(\w+)/)![1] + (r.dataset.rKind ? `:${r.dataset.rKind}` : ``))
    expect(kinds).toEqual([`gap`, `hunk`, `line:context`, `line:del`, `line:add`, `line:add`, `line:context`, `line:meta`, `gap`, `hunk`, `line:del`, `line:add`, `line:context`])
    expect(m.qa(`.xui-Diff-gap`).map((g) => g.textContent)).toEqual([`3 unchanged lines`, `12 unchanged lines`])
    expect(m.q(`[data-xui-id="d.hunk.1"]`).textContent).toBe(`@@ -4,4 +4,5 @@ import { db } from "./db"`)
    const del = m.q(`[data-xui-id="d.line.3"]`)
    expect([...del.querySelectorAll(`.xui-Diff-gutter`)].map((g) => g.textContent)).toEqual([`5`, ``])
    expect(del.querySelector(`.xui-Diff-sign`)!.textContent).toBe(`−`)
    expect(del.querySelector(`.xui-Diff-sign`)!.getAttribute(`aria-hidden`)).toBe(`true`)
    expect(del.querySelector(`.xui-sr-only`)!.textContent).toBe(`removed `)
    const add = m.q(`[data-xui-id="d.line.4"]`)
    expect([...add.querySelectorAll(`.xui-Diff-gutter`)].map((g) => g.textContent)).toEqual([``, `5`])
    expect(add.querySelector(`.xui-Diff-sign`)!.textContent).toBe(`+`)
    expect(add.querySelector(`.xui-sr-only`)!.textContent).toBe(`added `)
    expect(add.querySelector(`.xui-Diff-code`)!.textContent).toBe(`  const row = db.get(key)`)
    const meta = m.q(`[data-xui-id="d.line.7"]`)
    expect(meta.querySelector(`.xui-Diff-gutter`)).toBeNull()
    expect(meta.textContent).toBe(`No newline at end of file`)
    expect(m.q(`[data-xui-id="d.body"]`).getAttribute(`role`)).toBe(`list`)
  })
  it(`tokens: the path's language paints through the token recipe; plain keeps the kind colours`, () => {
    const m = mount(diff())
    const code = m.q(`[data-xui-id="d.line.4"] .xui-Diff-code`)
    const kinds = [...code.querySelectorAll(`.xui-Diff-token`)].map((t) => (t as HTMLElement).dataset.rKind)
    expect(kinds).toContain(`keyword`)
    expect(code.dataset.rKind).toBe(`add`)
    cleanup()
    const plain = mount(diff({ language: `plain` }))
    expect(plain.q(`.xui-Diff-token`)).toBeNull()
    cleanup()
    const unknown = mount(diff({ path: `notes/README` }))
    expect(unknown.q(`.xui-Diff-token`)).toBeNull()
  })
  it(`a press flips open (bound) and fires change {open}`, () => {
    const m = mount(diff({ open: { "@path": `/open` } }), { open: true })
    fireEvent.click(m.q(`[data-xui-id="d.header"]`))
    expect(m.data().open).toBe(false)
    expect(m.events.at(-1)).toEqual({ event: `change`, payload: { open: false } })
    expect(m.q(`[data-xui-id="d.body"]`)).toBeNull()
    expect(m.q(`[data-xui-id="d.header"]`).getAttribute(`aria-expanded`)).toBe(`false`)
    expect(m.q(`[data-xui-id="d.header"]`).hasAttribute(`data-xui-open`)).toBe(false)
    expect(m.q(`.xui-Diff-chevron`).dataset.rOpen).toBe(`false`)
    fireEvent.click(m.q(`[data-xui-id="d.header"]`))
    expect(m.data().open).toBe(true)
    expect(m.q(`[data-xui-id="d.body"]`)).not.toBeNull()
    cleanup()
    const unbound = mount(diff({ open: false }))
    expect(unbound.q(`[data-xui-id="d.body"]`)).toBeNull()
    fireEvent.click(unbound.q(`[data-xui-id="d.header"]`))
    expect(unbound.q(`[data-xui-id="d.body"]`)).not.toBeNull()
  })
  it(`phases: pending dims the chevron, done drops it, failed says so; none is pressable or shows the body`, () => {
    for (const phase of [`pending`, `done`, `failed`]) {
      const m = mount(diff({ phase }))
      const header = m.q(`[data-xui-id="d.header"]`)
      expect(header.hasAttribute(`disabled`), phase).toBe(true)
      expect(header.hasAttribute(`aria-expanded`), phase).toBe(false)
      expect(m.q(`[data-xui-id="d.body"]`), phase).toBeNull()
      expect(m.q(`.xui-Diff-additions`), phase).toBeNull()
      expect(m.q(`.xui-Diff-chevron`) !== null, phase).toBe(phase === `pending`)
      expect(m.q(`.xui-Diff-failed`)?.textContent ?? null, phase).toBe(phase === `failed` ? `failed` : null)
      fireEvent.click(header)
      expect(m.events, phase).toEqual([])
      cleanup()
    }
  })
  it(`no rows: one note by status; a rename shows the previous path`, () => {
    const m = mount(diff({ patch: ``, status: `renamed`, previousPath: `src/ttl.ts` }))
    expect(m.q(`.xui-Diff-note`).textContent).toBe(`Renamed without content changes`)
    expect(m.q(`.xui-Diff-previousPath`).textContent).toBe(`← src/ttl.ts`)
    expect(m.q(`.xui-Diff-letter`).textContent).toBe(`R`)
    cleanup()
    expect(mount(diff({ patch: `Binary files a/x.png and b/x.png differ` })).q(`.xui-Diff-note`).textContent).toBe(`Binary file`)
  })
  it(`maxLines caps the body; flush is a recipe prop`, () => {
    const m = mount(diff({ maxLines: 4, flush: true }))
    const body = m.q(`[data-xui-id="d.body"]`)
    expect(body.dataset.maxLines).toBe(`4`)
    expect(body.style.getPropertyValue(`--xui-diff-lines`)).toBe(`4`)
    expect(m.q(`[data-xui-id="d"]`).dataset.rFlush).toBe(`true`)
  })
})

const NODES = [
  { id: `a`, identifier: `EXP-12`, title: `Ship the parser`, icon: `status-done`, iconColor: `#22c55e`, wave: 0, lane: 0 },
  { id: `b`, title: `Wire the view`, wave: 0, lane: 1 },
  { id: `c`, identifier: `EXP-20`, title: `Release`, wave: 1, lane: 0, ring: `primary` },
  { id: `a`, title: `dropped`, wave: 3, lane: 3 },
]
const EDGES = [
  { from: `a`, to: `c`, tone: `danger`, dashed: true },
  { from: `b`, to: `c` },
  { from: `c`, to: `zz` },
]
const graph = (props: Record<string, unknown> = {}) => ({ id: `g`, component: `Graph`, props: { nodes: NODES, edges: EDGES, value: { "@path": `/sel` }, ...props }, on: { select: { event: { name: `open` } } } }) as unknown as NestedNode

describe(`Graph`, () => {
  it(`lays the nodes out at the layout's boxes, the edges behind them`, () => {
    const m = mount(graph(), { sel: `` })
    const root = m.q(`[data-xui-id="g"]`)
    expect(root.getAttribute(`role`)).toBe(`group`)
    expect(root.getAttribute(`aria-label`)).toBe(`Graph`)
    const canvas = m.q(`.xui-graph-canvas`)
    expect([canvas.style.width, canvas.style.height]).toEqual([`372px`, `88px`])
    const nodes = m.qa(`.xui-Graph-node`)
    expect(nodes.map((n) => n.getAttribute(`aria-label`))).toEqual([`EXP-12 Ship the parser`, `Wire the view`, `EXP-20 Release`])
    expect(nodes.map((n) => [n.style.left, n.style.top, n.style.width, n.style.height])).toEqual([
      [`4px`, `4px`, `176px`, `28px`],
      [`192px`, `4px`, `176px`, `28px`],
      [`4px`, `56px`, `176px`, `28px`],
    ])
    expect(nodes[2]!.dataset.rRing).toBe(`primary`)
    expect(nodes[0]!.hasAttribute(`data-r-ring`)).toBe(false)
    expect(m.q(`[data-xui-id="g.icon.0"]`).style.color).toBe(`rgb(34, 197, 94)`)
    expect(m.q(`[data-xui-id="g.icon.0"] svg`).getAttribute(`data-icon`)).toBe(`status-done`)
    expect(m.q(`[data-xui-id="g.icon.1"]`)).toBeNull()
    const edges = m.qa(`.xui-Graph-edge`)
    expect(edges).toHaveLength(2)
    expect(edges.map((e) => e.dataset.rTone)).toEqual([`danger`, `neutral`])
    expect(edges.map((e) => e.getAttribute(`stroke-dasharray`))).toEqual([`4 3`, null])
    expect(edges[0]!.getAttribute(`d`)).toBe(`M92 32C92 44 92 44 92 56`)
    expect(m.q(`.xui-graph-edges`).getAttribute(`aria-hidden`)).toBe(`true`)
  })
  it(`a press selects (bound value + select {id}); the value node is selected`, () => {
    const m = mount(graph(), { sel: `a` })
    expect(m.qa(`.xui-Graph-node[data-xs~="selected"]`).map((n) => n.getAttribute(`aria-label`))).toEqual([`EXP-12 Ship the parser`])
    expect(m.q(`[data-xui-id="g.node.0"]`).getAttribute(`aria-current`)).toBe(`true`)
    fireEvent.click(m.q(`[data-xui-id="g.node.2"]`))
    expect(m.data().sel).toBe(`c`)
    expect(m.events.at(-1)).toEqual({ event: `select`, payload: { id: `c` } })
    expect(m.q(`[data-xui-id="g.node.2"]`).dataset.xs).toContain(`selected`)
    expect(m.q(`[data-xui-id="g.node.0"]`).hasAttribute(`aria-current`)).toBe(false)
  })
  it(`compact: narrow nodes, the title drops where an identifier stands; horizontal transposes`, () => {
    const m = mount(graph({ compact: true }), { sel: `` })
    expect(m.qa(`.xui-Graph-node`).map((n) => n.style.width)).toEqual([`112px`, `112px`, `112px`])
    expect(m.qa(`.xui-Graph-title`).map((t) => t.textContent)).toEqual([`Wire the view`])
    expect(m.qa(`.xui-Graph-identifier`).map((t) => t.textContent)).toEqual([`EXP-12`, `EXP-20`])
    cleanup()
    const h = mount(graph({ orientation: `horizontal` }), { sel: `` })
    expect(h.qa(`.xui-Graph-node`).map((n) => [n.style.left, n.style.top])).toEqual([
      [`4px`, `4px`],
      [`4px`, `44px`],
      [`204px`, `4px`],
    ])
  })
})
