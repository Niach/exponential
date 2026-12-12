// FEED-131, the PRIMITIVE sets: `expectElementParity({ react, solid })`
// renders a React component and a Solid one (each alone, appended to
// <body>) and compares the WHOLE <body> (its attributes too: Radix writes
// `style="pointer-events: none"` / `data-scroll-locked`), `<script>`
// skipped, with the canonical rules of src/test/serialize.ts; portals and
// body attributes are cleaned up after each side. Its own module (#EXP-2167):
// the primitive files never load the React SURFACE renderer that
// src/test/parity.ts loads at collection.

import { expect } from "vitest"
import { act as reactAct, createElement, type ReactElement } from "react"
import { act } from "./act"
import { createRoot } from "react-dom/client"
import type { JSX } from "solid-js"
import { render as renderSolid } from "solid-js/web"
import { serializeDom } from "./serialize"

export { serializeDom }

;(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true

export interface RenderedElement {
  /** The container the tree was rendered into (appended to <body>). */
  container: HTMLElement
  /** Unmounts, removes the container, every node added to <body> since the
   *  render (portals) and restores <body>'s attributes. */
  cleanup: () => void
}

const tick = () => new Promise<void>((r) => setTimeout(r, 0))

/** <body>'s state before a render, for a cleanup that also takes portals
 *  and body attributes (Radix's scroll lock, `pointer-events`) away. */
function bodySnapshot(): () => void {
  const children = new Set(Array.from(document.body.childNodes))
  const attrs = Array.from(document.body.attributes).map((a) => [a.name, a.value] as const)
  return () => {
    for (const n of Array.from(document.body.childNodes)) if (!children.has(n)) n.remove()
    for (const a of Array.from(document.body.attributes)) document.body.removeAttribute(a.name)
    for (const [k, v] of attrs) document.body.setAttribute(k, v)
  }
}

/** A React COMPONENT (hooks allowed: `defaultOpen` state) rendered into a
 *  fresh `<div>` on <body>; resolves after `act` + a tick. */
export async function renderReactElement(component: () => ReactElement): Promise<RenderedElement> {
  const restore = bodySnapshot()
  const container = document.createElement(`div`)
  document.body.appendChild(container)
  const r = createRoot(container)
  await act(async () => {
    r.render(createElement(component))
    await tick()
  })
  return {
    container,
    cleanup: () => {
      reactAct(() => r.unmount())
      container.remove()
      restore()
    },
  }
}

/** A Solid tree rendered into a fresh `<div>` on <body>; resolves after a tick. */
export async function renderSolidElement(fn: () => JSX.Element): Promise<RenderedElement> {
  const restore = bodySnapshot()
  const container = document.createElement(`div`)
  document.body.appendChild(container)
  const dispose = renderSolid(fn, container)
  await tick()
  return {
    container,
    cleanup: () => {
      dispose()
      container.remove()
      restore()
    },
  }
}

/** The whole <body> (attributes included, `<script>` skipped) canonical. */
export const serializeBody = (): string => serializeDom(document.body)

/** Both sides' canonical <body>, each rendered ALONE (React first). */
export async function renderElementsBoth(c: { react: () => ReactElement; solid: () => JSX.Element }): Promise<{ react: string; solid: string }> {
  const r = await renderReactElement(c.react)
  let react: string
  try {
    react = serializeBody()
  } finally {
    r.cleanup()
  }
  const s = await renderSolidElement(c.solid)
  try {
    return { react, solid: serializeBody() }
  } finally {
    s.cleanup()
  }
}

/** THE primitive parity assertion: Solid's <body> equals React's. */
export async function expectElementParity(c: { react: () => ReactElement; solid: () => JSX.Element }): Promise<void> {
  const { react, solid } = await renderElementsBoth(c)
  expect(solid).toBe(react)
}
