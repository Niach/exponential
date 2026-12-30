import { createContext, useContext, useLayoutEffect, useRef, type ReactNode } from "react"
import { SETTINGS_DIALOG_TEST_IDS, settingsRowMatches } from "@exp/domain-contract/settings-dialog"

// #EXP-2549 (settings-nav.json `dialog` SEARCH): a page in FILTER MODE. The
// page renders as it always does (its live controls and all); this host
// then shows only the settings ROWS that match the query (every word in the
// row's text or the page's label, case- and diacritic-folded) and the bands
// that still hold one, and hides everything else. Re-applied whenever the
// page's DOM changes (data arriving, a control re-rendering).

const Filtering = createContext(false)

/** Whether the page renders in filter mode: folded rows open, so a match in
 *  them shows (#EXP-2973). */
export const useSettingsFiltering = (): boolean => useContext(Filtering)

/** What counts as ONE settings row on web: the app's row primitives and
 *  the genUI SettingsRow / Row a page's surface paints. */
export const SETTINGS_ROW_SELECTOR = [
  `[data-slot=glass-row]`,
  `[data-slot=list-row]`,
  `[data-slot=glass-toggle-row]`,
  `[data-slot=glass-input-row]`,
  `[data-slot=glass-picker-row]`,
  `[data-settings-row]`,
  `[data-xui-component=SettingsRow]`,
  `[data-xui-component=Row]`,
].join(`,`)
const BAND_SELECTOR = `[data-slot=glass-section-header]`
const HIDDEN = `data-settings-filtered`
const RESULT_GROUP = SETTINGS_DIALOG_TEST_IDS.resultGroup

function applyFilter(root: HTMLElement, words: readonly string[], pageLabel: string): number {
  for (const element of Array.from(root.querySelectorAll(`[${HIDDEN}]`))) element.removeAttribute(HIDDEN)
  const rows = Array.from(root.querySelectorAll<HTMLElement>(SETTINGS_ROW_SELECTOR)).filter(
    // The outermost row only: a row inside a row is part of it.
    (row) => !row.parentElement?.closest(SETTINGS_ROW_SELECTOR) || !root.contains(row.parentElement.closest(SETTINGS_ROW_SELECTOR))
  )
  const keep = new Set<Element>()
  let count = 0
  for (const row of rows) {
    if (!settingsRowMatches(words, { label: row.textContent ?? `` }, pageLabel)) continue
    count++
    for (let node: Element | null = row; node && node !== root; node = node.parentElement) keep.add(node)
  }
  // A band stays when the group right after it keeps a row.
  for (const band of Array.from(root.querySelectorAll(BAND_SELECTOR))) {
    const next = band.nextElementSibling
    if (next && keep.has(next)) for (let node: Element | null = band; node && node !== root; node = node.parentElement) keep.add(node)
  }
  const hide = (parent: Element) => {
    for (const child of Array.from(parent.children)) {
      if (!keep.has(child)) {
        child.setAttribute(HIDDEN, ``)
        continue
      }
      // Inside a kept row everything stays (its label, its control).
      if (child.matches(SETTINGS_ROW_SELECTOR)) continue
      hide(child)
    }
  }
  hide(root)
  return count
}

export function SettingsFilter({
  words,
  pageLabel,
  onCount,
  children,
}: {
  words: readonly string[]
  pageLabel: string
  /** The rows still shown (0 = the page has no match after all). */
  onCount?: (count: number) => void
  children: ReactNode
}) {
  const ref = useRef<HTMLDivElement | null>(null)
  const key = words.join(` `)
  const countRef = useRef(onCount)
  countRef.current = onCount
  useLayoutEffect(() => {
    const root = ref.current
    if (!root) return
    let frame = 0
    let last = -1
    const run = () => {
      frame = 0
      observer.disconnect()
      const count = applyFilter(root, key.split(` `).filter(Boolean), pageLabel)
      observer.observe(root, { childList: true, subtree: true, characterData: true })
      // A page without a match after all hides its whole result band (it
      // stays mounted, so data arriving later can bring it back).
      root.closest(`[data-xui-id^="${RESULT_GROUP}"]`)?.toggleAttribute(HIDDEN, count === 0)
      if (count !== last) {
        last = count
        countRef.current?.(count)
      }
    }
    const observer = new MutationObserver(() => {
      if (!frame) frame = requestAnimationFrame(run)
    })
    run()
    return () => {
      observer.disconnect()
      if (frame) cancelAnimationFrame(frame)
    }
  }, [key, pageLabel])
  return (
    <div ref={ref} className="settings-filter contents">
      <Filtering.Provider value={true}>{children}</Filtering.Provider>
    </div>
  )
}
