// VAPP-276 (docs/round-7-contract.md), the Solid twin of the React suite: a Popover / Menu `anchor`ed to a node
// elsewhere in the surface (a bottom-panel button): the anchor is the
// overlay's trigger (a press toggles it, aria-haspopup / aria-expanded /
// aria-controls), `side` + `align` reach the popper, Escape closes it and
// returns focus to the anchor. Placement itself is the browser suite's
// (browser/overlay.test.ts replays overlay-geometry.json in Chromium).

import { afterEach, describe, expect, it } from "vitest"
import { cleanup, fireEvent, render, waitFor } from "@solidjs/testing-library"
import { CORE_CATALOG_ID, reduceNested } from "@exponential_app/eui"
import type { NestedNode } from "@exponential_app/eui"
import type { HostedPopup } from "@exponential_app/eui/web"
import type { SurfaceActionEvent } from "./host"
import { ExponentialSurface } from "./surface"

afterEach(cleanup)

// Presence exits and focus returns settle over a frame.
const tick = () => new Promise((r) => setTimeout(r, 30))

const byId = (c: Element | Document, id: string) => c.querySelector<HTMLElement>(`[data-xui-id="${id}"]`)

const panel = (): NestedNode =>
  ({
    id: `root`,
    component: `Box`,
    children: [
      {
        id: `panel`,
        component: `Box`,
        style: { display: `flex`, flexDirection: `row`, justifyContent: `space-between` },
        children: [
          { id: `start`, component: `Button`, props: { label: `Start` } },
          { id: `clock`, component: `Button`, props: { label: `12:00` } },
        ],
      },
      { id: `startMenu`, component: `Menu`, props: { anchor: `start`, side: `top`, align: `start`, items: [{ label: `Files`, value: `files` }] } },
      { id: `calendar`, component: `Popover`, props: { anchor: `clock`, side: `top`, align: `end` }, children: [{ id: `month`, component: `Text`, props: { text: `November` } }] },
    ],
  }) as unknown as NestedNode

function mount() {
  const r = reduceNested(panel(), { catalogId: CORE_CATALOG_ID })
  expect(r.issues).toEqual([])
  return render(() => <ExponentialSurface root={r.root} theme="neutral" id="panel" />)
}

const content = (overlay: string) => document.querySelector<HTMLElement>(`[data-xui-overlay="${overlay}"]`)

describe(`anchor by id (VAPP-276)`, () => {
  it(`the anchored node is the Popover's trigger: a press toggles it, Escape returns focus to it`, async () => {
    const { container } = mount()
    const clock = byId(container, `clock`)!
    expect(clock.getAttribute(`aria-haspopup`)).toBe(`dialog`)
    expect(clock.getAttribute(`aria-expanded`)).toBe(`false`)
    // No own trigger: the overlay lays out nothing.
    expect(byId(container, `calendar`)!.getAttribute(`data-xui-overlay-root`)).toBe(`none`)
    fireEvent.click(clock)
    await tick()
    const pop = content(`Popover`)
    expect(pop).not.toBeNull()
    expect(pop!.textContent).toContain(`November`)
    expect(pop!.getAttribute(`data-side`)).toBe(`top`)
    expect(pop!.getAttribute(`data-align`)).toBe(`end`)
    expect(clock.getAttribute(`aria-expanded`)).toBe(`true`)
    expect(clock.getAttribute(`aria-controls`)).toBe(pop!.id)
    fireEvent.keyDown(pop!, { key: `Escape` })
    await tick()
    await waitFor(() => expect(content(`Popover`)).toBeNull())
    await waitFor(() => expect(document.activeElement).toBe(clock))
    expect(clock.getAttribute(`aria-expanded`)).toBe(`false`)
    // A second press opens it again, a third closes it.
    fireEvent.click(clock)
    await tick()
    await waitFor(() => expect(content(`Popover`)).not.toBeNull())
    fireEvent.click(clock)
    await tick()
    await waitFor(() => expect(content(`Popover`)).toBeNull())
  })

  it(`an anchored Menu draws no default trigger and opens from its anchor, side + align on the content`, async () => {
    const { container } = mount()
    expect(byId(container, `startMenu.trigger`)).toBeNull()
    const start = byId(container, `start`)!
    expect(start.getAttribute(`aria-haspopup`)).toBe(`menu`)
    fireEvent.click(start)
    await tick()
    const menu = content(`Menu`)
    expect(menu).not.toBeNull()
    expect(menu!.getAttribute(`data-side`)).toBe(`top`)
    expect(menu!.getAttribute(`data-align`)).toBe(`start`)
    expect(menu!.textContent).toContain(`Files`)
    fireEvent.keyDown(menu!, { key: `Escape` })
    await tick()
    await waitFor(() => expect(content(`Menu`)).toBeNull())
    await waitFor(() => expect(document.activeElement).toBe(start))
  })
})

describe(`hosted popups (VAPP-281)`, () => {
  it(`host.popupHost receives the layer, the content renders through its element, presses and Escape route back`, async () => {
    const mounted: HostedPopup[] = []
    const unmounted: string[] = []
    const actions: SurfaceActionEvent[] = []
    const box = document.createElement(`div`)
    document.body.append(box)
    const tree = panel()
    // A button inside the calendar fires an action.
    ;(tree.children![2] as NestedNode).children!.push({ id: `today`, component: `Button`, props: { label: `Today` }, on: { press: { event: { name: `today` } } } } as unknown as NestedNode)
    const r = reduceNested(tree, { catalogId: CORE_CATALOG_ID })
    expect(r.issues).toEqual([])
    const { container } = render(() => (
      <ExponentialSurface root={r.root} theme="neutral" id="panel" host={{ onAction: (e) => void actions.push(e), popupHost: { mount: (p) => (mounted.push(p), box), unmount: (p) => void unmounted.push(p.owner) } }} />
    ))
    fireEvent.click(byId(container, `clock`)!)
    await tick()
    expect(mounted.map((p) => [p.owner, p.kind, p.side, p.align])).toEqual([[`calendar`, `Popover`, `top`, `end`]])
    expect(Object.keys(mounted[0]!.anchor).sort()).toEqual([`height`, `width`, `x`, `y`])
    // The content is the host's, not the surface's overlay layer.
    const pop = content(`Popover`)!
    expect(box.contains(pop)).toBe(true)
    expect(container.querySelector(`[data-xui-layer="overlay"]`)!.contains(pop)).toBe(false)
    expect(box.getAttribute(`data-xui-hosted`)).toBe(`calendar`)
    fireEvent.click(byId(box, `today`)!)
    await tick()
    expect(actions.map((a) => a.name)).toContain(`today`)
    fireEvent.keyDown(pop, { key: `Escape` })
    await tick()
    await waitFor(() => expect(content(`Popover`)).toBeNull())
    expect(unmounted).toEqual([`calendar`])
    await waitFor(() => expect(document.activeElement).toBe(byId(container, `clock`)))
    // A Menu goes through the host too.
    fireEvent.click(byId(container, `start`)!)
    await tick()
    expect(mounted.at(-1)!.kind).toBe(`Menu`)
    expect(box.contains(content(`Menu`))).toBe(true)
    box.remove()
  })

  it(`a host that returns null keeps the in-surface overlay`, async () => {
    const r = reduceNested(panel(), { catalogId: CORE_CATALOG_ID })
    const { container } = render(() => <ExponentialSurface root={r.root} theme="neutral" id="panel" host={{ popupHost: { mount: () => null } }} />)
    fireEvent.click(byId(container, `clock`)!)
    await tick()
    await waitFor(() => expect(content(`Popover`)).not.toBeNull())
    expect(container.querySelector(`[data-xui-layer="overlay"]`)!.contains(content(`Popover`))).toBe(true)
  })
})

describe(`menu item iconColor (#EXP-1629)`, () => {
  it(`tints the item's glyph: a token as its variable, the host's bound colour as is; checkbox rows keep their glyph`, async () => {
    const tree = {
      id: `root`,
      component: `Box`,
      children: [{ id: `m`, component: `Menu`, props: { label: `Status`, items: [
        { label: `In Progress`, value: `p`, kind: `checkbox`, checked: true, icon: `status-in-progress`, iconColor: `$color.warning` },
        { label: `Blocked`, value: `b`, icon: `status-in-progress`, iconColor: { "@path": `/blocked` } },
        { label: `Plain`, value: `q`, icon: `status-backlog` },
      ] } }],
    } as unknown as NestedNode
    const r = reduceNested(tree, { catalogId: CORE_CATALOG_ID })
    expect(r.issues).toEqual([])
    const { container } = render(() => <ExponentialSurface root={r.root} theme="neutral" id="menu" data={{ blocked: `#ef4444` }} />)
    fireEvent.pointerDown(byId(container, `m.trigger`)!, { button: 0, ctrlKey: false, pointerType: `mouse` })
    fireEvent.click(byId(container, `m.trigger`)!)
    await tick()
    const glyphs = [...content(`Menu`)!.querySelectorAll<SVGElement>(`svg[data-icon^="status-"]`)]
    expect(glyphs.map((g) => g.style.color)).toEqual([`var(--xui-color-warning)`, `rgb(239, 68, 68)`, ``])
  })
})

describe(`Icon color`, () => {
  it(`wins over tone: a token as its variable, the host's bound hex as is; unreadable = the tone's`, async () => {
    const tree = {
      id: `root`,
      component: `Box`,
      children: [
        { id: `bound`, component: `Icon`, props: { name: `status-in-review`, color: { "@path": `/statusColor` }, tone: `danger` } },
        { id: `token`, component: `Icon`, props: { name: `status-done`, color: `$color.success` } },
        { id: `junk`, component: `Icon`, props: { name: `status-done`, color: { "@path": `/junk` }, tone: `danger` } },
        { id: `plain`, component: `Icon`, props: { name: `status-done`, tone: `danger` } },
      ],
    } as unknown as NestedNode
    const r = reduceNested(tree, { catalogId: CORE_CATALOG_ID })
    expect(r.issues).toEqual([])
    const { container } = render(() => <ExponentialSurface root={r.root} theme="neutral" id="icons" data={{ statusColor: `#3B82F6`, junk: `not a colour` }} />)
    expect([`bound`, `token`, `junk`, `plain`].map((id) => byId(container, id)!.style.color)).toEqual([`rgb(59, 130, 246)`, `var(--xui-color-success)`, ``, ``])
  })
})

// FEED-316: React's round7 twin: a switch entry IS a checkbox entry drawn
// with THE compact Switch at the row's end; the SAME DOM as React's.
describe(`menu switch entries (FEED-316)`, () => {
  const tree = {
    id: `root`,
    component: `Box`,
    children: [{ id: `m`, component: `Menu`, props: { label: `Options`, items: [
      { label: `Computer use`, value: `computer_use`, kind: `switch`, checked: { "@path": `/cu` } },
      { label: `Plan first`, value: `plan`, kind: `switch` },
    ] }, on: { select: { event: { name: `sel` } } } }],
  } as unknown as NestedNode
  it(`draws a compact Switch at the row's end, toggles on a press and stays open`, async () => {
    const r = reduceNested(tree, { catalogId: CORE_CATALOG_ID })
    expect(r.issues).toEqual([])
    const events: SurfaceActionEvent[] = []
    const { container } = render(() => <ExponentialSurface root={r.root} theme="neutral" id="menu" data={{ cu: true }} host={{ onAction: (e: SurfaceActionEvent) => void events.push(e) }} />)
    fireEvent.pointerDown(byId(container, `m.trigger`)!, { button: 0, ctrlKey: false, pointerType: `mouse` })
    fireEvent.click(byId(container, `m.trigger`)!)
    await tick()
    const rows = () => [...content(`Menu`)!.querySelectorAll<HTMLElement>(`[role="menuitemcheckbox"]`)]
    expect(rows().map((row) => row.getAttribute(`aria-checked`))).toEqual([`true`, `false`])
    expect(content(`Menu`)!.querySelector(`.xui-Menu-check`)).toBeNull()
    const track = rows()[0]!.lastElementChild as HTMLElement
    const scope = track.className.split(` `)[0]
    expect(track.outerHTML.replaceAll(scope!, `SCOPE`)).toBe(SWITCH_ON)
    expect((rows()[1]!.lastElementChild as HTMLElement).getAttribute(`data-state`)).toBe(`unchecked`)
    fireEvent.click(rows()[0]!)
    await tick()
    expect(events.map((e) => [e.name, e.context])).toEqual([[`sel`, { value: `computer_use`, checked: false }]])
    expect(content(`Menu`)).not.toBeNull()
    expect(rows()[0]!.getAttribute(`aria-checked`)).toBe(`false`)
    expect(rows()[0]!.lastElementChild!.getAttribute(`data-state`)).toBe(`unchecked`)
  })
})

const SWITCH_ON = `<span class="SCOPE xui-Switch-track" data-xui-part="Switch/track" data-r-checked="true" data-r-disabled="false" data-r-size="compact" data-xs="checked" data-state="checked" aria-hidden="true" style="--xui-switch-travel: 12px;"><span class="SCOPE xui-Switch-thumb" data-xui-part="Switch/thumb" data-r-checked="true" data-r-disabled="false" data-r-size="compact" data-xs="checked" data-state="checked"></span></span>`

// `matchAnchorWidth`: the panel takes the popper's anchor width (the anchor
// node by id, else the trigger); unset, the content keeps its own width.
describe(`Popover matchAnchorWidth`, () => {
  const tree = (matchAnchorWidth?: boolean, byIdAnchor = true): NestedNode =>
    ({
      id: `root`,
      component: `Box`,
      children: byIdAnchor
        ? [
            { id: `card`, component: `Box`, children: [{ id: `draft`, component: `Text`, props: { text: `/rev` } }] },
            { id: `commands`, component: `Popover`, props: { anchor: `card`, side: `top`, align: `start`, open: true, ...(matchAnchorWidth === undefined ? {} : { matchAnchorWidth }) }, children: [{ id: `review`, component: `Text`, props: { text: `/review` } }] },
          ]
        : [{ id: `commands`, component: `Popover`, props: { open: true, matchAnchorWidth }, slots: { trigger: { id: `t`, component: `Button`, props: { label: `Open` } } }, children: [{ id: `review`, component: `Text`, props: { text: `/review` } }] }],
    }) as unknown as NestedNode
  const open = (node: NestedNode) => {
    const r = reduceNested(node, { catalogId: CORE_CATALOG_ID })
    expect(r.issues).toEqual([])
    return render(() => <ExponentialSurface root={r.root} theme="neutral" id="typeahead" />)
  }
  it(`true: the content is the anchor's width (by id and a trigger)`, async () => {
    for (const byIdAnchor of [true, false]) {
      open(tree(true, byIdAnchor))
      await waitFor(() => expect(content(`Popover`)).not.toBeNull())
      expect(content(`Popover`)!.style.width, `byId ${byIdAnchor}`).toBe(`var(--radix-popover-trigger-width)`)
      cleanup()
    }
  })
  it(`false or unset: the content's own width`, async () => {
    for (const m of [false, undefined]) {
      open(tree(m))
      await waitFor(() => expect(content(`Popover`)).not.toBeNull())
      expect(content(`Popover`)!.style.width).toBe(``)
      cleanup()
    }
  })
})
