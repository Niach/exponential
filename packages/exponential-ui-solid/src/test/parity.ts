// FEED-128: THE DOM-parity pattern. One nested tree, rendered by the React
// renderer (`@exponential_app/eui-react`, a dev dependency for tests only) and
// by this one, both in jsdom; the surface roots serialised canonically
// (src/test/serialize.ts). Every native port adds a case with
// `expectDomParity` (src/parity.test.ts). The primitive sets' whole-body
// parity lives in src/test/element-parity.ts.
//
// No JSX here: React elements come from `createElement`, Solid's from
// `createComponent`, so one file serves both runtimes.
//
// #EXP-2167: the React renderer loads HERE, at module evaluation (top-level
// await), so a test file pays it while vitest COLLECTS it. Loaded lazily
// inside the first render it cost that file's first test 3–4 s of its 5 s
// budget on an idle machine (the whole React renderer transformed cold);
// under load the first test timed out, its abandoned render overlapped the
// next tests' `act()` (React does not support overlapping act scopes) and
// every later React side of the file rendered nothing.

import { expect } from "vitest"
import { act as reactAct, createElement, type FunctionComponent } from "react"
import { act } from "./act"
import { createRoot } from "react-dom/client"
import { createComponent } from "solid-js"
import { render as renderSolid } from "solid-js/web"
import { CORE_CATALOG_ID, reduceNested } from "@exponential_app/eui"
import type { NestedNode } from "@exponential_app/eui"
import { ExponentialSurface as SolidSurface } from "../surface"
import type { HostPlugin as SolidHostPlugin } from "../host"
import { serializeDom } from "./serialize"

export { serializeDom }

;(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true

/** The React renderer, loaded by path at module evaluation: its `.tsx`
 *  sources are React JSX, which this package's typecheck (Solid JSX) must
 *  not compile. The host plugin is typed loosely for the same reason. */
// eslint-disable-next-line @typescript-eslint/no-explicit-any
export type ReactHostPlugin = Record<string, any>
const REACT_RENDERER = `@exponential_app/eui-react`
const ReactSurface = ((await import(/* @vite-ignore */ REACT_RENDERER)) as { ExponentialSurface: FunctionComponent<Record<string, unknown>> }).ExponentialSurface

/** #EXP-2167: both surfaces' `announce` writes the live region 30 ms after
 *  the event (src/surface.tsx, React's surface.tsx). Snapshotting before
 *  that was a race on the wall clock: under load one side had spoken
 *  ("Check the highlighted fields") and the other not yet. After an
 *  interaction each side waits the delay out (`await announced()`: a later timer of a longer
 *  delay fires after it), so both snapshots hold the announcement. */
const ANNOUNCE_DELAY_MS = 30
export const announced = () => new Promise((res) => setTimeout(res, ANNOUNCE_DELAY_MS + 1))

export interface ParityCase {
  tree: NestedNode
  data?: Record<string, unknown>
  theme?: string
  mode?: `light` | `dark`
  width?: number | string
  direction?: `ltr` | `rtl`
  locale?: string
  states?: readonly string[]
  /** #EXP-1781: the host's FORCED states (both sides). */
  forcedStates?: Readonly<Record<string, readonly string[]>>
  /** The surface id (both sides; default `parity`). */
  id?: string
  reactHost?: ReactHostPlugin
  solidHost?: SolidHostPlugin
  /** Run on each side's container after the render (React's inside `act`):
   *  an event a jsdom never fires by itself, e.g. an `<img>` `load`. */
  settle?: (container: Element) => void
}



/** The case reduced once (both renderers paint the SAME normalized tree). */
function reduced(c: ParityCase) {
  return reduceNested(c.tree, { catalogId: CORE_CATALOG_ID })
}

/** React's surface root for the case. */
export async function renderReact(c: ParityCase): Promise<{ root: Element; cleanup: () => void }> {
  const { root, templates } = reduced(c)
  const container = document.createElement(`div`)
  document.body.appendChild(container)
  const r = createRoot(container)
  await act(async () => {
    r.render(createElement(ReactSurface, { id: c.id ?? `parity`, root, templates, data: c.data, theme: c.theme ?? `neutral`, mode: c.mode ?? `light`, width: c.width, direction: c.direction, locale: c.locale, states: c.states, forcedStates: c.forcedStates, host: c.reactHost }))
  })
  if (c.settle) await act(async () => c.settle!(container))
  return {
    root: container.querySelector(`.xui-surface`)!,
    cleanup: () => {
      reactAct(() => r.unmount())
      container.remove()
    },
  }
}

/** Solid's surface root for the case. */
export async function renderSolidSurface(c: ParityCase): Promise<{ root: Element; cleanup: () => void }> {
  const { root, templates } = reduced(c)
  const container = document.createElement(`div`)
  document.body.appendChild(container)
  const dispose = renderSolid(() => createComponent(SolidSurface, { id: c.id ?? `parity`, root, templates, data: c.data, theme: c.theme ?? `neutral`, mode: c.mode ?? `light`, width: c.width, direction: c.direction, locale: c.locale, states: c.states, forcedStates: c.forcedStates, host: c.solidHost }), container)
  await Promise.resolve()
  if (c.settle) {
    c.settle(container)
    await Promise.resolve()
  }
  return {
    root: container.querySelector(`.xui-surface`)!,
    cleanup: () => {
      dispose()
      container.remove()
    },
  }
}

/** Both renderers' canonical DOM for the case. */
export async function renderBoth(c: ParityCase): Promise<{ react: string; solid: string }> {
  const r = await renderReact(c)
  const s = await renderSolidSurface(c)
  try {
    return { react: serializeDom(r.root), solid: serializeDom(s.root) }
  } finally {
    r.cleanup()
    s.cleanup()
  }
}

/** THE parity assertion: the Solid surface's DOM equals React's. */
export async function expectDomParity(c: ParityCase): Promise<void> {
  const { react, solid } = await renderBoth(c)
  expect(solid).toBe(react)
}
