// Round 10 (docs/round-10-contract.md, #EXP-2696): the sliding `indicator`
// (Tabs ×3 variants, single Segmented; placed on the selected header's box,
// no transition on the first paint or under reduced motion, a slide after),
// Tabs `quiet` (separators, icon tints, header only = no content part) and
// the Menu's `keepOpen` + the phone sheet's drill-in with its Back row.
// jsdom has no layout: the headers' offset boxes are stubbed. Solid's
// round10 test pins the same.

import { afterEach, beforeEach, describe, expect, it } from "vitest"
import { act, cleanup, fireEvent, render } from "@testing-library/react"
import { CORE_CATALOG_ID, reduceNested } from "@exponential_app/eui"
import type { NestedNode } from "@exponential_app/eui"
import { INDICATOR_TRANSITION } from "@exponential_app/eui/web"
import type { SurfaceActionEvent } from "./host"
import { ExponentialSurface } from "./surface"

afterEach(cleanup)

const tree = (node: NestedNode) => reduceNested(node, { catalogId: CORE_CATALOG_ID }).root!

/** Header i sits at x = 3 + 64 i, 60 + 4 i wide, 28 tall. */
const HEADER = /(^|\s)xui-(Tabs-tab|Tabs-item|Segmented-item)(\s|$)/
function headerBox(el: HTMLElement): { x: number; y: number; w: number; h: number } | null {
  // The list: room for every strip tab (nothing folds).
  if (el.classList.contains(`xui-Tabs-list`)) return { x: 0, y: 0, w: 1000, h: 34 }
  if (!HEADER.test(el.className) || /-indicator(\s|$)/.test(el.className)) return null
  const cls = el.className.includes(`xui-Tabs-item`) ? `xui-Tabs-item` : el.className.includes(`xui-Tabs-tab`) ? `xui-Tabs-tab` : `xui-Segmented-item`
  const peers = [...(el.parentElement?.children ?? [])].filter((c) => c.classList.contains(cls) && !/-indicator(\s|$)/.test(c.className))
  const i = peers.indexOf(el)
  return i < 0 ? null : { x: 3 + 64 * i, y: 3, w: 60 + 4 * i, h: 28 }
}
const KEYS = { offsetLeft: `x`, offsetTop: `y`, offsetWidth: `w`, offsetHeight: `h` } as const
const saved = new Map<string, PropertyDescriptor | undefined>()
function stubLayout() {
  for (const [prop, key] of Object.entries(KEYS)) {
    saved.set(prop, Object.getOwnPropertyDescriptor(HTMLElement.prototype, prop))
    Object.defineProperty(HTMLElement.prototype, prop, {
      configurable: true,
      get(this: HTMLElement) {
        return headerBox(this)?.[key] ?? 0
      },
    })
  }
}
function unstubLayout() {
  for (const [prop, d] of saved) if (d) Object.defineProperty(HTMLElement.prototype, prop, d)
  saved.clear()
}

const tabs = (variant?: string, extra: Record<string, unknown> = {}): NestedNode =>
  ({
    id: `t`,
    component: `Tabs`,
    props: { value: `a`, ...(variant ? { variant } : {}), tabs: [`a`, `b`, `c`].map((v) => ({ label: v.toUpperCase(), value: v })), ...extra },
    children: [`a`, `b`, `c`].map((v) => ({ id: `p${v}`, component: `Text`, props: { text: v } })),
  }) as unknown as NestedNode

const indicatorOf = (c: Element, component = `Tabs`) => c.querySelector<HTMLElement>(`[data-xui-part="${component}/indicator"]`)

describe(`the sliding indicator (layout stubbed)`, () => {
  beforeEach(stubLayout)
  afterEach(unstubLayout)

  for (const variant of [`pill`, `strip`, `quiet`]) {
    it(`Tabs ${variant}: placed on the selected header at once, then slides`, async () => {
      const { container } = render(<ExponentialSurface root={tree(tabs(variant))} theme="neutral" id="ind" />)
      const ind = indicatorOf(container)!
      const header = variant === `strip` ? `item` : `tab`
      expect(ind.className).toContain(`xui-Tabs-${header} xui-Tabs-indicator`)
      expect(ind.getAttribute(`data-xs`)).toBe(`selected`)
      expect(ind.getAttribute(`aria-hidden`)).toBe(`true`)
      expect(ind.hasAttribute(`data-xui-placed`)).toBe(true)
      expect(ind.parentElement!.hasAttribute(`data-xui-slide`)).toBe(true)
      expect(ind.style.transform).toBe(`translate(3px, 3px)`)
      expect(ind.style.width).toBe(`60px`)
      expect(ind.style.height).toBe(`28px`)
      expect(ind.style.transition).toBe(`none`)
      const triggers = container.querySelectorAll<HTMLElement>(`[role="tab"]`)
      await act(async () => void fireEvent.mouseDown(triggers[2]!, { button: 0 }))
      expect(ind.style.transform).toBe(`translate(131px, 3px)`)
      expect(ind.style.width).toBe(`68px`)
      expect(ind.style.transition).toBe(INDICATOR_TRANSITION)
    })
  }

  it(`Segmented single: one indicator on the item; multiple: none`, async () => {
    const seg = (type: string, variant = `segmented`) => tree({ id: `s`, component: `Segmented`, props: { type, variant, value: type === `multiple` ? `a,b` : `b`, items: [`a`, `b`, `c`].map((v) => ({ label: v, value: v })) } } as unknown as NestedNode)
    for (const variant of [`segmented`, `toggles`, `outline`, `bar`]) {
      const { container, unmount } = render(<ExponentialSurface root={seg(`single`, variant)} theme="neutral" id="seg" />)
      const ind = indicatorOf(container, `Segmented`)!
      expect(ind.className).toContain(`xui-Segmented-item xui-Segmented-indicator`)
      expect(ind.style.transform).toBe(`translate(67px, 3px)`)
      expect(ind.style.transition).toBe(`none`)
      unmount()
    }
    const { container } = render(<ExponentialSurface root={seg(`multiple`)} theme="neutral" id="segm" />)
    expect(indicatorOf(container, `Segmented`)).toBeNull()
  })

  it(`reduced motion: the move is instant`, async () => {
    const mm = window.matchMedia
    window.matchMedia = ((q: string) => ({ matches: q.includes(`reduce`), media: q, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {}, onchange: null, dispatchEvent: () => false })) as typeof window.matchMedia
    try {
      const { container } = render(<ExponentialSurface root={tree(tabs())} theme="neutral" id="red" />)
      await act(async () => void fireEvent.mouseDown(container.querySelectorAll<HTMLElement>(`[role="tab"]`)[1]!, { button: 0 }))
      const ind = indicatorOf(container)!
      expect(ind.style.transform).toBe(`translate(67px, 3px)`)
      expect(ind.style.transition).toBe(`none`)
    } finally {
      window.matchMedia = mm
    }
  })
})

describe(`Tabs quiet (round 10 §1)`, () => {
  it(`no layout = not placed: the header keeps its own paint`, () => {
    const { container } = render(<ExponentialSurface root={tree(tabs(`quiet`))} theme="neutral" id="nl" />)
    expect(indicatorOf(container)!.hasAttribute(`data-xui-placed`)).toBe(false)
    expect(container.querySelector(`[data-xui-slide]`)).toBeNull()
  })

  it(`separatorBefore draws the separator part (no tab); iconColor tints the icon only`, () => {
    const node = tabs(`quiet`, { tabs: [{ label: `Issue`, value: `a` }, { label: `Agent`, value: `b`, icon: `star`, iconColor: `$color.success`, separatorBefore: true }] })
    const { container } = render(<ExponentialSurface root={tree(node)} theme="neutral" id="q" />)
    const list = container.querySelector(`[role="tablist"]`)!
    const sep = list.querySelector<HTMLElement>(`[data-xui-part="Tabs/separator"]`)!
    expect(sep.getAttribute(`aria-hidden`)).toBe(`true`)
    expect(sep.nextElementSibling!.getAttribute(`role`)).toBe(`tab`)
    expect(sep.nextElementSibling!.textContent).toBe(`Agent`)
    expect(list.querySelectorAll(`[role="tab"]`).length).toBe(2)
    const svg = list.querySelectorAll(`[role="tab"]`)[1]!.querySelector<SVGElement>(`svg`)!
    expect(svg.style.color).toBe(`var(--xui-color-success)`)
    expect((list.querySelectorAll(`[role="tab"]`)[1] as HTMLElement).style.color).toBe(``)
  })

  it(`header only: no children = no content part`, () => {
    const events: SurfaceActionEvent[] = []
    const node = { ...tabs(`quiet`), children: [], on: { change: { event: { name: `change` } } } } as unknown as NestedNode
    const { container } = render(<ExponentialSurface root={tree(node)} theme="neutral" id="h" host={{ onAction: (e) => void events.push(e) }} />)
    expect(container.querySelector(`[data-xui-part="Tabs/content"], [role="tabpanel"]`)).toBeNull()
    fireEvent.mouseDown(container.querySelectorAll<HTMLElement>(`[role="tab"]`)[1]!, { button: 0 })
    expect(events.map((e) => e.context.value)).toEqual([`b`])
  })

  it(`a disabled tab is muted and refuses presses (pill and strip)`, () => {
    for (const variant of [`pill`, `strip`]) {
      const events: SurfaceActionEvent[] = []
      const node = { ...tabs(variant), props: { ...tabs(variant).props, tabs: [{ label: `A`, value: `a` }, { label: `B`, value: `b`, disabled: true }] }, children: [], on: { change: { event: { name: `change` } } } } as unknown as NestedNode
      const { container, unmount } = render(<ExponentialSurface root={tree(node)} theme="neutral" id={`d${variant}`} host={{ onAction: (e) => void events.push(e) }} />)
      const b = container.querySelectorAll<HTMLElement>(`[role="tab"]`)[1]!
      expect(b.hasAttribute(`disabled`), variant).toBe(true)
      expect(b.getAttribute(`data-xs`) ?? ``, variant).toContain(`disabled`)
      fireEvent.mouseDown(b, { button: 0 })
      fireEvent.click(b)
      expect(events, variant).toEqual([])
      unmount()
    }
  })
})

const content = () => document.querySelector<HTMLElement>(`[data-xui-overlay="Menu"]`)
const settle = () => act(() => new Promise((resolve) => setTimeout(resolve, 20)))
const multi = {
  id: `m`,
  component: `Menu`,
  props: {
    label: `Options`,
    items: [
      { label: `Attach`, value: `attach`, keepOpen: true },
      { label: `Rename`, value: `rename` },
      {
        label: `Connectors`,
        kind: `submenu`,
        items: [
          { label: `GitHub`, value: `github`, kind: `checkbox`, checked: true },
          { label: `Add`, kind: `submenu`, items: [{ label: `Figma`, value: `figma`, keepOpen: true }, { label: `Linear`, value: `linear` }] },
        ],
      },
    ],
  },
  on: { select: { event: { name: `sel` } } },
} as unknown as NestedNode

describe(`Menu keepOpen + the phone sheet (round 10 §3)`, () => {
  afterEach(() => void delete (window as unknown as { matchMedia?: unknown }).matchMedia)
  const open = async (container: HTMLElement) => {
    fireEvent.pointerDown(container.querySelector(`[data-xui-id="m.trigger"]`)!, { button: 0, ctrlKey: false, pointerType: `mouse` })
    await settle()
  }
  const row = (label: string) => [...content()!.querySelectorAll<HTMLElement>(`[role^="menuitem"]`)].find((r) => r.textContent?.includes(label))!

  it(`a keepOpen action fires select and the menu stays; a plain one closes it`, async () => {
    const events: SurfaceActionEvent[] = []
    const { container } = render(<ExponentialSurface root={tree(multi)} theme="neutral" id="ko" host={{ onAction: (e) => void events.push(e) }} />)
    await open(container)
    await act(async () => void fireEvent.click(row(`Attach`)))
    await settle()
    expect(events.map((e) => e.context.value)).toEqual([`attach`])
    expect(content()).not.toBeNull()
    await act(async () => void fireEvent.click(row(`Rename`)))
    await settle()
    expect(events.map((e) => e.context.value)).toEqual([`attach`, `rename`])
    expect(content()).toBeNull()
  })

  it(`two levels beside: a searchable submenu inside a submenu keeps both open, its search at the top`, async () => {
    const searchable = JSON.parse(JSON.stringify(multi).replace(`"label":"Add","kind":"submenu"`, `"label":"Add","kind":"submenu","searchable":true`))
    const { container } = render(<ExponentialSurface root={tree(searchable)} theme="neutral" id="nest" />)
    await open(container)
    const any = (label: string) => [...document.querySelectorAll<HTMLElement>(`[role^="menuitem"]`)].find((r) => r.textContent?.includes(label))!
    await act(async () => void fireEvent.keyDown(any(`Connectors`), { key: `ArrowRight` }))
    await settle()
    await act(async () => void fireEvent.keyDown(any(`Add`), { key: `ArrowRight` }))
    await settle()
    await settle()
    const subs = [...document.querySelectorAll<HTMLElement>(`[data-xui-overlay="Menu.sub"]`)]
    expect(subs.map((s) => s.getAttribute(`data-state`))).toEqual([`open`, `open`])
    const inner = subs[1]!
    const input = inner.querySelector(`input`)!
    expect(document.activeElement).toBe(input)
    const firstRow = inner.querySelector(`[data-xui-part="Menu/item"]`)!
    expect(input.compareDocumentPosition(firstRow) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
    expect(firstRow.textContent).toContain(`Figma`)
    expect(content()).not.toBeNull()
  })

  it(`the sheet: a submenu replaces the rows under a Back row, two levels deep`, async () => {
    window.matchMedia = ((query: string) => ({ matches: query.includes(`hover: none`), media: query, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {}, onchange: null, dispatchEvent: () => false })) as unknown as typeof window.matchMedia
    const events: SurfaceActionEvent[] = []
    const { container } = render(<ExponentialSurface root={tree(multi)} theme="neutral" id="sh" host={{ onAction: (e) => void events.push(e) }} />)
    await open(container)
    expect(content()!.hasAttribute(`data-xui-sheet`)).toBe(true)
    expect(content()!.querySelector(`[data-xui-part="Menu/back"]`)).toBeNull()
    await act(async () => void fireEvent.click(row(`Connectors`)))
    await settle()
    const back = content()!.querySelector<HTMLElement>(`[data-xui-part="Menu/back"]`)!
    expect(back.className).toContain(`xui-Menu-item xui-Menu-back`)
    expect(back.textContent).toBe(`Back`)
    expect(back.querySelector(`svg`)!.getAttribute(`data-slot`)).toBe(`Menu.back`)
    expect(row(`GitHub`)).toBeDefined()
    expect(row(`Rename`)).toBeUndefined()
    await act(async () => void fireEvent.click(row(`GitHub`)))
    await settle()
    expect(content()).not.toBeNull()
    await act(async () => void fireEvent.click(row(`Add`)))
    await settle()
    await act(async () => void fireEvent.click(row(`Figma`)))
    await settle()
    expect(content()).not.toBeNull()
    expect(row(`Linear`)).toBeDefined()
    await act(async () => void fireEvent.click(content()!.querySelector<HTMLElement>(`[data-xui-part="Menu/back"]`)!))
    await settle()
    expect(row(`GitHub`)).toBeDefined()
    await act(async () => void fireEvent.click(content()!.querySelector<HTMLElement>(`[data-xui-part="Menu/back"]`)!))
    await settle()
    expect(row(`Rename`)).toBeDefined()
    expect(content()!.querySelector(`[data-xui-part="Menu/back"]`)).toBeNull()
    expect(events.map((e) => [e.context.value, e.context.checked])).toEqual([
      [`github`, false],
      [`figma`, undefined],
    ])
  })
})
