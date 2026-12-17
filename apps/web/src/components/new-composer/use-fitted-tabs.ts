import { useLayoutEffect, useMemo, useRef, useState, type RefObject } from "react"
import type { ComposerTab } from "@exp/domain-contract/new-composer"

// #EXP-2696 (new-composer.json TOP ROW): at most `maxVisible` tabs show and
// the rest sit in `···`; the row must also never CLIP a tab mid-label (a
// floating card is narrower than seven long agent names). This keeps the
// tabs that fit the row's width, the selected one always among them (it
// takes the last place), and hands the others to `···`. Widths are measured
// off the painted genUI tabs and kept per label; a tab never painted yet is
// estimated from its label.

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
const estimate = (tab: ComposerTab) => 44 + tab.label.length * 7.5

/** The pure fit: the tabs of `visible` whose widths add up within `width`,
 *  the selected one kept (it takes the last place; alone when nothing fits
 *  beside it, like the desktop's `fit_tabs`). */
export function fitTabs(
  visible: readonly ComposerTab[],
  selected: string,
  width: number | null,
  widthOf: (tab: ComposerTab) => number,
  metrics: TabsMetrics = DEFAULT_METRICS
): { shown: ComposerTab[]; hidden: ComposerTab[] } {
  if (width === null || width <= 0) return { shown: [...visible], hidden: [] }
  const cost = (row: readonly ComposerTab[]) =>
    row.reduce((sum, tab, index) => {
      if (index === 0) return sum + widthOf(tab)
      const divided = tab.kind === `device` && row[index - 1]!.kind !== `device`
      return sum + widthOf(tab) + (divided ? metrics.divider : metrics.gap)
    }, metrics.inset)
  const shown: ComposerTab[] = []
  for (const tab of visible) {
    if (shown.length > 0 && cost([...shown, tab]) > width) break
    shown.push(tab)
  }
  const pick = visible.find((tab) => tab.value === selected)
  if (pick && !shown.includes(pick)) {
    // Drop from the end until the selected one fits in the last place.
    while (shown.length > 0 && cost([...shown, pick]) > width) shown.pop()
    shown.push(pick)
  }
  const kept = new Set(shown.map((tab) => tab.value))
  // A divider only before the first device the row actually shows.
  let seenDevice = false
  const ordered = visible
    .filter((tab) => kept.has(tab.value))
    .map((tab) => {
      const first = tab.kind === `device` && !seenDevice
      if (tab.kind === `device`) seenDevice = true
      return { ...tab, separatorBefore: first && tab !== visible[0] }
    })
  return { shown: ordered, hidden: visible.filter((tab) => !kept.has(tab.value)) }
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
    // A tab alone in a row too narrow for it is ellipsized: add what is cut.
    const text = el.querySelector<HTMLElement>(`.xui-Tabs-tab-body > span`)
    widths.set(label, unscaled(rect.width) + (text ? Math.max(0, text.scrollWidth - text.clientWidth) : 0))
    if (before) metrics[before.el.nextElementSibling === el ? `gap` : `divider`] = unscaled(rect.left - before.end)
    else if (list) metrics.inset = 2 * Math.max(0, unscaled(rect.left - list.getBoundingClientRect().left) + list.scrollLeft)
    before = { el, end: rect.right }
  }
  return { widths, metrics }
}

export function useFittedTabs(
  boxRef: RefObject<HTMLElement | null>,
  visible: readonly ComposerTab[],
  selected: string
): { shown: ComposerTab[]; hidden: ComposerTab[] } {
  const [width, setWidth] = useState<number | null>(null)
  const widths = useRef(new Map<string, number>())
  const metrics = useRef(DEFAULT_METRICS)
  const [measured, setMeasured] = useState(0)
  useLayoutEffect(() => {
    const box = boxRef.current
    if (!box || typeof ResizeObserver === `undefined`) return
    const measure = () => {
      setWidth(box.clientWidth)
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
    () => fitTabs(visible, selected, width, (tab) => widths.current.get(tab.label) ?? estimate(tab), metrics.current),
    // `measured`: the widths and the metrics moved.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [visible, selected, width, measured]
  )
}
