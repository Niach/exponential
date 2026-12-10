// #EXP-2685: Tab inside a Row with `revealTrailing`, shared by the React
// and Solid surfaces. Its controls show only while the row is revealed
// (`REVEAL_CSS`, base-css.ts), and the browser blurs the row BEFORE it
// asks whether the next control is focusable: by then the control is
// `display: none` and Tab skips it. So Tab and Shift+Tab from a node of
// such a row move to the next (previous) tabbable in document order as
// painted at the keypress, when that one is inside the same row, the row
// holding its reveal (`data-xui-reveal-hold`) while the focus moves;
// anything else is the browser's own Tab.

const REVEAL_ROW = `[data-xui-part="Row/root"][data-m-reveal-trailing]`
const TABBABLE = `button:not([disabled]),a[href],input:not([disabled]),select:not([disabled]),textarea:not([disabled]),[tabindex]:not([tabindex="-1"])`

const painted = (el: HTMLElement): boolean => el.getClientRects().length > 0 && getComputedStyle(el).visibility !== `hidden`

/** The element Tab (`back` = Shift+Tab) moves to from `from` inside its
 *  reveal Row, or null (not in one, or the next stop is outside it). */
export function rowRevealTabTarget(from: Element, back: boolean): HTMLElement | null {
  const row = from.closest(REVEAL_ROW)
  if (!row) return null
  const doc = from.ownerDocument
  const stops = Array.from(doc.querySelectorAll<HTMLElement>(TABBABLE)).filter((el) => (el === from || painted(el)) && el.tabIndex >= 0)
  const at = stops.indexOf(from as HTMLElement)
  if (at < 0) return null
  const next = stops[back ? at - 1 : at + 1]
  return next && next.closest(REVEAL_ROW) === row ? next : null
}

/** Listen on a surface's root; the returned function detaches. */
export function attachRowRevealTab(root: HTMLElement): () => void {
  const onKeyDown = (e: KeyboardEvent) => {
    if (e.key !== `Tab` || e.defaultPrevented || e.altKey || e.ctrlKey || e.metaKey) return
    const next = e.target instanceof Element ? rowRevealTabTarget(e.target, e.shiftKey) : null
    if (!next) return
    e.preventDefault()
    // The row holds its reveal while the focus moves (`REVEAL_CSS`).
    const row = next.closest(REVEAL_ROW)!
    row.setAttribute(`data-xui-reveal-hold`, ``)
    next.focus()
    row.removeAttribute(`data-xui-reveal-hold`)
  }
  root.addEventListener(`keydown`, onKeyDown)
  return () => root.removeEventListener(`keydown`, onKeyDown)
}
