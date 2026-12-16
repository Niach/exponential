// VAPP-87: the BROWSER HARNESS — one page, picked by query string, that the
// headless-Chromium suites (`browser/*.test.ts`) and the screenshot script
// drive, and `bun run --filter @exponential_app/eui-react dev:harness` serves
// for a human:
//   ?view=kitchen-sink&theme=<id>&mode=light|dark&width=<px>&rtl=1&echo=150
//   ?view=geometry&case=900|390|900-rtl|390-rtl        (fixed fake measure)
//   ?view=overlay&case=<n>                              (overlay-geometry.json)
//   ?view=inset&case=<n>&searchable=1                   (#EXP-1629: its `inset` cases, a pill Select)
//   ?view=hosted                                        (VAPP-281: popups hosted outside a panel surface)
//   ?view=catalog                                        (every fixture case)
//   ?view=conditions&case=<n>&ctx=<n>                    (style-conditions.json)
//   ?view=tree&tree=<json>&data=<json>&width=&height=&viewportHeight=&locale=&dir=&chips=1  (any tree)
//     &gen=<key>:<n>  adds data[key] = n rows {id: "r<i>", title: "Item <i>"} (long lists without a long URL)
//   ?view=controls&theme=<id>                            (control-geometry.json, VAPP-91 conformance)
//   ?view=specimen&id=<id>&theme=<id>&mode=&width=&rtl=1 (one specimens.json entry, VAPP-93)
//   ?view=primitives&id=<id>&theme=<id>&mode=&width=   (one primitive-specimens.json entry, FEED-131: harness/primitives/)
//   ?view=mount                                          (__xuiMount / __xuiVList: the round-2 conformance suites)
//   ?view=bench-suite&scenario=<id>                      (VAPP-105: one scenario of @exponential_app/eui-bench; __xuiBenchSuite drives it)
// No app code: the SDK, its fixtures and a stub host with a 150 ms echo.

import { StrictMode, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react"
import { flushSync } from "react-dom"
import { createRoot } from "react-dom/client"
import { CORE_CATALOG_ID, reduceNested, reduceSurface, BUILTIN_THEME_IDS, THEME_SCHEMA_ID, componentDef } from "@exponential_app/eui"
// VAPP-106: the runtime catalog ships without the components' examples; the
// controls view paints each control from its example, so attach them here.
import { describeCatalog } from "@exponential_app/eui/prompt"
import type { FlatComponent, NestedNode, UiNode } from "@exponential_app/eui"
import { readPresence, setPointer, type PresenceScenario, type PresencePainted } from "@exponential_app/eui/web"
import benchFixture from "@exponential_app/eui/fixtures/bench-list.json"
import kitchenSink from "@exponential_app/eui/fixtures/kitchen-sink.json"
import geometry from "@exponential_app/eui/fixtures/layout-geometry.json"
import overlays from "@exponential_app/eui/fixtures/overlay-geometry.json"
import components from "@exponential_app/eui/fixtures/catalog-components.json"
import conditions from "@exponential_app/eui/fixtures/style-conditions.json"
import sinkData from "../fixtures/kitchen-sink.data.json"
import controlGeometry from "@exponential_app/eui/fixtures/control-geometry.json"
import specimens from "@exponential_app/eui/fixtures/specimens.json"
import benchManifest from "@exponential_app/eui-bench/scenarios/manifest.json"
import benchColdStart from "@exponential_app/eui-bench/scenarios/cold-start.json"
import benchCardGrid from "@exponential_app/eui-bench/scenarios/card-grid.json"
import benchList100k from "@exponential_app/eui-bench/scenarios/list-100k.json"
import benchStreaming from "@exponential_app/eui-bench/scenarios/streaming.json"
import benchThemeSwitch from "@exponential_app/eui-bench/scenarios/theme-switch.json"
import benchResize from "@exponential_app/eui-bench/scenarios/resize.json"
import benchDeepNesting from "@exponential_app/eui-bench/scenarios/deep-nesting.json"
import benchTemplate10k from "@exponential_app/eui-bench/scenarios/template-10k.json"
import benchOverlay from "@exponential_app/eui-bench/scenarios/overlay.json"
import benchTable1k from "@exponential_app/eui-bench/scenarios/table-1k.json"
import benchMarkdownLong from "@exponential_app/eui-bench/scenarios/markdown-long.json"
import benchMarkdownStream from "@exponential_app/eui-bench/scenarios/markdown-stream.json"
import { BASE_CSS, ExponentialSurface, WindowedList, useSurface } from "../src/index"
import type { HostPlugin, SurfaceHandle, SurfaceInputEvent, WindowedListHandle } from "../src/index"
import { harnessIcons } from "./icons"
import { mountPrimitives } from "./primitives/mount"

const params = new URLSearchParams(location.search)
const view = params.get(`view`) ?? `kitchen-sink`
const themeId = params.get(`theme`) ?? `exponential`
const mode = (params.get(`mode`) ?? `dark`) as `light` | `dark`
const rtl = params.get(`rtl`) === `1`
const width = params.get(`width`) ? Number(params.get(`width`)) : undefined
const echoMs = params.get(`echo`) ? Number(params.get(`echo`)) : 150

declare global {
  interface Window {
    __xuiFrames?: (rootId?: string) => { id: string; x: number; y: number; w: number; h: number }[]
    __xuiLog: unknown[]
    __xuiOverlay?: () => { x: number; y: number; w: number; h: number; side: string; anchor?: { x: number; y: number; width: number; height: number } } | null
    __xuiData?: () => unknown
    __xuiControls?: () => Record<string, Record<string, number> | null>
    __xuiBench?: { firstPaintMs?: number; handle: () => SurfaceHandle | null; flush: (fn: () => void) => void }
    __xuiHandle?: () => SurfaceHandle | null
    __xuiMount?: (tree: NestedNode, options?: MountOptions) => Promise<void>
    __xuiBenchSuite?: BenchSuiteApi
    __xuiVList?: (c: VListCase) => Promise<VListProbe>
    /** Round 4 motion: one animations.json `presence` scenario, painted after every step. */
    __xuiPresence?: (c: PresenceScenario) => Promise<PresencePainted[][]>
  }
}
window.__xuiLog = []

/** Every painted node's box relative to the root node's (the core's frames). */
window.__xuiFrames = (rootId = `root`) => {
  const origin = document.querySelector<HTMLElement>(`[data-xui-id="${rootId}"]`)
  if (!origin) return []
  const o = origin.getBoundingClientRect()
  return Array.from(document.querySelectorAll<HTMLElement>(`[data-xui-id]`)).map((el) => {
    const r = el.getBoundingClientRect()
    return { id: el.dataset.xuiId!, x: r.left - o.left, y: r.top - o.top, w: r.width, h: r.height }
  })
}

function KitchenSink() {
  const { $comment: _c, ...data } = sinkData as Record<string, unknown>
  const surface = useSurface({ surfaceId: `ks`, initial: kitchenSink as unknown as NestedNode, data })
  window.__xuiData = () => surface.data
  const [host, setHost] = useState(``)
  const plugin = useMemo<HostPlugin>(
    () => ({
      icons: harnessIcons,
      onAction: (e) => {
        window.__xuiLog.push({ action: e.name, event: e.event, componentId: e.componentId, context: e.context, payload: e.payload })
        return new Promise((r) => setTimeout(r, echoMs))
      },
      onInput: (e: SurfaceInputEvent) => {
        window.__xuiLog.push({ input: e.name, value: e.value, revision: e.revision, kind: e.kind })
        // The simulated host: echoes the value into the data model after one
        // round trip, then acknowledges the revision.
        return new Promise<void>((resolve) =>
          setTimeout(() => {
            if (e.path) surface.setData(e.path, e.value)
            setHost(String(e.value ?? ``))
            resolve()
          }, echoMs)
        )
      },
    }),
    [surface]
  )
  return (
    <div style={{ display: `flex`, flexDirection: `column`, gap: 8, alignItems: `flex-start` }}>
      <ExponentialSurface id="ks" surface={surface} host={plugin} theme={themeId} mode={mode} direction={rtl ? `rtl` : `ltr`} width={width ?? `100%`} locale={params.get(`locale`) ?? undefined} />
      <div id="host-echo" data-testid="host-echo" style={{ font: `12px ui-monospace, monospace`, opacity: 0.7, padding: 8 }}>
        host: {host}
      </div>
    </div>
  )
}

function Geometry() {
  const c = (geometry.cases as Record<string, { width: number; direction: `ltr` | `rtl` }>)[params.get(`case`) ?? `900`]
  const { root } = reduceNested(geometry.surface as unknown as NestedNode, { catalogId: CORE_CATALOG_ID })
  // The case's direction overrides the root's `direction` (the core copies
  // the root's direction onto every node; the spike flipped it the same way).
  root.style = { ...(root.style ?? {}), direction: c.direction }
  const measures = geometry.measures as Record<string, { w: number; h: number }>
  return <ExponentialSurface id="geo" root={root} theme="neutral" mode="light" width={c.width} direction={c.direction} measure={(node: UiNode) => measures[node.id] ?? null} />
}

/** #EXP-2460 (overlay-geometry.json `sheet`): an open press Menu, a bottom
 *  sheet on a phone viewport, the anchored popup elsewhere. */
function Sheet() {
  const tree: NestedNode = {
    id: `root`,
    component: `Box`,
    style: { padding: 24 },
    children: [{ id: `m`, component: `Menu`, props: { open: true, items: [{ label: `Open session`, value: `open` }, { label: `Stop waiting`, value: `stop`, destructive: true }] }, children: [{ id: `t`, component: `Button`, props: { label: `More` } }] }],
  }
  const { root } = reduceNested(tree, { catalogId: CORE_CATALOG_ID })
  return <ExponentialSurface id="sheet" root={root} theme={themeId} mode={mode} />
}

function Overlay() {
  const i = Number(params.get(`case`) ?? 0)
  const c = (overlays.cases as { anchor: { x: number; y: number; width: number; height: number }; size: { width: number; height: number }; viewport: { width: number; height: number }; side: string; align?: string; byId?: boolean; matchAnchorWidth?: boolean; contentWidth?: number }[])[i]
  const tree: NestedNode = {
    id: `root`,
    component: `Box`,
    style: { position: `relative`, width: c.viewport.width, height: c.viewport.height, overflow: `hidden` },
    // VAPP-276: `align` along the side; `byId` = no trigger, the Popover
    // names a SIBLING box in `anchor`.
    children: c.byId
      ? [
          { id: `anchor`, component: `Box`, style: { position: `absolute`, left: c.anchor.x, top: c.anchor.y, width: c.anchor.width, height: c.anchor.height, backgroundColor: `$color.primary` } },
          { id: `pop`, component: `Popover`, props: { open: true, side: c.side, align: c.align ?? `center`, anchor: `anchor`, ...(c.matchAnchorWidth ? { matchAnchorWidth: true } : {}) }, children: [{ id: `content`, component: `Box`, style: { width: c.contentWidth ?? c.size.width, height: c.size.height, backgroundColor: `$color.success` } }] },
        ]
      : [
          {
            id: `pop`,
            component: `Popover`,
            props: { open: true, side: c.side, align: c.align ?? `center`, ...(c.matchAnchorWidth ? { matchAnchorWidth: true } : {}) },
            style: { position: `absolute`, left: c.anchor.x, top: c.anchor.y, width: c.anchor.width, height: c.anchor.height },
            slots: { trigger: { id: `anchor`, component: `Box`, style: { width: c.anchor.width, height: c.anchor.height, backgroundColor: `$color.primary` } } },
            children: [{ id: `content`, component: `Box`, style: { width: c.contentWidth ?? c.size.width, height: c.size.height, backgroundColor: `$color.success` } }],
          },
        ],
  }
  const { root } = reduceNested(tree, { catalogId: CORE_CATALOG_ID })
  window.__xuiOverlay = () => {
    const el = document.querySelector<HTMLElement>(`[data-xui-overlay="Popover"]`)
    if (!el) return null
    const r = el.getBoundingClientRect()
    return { x: r.left, y: r.top, w: r.width, h: r.height, side: el.dataset.side ?? `` }
  }
  return <ExponentialSurface id="ov" root={root} theme="neutral" mode="light" width={c.viewport.width} />
}

function Inset() {
  // #EXP-1629: one overlay-geometry.json `inset` case: a pill Select at the
  // case's anchor (`searchable=1` = the popover path); the suite opens it.
  const c = (overlays.inset as { anchor: { x: number; y: number }; viewport: { width: number; height: number }; align: string }[])[Number(params.get(`case`) ?? 0)]
  const options = Array.from({ length: 6 }, (_, i) => ({ value: `o${i}`, label: `Option ${i}` }))
  const tree: NestedNode = {
    id: `root`,
    component: `Box`,
    style: { position: `relative`, width: c.viewport.width, height: c.viewport.height, overflow: `hidden` },
    children: [{ id: `wrap`, component: `Box`, style: { position: `absolute`, left: c.anchor.x, top: c.anchor.y }, children: [{ id: `pill`, component: `Select`, props: { label: `Pick`, triggerVariant: `pill`, align: c.align, searchable: params.get(`searchable`) === `1`, options, value: `o0` } }] }],
  }
  const { root } = reduceNested(tree, { catalogId: CORE_CATALOG_ID })
  window.__xuiOverlay = () => {
    const el = document.querySelector<HTMLElement>(`[data-xui-overlay="Select"]`)
    const t = document.querySelector<HTMLElement>(`#pill [aria-expanded="true"], [aria-expanded="true"]`)
    if (!el || !t) return null
    const r = el.getBoundingClientRect()
    const a = t.getBoundingClientRect()
    return { x: r.left, y: r.top, w: r.width, h: r.height, side: el.dataset.side ?? ``, anchor: { x: a.left, y: a.top, width: a.width, height: a.height } }
  }
  return <ExponentialSurface id="ov" root={root} theme="neutral" mode="light" width={c.viewport.width} />
}

function Catalog() {
  // EXP-1702: `?shard=k/n` paints every n-th case from the k-th. Every surface
  // carries its own <style>s, so one page of every case recalcs styles
  // quadratically (~16 s on a dev box, past 30 s on a hosted runner).
  const [k, n] = (params.get(`shard`) ?? `0/1`).split(`/`).map(Number)
  const cases = (components as { cases: { name: string; node: NestedNode }[] }).cases.filter((_, i) => i % n === k)
  return (
    <div style={{ display: `grid`, gap: 16, gridTemplateColumns: `repeat(auto-fill, minmax(280px, 1fr))`, padding: 16 }}>
      {cases.map((c) => {
        // A toast stays (duration 0) so a slow page still finds it painted.
        const node = c.node.component === `Toast` ? { ...c.node, props: { ...c.node.props, duration: 0 } } : c.node
        const { root, templates } = reduceNested(node as NestedNode, { catalogId: CORE_CATALOG_ID })
        return (
          <div key={c.name} style={{ display: `flex`, flexDirection: `column`, gap: 6 }}>
            <div style={{ font: `11px ui-monospace, monospace`, opacity: 0.6 }}>{c.name}</div>
            <ExponentialSurface id={c.name.replace(/[^a-z0-9]/gi, `-`)} root={root} templates={templates} theme={themeId} mode={mode} host={{ icons: harnessIcons }} />
          </div>
        )
      })}
    </div>
  )
}

/** One style-conditions.json case × context: a Box wearing the case's style
 *  on a surface of the context's size (the theme's breakpoints overridden
 *  when the context names its own), its states forced. */
function Conditions() {
  type Ctx = { width: number; height?: number; states?: string[]; breakpoints?: Record<string, number>; formFactor?: `phone` | `wide`; containerWidth?: number }
  const c = (conditions.cases as { style: Record<string, unknown>; contexts: Ctx[] }[])[Number(params.get(`case`) ?? 0)]
  const ctx = c.contexts[Number(params.get(`ctx`) ?? 0)]
  const theme = ctx.breakpoints ? { $schema: THEME_SCHEMA_ID, id: `bp`, name: `Breakpoints`, extends: `neutral`, tokens: { breakpoint: ctx.breakpoints } } : `neutral`
  const node = { id: `n`, component: `Box`, style: { ...c.style, width: 40, height: 40 } }
  // Round 8: an `@container` case puts the node in a parent box of the
  // context's `containerWidth`; without one the parent is not laid out
  // (`display: none`: a container query never matches).
  const contained = Object.keys(c.style).some((k) => k.startsWith(`@container`))
  const tree = contained ? { id: `p`, component: `Box`, style: ctx.containerWidth === undefined ? { display: `none` } : { width: ctx.containerWidth }, children: [node] } : node
  const { root } = reduceNested(tree as unknown as NestedNode, { catalogId: CORE_CATALOG_ID, validate: false })
  // No context height = no height at all (a content-sized root is not a
  // viewport), so height conditions do not match, as in the core.
  return <ExponentialSurface id="cond" root={root} theme={theme as never} mode="light" width={ctx.width} viewportHeight={ctx.height} style={ctx.height === undefined ? undefined : { height: ctx.height }} states={ctx.states?.map((s) => s)} formFactor={ctx.formFactor} />
}

/** `&chips=1` (#EXP-1882): every `#ABC-1` in a Markdown is an issue chip,
 *  every `#LONG-1` one wider than a phone's line. */
const HARNESS_CHIPS: Record<string, string> = { "#ABC-1": `ABC-1 Fix login`, "#LONG-1": `LONG-1 Agents narrate issue identifiers in their replies and the chips wrap` }

function harnessChips(text: string) {
  const parts = text.split(/(#ABC-1|#LONG-1)/)
  if (parts.length === 1) return null
  return parts.filter(Boolean).map((t) => (HARNESS_CHIPS[t] ? { text: t, href: `https://app.example/i/${t.slice(1)}`, chip: { kind: `issue` as const, label: HARNESS_CHIPS[t], icon: `ui-issue` } } : { text: t }))
}

/** #VAPP-330: `outcome=<FunctionOutcome JSON>` answers every host function
 *  call with it after `echo` ms (round4 closeOnSubmit's rollback). */
function outcomeHost(): Pick<HostPlugin, `onFunctionCall`> {
  const raw = params.get(`outcome`)
  if (!raw) return {}
  return { onFunctionCall: (call) => (window.__xuiLog.push({ call: call.name, args: call.args }), new Promise((r) => setTimeout(() => r(JSON.parse(raw)), echoMs))) }
}

/** Any nested tree from the query (keyboard + overlay suites). */
function Tree() {
  const nested = JSON.parse(params.get(`tree`) ?? `{}`) as NestedNode
  const data = JSON.parse(params.get(`data`) ?? `{}`) as Record<string, unknown>
  const gen = params.get(`gen`)?.split(`:`)
  if (gen?.length === 2) data[gen[0]] = Array.from({ length: Number(gen[1]) }, (_, i) => ({ id: `r${i}`, title: `Item ${i}` }))
  const surface = useSurface({ surfaceId: `tree`, initial: nested, data })
  window.__xuiData = () => surface.data
  const plugin = useMemo<HostPlugin>(() => ({ icons: harnessIcons, onAction: (e) => void window.__xuiLog.push({ action: e.name, event: e.event, componentId: e.componentId, context: e.context }), ...(params.get(`chips`) === `1` ? { textLinks: harnessChips } : {}), ...outcomeHost() }), [])
  const h = params.get(`height`)
  const vh = params.get(`viewportHeight`)
  const dir = params.get(`dir`)
  return (
    <ExponentialSurface
      id="tree"
      surface={surface}
      host={plugin}
      theme={themeId}
      mode={mode}
      width={width ?? `100%`}
      locale={params.get(`locale`) ?? undefined}
      direction={dir === `rtl` || dir === `ltr` ? dir : undefined}
      viewportHeight={vh ? Number(vh) : undefined}
      style={h ? { height: Number(h) } : undefined}
    />
  )
}

/** VAPP-91 conformance: every control-geometry case of one theme, each its
 *  own surface; `__xuiControls()` reads the sizing part's box per case. */
function Controls() {
  type Entry = { part: string; cases: Record<string, { props: Record<string, unknown> }> }
  const byComponent = (controlGeometry.themes as unknown as Record<string, Record<string, Entry>>)[themeId] ?? {}
  const all = Object.entries(byComponent).flatMap(([component, entry]) => Object.entries(entry.cases).map(([name, c]) => ({ key: `${component} ${name}`, component, part: entry.part, props: c.props })))
  window.__xuiControls = () => {
    const out: Record<string, Record<string, number> | null> = {}
    for (const c of all) {
      const box = document.querySelector<HTMLElement>(`[data-case="${c.key}"]`)
      const el = box?.querySelector<HTMLElement>(`.xui-${c.component}-${c.part}:not(.xui-${c.component}-indicator)`)
      if (!el) {
        out[c.key] = null
        continue
      }
      const r = el.getBoundingClientRect()
      const cs = getComputedStyle(el)
      const px = (v: string) => parseFloat(v) || 0
      out[c.key] = {
        width: r.width,
        height: r.height,
        minHeight: px(cs.minHeight),
        paddingHorizontal: px(cs.paddingLeft),
        paddingVertical: px(cs.paddingTop),
        gap: px(cs.columnGap),
        borderWidth: px(cs.borderLeftWidth),
        borderRadius: Math.min(px(cs.borderTopLeftRadius), 9999),
      }
    }
    return out
  }
  return (
    <div style={{ display: `flex`, flexWrap: `wrap`, gap: 16, padding: 16, alignItems: `flex-start` }}>
      {all.map((c) => {
        const example = (describeCatalog().components[c.component]?.example ?? componentDef(c.component)?.example ?? {}) as Record<string, unknown>
        const { root, templates } = reduceNested({ id: `root`, component: c.component, props: { ...example, ...c.props } }, { catalogId: CORE_CATALOG_ID })
        return (
          <div key={c.key} data-case={c.key} style={{ width: 360 }}>
            <ExponentialSurface id={c.key.replace(/[^a-z0-9]/gi, `-`)} root={root} templates={templates} theme={themeId} mode="light" host={{ icons: harnessIcons }} />
          </div>
        )
      })}
    </div>
  )
}

/** VAPP-93: one specimens.json entry alone (the per-component docs shot). */
function Specimen() {
  const id = params.get(`id`) ?? ``
  const entry = (specimens as unknown as { specimens: { id: string; node: NestedNode; states?: Record<string, string[]> }[] }).specimens.find((s) => s.id === id)
  const surface = useSurface({ surfaceId: id || `specimen`, catalogId: CORE_CATALOG_ID, initial: entry?.node ?? { id: `root`, component: `Box` } })
  const plugin = useMemo<HostPlugin>(
    () => ({
      icons: harnessIcons,
      onAction: (e) => {
        window.__xuiLog.push({ action: e.name, event: e.event, componentId: e.componentId, context: e.context, payload: e.payload })
        return new Promise((r) => setTimeout(r, echoMs))
      },
      onInput: (e: SurfaceInputEvent) => {
        window.__xuiLog.push({ input: e.name, value: e.value, revision: e.revision, kind: e.kind })
        return new Promise<void>((resolve) =>
          setTimeout(() => {
            if (e.path) surface.setData(e.path, e.value)
            resolve()
          }, echoMs)
        )
      },
    }),
    [surface]
  )
  if (!entry) return <div>unknown specimen {id}</div>
  return (
    <div data-testid="exponential-ui-specimen" data-specimen={id}>
      {/* #EXP-1781: the entry's state rows paint their forced hover/pressed/focus. */}
      <ExponentialSurface id="specimen" surface={surface} host={plugin} theme={themeId} mode={mode} direction={rtl ? `rtl` : `ltr`} width={width ?? `100%`} forcedStates={entry?.states} />
    </div>
  )
}

/** Round 2: the 100,000-row list bench (fixtures/bench-list.json): the
 *  surface built from the fixture's components, rows generated; the first
 *  paint = reduce + bind + layout + paint of the first window (to the frame
 *  after the commit). scripts/bench-list.ts drives the scroll steps. */
function Bench() {
  const handle = useRef<SurfaceHandle>(null)
  const t0 = useRef(performance.now())
  const { root, templates, data } = useMemo(() => {
    const spec = benchFixture.rows
    const rows = Array.from({ length: spec.count }, (_, i) => ({ id: `r${i}`, title: `Row ${i}`, meta: String(i % 97) }))
    const r = reduceSurface(benchFixture.components as unknown as FlatComponent[], { catalogId: benchFixture.catalogId })
    return { root: r.root, templates: r.templates, data: { rows } }
  }, [])
  useEffect(() => {
    requestAnimationFrame(() => {
      window.__xuiBench = { firstPaintMs: performance.now() - t0.current, handle: () => handle.current, flush: (fn) => flushSync(fn) }
    })
  }, [])
  return <ExponentialSurface id="bench" root={root} templates={templates} data={data} theme={benchFixture.theme} mode="light" width={benchFixture.viewport.width} handleRef={handle} />
}

/** Round 2: the browser checks' surface (browser/round2.test.ts): a
 *  Resizable, a bounded sectioned List with sticky headers, a horizontal
 *  windowed List, animated / blurred / sticky boxes, overlays in a column. */
function Round2() {
  const handle = useRef<SurfaceHandle>(null)
  window.__xuiHandle = () => handle.current
  const days = [`Today`, `Yesterday`, `Earlier`]
  const data = useMemo(() => ({ sizes: [30, 70], items: Array.from({ length: 120 }, (_, i) => ({ id: `i${i}`, day: days[Math.min(2, Math.floor(i / 40))], title: `Item ${i}` })), chips: Array.from({ length: 300 }, (_, i) => ({ id: `c${i}`, label: `Chip ${i}` })) }), [])
  const r = useMemo(
    () =>
      reduceNested(
        {
          id: `root`,
          component: `Box`,
          style: { display: `flex`, flexDirection: `column`, gap: 16, padding: 16 },
          children: [
            { id: `rz`, component: `Resizable`, props: { sizes: { "@path": `/sizes` }, panels: [{ min: 20 }, {}], handle: true }, style: { height: 120 }, children: [{ id: `rz-a`, component: `Text`, props: { text: `A` } }, { id: `rz-b`, component: `Text`, props: { text: `B` } }] },
            { id: `sec`, component: `List`, props: { sectionBy: `day`, stickyHeaders: true, divided: true }, style: { height: 300 }, template: { component: `sec-row`, path: `/items`, key: `id` }, slots: { section: { id: `sec-head`, component: `Text`, props: { text: { "@path": `value` } } } }, children: [] },
            { id: `sec-row`, component: `Text`, props: { text: { "@path": `title` } }, style: { height: 40 } },
            { id: `hl`, component: `List`, props: { direction: `horizontal`, gap: `sm` }, style: { width: 358 }, template: { component: `hl-chip`, path: `/chips`, key: `id` }, children: [] },
            { id: `hl-chip`, component: `Text`, props: { text: { "@path": `label` } }, style: { width: 80 } },
            { id: `anim`, component: `Box`, style: { width: 40, height: 40, animation: `pulse`, backdropBlur: `$blur.md`, backgroundColor: `#ffffff80` } },
            { id: `col`, component: `Box`, style: { display: `flex`, flexDirection: `column` }, children: [{ id: `dr`, component: `Drawer`, props: { title: `Filters` }, slots: { trigger: { id: `dr-t`, component: `Button`, props: { label: `Filters` } } }, children: [] }] },
            { id: `vid`, component: `Video`, props: { src: `` } },
            { id: `ch`, component: `Chart`, props: { kind: `bar`, height: 180, title: `Runs`, categories: [`a`, `b`], series: [{ name: `x`, values: [1, 2] }, { name: `y`, values: [2, 1] }] } },
          ],
        } as unknown as NestedNode,
        { catalogId: CORE_CATALOG_ID }
      ),
    []
  )
  return <ExponentialSurface id="r2" root={r.root} templates={r.templates} data={data} theme="neutral" mode="light" width={390} direction={rtl ? `rtl` : `ltr`} handleRef={handle} host={{ icons: harnessIcons, onAction: (e) => void window.__xuiLog.push({ action: e.name, context: e.context }) }} />
}

/** `?view=mount` (browser/suites.test.ts, the round-2 suites through THIS
 *  renderer): `__xuiMount(tree, options)` paints any nested tree in a fresh
 *  surface (`__xuiHandle` = its handle); `__xuiVList(case)` mounts a bare
 *  `WindowedList` in a scroller of `viewport` px (a trailing pad keeps any
 *  `scroll` reachable) and returns its probe. */
interface MountOptions {
  data?: Record<string, unknown>
  width?: number
  dir?: `ltr` | `rtl`
  /** A built-in theme id (default neutral). */
  theme?: string
  /** `$control.hairline` override (a Resizable handle's thickness). */
  hairline?: number
  /** VAPP-200: a read-only surface. */
  readOnly?: boolean
  /** #EXP-2685: the host's forced states (browser/row-reveal.test.ts). */
  forced?: Record<string, string[]>
  /** #EDE-301 (focus-ring): the mode and contrast (default light, normal). */
  mode?: `light` | `dark`
  contrast?: `normal` | `high`
}
interface VListCase {
  extents: number[]
  gap: number
  viewport: number
  overscan?: number
  axis?: `vertical` | `horizontal`
  stickyRows?: number[]
}
interface VListProbe {
  /** Scroll the scroller to `at` and read the window back. */
  scroll: (at: number) => Promise<{ start: number; end: number; before: number; after: number; total: number; pinned: { row: number; offset: number } | null }>
  /** `scrollToIndex`, then the scroller's offset once the re-aims settle. */
  scrollToIndex: (index: number, align: `start` | `center` | `end` | `nearest`) => Promise<number>
}
const frames = (n = 2) => new Promise<void>((resolve) => {
  const step = (left: number) => (left <= 0 ? resolve() : requestAnimationFrame(() => step(left - 1)))
  step(n)
})
let mounted: ReturnType<typeof createRoot> | null = null
function remount(node: ReactNode): HTMLElement {
  mounted?.unmount()
  const host = document.getElementById(`mount`)!
  host.replaceChildren()
  const el = document.createElement(`div`)
  host.appendChild(el)
  mounted = createRoot(el)
  flushSync(() => mounted!.render(node))
  return el
}
/** Round 4 motion: neutral with 600 ms exits (`__xuiPresence`: timers far apart). */
const SLOW_EXITS = { $schema: THEME_SCHEMA_ID, id: `slow-exits`, name: `Slow exits`, extends: `neutral`, tokens: { motion: { standard: 600 } } } as never
function Mount() {
  useEffect(() => {
    window.__xuiMount = async (tree, options = {}) => {
      const { root, templates } = reduceNested(tree, { catalogId: CORE_CATALOG_ID })
      const handle: { current: SurfaceHandle | null } = { current: null }
      window.__xuiHandle = () => handle.current
      const base = options.theme ?? `neutral`
      const theme = options.hairline === undefined ? base : ({ $schema: THEME_SCHEMA_ID, id: `hairline`, name: `Hairline`, extends: base, tokens: { control: { hairline: options.hairline } } } as never)
      remount(<ExponentialSurface id="m" root={root} templates={templates} data={options.data} theme={theme} mode={options.mode ?? `light`} contrast={options.contrast ?? `normal`} width={options.width ?? `100%`} direction={options.dir} readOnly={options.readOnly} forcedStates={options.forced} handleRef={handle} host={{ icons: harnessIcons, onAction: (e) => void window.__xuiLog.push({ action: e.name, context: e.context }) }} />)
      await frames(3)
    }
    window.__xuiPresence = async (c) => {
      let update: ((s: { components: FlatComponent[]; data: Record<string, unknown> }) => void) | null = null
      function Presence() {
        const [s, set] = useState({ components: c.components, data: c.data })
        update = set
        const r = reduceSurface(s.components, { catalogId: CORE_CATALOG_ID })
        return <ExponentialSurface id="m" root={r.root} templates={r.templates} data={s.data} theme={SLOW_EXITS} mode="light" width={c.viewport?.width ?? 400} host={{ icons: harnessIcons }} />
      }
      const el = remount(<Presence />)
      await frames(3)
      let components = c.components
      let data = c.data
      const out: PresencePainted[][] = []
      for (const step of c.steps) {
        if (step.data) data = setPointer(data, step.data.path, step.data.value) as Record<string, unknown>
        if (step.components) components = step.components
        if (step.data || step.components) flushSync(() => update!({ components, data }))
        // Exits last 600 ms here (a slow theme): steps 250 ms apart start (and end) them well apart.
        if (step.data || step.components) await new Promise((r) => setTimeout(r, 250))
        // The painter ends an exit itself (its timer): wait it out.
        for (let k = 0; step.finishExit && k < 240 && readPresence(el, c.container).some((p) => p.id === step.finishExit); k++) await frames(1)
        await frames(2)
        out.push(readPresence(el, c.container, c.first))
      }
      return out
    }
    window.__xuiVList = async (c) => {
      const horizontal = c.axis === `horizontal`
      const main = horizontal ? `width` : `height`
      const cross = horizontal ? `height` : `width`
      const list: { current: WindowedListHandle | null } = { current: null }
      const estimate = (i: number) => c.extents[i]
      const el = remount(
        <div id="vl-scroller" style={{ [main]: c.viewport, [cross]: 200, overflow: `auto`, display: horizontal ? `flex` : `block` }}>
          <WindowedList ref={list} count={c.extents.length} itemKey={(i) => String(i)} estimatedItemHeight={estimate} overscan={c.overscan} axis={c.axis} gap={c.gap} stickyRows={c.stickyRows} renderItem={(i) => <div style={{ [main]: c.extents[i], [cross]: 20 }} />} />
          <div style={{ flex: `none`, [main]: c.viewport, [cross]: 1 }} />
        </div>
      )
      await frames(3)
      const scroller = el.querySelector<HTMLElement>(`#vl-scroller`)!
      const win = () => scroller.querySelector<HTMLElement>(`.xui-list-window`)!
      const pos = (item: HTMLElement) => (horizontal ? item.getBoundingClientRect().left - win().getBoundingClientRect().left : item.getBoundingClientRect().top - win().getBoundingClientRect().top)
      const offset = () => (horizontal ? scroller.scrollLeft : scroller.scrollTop)
      return {
        scroll: async (at) => {
          if (horizontal) scroller.scrollLeft = at
          else scroller.scrollTop = at
          await frames(3)
          const w = win()
          const start = Number(w.dataset.windowStart)
          const end = Number(w.dataset.windowEnd)
          const item = (i: number) => w.querySelector<HTMLElement>(`:scope > .xui-list-item[data-index="${i}"]`)!
          const painted = Number.parseFloat(w.style[main])
          const span = end > start ? { before: pos(item(start)), after: painted - (pos(item(end - 1)) + c.extents[end - 1]) } : { before: 0, after: painted }
          const pin = Array.from(w.querySelectorAll<HTMLElement>(`:scope > .xui-list-item`)).find((x) => x.style.zIndex === `1`)
          return { start, end, ...span, total: painted, pinned: pin ? { row: Number(pin.dataset.index), offset: pos(pin) } : null }
        },
        scrollToIndex: async (index, align) => {
          list.current!.scrollToIndex(index, align)
          await frames(8)
          return offset()
        },
      }
    }
  }, [])
  return (
    <>
      <style>{BASE_CSS}</style>
      <div id="mount" />
    </>
  )
}


/** VAPP-105: ONE scenario of the benchmark suite
 *  (packages/exponential-ui-bench/scenarios/<id>.json) mounted through
 *  `useSurface`, driven from outside by `window.__xuiBenchSuite`
 *  (runners/react.ts). Every mutation goes through React state inside
 *  `flush` (flushSync), so one "pass" = the DOM update flushed + a layout
 *  read, as scripts/bench-list.ts measures it. */
interface BenchSuiteApi {
  ready: boolean
  scenario: string
  firstPaintMs?: number
  /** cold-start: from the harness bundle's responseEnd to the first painted frame. */
  coldStartMs?: number
  flush: (fn: () => void) => void
  apply: (message: unknown) => void
  setData: (path: string, value: unknown) => void
  setTheme: (id: string) => void
  setMode: (mode: `light` | `dark`) => void
  setWidth: (px: number) => void
  scrollToIndex: (id: string, index: number, align?: `start` | `center` | `end` | `nearest`) => boolean
  /** Scroll the node's scroller by `by` px (its own box when it scrolls, else its first scrolling descendant) and fire `scroll`. */
  scroll: (id: string, by: number) => number
  /** A synchronous layout read on the surface root (ends a pass). */
  read: () => number
  nodes: () => number
  depth: () => number
  renderedItems: (selector: string) => number
  has: (selector: string) => boolean
}
type BenchScenario = {
  id: string
  theme: string
  mode: `light` | `dark`
  catalogId: string
  viewport: { width: number; height: number }
  surface: { nested: NestedNode } | { components: FlatComponent[] }
  data?: Record<string, unknown> | { generate: { path: string; count: number; item: Record<string, string> } }
  steps: Record<string, unknown>
}
const BENCH_SCENARIOS: Record<string, BenchScenario> = Object.fromEntries(
  [benchColdStart, benchCardGrid, benchList100k, benchStreaming, benchThemeSwitch, benchResize, benchDeepNesting, benchTemplate10k, benchOverlay, benchTable1k, benchMarkdownLong, benchMarkdownStream].map((s) => [s.id, s as unknown as BenchScenario])
)
/** src/scenarios.ts generateItems, ported: every field a string. */
function benchItems(spec: { count: number; item: Record<string, string> }): Record<string, string>[] {
  const fill = (template: string, i: number) => template.replace(/\{i % (\d+)\}/g, (_, n: string) => String(i % Number(n))).replace(/\{i\}/g, String(i))
  return Array.from({ length: spec.count }, (_, i) => Object.fromEntries(Object.entries(spec.item).map(([k, t]) => [k, fill(t, i)])))
}
function benchData(scenario: BenchScenario): Record<string, unknown> {
  const data = scenario.data
  if (!data) return {}
  if (`generate` in data && typeof data.generate === `object`) {
    const spec = (data as { generate: { path: string; count: number; item: Record<string, string> } }).generate
    return { [spec.path.replace(/^\//, ``)]: benchItems(spec) }
  }
  return data as Record<string, unknown>
}
function BenchSuite() {
  const id = params.get(`scenario`) ?? ``
  const scenario = BENCH_SCENARIOS[id]
  // VAPP-149: the generated rows are built BEFORE the surface's first
  // render starts the clock (firstPaintMs times the renderer, not benchItems).
  const initialData = useMemo(() => (scenario ? benchData(scenario) : {}), [scenario])
  if (!scenario) return <div>unknown scenario {id} (one of {benchManifest.scenarios.map((s) => s.id).join(`, `)})</div>
  return <BenchSuiteSurface scenario={scenario} initialData={initialData} />
}
function BenchSuiteSurface({ scenario, initialData }: { scenario: BenchScenario; initialData: Record<string, unknown> }) {
  const t0 = useRef(performance.now())
  const handle = useRef<SurfaceHandle>(null)
  const rootEl = useRef<HTMLDivElement>(null)
  const [theme, setTheme] = useState(scenario.theme)
  const [modeState, setMode] = useState<`light` | `dark`>(scenario.mode)
  const [surfaceWidth, setWidth] = useState(scenario.viewport.width)
  const surface = useSurface({ surfaceId: `bench`, catalogId: scenario.catalogId, initial: `nested` in scenario.surface ? scenario.surface.nested : undefined, data: initialData })
  // A flat surface (list-100k, streaming, template-10k, table-1k) arrives as
  // the updateComponents it would be streamed in; the layout effect's
  // setState re-renders synchronously before the first paint.
  useLayoutEffect(() => {
    if (`components` in scenario.surface) surface.apply({ version: `1.0`, updateComponents: { surfaceId: `bench`, components: scenario.surface.components } })
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])
  const plugin = useMemo<HostPlugin>(() => ({ icons: harnessIcons, onAction: (e) => void window.__xuiLog.push({ action: e.name, componentId: e.componentId }), ...(scenario.steps.markdownOptions ? { markdownOptions: scenario.steps.markdownOptions as HostPlugin[`markdownOptions`] } : {}) }), [])
  useEffect(() => {
    const surfaceEl = () => rootEl.current
    const nodeEl = (id: string) => surfaceEl()?.querySelector<HTMLElement>(`[data-xui-id="${CSS.escape(id)}"]`) ?? null
    const scrollerOf = (el: HTMLElement): HTMLElement => {
      if (el.scrollHeight > el.clientHeight + 1 && /auto|scroll/.test(getComputedStyle(el).overflowY)) return el
      for (const d of Array.from(el.querySelectorAll<HTMLElement>(`*`))) {
        if (d.scrollHeight > d.clientHeight + 1 && /auto|scroll/.test(getComputedStyle(d).overflowY)) return d
      }
      return el
    }
    const read = () => surfaceEl()?.getBoundingClientRect().height ?? 0
    const api: BenchSuiteApi = {
      ready: false,
      scenario: scenario.id,
      flush: (fn) => flushSync(fn),
      apply: (message) => surface.apply(message as Parameters<typeof surface.apply>[0]),
      setData: (path, value) => surface.setData(path, value),
      setTheme: (t) => setTheme(t),
      setMode: (m) => setMode(m),
      setWidth: (w) => setWidth(w),
      scrollToIndex: (id, index, align) => handle.current?.scrollToIndex(id, index, align) ?? false,
      scroll: (id, by) => {
        const el = nodeEl(id)
        if (!el) return -1
        const scroller = scrollerOf(el)
        scroller.scrollTop += by
        flushSync(() => scroller.dispatchEvent(new Event(`scroll`)))
        void (scroller.querySelector(`.xui-list-window`) ?? scroller).getBoundingClientRect()
        return scroller.scrollTop
      },
      read,
      nodes: () => surfaceEl()?.querySelectorAll(`[data-xui-id]`).length ?? 0,
      depth: () => {
        let max = 0
        for (const el of Array.from(surfaceEl()?.querySelectorAll<HTMLElement>(`[data-xui-id]`) ?? [])) {
          let d = 0
          for (let p: HTMLElement | null = el; p && p !== surfaceEl(); p = p.parentElement) if (p.hasAttribute(`data-xui-id`)) d++
          max = Math.max(max, d)
        }
        return max
      },
      renderedItems: (selector) => surfaceEl()?.querySelectorAll(selector).length ?? 0,
      has: (selector) => document.querySelector(selector) !== null,
    }
    window.__xuiBenchSuite = api
    requestAnimationFrame(() => {
      const now = performance.now()
      api.firstPaintMs = now - t0.current
      const bundle = performance.getEntriesByType(`resource`).find((e) => e.name.endsWith(`/dist/main.js`)) as PerformanceResourceTiming | undefined
      api.coldStartMs = now - (bundle?.responseEnd ?? 0)
      api.ready = true
    })
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])
  return (
    <div ref={rootEl} data-testid="bench-suite" data-scenario={scenario.id}>
      <ExponentialSurface id="bench" surface={surface} host={plugin} theme={theme} mode={modeState} width={surfaceWidth} viewportHeight={scenario.viewport.height} handleRef={handle} />
    </div>
  )
}

/** VAPP-281: a bottom-panel surface (800 x 44, outlined) whose start menu and
 *  calendar are HOSTED outside it: `host.popupHost` gives each a fixed box
 *  above the surface, placed at the anchor (side top; start / end edges). */
function Hosted() {
  // #EXP-2047 `?tick=1`: the clock goes 9:59 → 10:00 a moment after the
  // popups open (its button widens, its left edge moves): the calendar
  // hosted against it follows instead of closing.
  const [clock, setClock] = useState(params.get(`tick`) === `1` ? `9:59` : `12:00`)
  useEffect(() => {
    if (params.get(`tick`) !== `1`) return
    const t = setTimeout(() => setClock(`10:00`), 800)
    return () => clearTimeout(t)
  }, [])
  const tree = {
    id: `panel`,
    component: `Box`,
    style: { display: `flex`, flexDirection: `row`, justifyContent: `space-between`, alignItems: `center`, width: 800, height: 44, paddingHorizontal: 4, backgroundColor: `$color.card` },
    children: [
      { id: `start`, component: `Button`, props: { label: `Start`, variant: `ghost` } },
      { id: `clock`, component: `Button`, props: { label: clock, variant: `ghost` } },
      { id: `startMenu`, component: `Popover`, props: { anchor: `start`, side: `top`, align: `start`, open: true }, children: [`Files`, `Terminal`, `Settings`].map((t) => ({ id: t, component: `Text`, props: { text: t } })) },
      { id: `calendar`, component: `Popover`, props: { anchor: `clock`, side: `top`, align: `end`, open: true }, children: [{ id: `month`, component: `Heading`, props: { text: `November 2026`, level: `h4` } }, { id: `today`, component: `Text`, props: { text: `Friday, 6` } }] },
    ],
  } as unknown as NestedNode
  const { root } = reduceNested(tree, { catalogId: CORE_CATALOG_ID })
  const host = useMemo<HostPlugin>(() => ({
    popupHost: {
      // `mount` again with the same owner = its anchor moved: the same box, placed again.
      mount: (p) => {
        const s = document.querySelector(`[data-xui-surface="hosted"]`)!.getBoundingClientRect()
        const el = document.querySelector<HTMLElement>(`[data-xui-hosted="${p.owner}"]`) ?? document.createElement(`div`)
        el.removeAttribute(`style`)
        el.style.position = `fixed`
        if (p.side === `top`) el.style.bottom = `${innerHeight - (s.top + p.anchor.y - 4)}px`
        else el.style.top = `${s.top + p.anchor.y + p.anchor.height + 4}px`
        if (p.align === `end`) el.style.right = `${innerWidth - (s.left + p.anchor.x + p.anchor.width)}px`
        else el.style.left = `${s.left + p.anchor.x}px`
        document.body.append(el)
        return el
      },
      unmount: (p) => document.querySelector(`[data-xui-hosted="${p.owner}"]`)?.remove(),
    },
  }), [])
  return (
    <div style={{ position: `absolute`, left: 40, bottom: 40, outline: `1px dashed #f59e0b`, outlineOffset: 2 }}>
      <ExponentialSurface id="hosted" root={root} host={host} theme={themeId} mode={mode} width={800} />
    </div>
  )
}

function App() {
  if (view === `hosted`) return <Hosted />
  if (view === `bench`) return <Bench />
  if (view === `bench-suite`) return <BenchSuite />
  if (view === `round2`) return <Round2 />
  if (view === `mount`) return <Mount />
  if (view === `conditions`) return <Conditions />
  if (view === `tree`) return <Tree />
  if (view === `controls`) return <Controls />
  if (view === `geometry`) return <Geometry />
  if (view === `overlay`) return <Overlay />
  if (view === `sheet`) return <Sheet />
  if (view === `inset`) return <Inset />
  if (view === `catalog`) return <Catalog />
  if (!BUILTIN_THEME_IDS.includes(themeId)) return <div>unknown theme {themeId}</div>
  if (view === `specimen`) return <Specimen />
  return <KitchenSink />
}

if (view === `primitives`) void mountPrimitives()
else {
  document.body.style.margin = `0`
  document.body.style.background = view === `geometry` || view === `overlay` || view === `inset` ? `#fff` : mode === `dark` ? `#0f0f11` : `#f4f4f5`
  createRoot(document.getElementById(`app`)!).render(
    <StrictMode>
      <App />
    </StrictMode>
  )
}
