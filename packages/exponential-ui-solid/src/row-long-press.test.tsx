// #EXP-2460: interactions-round1.json `rowLongPress` and the press Menu's
// bottom sheet (overlay-geometry.json `sheet`) on Solid, like React's
// interactions-fixture.test.tsx.

import { afterEach, describe, expect, it, vi } from "vitest"
import { cleanup, fireEvent, render } from "@solidjs/testing-library"
import { CORE_CATALOG_ID, reduceNested } from "@exponential_app/eui"
import type { NestedNode } from "@exponential_app/eui"
import fixture from "@exponential_app/eui/fixtures/interactions-round1.json"
import type { SurfaceActionEvent } from "./host"
import { ExponentialSurface } from "./surface"

afterEach(() => cleanup())

const tree = (node: NestedNode) => reduceNested(node, { catalogId: CORE_CATALOG_ID }).root

interface Step {
  do: `longPress` | `tap` | `pick`
  shown: boolean
  presses: number
  selects: string[]
}
const fx = (fixture as unknown as { rowLongPress: { surfaces: Record<string, NestedNode>; cases: { name: string; surface: string; steps: Step[] }[] } }).rowLongPress

function touch(type: string, target: EventTarget, x = 10, y = 10) {
  const e = new MouseEvent(type, { bubbles: true, cancelable: true, clientX: x, clientY: y, button: 0 })
  Object.defineProperty(e, `pointerId`, { value: 1 })
  Object.defineProperty(e, `pointerType`, { value: `touch` })
  target.dispatchEvent(e)
}

describe(`fixtures/interactions-round1.json rowLongPress`, () => {
  afterEach(() => vi.useRealTimers())
  for (const c of fx.cases) {
    it(`rowLongPress: ${c.name}`, () => {
      vi.useFakeTimers()
      const actions: SurfaceActionEvent[] = []
      const { container } = render(() => <ExponentialSurface root={tree(fx.surfaces[c.surface]!)} theme="neutral" id="rl" host={{ onAction: (e: SurfaceActionEvent) => void actions.push(e) }} />)
      vi.advanceTimersByTime(20)
      const row = container.querySelector<HTMLElement>(`[data-xui-part="Row/root"]`)!
      const content = () => document.querySelector<HTMLElement>(`[data-xui-overlay="Menu"][data-state="open"]`)
      for (const [i, s] of c.steps.entries()) {
        if (s.do === `longPress` || s.do === `tap`) {
          touch(`pointerdown`, row)
          if (s.do === `longPress`) vi.advanceTimersByTime(600)
          touch(`pointerup`, row)
          fireEvent.click(row)
        } else fireEvent.click(content()!.querySelector(`[role="menuitem"]`)!)
        vi.advanceTimersByTime(20)
        const at = `${c.name}: step ${i} (${s.do})`
        expect(content() !== null, `${at} shown`).toBe(s.shown)
        expect(actions.filter((a) => a.name === `press`).length, `${at} presses`).toBe(s.presses)
        expect(actions.filter((a) => a.name === `select`).map((a) => (a.context as { value: string }).value), `${at} selects`).toEqual(s.selects)
      }
    })
  }

  it(`a move past the slop, a mouse or a scroll never long-presses`, () => {
    vi.useFakeTimers()
    const { container } = render(() => <ExponentialSurface root={tree(fx.surfaces.menu!)} theme="neutral" id="rl" />)
    const row = container.querySelector<HTMLElement>(`[data-xui-part="Row/root"]`)!
    const content = () => document.querySelector(`[data-xui-overlay="Menu"][data-state="open"]`)
    touch(`pointerdown`, row)
    touch(`pointermove`, row, 30, 10)
    vi.advanceTimersByTime(600)
    expect(content()).toBeNull()
    touch(`pointerdown`, row)
    window.dispatchEvent(new Event(`scroll`))
    vi.advanceTimersByTime(600)
    expect(content()).toBeNull()
    const mouse = new MouseEvent(`pointerdown`, { bubbles: true, cancelable: true, button: 0 })
    Object.defineProperty(mouse, `pointerType`, { value: `mouse` })
    row.dispatchEvent(mouse)
    vi.advanceTimersByTime(600)
    expect(content()).toBeNull()
  })
})

describe(`Menu bottom sheet`, () => {
  const menu = { id: `m`, component: `Menu`, props: { items: [{ label: `Open session`, value: `open` }, { label: `Stop`, value: `stop` }] }, children: [{ id: `t`, component: `Button`, props: { label: `More` } }] } as NestedNode
  const withMedia = (matches: boolean) => {
    const queries: string[] = []
    window.matchMedia = ((query: string) => {
      queries.push(query)
      return { matches: matches && query.includes(`hover: none`), media: query, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {}, onchange: null, dispatchEvent: () => false }
    }) as unknown as typeof window.matchMedia
    return queries
  }
  afterEach(() => void delete (window as unknown as { matchMedia?: unknown }).matchMedia)
  const settle = () => new Promise((resolve) => setTimeout(resolve, 20))
  for (const phone of [true, false]) {
    it(phone ? `a phone: the sheet` : `wide: the dropdown`, async () => {
      const queries = withMedia(phone)
      const { container } = render(() => <ExponentialSurface root={tree(menu)} theme="neutral" id="ms" />)
      fireEvent.pointerDown(container.querySelector(`[data-xui-id="t"]`)!.closest(`.xui-trigger`)!, { button: 0, ctrlKey: false, pointerType: `mouse` })
      await settle()
      expect(queries).toContain(`(max-width: 767.98px) and (hover: none)`)
      const content = document.querySelector<HTMLElement>(`[data-xui-overlay="Menu"][data-state="open"]`)!
      expect(content).not.toBeNull()
      expect(content.querySelectorAll(`.xui-Menu-item`).length).toBe(2)
      const scrim = document.querySelector(`[data-xui-overlay-backdrop="Menu"]`)
      if (phone) {
        expect(content.hasAttribute(`data-xui-sheet`)).toBe(true)
        expect(content.getAttribute(`data-xui-part`)).toBe(`Drawer/content`)
        expect(content.getAttribute(`data-side`)).toBe(`bottom`)
        expect(content.firstElementChild?.getAttribute(`data-xui-part`)).toBe(`Drawer/handle`)
        expect(scrim?.getAttribute(`data-xui-part`)).toBe(`Drawer/overlay`)
        // A press on the scrim dismisses.
        fireEvent.pointerDown(scrim!, { button: 0, pointerType: `mouse` })
        await settle()
        expect(document.querySelector(`[data-xui-overlay="Menu"][data-state="open"]`)).toBeNull()
      } else {
        expect(content.hasAttribute(`data-xui-sheet`)).toBe(false)
        expect(content.getAttribute(`data-xui-part`)).toBe(`Menu/content`)
        expect(content.querySelector(`[data-xui-part="Drawer/handle"]`)).toBeNull()
        expect(scrim).toBeNull()
      }
    })
  }
})
