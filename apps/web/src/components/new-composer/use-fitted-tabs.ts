import { useLayoutEffect, useMemo, useRef, useState, type RefObject } from "react"
import type { ComposerTab } from "@exp/domain-contract/new-composer"

// #EXP-2696 (new-composer.json TOP ROW): at most `maxVisible` tabs show and
// the rest sit in `···`; the row must also never CLIP a tab mid-label (a
// floating card is narrower than seven long agent names). This keeps the
// tabs that fit the row's width, the selected one always among them (it
// takes the last place), and hands the others to `···`. Widths are measured
// off the rendered genUI tabs and kept per tab; a tab never measured yet is
// estimated from its label.

/** genUI Tabs packs its tabs edge to edge inside a 3px-padded list. */
const TAB_GAP = 0
const GROUP_CHROME = 8
/** A later group: its divider (`genui-tabs.tsx`, `mx-1 w-px` between gaps)
 *  plus its own list's padding. */
const DIVIDER = 28
const estimate = (tab: ComposerTab) => 44 + tab.label.length * 7.5

/** The pure fit: the tabs of `visible` whose widths add up within `width`,
 *  the selected one kept (it takes the last place). */
export function fitTabs(
  visible: readonly ComposerTab[],
  selected: string,
  width: number | null,
  widthOf: (tab: ComposerTab) => number
): { shown: ComposerTab[]; hidden: ComposerTab[] } {
  if (width === null || width <= 0) return { shown: [...visible], hidden: [] }
  const shown: ComposerTab[] = []
  let used = GROUP_CHROME
  for (const tab of visible) {
    const add = widthOf(tab) + TAB_GAP + (tab.separatorBefore && shown.length > 0 ? DIVIDER : 0)
    if (used + add > width && shown.length > 0) break
    used += add
    shown.push(tab)
  }
  if (!shown.some((tab) => tab.value === selected)) {
    const pick = visible.find((tab) => tab.value === selected)
    if (pick) {
      // Drop from the end until the selected one fits in the last place
      // (a device after agents stands behind the divider).
      const cost = () =>
        shown.reduce((sum, tab) => sum + widthOf(tab) + TAB_GAP, GROUP_CHROME) +
        widthOf(pick) +
        (pick.kind === `device` && shown.some((tab) => tab.kind !== `device`) ? DIVIDER : 0)
      while (shown.length > 1 && cost() > width) shown.pop()
      shown.push(pick)
    }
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

export function useFittedTabs(
  boxRef: RefObject<HTMLElement | null>,
  visible: readonly ComposerTab[],
  selected: string
): { shown: ComposerTab[]; hidden: ComposerTab[] } {
  const [width, setWidth] = useState<number | null>(null)
  const widths = useRef(new Map<string, number>())
  const [, remeasured] = useState(0)
  useLayoutEffect(() => {
    const box = boxRef.current
    if (!box || typeof ResizeObserver === `undefined`) return
    const observer = new ResizeObserver(() => setWidth(box.clientWidth))
    observer.observe(box)
    setWidth(box.clientWidth)
    return () => observer.disconnect()
  }, [boxRef])
  const fitted = useMemo(
    () => fitTabs(visible, selected, width, (tab) => widths.current.get(tab.value) ?? estimate(tab)),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [visible, selected, width, widths.current.size]
  )
  // Measure what rendered (the genUI tab buttons, in row order).
  useLayoutEffect(() => {
    const box = boxRef.current
    if (!box) return
    const buttons = [...box.querySelectorAll<HTMLElement>(`.xui-Tabs-tab`)]
    if (buttons.length !== fitted.shown.length) return
    let fresh = false
    fitted.shown.forEach((tab, index) => {
      const measured = buttons[index]!.getBoundingClientRect().width
      if (measured > 0 && widths.current.get(tab.value) !== measured) {
        widths.current.set(tab.value, measured)
        fresh = true
      }
    })
    if (fresh) remeasured((n) => n + 1)
  })
  return fitted
}
