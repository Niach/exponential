// #EXP-2696 (docs/round-10-contract.md §2, src/tab-indicator.ts): THE
// sliding `indicator` of Tabs (every variant) and Segmented (`type: single`)
// on the web, framework free so the React and Solid renderers share it. ONE
// absolutely positioned element per list (z below the headers, inert) wears
// the selected header's recipe in the `selected` state; this places it on
// that header's border box (`transform: translate(x, y)` + width/height) and
// lets a CSS transition over `$motion.standard` on `$ease.standard` slide it
// to every new box (a new selection, a resize, a re-layout: it never jumps).
// The first paint, reduced motion and a swipe's drag (FEED-200: the finger
// carries it towards the neighbour) = no transition. While placed, the list
// carries `data-xui-slide` and the base CSS strips the selected header's own
// fill, border and shadow (its text and icon colours stay its own).

import { swipeIndicator, swipeProgress, swipeStep } from "../swipe"
import type { IndicatorBox } from "../tab-indicator"
import type { TabSwipeDrag } from "./tabs-swipe"

const SLIDE = `var(--xui-motion-standard) var(--xui-ease-standard,ease)`
/** The indicator's transition while it slides (the `indicatorAt` tween). */
export const INDICATOR_TRANSITION = `transform ${SLIDE}, width ${SLIDE}, height ${SLIDE}`

/** A header's border box in its list's coordinates (the list is the
 *  indicator's offset parent); null = not laid out (a folded strip tab, a
 *  hidden list, no layout at all). */
export function headerBox(el: HTMLElement | null | undefined): IndicatorBox | null {
  if (!el || el.hasAttribute(`data-folded`)) return null
  const w = el.offsetWidth
  const h = el.offsetHeight
  if (!w && !h) return null
  return { x: el.offsetLeft, y: el.offsetTop, w, h }
}

/** The indicator's inline style at `box`; `animate` = slide there from the
 *  box it shows now, else jump (the first paint, reduced motion, a drag). */
export function indicatorStyle(box: IndicatorBox, animate: boolean): { transform: string; width: string; height: string; transition: string } {
  return { transform: `translate(${box.x}px, ${box.y}px)`, width: `${box.w}px`, height: `${box.h}px`, transition: animate ? INDICATOR_TRANSITION : `none` }
}

export interface SlidingIndicatorSource {
  /** Every header (the `tab`, a strip's `item`, a Segmented `item`) by its
   *  array index. */
  headers: () => readonly (HTMLElement | null | undefined)[]
  /** The selected header's array index; -1 = none (no indicator). */
  active: () => number
  /** A swipeable Tabs' live drag (null = at rest). */
  drag?: () => TabSwipeDrag | null
  rtl?: () => boolean
  /** The surface's reduced motion (the media query zeroes it in CSS too). */
  reduced: () => boolean
}

export interface SlidingIndicator {
  /** Re-measure and place (after every render: a new value, a reorder). */
  sync: () => void
  dispose: () => void
}

/**
 * Drive `indicator` inside `list`: `sync` after every render; a
 * ResizeObserver on the list and every header (a resize, a font load, a
 * sibling growing) and the fonts' load re-measure on their own.
 */
export function attachSlidingIndicator(list: HTMLElement, indicator: HTMLElement, src: SlidingIndicatorSource): SlidingIndicator {
  let shown: IndicatorBox | null = null
  let disposed = false
  const observed = new Set<Element>()
  const observer = typeof ResizeObserver === `undefined` ? null : new ResizeObserver(() => sync())
  observer?.observe(list)
  const observe = (heads: readonly (HTMLElement | null | undefined)[]) => {
    if (!observer) return
    const now = new Set(heads.filter((h): h is HTMLElement => Boolean(h)))
    for (const el of observed) {
      if (now.has(el as HTMLElement)) continue
      observer.unobserve(el)
      observed.delete(el)
    }
    for (const el of now) {
      if (observed.has(el)) continue
      observer.observe(el)
      observed.add(el)
    }
  }
  const sync = () => {
    if (disposed) return
    const heads = src.headers()
    observe(heads)
    const index = src.active()
    let box = index >= 0 ? headerBox(heads[index]) : null
    const drag = src.drag?.() ?? null
    if (box && drag) {
      const to = headerBox(heads[index + swipeStep(drag.offset, src.rtl?.() ?? false)])
      if (to) {
        const span = swipeIndicator({ x: box.x, w: box.w }, { x: to.x, w: to.w }, swipeProgress(drag.offset, drag.width))
        box = { ...box, x: span.x, w: span.w }
      }
    }
    if (!box) {
      shown = null
      if (indicator.hasAttribute(`data-xui-placed`)) indicator.removeAttribute(`data-xui-placed`)
      if (list.hasAttribute(`data-xui-slide`)) list.removeAttribute(`data-xui-slide`)
      return
    }
    if (shown && !drag && shown.x === box.x && shown.y === box.y && shown.w === box.w && shown.h === box.h) return
    const style = indicatorStyle(box, shown !== null && !drag && !src.reduced())
    indicator.style.transition = style.transition
    indicator.style.transform = style.transform
    indicator.style.width = style.width
    indicator.style.height = style.height
    shown = box
    if (!indicator.hasAttribute(`data-xui-placed`)) indicator.setAttribute(`data-xui-placed`, ``)
    if (!list.hasAttribute(`data-xui-slide`)) list.setAttribute(`data-xui-slide`, ``)
  }
  const fonts = typeof document !== `undefined` ? (document as Document & { fonts?: FontFaceSet }).fonts : undefined
  void fonts?.ready?.then(() => sync())
  sync()
  return {
    sync,
    dispose: () => {
      disposed = true
      observer?.disconnect()
      observed.clear()
    },
  }
}

/** The indicator's part attributes: the `indicator` part wearing the
 *  selected header's recipe class (`xui-Tabs-tab`, `xui-Tabs-item`,
 *  `xui-Segmented-item`) so every theme paints it like that header. Works on
 *  React's `className` and Solid's `class`. */
export function indicatorAttrs<T extends Record<string, unknown>>(attrs: T, component: string, header: string): T {
  const key = `className` in attrs ? `className` : `class`
  const cls = String(attrs[key] ?? ``)
  return { ...attrs, [key]: cls.replace(`xui-${component}-indicator`, `xui-${component}-${header} xui-${component}-indicator`), "aria-hidden": `true` }
}
