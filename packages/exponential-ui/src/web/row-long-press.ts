// #EXP-2460: a Row's LONG-PRESS in the DOM, shared by the React and Solid
// surfaces (fixtures/interactions-round1.json `rowLongPress`). A touch or
// pen press held `ROW_LONG_PRESS_MS` anywhere on a Row (the expanded Row
// macro's root) opens the LAST press Menu inside it (its trailing slot's;
// a nested Row's are its own) as a press on its trigger would: the Menu
// wrapper receives `MENU_OPEN_EVENT` and opens itself. A move past
// `ROW_LONG_PRESS_SLOP`, a release, a cancel or a scroll cancel it; the
// click that ends a long-press never reaches the row (no `press`, a row
// without a Menu too), and the browser's own long-press context menu is
// swallowed on a row whose Menu opened. A mouse
// (right-click included) never long-presses; a row without a press Menu
// behaves as before.

export const ROW_LONG_PRESS_MS = 500
export const ROW_LONG_PRESS_SLOP = 10
/** The event a press Menu's wrapper listens for: open (never toggles). */
export const MENU_OPEN_EVENT = `xui-menu-open`

const ROW = `[data-xui-part="Row/root"]`
const PRESS_MENU = `[data-xui-c="Menu"][data-r-open-on="press"]`

/** The press Menu a long-press on `row` opens: the last one inside it whose
 *  nearest Row is `row` itself; null without one. */
export function rowLongPressMenu(row: Element): HTMLElement | null {
  const menus = Array.from(row.querySelectorAll<HTMLElement>(PRESS_MENU)).filter((m) => m.closest(ROW) === row)
  return menus[menus.length - 1] ?? null
}

/** Listen on a surface's root (delegated: rows in its overlays too); the
 *  returned function detaches. */
export function attachRowLongPress(root: HTMLElement, delay: number = ROW_LONG_PRESS_MS): () => void {
  const win = root.ownerDocument.defaultView ?? window
  let press: { id: number; x: number; y: number; timer: ReturnType<typeof setTimeout>; row: Element } | null = null
  // The gesture that opened a Menu: its click and context menu are swallowed.
  let fired: Element | null = null
  // The row a held press (Menu or not) ended on: its click is swallowed.
  let held: Element | null = null
  let release: ReturnType<typeof setTimeout> | undefined
  const onScroll = () => cancel()
  const cancel = () => {
    if (!press) return
    clearTimeout(press.timer)
    press = null
    win.removeEventListener(`scroll`, onScroll, true)
  }
  const onPointerDown = (e: PointerEvent) => {
    cancel()
    clearTimeout(release)
    fired = null
    held = null
    if (e.pointerType === `mouse` || (e.button !== undefined && e.button > 0)) return
    const row = (e.target as Element | null)?.closest?.(ROW)
    if (!row || !root.contains(row)) return
    const timer = setTimeout(() => {
      const menu = rowLongPressMenu(row)
      cancel()
      // A long-press never presses the row; only one with a Menu opens it
      // (and keeps the browser's own context menu away).
      held = row
      if (!menu) return
      fired = row
      menu.dispatchEvent(new CustomEvent(MENU_OPEN_EVENT))
    }, delay)
    press = { id: e.pointerId, x: e.clientX, y: e.clientY, timer, row }
    win.addEventListener(`scroll`, onScroll, { capture: true, passive: true })
  }
  const onPointerMove = (e: PointerEvent) => {
    if (press && e.pointerId === press.id && Math.hypot(e.clientX - press.x, e.clientY - press.y) > ROW_LONG_PRESS_SLOP) cancel()
  }
  const onPointerEnd = () => {
    cancel()
    // The click follows the release; past it the next gesture is its own.
    if (held) release = setTimeout(() => (fired = held = null), 700)
  }
  const onContextMenu = (e: Event) => {
    const row = (e.target as Element | null)?.closest?.(ROW)
    if (row && (row === fired || (row === press?.row && rowLongPressMenu(row)))) e.preventDefault()
  }
  // Ahead of every framework listener (React's root, Solid's document).
  const onClick = (e: Event) => {
    if (!held) return
    const row = (e.target as Element | null)?.closest?.(ROW)
    const was = held
    fired = held = null
    clearTimeout(release)
    if (row !== was) return
    e.preventDefault()
    e.stopImmediatePropagation()
  }
  root.addEventListener(`pointerdown`, onPointerDown as EventListener)
  root.addEventListener(`pointermove`, onPointerMove as EventListener)
  root.addEventListener(`pointerup`, onPointerEnd)
  root.addEventListener(`pointercancel`, onPointerEnd)
  root.addEventListener(`contextmenu`, onContextMenu)
  win.addEventListener(`click`, onClick, true)
  return () => {
    cancel()
    clearTimeout(release)
    root.removeEventListener(`pointerdown`, onPointerDown as EventListener)
    root.removeEventListener(`pointermove`, onPointerMove as EventListener)
    root.removeEventListener(`pointerup`, onPointerEnd)
    root.removeEventListener(`pointercancel`, onPointerEnd)
    root.removeEventListener(`contextmenu`, onContextMenu)
    win.removeEventListener(`click`, onClick, true)
  }
}
