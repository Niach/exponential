import { useLayoutEffect, useMemo, useRef, useState, type RefObject } from "react"
import type { ComposerTab } from "@exp/domain-contract/new-composer"

// new-composer.json #EXP-2974: the measured half of the top row, `fits` for
// `composerRow`: do ALL tabs fit the room beside `···`? Widths are measured
// off the painted genUI tabs and kept per label (a grouped row paints none);
// a tab never painted yet is estimated from its label, a little short, so a
// close call paints once and is measured.

/** The row's own room besides its tabs, as painted (`measureTabs`). */
export interface TabsMetrics {
  /** The list's start + end padding. */
  inset: number
  /** Between two neighbours. */
  gap: number
  /** Between two neighbours with the devices' divider between them. */
  divider: number
}
const DEFAULT_METRICS: TabsMetrics = { inset: 8, gap: 2, divider: 28 }
const estimate = (tab: ComposerTab) => 40 + tab.label.length * 6.5

/** The pure fit: every tab at its natural width within `width`. Unmeasured
 *  = it fits. */
export function tabsFit(
  tabs: readonly ComposerTab[],
  width: number | null,
  widthOf: (tab: ComposerTab) => number,
  metrics: TabsMetrics = DEFAULT_METRICS
): boolean {
  if (width === null || width <= 0) return true
  const used = tabs.reduce(
    (sum, tab, index) => sum + widthOf(tab) + (index === 0 ? 0 : tab.separatorBefore ? metrics.divider : metrics.gap),
    metrics.inset
  )
  return used <= width + 0.5
}

/** The room as the row's own width allows it, whatever the selected tab
 *  shows beside it (the team filter): the smallest at the present `outer`
 *  width, so a switch never flips the row back and forth. */
export function steadyRoom(before: { outer: number; room: number } | null, outer: number, room: number): { outer: number; room: number } {
  return before && Math.abs(before.outer - outer) < 1 ? { outer, room: Math.min(before.room, room) } : { outer, room }
}

/** The painted row: each tab's natural width by its label, the row's
 *  metrics. Read by LABEL, never by position: the genUI surface paints a new
 *  tab list after its host did, so the row can still hold the tabs before. */
export function measureTabs(box: HTMLElement): { widths: Map<string, number>; metrics: Partial<TabsMetrics> } {
  const widths = new Map<string, number>()
  const metrics: Partial<TabsMetrics> = {}
  const list = box.querySelector<HTMLElement>(`.xui-Tabs-list`)
  // The dialog zooms in as it opens: rects are scaled then, layout is not,
  // and no observer fires when the zoom ends. Undo the scale.
  const scale = box.getBoundingClientRect().width / box.offsetWidth || 1
  const unscaled = (size: number) => Math.max(0, size / scale)
  let before: { el: HTMLElement; end: number } | null = null
  for (const el of box.querySelectorAll<HTMLElement>(`.xui-Tabs-tab`)) {
    const rect = el.getBoundingClientRect()
    const label = el.textContent
    if (!label || rect.width <= 0) continue
    const text = el.querySelector<HTMLElement>(`.xui-Tabs-tab-body > span`)
    widths.set(label, unscaled(rect.width) + (text ? Math.max(0, text.scrollWidth - text.clientWidth) : 0))
    if (before) metrics[before.el.nextElementSibling === el ? `gap` : `divider`] = unscaled(rect.left - before.end)
    else if (list) metrics.inset = 2 * Math.max(0, unscaled(rect.left - list.getBoundingClientRect().left) + list.scrollLeft)
    before = { el, end: rect.right }
  }
  return { widths, metrics }
}

/** `boxRef` = the tabs' room, its parent = the whole row. */
export function useTabsFit(boxRef: RefObject<HTMLElement | null>, tabs: readonly ComposerTab[]): boolean {
  const [width, setWidth] = useState<number | null>(null)
  const room = useRef<{ outer: number; room: number } | null>(null)
  const widths = useRef(new Map<string, number>())
  const metrics = useRef(DEFAULT_METRICS)
  const [measured, setMeasured] = useState(0)
  useLayoutEffect(() => {
    const box = boxRef.current
    if (!box || typeof ResizeObserver === `undefined`) return
    const measure = () => {
      room.current = steadyRoom(room.current, box.parentElement?.clientWidth ?? box.clientWidth, box.clientWidth)
      setWidth(room.current.room)
      const painted = measureTabs(box)
      let fresh = false
      for (const [label, size] of painted.widths) {
        if (Math.abs((widths.current.get(label) ?? 0) - size) < 0.5) continue
        widths.current.set(label, size)
        fresh = true
      }
      const next = { ...metrics.current, ...painted.metrics }
      if ((Object.keys(next) as (keyof TabsMetrics)[]).some((key) => Math.abs(next[key] - metrics.current[key]) >= 0.5)) {
        metrics.current = next
        fresh = true
      }
      if (fresh) setMeasured((n) => n + 1)
    }
    // The box (the card's width) and every tab (its label, the font landing).
    const sizes = new ResizeObserver(measure)
    const watch = () => {
      sizes.disconnect()
      sizes.observe(box)
      if (box.parentElement) sizes.observe(box.parentElement)
      for (const tab of box.querySelectorAll(`.xui-Tabs-tab`)) sizes.observe(tab)
    }
    // The surface paints its tabs on its own.
    const paints = new MutationObserver(() => {
      watch()
      measure()
    })
    paints.observe(box, { childList: true, subtree: true, characterData: true })
    watch()
    measure()
    return () => {
      sizes.disconnect()
      paints.disconnect()
    }
  }, [boxRef])
  return useMemo(
    () => tabsFit(tabs, width, (tab) => widths.current.get(tab.label) ?? estimate(tab), metrics.current),
    // `measured`: the widths and the metrics moved.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [tabs, width, measured]
  )
}
