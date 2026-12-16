// VAPP-91: the Exponential UI conformance suite. The fixtures under
// fixtures/ are the contract; conformance/manifest.json (GENERATED, drift-
// gated) names every suite, its files, what a renderer must do with each
// case and how many cases it has. A renderer's runner replays the suites and
// writes a report; `checkReport` decides conformance: every suite present,
// every case run, nothing failed.

import componentsFixture from "../fixtures/catalog-components.json" with { type: "json" }
import macrosFixture from "../fixtures/catalog-macros.json" with { type: "json" }
import basicFixture from "../fixtures/catalog-basic-map.json" with { type: "json" }
import extensionFixture from "../fixtures/catalog-extension.json" with { type: "json" }
import resolvedFixture from "../fixtures/theme-resolved.json" with { type: "json" }
import recipesFixture from "../fixtures/theme-recipes.json" with { type: "json" }
import extendsFixture from "../fixtures/theme-extends.json" with { type: "json" }
import invalidFixture from "../fixtures/theme-invalid.json" with { type: "json" }
import controlFixture from "../fixtures/control-geometry.json" with { type: "json" }
import layoutFixture from "../fixtures/layout-geometry.json" with { type: "json" }
import overlayFixture from "../fixtures/overlay-geometry.json" with { type: "json" }
import transportFixture from "../fixtures/host-transport.json" with { type: "json" }
import policyFixture from "../fixtures/host-policy.json" with { type: "json" }
import routerFixture from "../fixtures/host-router.json" with { type: "json" }
import a2ui10Fixture from "../fixtures/a2ui10-messages.json" with { type: "json" }
import bindFixture from "../fixtures/bind-time.json" with { type: "json" }
import conditionsFixture from "../fixtures/style-conditions.json" with { type: "json" }
import codeFixture from "../fixtures/code-tokens.json" with { type: "json" }
import formatFixture from "../fixtures/format.json" with { type: "json" }
import templateItemsFixture from "../fixtures/template-items.json" with { type: "json" }
import directionFixture from "../fixtures/text-direction.json" with { type: "json" }
import resizableFixture from "../fixtures/resizable.json" with { type: "json" }
import virtualListFixture from "../fixtures/virtual-list.json" with { type: "json" }
import animationsFixture from "../fixtures/animations.json" with { type: "json" }
import pointerFixture from "../fixtures/pointer.json" with { type: "json" }
import readOnlyFixture from "../fixtures/read-only.json" with { type: "json" }
import focusRingFixture from "../fixtures/focus-ring.json" with { type: "json" }
import { focusRingCaseCount } from "./focus-ring"
import { BUILTIN_THEME_IDS } from "./themes"
import { MODES } from "./theme"
import { HOST_CONTRACT_VERSION } from "./host/contract"

/** 2 = round 2: the round-1 bind/style/code fixtures and the round-2
 *  contract fixtures became suites (docs/round-2-contract.md §8). */
export const CONFORMANCE_VERSION = 2

export interface ConformanceSuite {
  id: string
  files: string[]
  /** What a runner does with each case. */
  check: string
  /** How a case is counted. */
  unit: string
  cases: number
}

export interface ConformanceManifest {
  $comment: string
  version: number
  hostContractVersion: number
  suites: ConformanceSuite[]
}

const n = (v: unknown) => (Array.isArray(v) ? v.length : Object.keys(v as object).length)

const BUNDLED: Record<string, unknown> = {
  "catalog-components.json": componentsFixture,
  "catalog-macros.json": macrosFixture,
  "catalog-basic-map.json": basicFixture,
  "catalog-extension.json": extensionFixture,
  "theme-resolved.json": resolvedFixture,
  "theme-recipes.json": recipesFixture,
  "theme-extends.json": extendsFixture,
  "theme-invalid.json": invalidFixture,
  "control-geometry.json": controlFixture,
  "layout-geometry.json": layoutFixture,
  "overlay-geometry.json": overlayFixture,
  "host-transport.json": transportFixture,
  "host-policy.json": policyFixture,
  "host-router.json": routerFixture,
  "a2ui10-messages.json": a2ui10Fixture,
  "bind-time.json": bindFixture,
  "style-conditions.json": conditionsFixture,
  "code-tokens.json": codeFixture,
  "format.json": formatFixture,
  "template-items.json": templateItemsFixture,
  "text-direction.json": directionFixture,
  "resizable.json": resizableFixture,
  "virtual-list.json": virtualListFixture,
  "animations.json": animationsFixture,
  "pointer.json": pointerFixture,
  "read-only.json": readOnlyFixture,
  "focus-ring.json": focusRingFixture,
}

/** The manifest over the bundled fixtures, or over `fixture(name)` (the
 *  generator passes the files it is about to write). */
export function conformanceManifest(fixture: (name: string) => unknown = (name) => BUNDLED[name]): ConformanceManifest {
  /* eslint-disable @typescript-eslint/no-explicit-any */
  const f = (name: string) => fixture(name) as any
  const componentsFixture = f(`catalog-components.json`), macrosFixture = f(`catalog-macros.json`), basicFixture = f(`catalog-basic-map.json`)
  const extensionFixture = f(`catalog-extension.json`), resolvedFixture = f(`theme-resolved.json`), recipesFixture = f(`theme-recipes.json`)
  const extendsFixture = f(`theme-extends.json`), invalidFixture = f(`theme-invalid.json`), controlFixture = f(`control-geometry.json`)
  const layoutFixture = f(`layout-geometry.json`), overlayFixture = f(`overlay-geometry.json`)
  const transportFixture = f(`host-transport.json`), policyFixture = f(`host-policy.json`), routerFixture = f(`host-router.json`), a2ui10 = f(`a2ui10-messages.json`)
  const bindF = f(`bind-time.json`), conditionsF = f(`style-conditions.json`), codeF = f(`code-tokens.json`), formatF = f(`format.json`), itemsF = f(`template-items.json`)
  const directionF = f(`text-direction.json`), resizableF = f(`resizable.json`), listF = f(`virtual-list.json`), animationsF = f(`animations.json`)
  const pointerF = f(`pointer.json`), readOnlyF = f(`read-only.json`), focusF = f(`focus-ring.json`)
  const animationCases = Object.values(animationsF.themes as Record<string, object>).reduce<number>((sum, t) => sum + n(t), 0) + 1 + n(animationsF.opacity) + Object.values(animationsF.exits as Record<string, object>).reduce<number>((sum, t) => sum + n(t), 0) + n(animationsF.delay) + n(animationsF.presence)
  const controlCases = Object.values(controlFixture.themes as Record<string, Record<string, { cases: object }>>).reduce((sum, t) => sum + Object.values(t).reduce((s, c) => s + n(c.cases), 0), 0)
  const suites: ConformanceSuite[] = [
    { id: `catalog`, files: [`fixtures/catalog-components.json`], unit: `case`, cases: n(componentsFixture.cases), check: `Reduce the case's nested node with the core catalog: no issues. Paint it under the default theme: no crash, no Unknown placeholder, every visible node painted.` },
    { id: `macros`, files: [`fixtures/catalog-macros.json`], unit: `case`, cases: n(macrosFixture.cases), check: `Expand the case: the tree equals \`expanded\` (JSON-equal, recipes included).` },
    { id: `basic-map`, files: [`fixtures/catalog-basic-map.json`], unit: `case`, cases: n(basicFixture.cases), check: `Reduce the A2UI basic surface: the tree and the issues equal the expected ones.` },
    { id: `extension`, files: [`fixtures/catalog-extension.json`], unit: `case`, cases: n(extensionFixture.cases), check: `Register the extension; reduce each case: tree + issues equal; its natives reach the extension painter (an \`Extension\` leaf of that kind).` },
    { id: `theme-resolved`, files: [`fixtures/theme-resolved.json`], unit: `theme`, cases: n(resolvedFixture.themes), check: `Load each built-in theme: the resolved theme equals the fixture.` },
    { id: `theme-recipes`, files: [`fixtures/theme-recipes.json`], unit: `case`, cases: n(recipesFixture.cases), check: `Resolve the part's recipe for the case's theme, props, mode and states: the visual equals the fixture.` },
    { id: `theme-extends`, files: [`fixtures/theme-extends.json`], unit: `case`, cases: n(extendsFixture.cases), check: `Load the theme over its parents: the chain and the probed styles equal the fixture.` },
    { id: `theme-invalid`, files: [`fixtures/theme-invalid.json`], unit: `case`, cases: n(invalidFixture.cases), check: `Validate the bad theme: the same issue paths, never a crash.` },
    { id: `control-geometry`, files: [`fixtures/control-geometry.json`], unit: `theme × control × case`, cases: controlCases, check: `Measure the control under the theme: the box (height, padding, gap, border, radius) equals the fixture.` },
    { id: `layout`, files: [`fixtures/layout-geometry.json`], unit: `width × direction`, cases: n(layoutFixture.cases), check: `Lay the surface out with the fixture's fixed measure: every node's frame equals the fixture (exact for the Rust core and native painters, within 1 px for a CSS renderer).` },
    { id: `overlay`, files: [`fixtures/overlay-geometry.json`], unit: `case`, cases: n(overlayFixture.cases), check: `Place the overlay: side, flip and frame equal the fixture within \`tolerancePx\`.` },
    { id: `replay`, files: [`fixtures/kitchen-sink.json`, `fixtures/kitchen-sink.expanded.json`], unit: `theme × mode`, cases: BUILTIN_THEME_IDS.length * MODES.length, check: `Paint the kitchen sink under each built-in theme and mode: the reduced tree equals kitchen-sink.expanded.json, no Unknown, the accessibility order is the pre-order of the painted nodes.` },
    { id: `host-transport`, files: [`fixtures/host-transport.json`], unit: `case`, cases: n(transportFixture.jsonl) + n(transportFixture.sse) + n(transportFixture.mcp) + n(transportFixture.mcpAction), check: `Feed the chunks through ONE decoder (JSONL / SSE), or decode the MCP result, or build the MCP action call: messages + issues equal \`expected\`.` },
    // #AXC-12: the Express inference format on every wire.
    { id: `host-express`, files: [`fixtures/host-transport.json`], unit: `case`, cases: n(transportFixture.express) + n(transportFixture.expressOpen) + n(transportFixture.expressSse) + n(transportFixture.expressWs) + n(transportFixture.expressMcp) + n(transportFixture.expressContentTypes) + n(transportFixture.expressCapabilities), check: `\`express*\`: feed the chunks through ONE ExpressDecoder / SseDecoder / FrameDecoder, decode the MCP result, sniff the Content-Type, build the renderer capabilities: messages, issues and text equal \`expected\`; \`expressOpen\` (#VAPP-300): every push's and the end's \`open\` (absent = []) equal \`expected\`.` },
    { id: `host-policy`, files: [`fixtures/host-policy.json`], unit: `case`, cases: n(policyFixture.functions) + n(policyFixture.combine) + n(policyFixture.urls) + n(policyFixture.media) + n(policyFixture.sources) + n(policyFixture.sourceParams) + n(policyFixture.negotiation), check: `Decide the function / combine / url, build the media request, parse the source, append the bind action's params to a source, negotiate the catalog ids: each equals \`expected\`.` },
    { id: `host-router`, files: [`fixtures/host-router.json`], unit: `package, screen or flow`, cases: n(routerFixture.validation) + n(routerFixture.records) + n(routerFixture.screens) + n(routerFixture.navigate) + n(routerFixture.crossApp) + n(routerFixture.flows), check: `Validate each package; validate each record against its kind's schema; resolve each screen (\`resolveScreen\`) and navigate target (\`navigateTarget\`, VAPP-218); decide each link from another app (\`crossAppTarget\`, #EXP-1674); for each flow build ONE router with \`extensionIds\`, install \`packages\` (issues = \`installIssues\`), route every step: the ops equal \`expected\`.` },
    // Round 9 §15: the A2UI 1.0 wire.
    { id: `a2ui10`, files: [`fixtures/a2ui10-messages.json`], unit: `flow or case`, cases: n(a2ui10.ids) + n(a2ui10.flows) + n(a2ui10.mint) + n(a2ui10.errors) + n(a2ui10.actions) + n(a2ui10.rendererCalls) + n(a2ui10.cards), check: `Route every flow's steps on one router ({trusted}): the ops byte for byte; ids, mint, errors, actions, rendererCalls (answerRendererCall) and cards equal the fixture.` },
    // Round 1 fixtures every renderer already replays, now counted (round 2).
    { id: `bind`, files: [`fixtures/bind-time.json`], unit: `case`, cases: n(bindF.cases) + n(bindF.extra), check: `Expand the input; for every dataset run the bind pass: the bound tree, every \`set\` press and the per-row slot cells equal the fixture (reducer \`issues\` too for \`extra\`).` },
    { id: `style-conditions`, files: [`fixtures/style-conditions.json`], unit: `case`, cases: n(conditionsF.cases), check: `Flatten the style for every context: equal to \`expected\` (key order irrelevant).` },
    { id: `code-tokens`, files: [`fixtures/code-tokens.json`], unit: `case`, cases: n(codeF.cases), check: `Tokenize the code: the lines of tokens equal \`expected\`.` },
    // Round 2 (docs/round-2-contract.md).
    { id: `format`, files: [`fixtures/format.json`], unit: `call or value`, cases: n(formatF.calls) + n(formatF.zoned) + n(formatF.display) + n(formatF.chartValues), check: `Resolve each format call through the English fallback (\`zoned\`: at the case's \`offsetMinutes\`): the string equals \`expected\` exactly; display each value in a text prop: equals \`expected\`; format each \`chartValues\` value in its \`valueFormat\` as a Chart's ticks, tooltip and value labels (the Rust core's \`props.chart.valueLabels\`): equals \`expected\`. A platform Formatter may run too, at en-US / UTC (\`zoned\`: \`timeZone\`), comparing after U+202F and U+00A0 → space.` },
    { id: `template-items`, files: [`fixtures/template-items.json`], unit: `case`, cases: n(itemsF.keys) + n(itemsF.rowKeys) + n(itemsF.instances) + n(itemsF.reduce), check: `Key the items / rows, list the template instances (path, key, accumulated suffix), reduce the surfaces (templates lifted): equal to \`expected\`.` },
    { id: `text-direction`, files: [`fixtures/text-direction.json`], unit: `surface direction`, cases: n(directionF.cases), check: `Reduce the tree; every node's resolved direction and physical text alignment equal \`expected\`.` },
    { id: `resizable`, files: [`fixtures/resizable.json`], unit: `case`, cases: n(resizableF.normalize) + n(resizableF.resize) + n(resizableF.keys) + n(resizableF.extents) + n(resizableF.drag), check: `Normalize / resize / key / measure / convert: the numbers equal \`expected\` within 1e-6.` },
    { id: `virtual-list`, files: [`fixtures/virtual-list.json`], unit: `case`, cases: n(listF.windows) + n(listF.scrollTo) + n(listF.sections) + n(listF.sectionedScrollTo) + n(listF.sticky), check: `Window the extents, compute the scrollToIndex offset (sectioned: data index → row), group the sections, pin the sticky header: equal to \`expected\`.` },
    { id: `animations`, files: [`fixtures/animations.json`], unit: `theme × animation`, cases: animationCases, check: `Time each animation under the theme and sample its frames (and the reduced-motion frame): equal to \`expected\` within 1e-3; \`opacity\`: the painted opacity = the node's own × the frame's, within 1e-3; \`exits\` and \`delay\` the same off the visual's timing; \`presence\`: replay each scenario on a surface, the container's painted children (ids, ghosts, enter delays) equal to \`expect\` after every step.` },
    // EXP-1385: the data model's pointer reads and writes.
    { id: `pointer`, files: [`fixtures/pointer.json`], unit: `write or read`, cases: n(pointerF.writes) + n(pointerF.reads), check: `Write each \`writes\` case: \`expected\` + its read-back \`read\`, or \`error\` with the data unchanged; read each \`reads\` case: \`expected\`.` },
    // VAPP-200: a read-only surface (an app at app access `read`).
    { id: `read-only`, files: [`fixtures/read-only.json`], unit: `case`, cases: n(readOnlyF.cases), check: `Reduce the case; the read-only pass disables exactly \`disabled\` (root, then each lifted template by key). A painting runner mounts it with \`readOnly\`: every \`inert\` id paints disabled, every \`live\` id enabled; without \`readOnly\` the \`disabled\` ids paint enabled.` },
    // #EDE-301: ONE keyboard-focus look on every renderer.
    { id: `focus-ring`, files: [`fixtures/focus-ring.json`], unit: `theme × mode × contrast × probe`, cases: focusRingCaseCount(focusF), check: `Focus each probe the way its \`origin\` says (keyboard = Tab, pointer = a press, autofocus = an opening overlay's focus) under the theme, mode and contrast: the painted focus outline (outer edge frame, corner radius, stroke width, colour) and the selected row's active marker equal the fixture, null = none painted. A native runner may check its painter's recipe function instead of pixels.` },
  ]
  return {
    $comment: `GENERATED by \`bun run --filter @exponential_app/eui generate\` (VAPP-91). The Exponential UI conformance suite: a renderer is "Exponential UI conformant" when its runner reports every suite below with \`cases\` run and none failed (\`bun run --filter @exponential_app/eui conformance:check <report.json>\`). conformance/README.md says how to write a runner for a new platform.`,
    version: CONFORMANCE_VERSION,
    hostContractVersion: HOST_CONTRACT_VERSION,
    suites,
  }
}

/** What a runner writes (conformance/report.schema.json). */
export interface ConformanceReport {
  renderer: string
  platform: string
  version: string
  conformanceVersion: number
  suites: Record<string, { cases: number; passed: number; failed: string[]; skipped?: string[] }>
}

export interface ReportVerdict {
  conformant: boolean
  problems: string[]
}

export function checkReport(report: ConformanceReport, manifest: ConformanceManifest = conformanceManifest()): ReportVerdict {
  const problems: string[] = []
  if (report.conformanceVersion !== manifest.version) problems.push(`conformanceVersion ${report.conformanceVersion} ≠ ${manifest.version}`)
  for (const suite of manifest.suites) {
    const r = report.suites?.[suite.id]
    if (!r) {
      problems.push(`${suite.id}: missing`)
      continue
    }
    if (r.cases !== suite.cases) problems.push(`${suite.id}: ran ${r.cases} of ${suite.cases} cases`)
    if (r.failed.length) problems.push(`${suite.id}: ${r.failed.length} failed (${r.failed.slice(0, 5).join(`; `)}${r.failed.length > 5 ? `; …` : ``})`)
    if (r.passed + r.failed.length !== r.cases) problems.push(`${suite.id}: passed + failed ≠ cases`)
    if (r.skipped?.length) problems.push(`${suite.id}: ${r.skipped.length} skipped`)
  }
  for (const id of Object.keys(report.suites ?? {})) if (!manifest.suites.some((s) => s.id === id)) problems.push(`${id}: not a suite of this manifest`)
  return { conformant: problems.length === 0, problems }
}
