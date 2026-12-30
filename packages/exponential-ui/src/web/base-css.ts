// VAPP-87: the structural CSS every surface carries (layer `xui-base`, the
// lowest). It restates taffy's defaults on EVERY painted element — the three
// "CSS equals taffy" rules of the VAPP-4 spike:
//   1. `box-sizing: border-box; display: flex; flex-direction: row;
//      position: relative` on every node, `min-width` left at `auto`
//      (never `0` as a default: that broke 5/48 frames at 390);
//   2. control chrome is paint or lives INSIDE the measured size (borders
//      start at 0 and only a recipe/style adds one, which the core also
//      counts as layout);
//   3. `overflow: hidden` is emitted as `overflow: clip` (theme-css.ts).
// Natives then add their own structure under `[data-xui-c="…"]`; a theme
// never needs to (recipes carry only visuals, sizes and spacing).

import { QR_SCANNER } from "./round5"
import { CODE_BLOCK_GEOMETRY, LOG_VIEW } from "./ci"
import { LAYOUT_CONSTANTS, TOUCH_TARGET } from "../layout"
import { FOCUS_RING } from "../focus-recipe"
import { ANIMATION_NAMES, CI_STATUS_SPIN_MS, DIFF_VIEW, ANIMATION_PROPERTIES_CSS, EXIT_ANIMATION_NAMES, RTL_MIRRORED_ICONS, SEARCH_LIST_FADE, SKELETON_OPACITY_HIGH, SKELETON_OPACITY_LOW, SKELETON_PULSE_MS, SKELETON_REDUCED_OPACITY, TAB_STRIP_MAX_WIDTH, TEXT_SHIMMER, keyframesCss } from "@exponential_app/eui"

/** EXP-1324: the Text `shimmer` (catalog/style.json `textShimmer`, shadcn's
 *  `shimmer` utility): the glyphs clip a gradient of the text colour that
 *  slides right → left; light mode fades the highlight, dark lifts it in
 *  OKLCH (src/text-shimmer.ts is the same maths for the natives); rtl
 *  reverses; reduce motion = plain text (REDUCED_EXTRA). */
const S = TEXT_SHIMMER
const SHIMMER_CSS = `@keyframes xui-shimmer{from{background-position:100% 0}to{background-position:0 0}}
[data-xui-shimmer]{--_spread:${S.spreadPx}px;--_base:currentColor;--_highlight:oklch(from currentColor l c h / calc(alpha * ${S.lightAlphaFactor}));background-image:linear-gradient(calc(90deg + ${S.angleDeg}deg),var(--_base) calc(50% - var(--_spread)),color-mix(in oklab,var(--_highlight),var(--_base) 50%) calc(50% - var(--_spread) * .5),var(--_highlight) 50%,color-mix(in oklab,var(--_highlight),var(--_base) 50%) calc(50% + var(--_spread) * .5),var(--_base) calc(50% + var(--_spread)));background-repeat:no-repeat;background-size:calc(200% + var(--_spread) * 2) 100%;background-position:0 0;-webkit-background-clip:text;background-clip:text;-webkit-text-fill-color:transparent;animation:xui-shimmer ${S.durationMs}ms linear infinite}
[data-xui-mode="dark"] [data-xui-shimmer]{--_highlight:oklch(from currentColor min(1, max(${S.highlightLightnessMin}, calc(l + ${S.highlightLightnessBoost}))) c h / min(1, calc(alpha + ${S.highlightAlphaBoost})))}
[dir="rtl"] [data-xui-shimmer]{animation-direction:reverse}`

/** #EXP-2204 (docs/ci-components-contract.md §4–§6): LogLines (the toolbar
 *  over the windowed log: rows never wrap, the body scrolls both ways, a
 *  step row stays the body's width while the lines scroll sideways),
 *  JobGraph (absolute nodes over the hover connectors, the list below md)
 *  and THE running glyph's spin (one linear turn per `ciStatus.spinMs`). */
const CI_CSS = `[data-xui-c="LogLines"].xui-el{flex-direction:column;min-width:0;min-height:0;flex:1 1 auto}
.xui-LogLines-toolbar{display:flex;flex-direction:row;align-items:center;row-gap:var(--xui-spacing-sm);min-width:0;flex-shrink:0;height:auto !important;min-height:var(--xui-control-input)}
.xui-LogLines-toolbar[data-xui-compact]{flex-direction:column;align-items:stretch}
.xui-LogLines-search{flex:0 1 auto;width:${LOG_VIEW.searchWidth}px;min-width:0;margin:0;outline:none;appearance:none;-webkit-appearance:none}
.xui-LogLines-search::-webkit-search-cancel-button{display:none}
.xui-LogLines-count{flex-shrink:0;white-space:nowrap;font-variant-numeric:tabular-nums}
.xui-LogLines-prev,.xui-LogLines-next,.xui-LogLines-follow,.xui-LogLines-timestamps{display:inline-flex;align-items:center;justify-content:center;flex-shrink:0;white-space:nowrap;cursor:pointer;user-select:none}
.xui-LogLines-prev:disabled,.xui-LogLines-next:disabled{cursor:default;pointer-events:none}
.xui-LogLines-prev>svg,.xui-LogLines-next>svg{width:16px;height:16px}
.xui-log-find{display:flex;flex-direction:row;align-items:center;gap:var(--xui-spacing-sm);flex:1 1 auto;min-width:0;min-height:var(--xui-control-input)}
.xui-log-toggles{display:flex;flex-direction:row;align-items:center;justify-content:flex-end;gap:var(--xui-spacing-sm);flex-shrink:0;margin-inline-start:auto;min-height:var(--xui-control-input)}
[data-xui-compact]>.xui-log-find>.xui-LogLines-search{flex:1 1 auto;width:auto}
[data-xui-compact]>.xui-log-toggles{margin-inline-start:0}
.xui-LogLines-body{display:block;box-sizing:content-box;height:calc(var(--xui-log-lines) * 1lh);flex:1 1 auto;min-height:0;min-width:0;overflow:auto;outline:none;white-space:pre;tab-size:2}
.xui-log-rows{display:block;width:max-content;min-width:100%}
.xui-log-gap{display:block}
.xui-LogLines-section{display:flex;flex-direction:row;align-items:center;position:sticky;inset-inline-start:0;width:var(--xui-log-width,100%);cursor:pointer;user-select:none;white-space:nowrap;outline:none}
.xui-LogLines-section:focus-visible{box-shadow:inset 0 0 0 ${FOCUS_RING.width}px var(--xui-color-ring)}
.xui-LogLines-chevron,.xui-LogLines-sectionIcon{display:inline-flex;flex-shrink:0}
.xui-LogLines-chevron>svg,.xui-LogLines-sectionIcon>svg,.xui-JobGraph-icon>svg,.xui-JobGraph-chevron>svg{width:100%;height:100%}
[dir="rtl"] .xui-LogLines-chevron[data-r-open="false"]{scale:-1 1}
.xui-LogLines-sectionTitle{flex:0 1 auto;min-width:0;overflow:clip;text-overflow:ellipsis}
.xui-LogLines-sectionMeta{margin-inline-start:auto;flex-shrink:0;font-variant-numeric:tabular-nums}
.xui-LogLines-line{display:flex;flex-direction:row;height:1lh}
.xui-log-indent{flex-shrink:0;width:${LOG_VIEW.indent}px}
.xui-LogLines-gutter{box-sizing:content-box;display:inline-flex;justify-content:flex-end;flex-shrink:0;user-select:none;text-decoration:none;cursor:pointer;outline:none;font-variant-numeric:tabular-nums}
.xui-LogLines-gutter:focus-visible{box-shadow:inset 0 0 0 ${FOCUS_RING.width}px var(--xui-color-ring);border-radius:2px}
.xui-LogLines-time{box-sizing:content-box;min-width:8ch;flex-shrink:0;user-select:none;font-variant-numeric:tabular-nums}
.xui-LogLines-code{flex:0 0 auto;min-width:calc(var(--xui-log-cols,0) * 1ch)}
[data-xui-c="JobGraph"].xui-el{flex-direction:column;min-width:0;overflow-x:auto;overflow-y:clip}
.xui-jobgraph-canvas{position:relative;flex-shrink:0}
.xui-JobGraph-stage{position:absolute;display:flex;align-items:center;white-space:nowrap;overflow:clip;text-overflow:ellipsis}
.xui-jobgraph-edges{position:absolute;left:0;top:0;overflow:visible;pointer-events:none}
.xui-JobGraph-edge{fill:none;stroke:currentColor}
.xui-JobGraph-node{position:absolute;display:flex;flex-direction:row;align-items:center;cursor:pointer;outline:none;text-align:start}
.xui-JobGraph-row{display:flex;flex-direction:row;align-items:center;width:100%;flex-shrink:0;cursor:pointer;outline:none;text-align:start}
.xui-JobGraph-row:focus-visible{box-shadow:inset 0 0 0 ${FOCUS_RING.width}px var(--xui-color-ring)}
.xui-JobGraph-icon,.xui-JobGraph-chevron{display:inline-flex;flex-shrink:0}
.xui-JobGraph-name{flex:1 1 auto;min-width:0;overflow:clip;text-overflow:ellipsis;white-space:nowrap}
.xui-JobGraph-meta{flex-shrink:0;white-space:nowrap;font-variant-numeric:tabular-nums}
[data-xui-ci-spin]>svg{animation:xui-ci-spin ${CI_STATUS_SPIN_MS}ms linear infinite}
@keyframes xui-ci-spin{to{rotate:360deg}}`

/** #EDE-358 (docs/diff-graph-contract.md §1–§2): Diff (the header row: the
 *  directory truncates at its START before the basename does, the hairline
 *  under it while the body shows; the body scrolls both ways as one, every
 *  row the widest's width, the gap label stays at the visible start) and
 *  Graph (absolute nodes over the cubic edges, the box scrolls past its
 *  size). The colours are the recipes'; the geometry style.json's. */
const DIFF_GRAPH_CSS = `[data-xui-c="Diff"].xui-el{flex-direction:column;min-width:0;overflow:clip}
.xui-Diff-header{display:flex;flex-direction:row;align-items:center;flex-shrink:0;box-sizing:border-box;width:100%;min-width:0;white-space:nowrap;text-align:start;cursor:pointer;user-select:none;outline:none}
.xui-Diff-header:disabled{cursor:default}
.xui-Diff-header[data-xui-open]{border-bottom-width:var(--xui-border-hairline,1px)}
.xui-Diff-header:focus-visible{box-shadow:inset 0 0 0 ${FOCUS_RING.width}px var(--xui-color-ring)}
.xui-Diff-letter{flex-shrink:0;text-align:center}
.xui-diff-path{display:flex;flex-direction:row;flex:0 1 auto;min-width:0;overflow:clip}
.xui-Diff-dir{flex:0 100000 auto;min-width:0;overflow:clip;text-overflow:ellipsis;direction:rtl;text-align:start}
.xui-Diff-base{flex:0 1 auto;min-width:0;overflow:clip;text-overflow:ellipsis}
.xui-Diff-previousPath{flex:0 100000 auto;min-width:0;overflow:clip;text-overflow:ellipsis}
.xui-diff-spacer{flex:1 1 0;min-width:0}
.xui-diff-counts,.xui-Diff-failed{flex-shrink:0;font-variant-numeric:tabular-nums}
.xui-Diff-chevron{display:inline-flex;flex-shrink:0}
.xui-Diff-chevron>svg{width:100%;height:100%}
.xui-Diff-body{display:block;overflow:auto;outline:none;white-space:pre}
.xui-Diff-body[data-max-lines]{max-height:calc(var(--xui-diff-lines) * ${DIFF_VIEW.lineHeight}px + 4px)}
.xui-diff-rows{display:block;width:max-content;min-width:100%}
.xui-Diff-gap,.xui-Diff-hunk{display:block;box-sizing:border-box;height:${DIFF_VIEW.lineHeight}px}
.xui-diff-gap-text{position:sticky;inset-inline-start:${DIFF_VIEW.paddingX}px;display:inline-block}
.xui-Diff-line{display:flex;flex-direction:row;height:${DIFF_VIEW.lineHeight}px}
.xui-Diff-gutter{box-sizing:border-box;flex-shrink:0;width:${DIFF_VIEW.gutterWidth}px;text-align:end;font-variant-numeric:tabular-nums;user-select:none}
.xui-Diff-sign{flex-shrink:0;width:${DIFF_VIEW.signWidth}px;text-align:center;user-select:none}
.xui-Diff-code{flex:1 0 auto;white-space:pre;tab-size:4;padding-inline-end:${DIFF_VIEW.paddingX}px}
.xui-Diff-line[data-r-kind="meta"]>.xui-Diff-code{padding-inline-start:${DIFF_VIEW.paddingX}px}
.xui-Diff-note{display:block;font-family:var(--xui-font-sans);white-space:normal}
[data-xui-c="Graph"].xui-el{flex-direction:column;min-width:0;overflow:auto}
.xui-graph-canvas{position:relative;flex-shrink:0}
.xui-graph-edges{position:absolute;left:0;top:0;overflow:visible;pointer-events:none}
.xui-Graph-edge{fill:none;stroke:currentColor;stroke-linecap:round}
[data-xui-c="Graph"] .xui-graph-canvas>.xui-Graph-node{position:absolute;box-sizing:border-box;display:flex;flex-direction:row;align-items:center;cursor:pointer;outline:none;text-align:start;white-space:nowrap;overflow:clip}
.xui-Graph-icon{display:inline-flex;flex-shrink:0}
.xui-Graph-icon>svg{width:100%;height:100%}
.xui-Graph-identifier{flex-shrink:0}
.xui-Graph-title{flex:0 1 auto;min-width:0;overflow:clip;text-overflow:ellipsis}`

/** EXP-1259: under reduce motion nothing scales (a pressed button stays
 *  put) and a placeholder holds still at its reduced opacity. */
const REDUCED_EXTRA = `.xui-surface [data-xui-shimmer]{animation:none !important;background-image:none !important;-webkit-text-fill-color:currentColor !important}.xui-surface [data-xui-c="Button"].xui-el:active,.xui-surface [data-xui-c="Button"][data-hold][data-xs~="pressed"].xui-el{scale:none !important}.xui-surface .xui-QrScanner-scanLine{animation:none !important}.xui-surface [data-xui-ci-spin]>svg{animation:none !important}.xui-surface [data-xui-c="Skeleton"].xui-el:not([data-rows]),.xui-surface .xui-Skeleton-dot,.xui-surface .xui-Skeleton-bar{animation:none !important;opacity:${SKELETON_REDUCED_OPACITY} !important}`

/** Round 2 §2: the `animation` key's keyframe sets (style.json
 *  `animations`; the individual `translate`/`rotate`/`scale` properties
 *  compose outside a node's own `transform`; opacity moves `--xui-a-opacity`,
 *  which the node's `opacity` multiplies), the animated custom properties
 *  registered so they interpolate (`ANIMATION_PROPERTIES_CSS`: that one and
 *  the shimmer band's `--xui-band`), and the glyphs that mirror
 *  in an rtl node (catalog/locale.json `rtlMirroredIcons`, by the element's
 *  `dir`, so a node's own direction counts). */
const ROUND2_CSS = `${[...ANIMATION_NAMES, ...EXIT_ANIMATION_NAMES].map(keyframesCss).join(`\n`)}
:is(${RTL_MIRRORED_ICONS.map((n) => `svg[data-icon="${n}"]`).join(`,`)}):dir(rtl){scale:-1 1}`

/** EXP-1673: a surface with `data-xui-overlays="inline"` (a static render)
 *  paints its open overlays in place below the trigger: no backdrop, no
 *  fixed or popper positioning, no motion. Unlayered, over the recipes. */
const INLINE_OVERLAYS_CSS = [
  `[data-xui-overlays="inline"] :is(.xui-Dialog-overlay,.xui-Drawer-overlay){display:none}`,
  `[data-xui-overlays="inline"] :is(.xui-Dialog-content,.xui-Drawer-content){position:relative;inset:auto;transform:none;max-height:none;width:100%;animation:none}`,
  `[data-xui-overlays="inline"] [data-radix-popper-content-wrapper]{position:static !important;transform:none !important;min-width:0 !important}`,
  `[data-xui-overlays="inline"] :is(.xui-Popover-content,.xui-Tooltip-content,.xui-Menu-content){animation:none}`,
].join(`\n`)

// #VAPP-258: a `Markdown/quote` part's border and horizontal padding are its
// BAR (the inline-start side, as the natives paint it); the part layer keeps
// the theme's quote rule (all sides on a plain box) to that side. The sheet
// opens with the layer order (theme-css LAYERS), so `xui-part` ranks above
// `xui-recipe` whichever sheet a page loads first. A task item's box sits in
// the list gutter (the marker's place) as the natives paint it.
// #VAPP-289: `.xui-Avatar-image`'s object-position `calc(50% + 0px) 50%` =
// the centre, but NOT the initial value: Chromium then always paints the
// `Avatar/image` fill under the picture (its round edge's antialiasing)
// instead of skipping it as obscured only when the picture had decoded by
// the paint, which made React and Solid differ by timing.
/** #EXP-2303 (catalog/layout.json `touchTarget`, fixtures/touch-targets.json):
 *  on a PHONE surface (`data-xui-touch`, the surface's `formFactorOf`) every
 *  control keeps its painted box and gets an invisible `::after` hit area
 *  centred on it, grown to `touchTarget` on each short axis (`min(0px, 50% -
 *  target/2)` per edge). It sits at `z-index:-1` in its parent, which the
 *  rule isolates (past up to two sole-child wrappers, a List's listitem):
 *  above that parent's own background, under every other box in it, so a
 *  direct hit on a neighbour always wins. Text fields (<input>,
 *  <textarea>) are their own target; a bubble tail owns its pseudo boxes.
 *  #EXP-2549: the Dialog's close × keeps its `absolute` (top-right). */
export const TOUCH_TARGET_SELECTOR = `:is(button,a[href],summary,[role=button],[role=link],[role=checkbox],[role=radio],[role=switch],[role=tab],[role=menuitem],[role=menuitemcheckbox],[role=menuitemradio],[role=option],[role=slider],[role=treeitem]):not(input,textarea,[data-xui-tail])`
const T = TOUCH_TARGET_SELECTOR
const TOUCH_CSS = `.xui-surface[data-xui-touch] :is(:has(>${T}:not(:only-child)),:has(>:not(:only-child)>${T}:only-child),:has(>:not(:only-child)>:only-child>${T}:only-child)){isolation:isolate}
.xui-surface[data-xui-touch] :where(${TOUCH_TARGET_SELECTOR}):not(.xui-Dialog-close){position:relative}
.xui-surface[data-xui-touch] ${TOUCH_TARGET_SELECTOR}::after{content:"";position:absolute;inset:min(0px,calc(50% - ${TOUCH_TARGET / 2}px));z-index:-1}`

/** #EXP-2685: a Row's `revealTrailing` (the core's `surface/reveal.rs`).
 *  Its trailing part's topmost Buttons and Menus are `display: none` until
 *  the row is revealed: hovered, keyboard-focused (on it or inside its
 *  trailing part) or holding an open Menu there; `swap` also hides the
 *  items beside them that hold no control while revealed. Tab inside such a
 *  row is `web/row-reveal.ts`'s. */
const REVEAL_ROW = `[data-xui-part="Row/root"]`
const REVEAL_TRAIL = `[data-xui-part="Row/trailing"]`
const REVEAL_CONTROL = `:is([data-xui-c="Button"],[data-xui-c="Menu"])`
const REVEALED = `:is(:hover,[data-xs~="hover"],[data-xui-reveal-hold],:focus-visible,[data-xs~="focus"],:has(>${REVEAL_TRAIL} :is(:focus-visible,[data-xs~="focus"],[data-xui-c="Menu"]>[aria-expanded="true"])))`
const REVEAL_TOP = `${REVEAL_CONTROL}:not(${REVEAL_TRAIL} ${REVEAL_CONTROL} *)`
const REVEAL_REST = `:not(${REVEAL_CONTROL}):not(:has(${REVEAL_CONTROL}))`
export const REVEAL_CSS = `${REVEAL_ROW}[data-m-reveal-trailing]:not(${REVEALED})>${REVEAL_TRAIL} ${REVEAL_TOP}{display:none!important}
${REVEAL_ROW}[data-m-reveal-trailing="swap"]${REVEALED}>${REVEAL_TRAIL}:has(${REVEAL_CONTROL})>${REVEAL_REST},${REVEAL_ROW}[data-m-reveal-trailing="swap"]${REVEALED}>${REVEAL_TRAIL} :not(${REVEAL_CONTROL}):has(${REVEAL_CONTROL}):not(${REVEAL_TRAIL} ${REVEAL_CONTROL} *)>${REVEAL_REST}{display:none!important}`

/** #EDE-301 (src/focus-recipe.ts, fixtures/focus-ring.json): THE keyboard
 *  focus outline, 1 px of `ring` 1 px outside the box (it follows the
 *  corners); a destructive Button's in `destructive`; under more contrast
 *  2 px of `foreground`. Keyboard only: `:focus-visible` minus the quiet
 *  marks, and a text field only when Tab brought the focus there
 *  (`data-xui-key-focus`, focus.ts `watchFocusModality`): a click or an
 *  autofocus leaves it its `strokeActive` edge alone. */
const FOCUS_ON = `:is(:focus-visible:not([data-xui-quiet-focus]),:is(button,a[href],[tabindex]:not([tabindex="-1"]))[data-xs~="focus"])`
const FOCUS_TARGETS = `:is(.xui-el:not([data-xui-c="Input"],[data-xui-c="Textarea"],[data-xui-c="NumberField"],[data-xui-c="ChipInput"]),.xui-Menu-trigger,.xui-Resizable-handle,.xui-ChoiceTiles-tile,a.xui-CodeBlock-lineNumber,.xui-chart-svg,.xui-JobGraph-node,.xui-Graph-node)`
const FIELD_TARGETS = `:is(.xui-Input-field,.xui-Textarea-field,.xui-NumberField-field,.xui-ChipInput-field)`
const FIELD_ON = `:is([data-xui-key-focus],:has([data-xui-key-focus]),.xui-el[data-xs~="focus"],.xui-el[data-xs~="focus"] *)`
export const FOCUS_OUTLINE_CSS = `${FOCUS_TARGETS}${FOCUS_ON},${FIELD_TARGETS}${FIELD_ON}{outline:${FOCUS_RING.width}px solid var(--xui-color-${FOCUS_RING.color});outline-offset:${FOCUS_RING.offset}px}
[data-xui-c="Button"][data-r-variant="destructive"].xui-el${FOCUS_ON}{outline-color:var(--xui-color-${FOCUS_RING.destructiveColor})}
.xui-el.xui-Row-root[data-xui-part="Row/root"]${FOCUS_ON}{outline-offset:-${FOCUS_RING.width}px}
[data-xui-contrast="more"] .xui-el.xui-Row-root[data-xui-part="Row/root"]${FOCUS_ON}{outline-offset:-${FOCUS_RING.contrastWidth}px!important}
[data-xui-contrast="more"] :is(${FOCUS_TARGETS}${FOCUS_ON},${FIELD_TARGETS}${FIELD_ON}){outline:${FOCUS_RING.contrastWidth}px solid var(--xui-color-${FOCUS_RING.contrastColor})!important;outline-offset:${FOCUS_RING.offset}px!important}
[data-xui-part="Row/root"][data-m-selected="true"]::before{content:"";position:absolute;inset-block:0;inset-inline-start:0;width:${FOCUS_RING.markerWidth}px;background:var(--xui-color-${FOCUS_RING.markerColor});border-start-start-radius:inherit;border-end-start-radius:inherit;pointer-events:none}`

export const BASE_CSS = `@layer xui-base, xui-recipe, xui-node, xui-part, xui-author;
${ANIMATION_PROPERTIES_CSS}
@layer xui-base{
${ROUND2_CSS}
.xui-surface{display:block;position:relative;font-family:var(--xui-font-sans);color:var(--xui-color-foreground);font-size:var(--xui-type-size-sm);line-height:var(--xui-type-lineHeight-sm);-webkit-font-smoothing:antialiased}
.xui-surface *{box-sizing:border-box}
.xui-container{container-type:inline-size;container-name:xui;width:100%;position:relative}
[data-xui-c="Embed"].xui-el>.xui-surface{flex:1 1 0%;min-width:0}
:where([data-xui-part]){border:0 solid transparent}
.xui-el{box-sizing:border-box;display:flex;flex-direction:row;position:relative;margin:0;padding:0;border:0 solid transparent;min-width:auto;min-height:auto;font:inherit;color:inherit;background:transparent;text-align:start;text-decoration:none;outline:0 solid transparent;appearance:none;-webkit-appearance:none}
button:where([data-xui-part],.xui-calendar-nav,.xui-table-sort,.xui-carousel-nav){margin:0;padding:0;border:0 solid transparent;background:transparent;color:inherit;font:inherit;appearance:none;-webkit-appearance:none}
${FOCUS_OUTLINE_CSS}
.xui-surface ::highlight(xui-match){background-color:var(--xui-color-match)}
.xui-surface ::highlight(xui-match-current){background-color:var(--xui-color-matchCurrent)}
.xui-KeyRecorder-field[data-m-recording="true"]:focus-visible{outline:none}
.xui-leaf{flex-direction:column}
${TOUCH_CSS}
.xui-leaf>.xui-measured{flex-shrink:0}
[data-xui-c="Text"].xui-el{display:block;white-space:pre-wrap;overflow-wrap:anywhere}
[data-xui-c="Text"][data-lines="1"].xui-el{white-space:nowrap;overflow:clip;text-overflow:ellipsis;min-width:0}
[data-xui-c="Text"][data-clamp].xui-el{display:-webkit-box;-webkit-box-orient:vertical;overflow:clip}
[data-xui-c="Text"][data-xui-align="start"].xui-el{text-align:start}
[data-xui-c="Text"][data-xui-align="center"].xui-el{text-align:center}
[data-xui-c="Text"][data-xui-align="end"].xui-el{text-align:end}
[data-xui-c="Text"][data-xui-dropcap].xui-el{display:flow-root}
[data-xui-c="Button"].xui-el,[data-xui-c="Toggle"].xui-el,[data-xui-c="Link"].xui-el{display:inline-flex;align-items:center;justify-content:center;white-space:nowrap;cursor:pointer;user-select:none;flex-shrink:0;transition:background-color var(--xui-motion-fast) var(--xui-ease-standard,ease),color var(--xui-motion-fast) var(--xui-ease-standard,ease),opacity var(--xui-motion-fast) var(--xui-ease-standard,ease),border-color var(--xui-motion-fast) var(--xui-ease-standard,ease),scale var(--xui-motion-fast) var(--xui-ease-standard,ease)}
[data-xui-c="Button"].xui-el:disabled,[data-xui-c="Toggle"].xui-el:disabled{cursor:default;pointer-events:none}
[data-xui-c="Link"].xui-el{text-decoration:underline;text-underline-offset:3px}
.xui-Button-icon,.xui-Button-spinner,.xui-Toggle-icon{display:inline-flex;align-items:center;justify-content:center;flex-shrink:0}
.xui-Button-icon>svg,.xui-Toggle-icon>svg,.xui-Button-spinner>svg,.xui-icon>svg{width:100%;height:100%}
.xui-icon{display:inline-flex;align-items:center;justify-content:center;flex-shrink:0}
[data-xui-c="Icon"].xui-el{display:inline-flex;align-items:center;justify-content:center;flex-shrink:0}
[data-xui-c="Icon"].xui-el>svg{width:100%;height:100%}
[data-xui-c="Image"].xui-el{overflow:clip}
[data-xui-c="Image"].xui-el>img{display:block;position:absolute;inset:0;width:100%;height:100%}
.xui-image-placeholder{display:flex;align-items:center;justify-content:center;width:100%;height:100%;min-height:24px;background:repeating-linear-gradient(45deg,color-mix(in srgb,currentColor 12%,transparent) 0 6px,color-mix(in srgb,currentColor 4%,transparent) 6px 12px);color:var(--xui-color-mutedForeground);font-size:var(--xui-type-size-xs)}
[data-xui-c="Video"].xui-el{overflow:clip;background-color:#000000d9}
.xui-media-sizer{display:block;max-width:100%;height:0;flex:0 1 auto;visibility:hidden;pointer-events:none}
.xui-zoom-placeholder{position:absolute;left:0;top:0;right:0;bottom:0;display:flex;flex-direction:column;align-items:center;justify-content:center;gap:4px;pointer-events:none;background-color:color-mix(in srgb,var(--xui-color-mutedForeground) 8%,transparent);color:color-mix(in srgb,var(--xui-color-mutedForeground) 60%,transparent)}
.xui-zoom-placeholder>svg{width:20px;height:20px;flex-shrink:0}
.xui-zoom-placeholder>span{max-width:100%;font-size:12px;line-height:16px;font-weight:400;white-space:nowrap;overflow:clip;text-overflow:ellipsis}
[data-xui-c="Video"].xui-el>video{display:block;position:absolute;inset:0;width:100%;height:100%;object-fit:contain}
[data-xui-c="AudioPlayer"].xui-el>audio{display:none}
.xui-video-poster{position:absolute;inset:0;display:block;width:100%;height:100%;object-fit:cover;pointer-events:none}
.xui-media-play{display:flex;align-items:center;justify-content:center;flex:none;padding:0;border:0;border-radius:9999px;cursor:pointer}
.xui-media-play:disabled{cursor:default}
.xui-media-play>svg{fill:currentColor}
.xui-media-play[data-size="lg"]{position:absolute;inset:0;margin:auto;width:44px;height:44px;background-color:#ffffff2e;color:#ffffff}
.xui-media-play[data-size="lg"]>svg{width:20px;height:20px}
.xui-media-play[data-size="sm"]{width:28px;height:28px;background-color:var(--xui-color-foreground);color:var(--xui-color-background)}
.xui-media-play[data-size="sm"]>svg{width:14px;height:14px}
.xui-video-duration{position:absolute;bottom:6px;inset-inline-end:8px;padding:0 6px;border-radius:4px;background-color:#00000099;color:#ffffff;font-size:12px;line-height:18px;font-variant-numeric:tabular-nums}
.xui-AudioPlayer-controls{display:flex;flex-direction:row;align-items:center;gap:8px;width:100%;flex-shrink:0;padding:0 8px;border-radius:9999px;background-color:var(--xui-color-muted)}
[data-xui-c="AudioPlayer"][data-r-size="compact"].xui-el{width:fit-content;max-width:100%;flex:none}
.xui-AudioPlayer-controls[data-r-size="compact"]{width:auto;padding:0 10px 0 2px}
.xui-audio-clock[data-reserve]{display:inline-grid;justify-items:start}
.xui-audio-clock[data-reserve]::before{content:attr(data-reserve);visibility:hidden;grid-area:1/1}
.xui-audio-clock[data-reserve]>span{grid-area:1/1}
.xui-audio-clock[data-failed]{color:var(--xui-color-destructive)}
.xui-audio-progress{flex:1 1 0;height:4px;border-radius:9999px;overflow:hidden;background-color:color-mix(in srgb,var(--xui-color-mutedForeground) 35%,transparent)}
.xui-audio-progress>span{display:block;height:100%;background-color:var(--xui-color-foreground)}
.xui-audio-wave{flex:1 1 0;min-width:0;height:24px;display:flex;align-items:center;cursor:pointer;touch-action:none}
.xui-audio-wave>svg{display:block;overflow:visible}
.xui-audio-wave:dir(rtl)>svg,[data-xui-c="Ring"].xui-el:dir(rtl)>svg{transform:scaleX(-1)}
.xui-audio-wave rect{fill:color-mix(in srgb,var(--xui-color-mutedForeground) 35%,transparent)}
.xui-audio-wave rect[data-played]{fill:var(--xui-color-foreground)}
.xui-audio-clock{font-size:12px;color:var(--xui-color-mutedForeground);font-variant-numeric:tabular-nums;white-space:nowrap}
[data-xui-c="Avatar"].xui-el{overflow:clip;flex-shrink:0;align-items:center;justify-content:center}
.xui-Avatar-image{width:100%;height:100%;object-fit:cover;object-position:calc(50% + 0px) 50%;border-radius:inherit}
.xui-Avatar-fallback{display:flex;align-items:center;justify-content:center;width:100%;height:100%;border-radius:inherit;text-transform:uppercase;user-select:none}
[data-xui-c="List"].xui-el{flex-direction:column;overflow:auto;min-height:0}
[data-xui-c="List"][data-r-direction="horizontal"].xui-el{flex-direction:row}
.xui-List-divider{flex-shrink:0;align-self:stretch;border-style:solid;border-width:0}
.xui-list-window{position:relative;width:100%;flex-shrink:0}
.xui-list-window[data-axis="horizontal"]{width:auto;align-self:flex-start}
.xui-list-item{position:absolute;left:0;right:0}
.xui-list-window[data-axis="horizontal"]>.xui-list-item{left:auto;right:auto;top:0}
.xui-list-row{display:flex;flex-direction:column;position:relative}
.xui-list-row[data-axis="horizontal"]{flex-direction:row}
.xui-list-gap{position:absolute;display:flex;pointer-events:none}
.xui-list-gap[data-axis="vertical"]{left:0;right:0;flex-direction:column;transform:translateY(-50%)}
.xui-list-gap[data-axis="horizontal"]{top:0;bottom:0;flex-direction:row;transform:translateX(-50%)}
.xui-list-gap[data-axis="horizontal"]:dir(rtl){transform:translateX(50%)}
.xui-list-gap[data-axis="horizontal"]>.xui-List-divider{width:var(--xui-control-hairline,1px) !important;height:auto !important}
.xui-List-section{display:flex;flex-direction:row;align-items:center;flex-shrink:0}
[data-xui-c="Resizable"].xui-el{flex-direction:row;align-items:stretch;min-width:0;min-height:0}
[data-xui-c="Resizable"][data-orientation="vertical"].xui-el{flex-direction:column}
.xui-Resizable-panel{display:flex;flex-direction:column;min-width:0;min-height:0;overflow:clip}
.xui-Resizable-handle{position:relative;display:flex;align-items:center;justify-content:center;flex:0 0 var(--xui-control-hairline);min-width:0;min-height:0;touch-action:none;user-select:none;outline:none;z-index:1}
[data-orientation="horizontal"]>.xui-Resizable-handle{cursor:col-resize}
[data-orientation="vertical"]>.xui-Resizable-handle{cursor:row-resize}
.xui-resize-hit{position:absolute}
[data-orientation="horizontal"]>.xui-Resizable-handle>.xui-resize-hit{top:0;bottom:0;left:50%;transform:translateX(-50%)}
[data-orientation="vertical"]>.xui-Resizable-handle>.xui-resize-hit{left:0;right:0;top:50%;transform:translateY(-50%)}
.xui-Resizable-grip{flex:none;pointer-events:none}
[data-xui-c="Carousel"].xui-el{flex-direction:column;overflow:clip}
.xui-carousel-track{display:flex;flex-direction:row;overflow-x:auto;scroll-snap-type:x mandatory;scrollbar-width:none;gap:var(--xui-spacing-sm)}
.xui-carousel-track::-webkit-scrollbar{display:none}
.xui-Carousel-page{flex:0 0 100%;scroll-snap-align:start;display:flex;flex-direction:column}
.xui-carousel-dots{display:flex;justify-content:center;gap:var(--xui-spacing-xs);padding-top:var(--xui-spacing-sm)}
.xui-Carousel-indicator{width:6px;height:6px;border-radius:9999px;background:var(--xui-color-border);padding:0;cursor:pointer}
.xui-Carousel-indicator[data-xs~="selected"]{background:var(--xui-color-primary)}
.xui-carousel-stage{position:relative;display:flex;flex-direction:column;min-width:0}
.xui-Carousel-counter{position:absolute;top:var(--xui-spacing-sm);inset-inline-end:var(--xui-spacing-sm);z-index:1;pointer-events:none;display:inline-flex;align-items:center;white-space:nowrap;font-variant-numeric:tabular-nums}
.xui-Carousel-thumbnails{display:flex;flex-direction:row;justify-content:flex-start;flex-shrink:0;overflow-x:auto;scrollbar-width:none}
.xui-Carousel-thumbnails::-webkit-scrollbar{display:none}
.xui-Carousel-thumbnail{position:relative;flex:0 0 auto;overflow:hidden;cursor:pointer;padding:0;border-style:solid}
.xui-carousel-thumb{position:absolute;inset:0;display:block;width:100%;height:100%;object-fit:cover;pointer-events:none}
.xui-carousel-thumb-fallback{position:absolute;inset:0;display:flex;align-items:center;justify-content:center;color:var(--xui-color-mutedForeground);pointer-events:none}
.xui-carousel-thumb-fallback>svg{width:var(--xui-control-iconMd);height:var(--xui-control-iconMd)}
[data-xui-c="Tabs"].xui-el{flex-direction:column}
.xui-Tabs-list{display:flex;flex-direction:row;align-self:flex-start;flex-shrink:0}
.xui-Tabs-list[data-fill="true"]{align-self:stretch}
.xui-Tabs-tab{display:inline-flex;flex-direction:column;align-items:center;justify-content:center;gap:var(--xui-spacing-xs);cursor:pointer;white-space:nowrap;flex:0 0 auto;position:relative}
.xui-Tabs-list[data-fill="true"]>.xui-Tabs-tab{flex:1 1 0}
.xui-Tabs-tab-body{display:inline-flex;align-items:center;gap:var(--xui-spacing-xs)}
.xui-Tabs-close,.xui-Tabs-new{display:inline-flex;align-items:center;justify-content:center;align-self:center;flex-shrink:0;cursor:pointer;padding:0;border:0}
.xui-Tabs-close>svg{width:12px;height:12px}
.xui-Tabs-new>svg{width:16px;height:16px}
.xui-Tabs-content{display:flex;flex-direction:column;outline:none}
.xui-Tabs-content[hidden]{display:none}
.xui-Tabs-list[data-r-variant="strip"]{align-self:stretch;align-items:center}
.xui-Tabs-item{display:flex;flex-direction:row;align-items:center;flex-shrink:0;min-width:0;max-width:${TAB_STRIP_MAX_WIDTH}px}
.xui-Tabs-item>.xui-Tabs-tab{flex-direction:row;flex-shrink:1;min-width:0;touch-action:pan-y}
.xui-Tabs-item .xui-Tabs-tab-body{min-width:0}
.xui-Tabs-item .xui-Tabs-tab-body>span:not([data-count]){min-width:0;overflow:hidden;text-overflow:ellipsis}
.xui-Tabs-more{display:inline-flex;align-items:center;justify-content:center;flex-shrink:0;cursor:pointer;white-space:nowrap;font-variant-numeric:tabular-nums}
.xui-Tabs-item:has(>.xui-Tabs-close){padding-inline-end:var(--xui-spacing-xs) !important}
.xui-Tabs-item>.xui-Tabs-tab:has(+.xui-Tabs-close){padding-inline-end:var(--xui-spacing-xs) !important}
.xui-Tabs-item[data-folded],.xui-Tabs-more[data-folded]{position:absolute;top:0;inset-inline-start:0;visibility:hidden;pointer-events:none}
.xui-Tabs-pager{display:flex;flex-direction:column;position:relative;overflow:hidden;touch-action:pan-y;min-width:0}
.xui-Tabs-pager>.xui-Tabs-content[data-state]{animation:none}
.xui-Tabs-pager>[data-xui-page]{position:absolute;top:0;left:0;width:100%;pointer-events:none}
.xui-Tabs-list{position:relative;isolation:isolate}
[data-xui-c="Segmented"].xui-el{isolation:isolate}
.xui-Tabs-list>.xui-Tabs-indicator,[data-xui-c="Segmented"].xui-el>.xui-Segmented-indicator{position:absolute;left:0;top:0;margin:0;min-width:0;min-height:0;max-width:none;max-height:none;flex:none;pointer-events:none;z-index:-1}
.xui-Tabs-list>.xui-Tabs-indicator:not([data-xui-placed]),[data-xui-c="Segmented"].xui-el>.xui-Segmented-indicator:not([data-xui-placed]){visibility:hidden}
[data-xui-slide]>:is(.xui-Tabs-tab,.xui-Tabs-item,.xui-Segmented-item):is([data-state="active"],[data-state="on"],[aria-current="page"],[data-xs~="selected"]):not(.xui-Tabs-indicator,.xui-Segmented-indicator){background-color:transparent !important;background-image:none !important;border-color:transparent !important;box-shadow:none !important;backdrop-filter:none !important;-webkit-backdrop-filter:none !important}
.xui-Tabs-list[data-r-variant="quiet"]{max-width:100%;min-width:0;flex-wrap:nowrap;align-items:center;overflow-x:auto;overflow-y:hidden;overscroll-behavior-x:contain;scrollbar-width:thin}
@media (hover:none){.xui-Tabs-list[data-r-variant="quiet"]{scrollbar-width:none}.xui-Tabs-list[data-r-variant="quiet"]::-webkit-scrollbar{display:none}}
[data-xui-c="Tabs"][data-r-variant="quiet"].xui-el{min-width:0}
.xui-Tabs-separator{flex:0 0 auto;align-self:center;margin:0 var(--xui-spacing-xs)}
[data-xui-c="Segmented"].xui-el{display:inline-flex;align-items:center;align-self:flex-start;flex-wrap:nowrap}
[data-xui-c="Segmented"][data-r-fill="true"].xui-el,[data-xui-c="Segmented"][data-r-variant="bar"].xui-el{align-self:stretch}
.xui-Segmented-item{display:inline-flex;align-items:center;justify-content:center;cursor:pointer;white-space:nowrap;flex:0 0 auto;min-width:0}
[data-xui-c="Segmented"][data-r-fill="true"].xui-el>.xui-Segmented-item,[data-xui-c="Segmented"][data-r-variant="bar"].xui-el>.xui-Segmented-item{flex:1 1 0}
[data-xui-c="Segmented"][data-r-variant="bar"].xui-el{align-items:stretch;height:var(--xui-control-tabBar);width:100%}
[data-xui-c="Segmented"][data-r-variant="bar"].xui-el>.xui-Segmented-item{flex-direction:column;gap:var(--xui-spacing-xxs);padding:var(--xui-spacing-xs) 0}
[data-xui-c="Segmented"][data-r-variant="bar"].xui-el .xui-Segmented-label{font-size:var(--xui-type-size-xs);line-height:var(--xui-type-lineHeight-xs);white-space:nowrap}
.xui-Segmented-icon{display:inline-flex;align-items:center;justify-content:center;flex-shrink:0}
[data-xui-c="Segmented"][data-r-orientation="vertical"].xui-el{flex-direction:column;align-items:stretch}
[data-xui-c="Segmented"][data-r-orientation="vertical"][data-r-variant="bar"].xui-el{height:auto;width:auto;align-self:flex-start}
[data-xui-c="Segmented"][data-r-orientation="vertical"].xui-el>.xui-Segmented-item{flex:0 0 auto}
.xui-Segmented-icon{position:relative}
.xui-Segmented-badge{position:absolute;top:0;left:100%;transform:translate(-50%,-50%);box-sizing:border-box;display:inline-flex;align-items:center;justify-content:center;white-space:nowrap;line-height:1;font-variant-numeric:tabular-nums;pointer-events:none}
[dir="rtl"] .xui-Segmented-badge{left:auto;right:100%;transform:translate(50%,-50%)}
.xui-Segmented-label{min-width:0;overflow:hidden;text-overflow:ellipsis}
[data-xui-c="Accordion"].xui-el{flex-direction:column}
.xui-Accordion-item{display:flex;flex-direction:column}
.xui-Accordion-trigger{display:flex;align-items:center;justify-content:space-between;width:100%;cursor:pointer;text-align:start}
.xui-Accordion-trigger>svg{transition:transform var(--xui-motion-fast) var(--xui-ease-standard,ease)}
.xui-Accordion-trigger[data-state="open"]>svg{transform:rotate(180deg)}
.xui-Accordion-content{display:flex;flex-direction:column;overflow:clip}
.xui-Accordion-content[hidden]{display:none}
.xui-Dialog-overlay,.xui-Drawer-overlay{position:fixed;inset:0;z-index:50}
.xui-Dialog-content{position:fixed;left:50%;top:50%;transform:translate(-50%,-50%);z-index:51;display:flex;flex-direction:column;width:calc(100% - 32px);max-width:512px;max-height:calc(100% - 32px);overflow:auto;outline:none}
.xui-Dialog-content[data-xui-hold]{top:calc(50% + var(--xui-dialog-h0) / 2);transform:translate(-50%,-100%);max-height:calc(50% + var(--xui-dialog-h0) / 2 - 16px)}
.xui-Dialog-content[data-r-size="panel"]{width:min(max(860px,80%),1200px,calc(100% - 32px));max-width:none;height:min(max(600px,85%),860px,calc(100% - 32px));max-height:none;overflow:hidden}
.xui-Dialog-content[data-r-size="panel"]>.xui-overlay-body{flex:1 1 auto;min-height:0;gap:0}
.xui-Dialog-content[data-r-size="panel"]>.xui-overlay-body>*{flex:1 1 0;min-height:0}
.xui-Dialog-content[data-r-size="panel"][data-xui-sheet]{left:0;top:0;transform:none;width:100%;height:100%}
.xui-Dialog-content[data-r-size="panel"][data-xui-sheet]>.xui-Dialog-close{top:calc(var(--xui-spacing-sm) + env(safe-area-inset-top,0px));inset-inline-end:calc(var(--xui-spacing-sm) + env(safe-area-inset-right,0px))}
.xui-Drawer-content{position:fixed;z-index:51;display:flex;flex-direction:column;overflow:auto;outline:none}
.xui-Drawer-content[data-side="bottom"]{left:0;right:0;bottom:0;max-height:85%}
.xui-Drawer-content[data-side="top"]{left:0;right:0;top:0;max-height:85%}
.xui-Drawer-content[data-side="left"]{left:0;top:0;bottom:0;width:min(85%,360px)}
.xui-Drawer-content[data-side="right"]{right:0;top:0;bottom:0;width:min(85%,360px)}
.xui-Drawer-handle{align-self:center;width:36px;height:4px;border-radius:9999px;background:var(--xui-color-border);flex-shrink:0}
.xui-overlay-head{display:contents}
.xui-overlay-head>*{margin:0}
.xui-overlay-body{display:flex;flex-direction:column;gap:var(--xui-spacing-md);min-height:0}
.xui-Dialog-footer,.xui-Drawer-footer{display:flex;flex-direction:row;justify-content:flex-end;flex-wrap:wrap}
.xui-Dialog-close{position:absolute;top:var(--xui-spacing-sm);inset-inline-end:var(--xui-spacing-sm);display:inline-flex;align-items:center;justify-content:center;cursor:pointer;padding:0}
.xui-Dialog-close>svg{width:16px;height:16px}
.xui-Popover-content,.xui-Tooltip-content,.xui-Menu-content,.xui-Select-content,.xui-TimePicker-list{z-index:52;display:flex;flex-direction:column;outline:none;max-height:var(--radix-popper-available-height,320px);overflow:auto}
.xui-Popover-content{gap:var(--xui-spacing-md)}
.xui-Tooltip-content{max-width:280px}
.xui-Menu-item,.xui-Select-item,.xui-TimePicker-item{display:flex;align-items:center;cursor:pointer;user-select:none;white-space:nowrap;outline:none}
.xui-Menu-item[data-disabled],.xui-Select-item[data-disabled],.xui-Select-item[aria-disabled="true"]{pointer-events:none}
.xui-Menu-item>svg,.xui-Select-item>svg{width:16px;height:16px;flex-shrink:0}
.xui-Menu-separator{align-self:stretch;flex-shrink:0}
.xui-Menu-label{display:flex;align-items:center}
.xui-Menu-trigger{display:inline-flex;align-items:center;justify-content:center;white-space:nowrap;flex-shrink:0;cursor:pointer}
[data-xui-overlay-root].xui-el{flex-direction:row;align-self:auto;align-items:flex-start}
[data-xui-overlay-root="stretch"].xui-el{align-items:stretch}
[data-xui-overlay-root="none"].xui-el{display:contents}
[data-xui-hosted]>[data-radix-popper-content-wrapper]{position:static!important;transform:none!important;min-width:0!important}
[data-radix-popper-content-wrapper]:has(>[data-xui-sheet]){position:fixed!important;inset:auto 0 0 0!important;transform:none!important;min-width:0!important}
.xui-Drawer-content[data-xui-sheet]{max-height:85dvh!important}
.xui-Drawer-content[data-xui-sheet]>.xui-Menu-item{white-space:normal;flex-shrink:0}
.xui-Drawer-content[data-xui-sheet]>.xui-Select-body{flex:1 1 auto}
.xui-Drawer-content[data-xui-sheet] .xui-Select-listbox{max-height:none;flex:1 1 auto;min-height:0}
.xui-Select-listbox>.xui-Menu-separator{margin:var(--xui-spacing-xs) 0}
@media (hover:none){[data-xui-part="Row/root"]:has([data-xui-c="Menu"][data-r-open-on="press"]){-webkit-touch-callout:none;-webkit-user-select:none;user-select:none}}
${REVEAL_CSS}
.xui-trigger{display:flex;flex-direction:row;align-items:stretch;flex:1 1 auto;min-width:0}
.xui-Tooltip-anchor{display:flex;flex-direction:row;flex:1 1 auto;min-width:0}
.xui-field-column{display:flex;flex-direction:column;gap:var(--xui-spacing-xs);min-width:0}
.xui-field-row{display:flex;flex-direction:row;align-items:flex-start;gap:var(--xui-spacing-sm);min-width:0}
.xui-field-text{display:flex;flex-direction:column;gap:var(--xui-spacing-xxs);min-width:0}
[data-xui-c="Input"].xui-el,[data-xui-c="Textarea"].xui-el,[data-xui-c="Select"].xui-el,[data-xui-c="DatePicker"].xui-el,[data-xui-c="DateRangePicker"].xui-el,[data-xui-c="TimePicker"].xui-el,[data-xui-c="NumberField"].xui-el,[data-xui-c="ChipInput"].xui-el,[data-xui-c="FileUpload"].xui-el,[data-xui-c="Slider"].xui-el,[data-xui-c="Radio"].xui-el,[data-xui-c="Composer"].xui-el{flex-direction:column;gap:var(--xui-spacing-xs);min-width:0}
[data-xui-c="Checkbox"].xui-el{flex-direction:row;align-items:flex-start;gap:var(--xui-spacing-sm);cursor:pointer}
[data-xui-c="Checkbox"].xui-el>.xui-field-text{flex:1 1 0%}
.xui-Checkbox-box{margin-top:max(0px,calc((var(--xui-type-lineHeight-sm) - var(--xui-control-checkbox)) / 2))}
[data-xui-c="Switch"].xui-el{flex-direction:row;align-items:center;cursor:pointer}
.xui-Switch-body{display:flex;flex-direction:column;gap:var(--xui-spacing-xxs);flex:1 1 0%;min-width:0}
.xui-Input-field,.xui-Textarea-field{display:block;width:100%;min-width:0;margin:0;outline:none;appearance:none;border:0 solid transparent;background:transparent;color:inherit;font:inherit}
.xui-Input-field::placeholder,.xui-Textarea-field::placeholder,.xui-Composer-field::placeholder{color:var(--xui-color-mutedForeground)}
.xui-Input-field[data-r-variant="row"]{display:flex;flex-direction:row;align-items:center;cursor:text}
.xui-Input-field[data-r-variant="row"]>.xui-Input-label{flex:0 0 auto;white-space:nowrap;cursor:inherit}
.xui-Input-rowfield{display:block;flex:1 1 auto;align-self:stretch;width:auto;min-width:0;margin:0;padding:0;outline:none;appearance:none;border:0;background:transparent;font:inherit;text-align:end;color:color-mix(in srgb,currentColor 70%,transparent)}
.xui-Input-rowfield::placeholder{color:var(--xui-color-mutedForeground)}
.xui-Input-field[data-r-type="search"]:not([data-r-variant="row"]):not(input){display:flex;flex-direction:row;align-items:center;cursor:text}
.xui-Input-field[data-r-type="search"]>.xui-Input-icon{flex-shrink:0}
.xui-Input-searchfield{display:block;flex:1 1 auto;align-self:stretch;width:auto;min-width:0;margin:0;padding:0;outline:none;appearance:none;border:0;background:transparent;color:inherit;font:inherit}
.xui-Input-searchfield::placeholder{color:var(--xui-color-mutedForeground)}
.xui-Input-searchfield::-webkit-search-decoration{appearance:none}
.xui-Textarea-field{resize:none;line-height:var(--xui-type-lineHeight-sm);padding-top:var(--xui-spacing-sm);padding-bottom:var(--xui-spacing-sm)}
.xui-Input-label,.xui-Textarea-label,.xui-Select-label,.xui-DatePicker-label,.xui-DateRangePicker-label,.xui-TimePicker-label,.xui-NumberField-label,.xui-ChipInput-label,.xui-FileUpload-label,.xui-Slider-label,.xui-Radio-label,.xui-Checkbox-label,.xui-Switch-label{display:block;cursor:inherit}
.xui-Select-trigger,.xui-DatePicker-trigger,.xui-DateRangePicker-trigger,.xui-TimePicker-trigger{display:flex;flex-direction:row;align-items:center;justify-content:space-between;gap:var(--xui-spacing-sm);width:100%;min-width:0;cursor:pointer;text-align:start;white-space:nowrap}
.xui-Select-trigger>span,.xui-DatePicker-trigger>span,.xui-DateRangePicker-trigger>span,.xui-TimePicker-trigger>span{overflow:clip;text-overflow:ellipsis;min-width:0;flex:1 1 auto}
.xui-Select-trigger>svg,.xui-DatePicker-trigger>svg,.xui-DateRangePicker-trigger>svg,.xui-TimePicker-trigger>svg{width:16px;height:16px;flex-shrink:0;opacity:.6}
.xui-Select-trigger[data-r-trigger-variant="row"]>.xui-Select-label{flex:0 0 auto}
.xui-Select-trigger[data-r-trigger-variant="row"]>.xui-Select-spacer{flex:1 1 0;min-width:0}
.xui-Select-trigger[data-r-trigger-variant="row"]>.xui-Select-button,.xui-Select-control>.xui-Select-button{display:flex;flex-direction:row;align-items:center;flex:0 1 auto;min-width:0;overflow:visible}
.xui-Select-labels{display:flex;flex-direction:column;flex:0 1 auto;min-width:0;white-space:normal}
.xui-Select-labels>.xui-Select-description{display:block;max-width:${LAYOUT_CONSTANTS.selectRowDescriptionMaxWidth}px}
.xui-Select-control{display:flex;flex-direction:row;align-items:center;justify-content:flex-end;flex:1 1 0}
.xui-Select-button>span{overflow:clip;text-overflow:ellipsis;min-width:0;flex:0 1 auto;max-width:${LAYOUT_CONSTANTS.selectRowValueMaxWidth}px}
.xui-Select-button>svg{width:16px;height:16px;flex-shrink:0}
.xui-Select-search{display:flex;align-items:center;box-sizing:border-box;width:100%;min-width:0;flex-shrink:0;margin:0;padding:var(--xui-spacing-xs) var(--xui-spacing-sm);gap:var(--xui-spacing-xs);border:0;border-bottom:1px solid var(--xui-color-border);background:transparent;color:inherit;font:inherit}
.xui-Select-check{display:inline-flex;margin-inline-start:auto;flex-shrink:0}
.xui-Select-trigger:is([data-r-trigger-variant="pill"],[data-r-trigger-variant="inline"],[data-r-trigger-variant="subtle"]){width:auto;max-width:100%;align-self:flex-start;justify-content:flex-start}
[data-xui-c="Select"][data-r-trigger-variant="subtle"]{min-width:0}
.xui-Select-trigger:is([data-r-trigger-variant="pill"],[data-r-trigger-variant="button"],[data-r-trigger-variant="inline"],[data-r-trigger-variant="subtle"])>svg{opacity:1}
.xui-Select-item[data-mono]{font-family:var(--xui-font-mono)}
.xui-Select-clear{display:inline-flex;align-items:center;justify-content:center;flex-shrink:0;margin:0;padding:0;border:0;background:transparent;cursor:pointer;color:var(--xui-color-mutedForeground)}
.xui-Select-clear>svg{flex-shrink:0}
.xui-Select-item>.xui-Select-trailing{flex-shrink:0;color:var(--xui-color-mutedForeground);font-family:var(--xui-font-sans)}
.xui-Select-item>span:not(.xui-Select-check){min-width:0;overflow:clip;text-overflow:ellipsis}
.xui-Select-itemIcon{display:inline-flex;align-items:center;justify-content:center;flex-shrink:0}
.xui-Select-itemIcon>svg{width:100%;height:100%}
.xui-Select-item>.xui-Select-itemText{display:flex;flex-direction:column;flex:1 1 auto;min-width:0}
.xui-Select-itemHint{margin-inline-start:auto;flex-shrink:0;white-space:nowrap}
.xui-Select-itemHint+.xui-Select-check{margin-inline-start:0}
/* #EXP-2161: an option section's heading (web's picker group heading): a text row, never picked; under a row the group gap. */
.xui-Select-sectionHeading{display:block;flex-shrink:0;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;cursor:default;user-select:none}
.xui-Select-item+.xui-Select-sectionHeading{margin-top:${LAYOUT_CONSTANTS.selectSectionGap}px}
.xui-Select-itemLabel,.xui-Select-itemDescription{display:block;min-width:0;overflow:clip;text-overflow:ellipsis;white-space:nowrap}
.xui-Checkbox-box{display:inline-flex;align-items:center;justify-content:center;flex-shrink:0;padding:0;cursor:pointer}
.xui-Checkbox-check{display:inline-flex;align-items:center;justify-content:center}
.xui-Checkbox-check>svg{width:100%;height:100%}
[data-xui-c="Radio"][data-r-orientation="horizontal"].xui-el>.xui-radio-items{flex-direction:row;flex-wrap:wrap}
.xui-radio-items{display:flex;flex-direction:column;gap:inherit}
.xui-radio-row{display:flex;align-items:center;gap:var(--xui-spacing-sm);cursor:pointer}
.xui-Radio-item{display:inline-flex;align-items:center;justify-content:center;flex-shrink:0;padding:0;cursor:pointer}
.xui-ChoiceTiles-tile{display:flex;flex-direction:column;align-items:stretch;min-width:0;margin:0;font:inherit;color:inherit;text-align:start;appearance:none;-webkit-appearance:none;cursor:pointer;outline:none}
.xui-ChoiceTiles-tile:disabled{cursor:not-allowed}
.xui-ChoiceTiles-picture{position:relative;display:flex;align-items:center;justify-content:center;align-self:stretch;aspect-ratio:1.6;flex-shrink:0;min-width:0;overflow:clip;color:var(--xui-color-mutedForeground)}
.xui-ChoiceTiles-picture>img{display:block;position:absolute;inset:0;width:100%;height:100%;object-fit:cover}
.xui-ChoiceTiles-picture>svg{width:var(--xui-control-iconMd);height:var(--xui-control-iconMd);opacity:.6}
.xui-ChoiceTiles-label,.xui-ChoiceTiles-description{display:block;min-width:0;overflow-wrap:anywhere;white-space:pre-wrap}
.xui-ChoiceTiles-error{grid-column:1/-1;display:flex;flex-direction:column;gap:2px}
.xui-Switch-track{display:inline-flex;align-items:center;flex-shrink:0;padding:2px;cursor:pointer;transition:background-color var(--xui-motion-fast) var(--xui-ease-standard,ease)}
.xui-Switch-thumb{display:block;transition:transform var(--xui-motion-fast) var(--xui-ease-standard,ease);transform:translateX(0)}
.xui-Switch-track[data-state="checked"]>.xui-Switch-thumb{transform:translateX(var(--xui-switch-travel,12px))}
.xui-Switch-track[data-state="checked"]>.xui-Switch-thumb:dir(rtl){transform:translateX(calc(-1 * var(--xui-switch-travel,12px)))}
.xui-slider-head{display:flex;justify-content:space-between;gap:var(--xui-spacing-sm)}
.xui-Slider-track{position:relative;display:flex;align-items:center;width:100%;flex-grow:1;overflow:visible;touch-action:none;user-select:none}
.xui-slider-root{display:flex;align-items:center;width:100%;min-height:var(--xui-control-slider);touch-action:none;user-select:none;position:relative}
.xui-Slider-range{position:absolute;height:100%;left:0;border-radius:inherit}
.xui-Slider-thumb{display:block;cursor:grab;outline:none}
.xui-slider-row{display:flex;align-items:center;gap:var(--xui-spacing-sm);width:100%;min-width:0}
.xui-slider-row>.xui-slider-root{flex:1 1 0;width:auto;min-width:0}
.xui-Slider-icon{display:inline-flex;flex-shrink:0}
.xui-Slider-icon>svg{width:100%;height:100%}
.xui-Slider-end{flex-shrink:0;text-align:end;white-space:nowrap}
.xui-DatePicker-calendar,.xui-DateRangePicker-calendar{display:flex;flex-direction:column;gap:var(--xui-spacing-sm);padding:var(--xui-spacing-sm)}
.xui-calendar-head{display:flex;align-items:center;justify-content:space-between;gap:var(--xui-spacing-sm);font-weight:var(--xui-type-weight-medium)}
.xui-calendar-nav{display:inline-flex;align-items:center;justify-content:center;width:28px;height:28px;border-radius:var(--xui-radius-sm);cursor:pointer;padding:0}
.xui-calendar-nav:hover{background:var(--xui-color-accent)}
.xui-calendar-nav>svg{width:16px;height:16px}
.xui-calendar-grid{display:grid;grid-template-columns:repeat(7,32px);gap:2px}
.xui-calendar-weekday{display:flex;align-items:center;justify-content:center;height:24px;font-size:var(--xui-type-size-xs);color:var(--xui-color-mutedForeground)}
.xui-DatePicker-day,.xui-DateRangePicker-day{display:flex;align-items:center;justify-content:center;width:32px;height:32px;border-radius:var(--xui-radius-sm);cursor:pointer;padding:0;font-size:var(--xui-type-size-sm)}
.xui-DatePicker-day:hover,.xui-DateRangePicker-day:hover{background:var(--xui-color-accent)}
.xui-DatePicker-day[data-xs~="selected"],.xui-DateRangePicker-day[data-xs~="selected"]{background:var(--xui-color-primary);color:var(--xui-color-primaryForeground)}
.xui-DatePicker-day:disabled,.xui-DateRangePicker-day:disabled{opacity:.3;cursor:default;pointer-events:none}
.xui-Composer-field{display:block;width:100%;min-width:0;margin:0;padding:0;outline:none;border:0;background:transparent;color:inherit;font:inherit;resize:none;max-height:200px}
.xui-composer-bar{display:flex;align-items:center;justify-content:flex-end;gap:var(--xui-spacing-xs)}
.xui-composer-leading{display:flex;align-items:center;flex-shrink:0;margin-inline-end:auto}
.xui-composer-trailing{display:flex;align-items:center;flex-shrink:0}
.xui-Composer-attachment{display:inline-flex;align-items:center;justify-content:center;cursor:pointer;padding:0}
.xui-Composer-send{display:inline-flex;align-items:center;justify-content:center;cursor:pointer;padding:0}
.xui-Composer-send>svg,.xui-Composer-attachment>svg{width:16px;height:16px}
.xui-Composer-send:disabled{opacity:.5;pointer-events:none}
[data-xui-c="Composer"][data-r-layout="flat"].xui-el{flex-direction:row;flex-wrap:wrap;align-items:flex-end}
[data-r-layout="flat"]>.xui-Composer-field{flex:1 1 0;width:auto;min-width:160px;align-self:stretch}
[data-r-layout="flat"]>.xui-composer-bar{flex-shrink:0;min-height:var(--xui-control-buttonIcon)}
[data-r-layout="flat"]>.xui-Composer-field~.xui-composer-bar{flex-shrink:1;min-width:0;margin-inline-start:auto}
[data-r-layout="flat"]>.xui-composer-bar>.xui-composer-trailing{flex-shrink:1;min-width:0;overflow:hidden}
[data-r-layout="flat"]>.xui-composer-bar>.xui-Composer-attachment,[data-r-layout="flat"]>.xui-composer-bar>.xui-Composer-send{flex-shrink:0}
.xui-composer-above{display:flex;flex-direction:column;align-self:stretch;flex-shrink:0;min-width:0}
[data-r-layout="flat"]>.xui-composer-above{flex:0 0 100%}
[data-xui-c="Ring"].xui-el,[data-xui-c="Spinner"].xui-el{display:inline-flex;align-items:center;justify-content:center;flex-shrink:0}
[data-xui-c="Ring"].xui-el>svg,[data-xui-c="Spinner"].xui-el>svg{width:100%;height:100%;display:block}
.xui-Ring-label{position:absolute;inset:0;display:flex;align-items:center;justify-content:center}
[data-xui-c="CountBadge"].xui-el{display:inline-flex;align-items:center;justify-content:center;flex-shrink:0;box-sizing:border-box;white-space:nowrap;font-variant-numeric:tabular-nums;pointer-events:none}
[data-xui-c="VoiceWave"].xui-el{position:relative;display:inline-flex;align-items:center;justify-content:center;flex-shrink:0}
[data-xui-c="VoiceWave"].xui-el>svg{position:absolute;inset:0;width:100%;height:100%;display:block;overflow:visible;pointer-events:none}
.xui-VoiceWave-child{position:relative;display:flex;align-items:center;justify-content:center;flex-shrink:0}
.xui-VoiceWave-child[data-hidden]{visibility:hidden;pointer-events:none}
[data-xui-c="QrCode"].xui-el{flex-direction:column;align-items:center;flex-shrink:0}
.xui-QrCode-plate{display:block;flex-shrink:0;overflow:hidden}
.xui-QrCode-plate>svg{display:block;width:100%;height:100%}
.xui-QrCode-label{text-align:center}
[data-xui-c="QrScanner"].xui-el{flex-direction:column;align-items:center}
.xui-QrScanner-viewfinder{position:relative;display:block;width:100%;max-width:${QR_SCANNER.maxWidth}px;aspect-ratio:${QR_SCANNER.aspectRatio};flex-shrink:0;overflow:hidden;isolation:isolate}
.xui-QrScanner-feed{position:absolute;inset:0;display:block;overflow:hidden}
.xui-QrScanner-feed>video,.xui-QrScanner-feed>canvas,.xui-QrScanner-feed>img{display:block;width:100%;height:100%;object-fit:cover}
.xui-QrScanner-corner{position:absolute;width:${QR_SCANNER.cornerLength}px;height:${QR_SCANNER.cornerLength}px;overflow:visible;pointer-events:none}
.xui-QrScanner-corner[data-corner="tl"]{top:0;left:0}.xui-QrScanner-corner[data-corner="tr"]{top:0;right:0}.xui-QrScanner-corner[data-corner="bl"]{bottom:0;left:0}.xui-QrScanner-corner[data-corner="br"]{bottom:0;right:0}
.xui-QrScanner-scanLine{position:absolute;left:${QR_SCANNER.scanLineInset}px;right:${QR_SCANNER.scanLineInset}px;height:${QR_SCANNER.scanLineHeight}px;top:calc(50% - ${QR_SCANNER.scanLineHeight / 2}px);border-radius:${QR_SCANNER.scanLineHeight / 2}px;pointer-events:none;animation:xui-qr-sweep ${QR_SCANNER.sweepMs}ms var(--xui-ease-standard,ease) infinite alternate}
[data-xui-c="QrScanner"][data-r-disabled="true"].xui-el .xui-QrScanner-scanLine{animation:none}
.xui-QrScanner-placeholder{position:absolute;inset:0;display:flex;flex-direction:column;align-items:center;justify-content:center;gap:var(--xui-spacing-xs);text-align:center;padding:var(--xui-spacing-md)}
.xui-QrScanner-placeholderIcon{display:inline-flex;width:${QR_SCANNER.placeholderIconSize}px;height:${QR_SCANNER.placeholderIconSize}px;flex-shrink:0}
.xui-QrScanner-placeholderIcon>svg{width:100%;height:100%}
.xui-QrScanner-hint{text-align:center}
@keyframes xui-qr-sweep{from{top:0}to{top:calc(100% - ${QR_SCANNER.scanLineHeight}px)}}
[data-xui-c="Button"][data-hold].xui-el{touch-action:none;-webkit-touch-callout:none;-webkit-user-select:none;user-select:none}
[data-xui-c="Button"][data-hold][data-xs~="pressed"].xui-el:not([data-r-variant="link"],[data-r-variant="ghost"]){scale:var(--xui-scale-press,1)}
[data-xui-c="Spinner"].xui-el>svg,.xui-Button-spinner>svg{animation:xui-spin 0.8s linear infinite}
[data-xui-c="Skeleton"].xui-el:not([data-rows]),.xui-Skeleton-dot,.xui-Skeleton-bar{animation:xui-skeleton ${SKELETON_PULSE_MS}ms ease-in-out infinite;opacity:${SKELETON_OPACITY_LOW};flex-shrink:0}
[data-xui-c="Skeleton"][data-rows].xui-el{display:flex;flex-direction:column;align-self:stretch;flex-shrink:0;background:none;border-radius:0}
.xui-Skeleton-row{display:flex;flex-direction:row;align-items:center;flex-shrink:0}
.xui-Skeleton-dot{display:block}
.xui-Skeleton-bar{display:block}
.xui-Skeleton-bar[data-title]{flex-shrink:1;min-width:0}
@keyframes xui-skeleton{0%,100%{opacity:${SKELETON_OPACITY_LOW}}50%{opacity:${SKELETON_OPACITY_HIGH}}}
[data-xui-c="SearchList"].xui-el{display:flex;flex-direction:column;overflow:hidden;min-width:0}
.xui-SearchList-head,.xui-Menu-head{display:flex;flex-direction:row;align-items:center;flex-shrink:0}
.xui-SearchList-search,.xui-Menu-search{display:flex;align-items:center;gap:8px;flex:1 1 auto;min-width:0;align-self:stretch}
.xui-SearchList-search>svg,.xui-Menu-search>svg{width:16px;height:16px;opacity:.6;flex-shrink:0}
.xui-SearchList-search>input,.xui-Menu-search>input{flex:1 1 auto;min-width:0;height:100%;padding:0;border:0;outline:none;background:transparent;color:inherit;font:inherit}
.xui-SearchList-count,.xui-Menu-count{flex-shrink:0;font-variant-numeric:tabular-nums}
.xui-Progress-value,.xui-Meter-value{font-variant-numeric:tabular-nums}
.xui-SearchList-body,.xui-Menu-body,.xui-Select-body{display:flex;flex-direction:column;position:relative;flex-shrink:1;min-height:0}
.xui-SearchList-list,.xui-Menu-list{display:flex;flex-direction:column;flex-shrink:1;min-height:0;overflow-y:auto}
.xui-SearchList-item{display:flex;flex-direction:row;align-items:center;flex-shrink:0;cursor:pointer;user-select:none;white-space:nowrap}
.xui-SearchList-item[aria-disabled="true"]{pointer-events:none}
.xui-SearchList-icon,.xui-SearchList-check{display:inline-flex;flex-shrink:0}
.xui-SearchList-icon>svg,.xui-SearchList-check>svg{width:100%;height:100%}
.xui-SearchList-identifier{flex-shrink:0}
.xui-SearchList-label{flex:1 1 auto;min-width:0;overflow:hidden;text-overflow:ellipsis}
.xui-SearchList-fade,.xui-Menu-fade,.xui-Select-fade{position:absolute;left:0;right:0;bottom:0;height:${SEARCH_LIST_FADE}px;pointer-events:none;background:linear-gradient(to bottom,transparent,var(--xui-color-popover)) !important}
.xui-menu-search{display:flex;flex-direction:column;min-width:240px}
.xui-menu-search .xui-Menu-item{flex-shrink:0}
[data-xui-c="Markdown"].xui-el{display:block;min-width:0;overflow-wrap:anywhere}
[data-xui-c="Markdown"][data-lines].xui-el{display:-webkit-box;-webkit-box-orient:vertical;overflow:clip}
.xui-md[data-selectable="false"]{-webkit-user-select:none;user-select:none}
.xui-md>:first-child{margin-top:0}
.xui-md>:last-child{margin-bottom:0}
.xui-Markdown-paragraph{margin:0 0 var(--xui-spacing-sm)}
.xui-Markdown-heading{margin:var(--xui-spacing-md) 0 var(--xui-spacing-xs);font-weight:var(--xui-type-weight-semibold);line-height:1.25}
.xui-md ul,.xui-md ol{margin:0 0 var(--xui-spacing-sm);padding-inline-start:1.4em}
.xui-md ul{list-style:disc}
.xui-md ol{list-style:decimal}
.xui-md li>ul,.xui-md li>ol{margin-bottom:0}
.xui-Markdown-listItem{margin:0}
.xui-md li[data-task]{list-style:none;position:relative}
.xui-Markdown-listItem>input[type=checkbox]{appearance:none;display:inline-grid;place-content:center;position:absolute;inset-inline-start:-1.4em;line-height:inherit;top:calc((1lh - 16px) / 2);width:16px;height:16px;margin:0;border:1px solid var(--xui-color-input);border-radius:4px;background:var(--xui-color-card)}
.xui-Markdown-listItem>input[type=checkbox]:checked{background:var(--xui-color-primary);border-color:var(--xui-color-primary)}
.xui-Markdown-listItem>input[type=checkbox]:checked::before{content:"";width:14px;height:14px;background:var(--xui-color-primaryForeground);mask:url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24' fill='none' stroke='black' stroke-width='2' stroke-linecap='round' stroke-linejoin='round'%3E%3Cpath d='M20 6 9 17l-5-5'/%3E%3C/svg%3E") center/contain no-repeat}
.xui-Markdown-code{font-family:var(--xui-font-mono);font-size:.925em;padding:0 .3em;border-radius:4px;background:var(--xui-color-muted)}
.xui-Markdown-codeBlock{display:flex;align-items:flex-start;gap:8px;min-width:0;font-family:var(--xui-font-mono);font-size:var(--xui-type-size-xs);white-space:pre;overflow:hidden;padding:var(--xui-spacing-sm);margin:0 0 var(--xui-spacing-sm);border-radius:var(--xui-radius-sm);background:var(--xui-color-muted)}
.xui-md-codeScroll{display:block;flex:1 1 auto;min-width:0;overflow-x:auto;overflow-y:hidden;font:inherit;white-space:pre;outline:none}
.xui-md-codeCopy{font:inherit;margin-block-start:calc((1lh - 24px) / 2)}
.xui-Markdown-codeBlock .xui-CodeBlock-token{font:inherit !important;letter-spacing:inherit !important;padding:0 !important;margin:0 !important;border:0 !important;background:none !important}
.xui-Markdown-quote{margin:0 0 var(--xui-spacing-sm);padding-inline-start:var(--xui-spacing-md);border-inline-start:2px solid var(--xui-color-border);color:var(--xui-color-mutedForeground)}
.xui-Markdown-link{color:var(--xui-color-primary);text-decoration:underline;text-underline-offset:3px}
.xui-Markdown-tableScroll{display:block;max-width:100%;overflow-x:auto;margin:0 0 var(--xui-spacing-sm)}
.xui-Markdown-table{border-collapse:collapse;margin:0}
.xui-Markdown-cellText{overflow-wrap:break-word}
.xui-Markdown-table th,.xui-Markdown-table td{border:1px solid var(--xui-color-border);padding:var(--xui-spacing-xs) var(--xui-spacing-sm);text-align:start}
.xui-Markdown-image{height:160px;margin:0 0 var(--xui-spacing-sm);overflow:hidden}
.xui-Markdown-image>img{display:block;width:100%;height:100%;object-fit:contain;object-position:0 0}
.xui-Markdown-image>img:dir(rtl){object-position:100% 0}
.xui-Markdown-imageAlt{color:var(--xui-color-mutedForeground)}
.xui-Markdown-image[data-pressable]{cursor:pointer}
.xui-Markdown-image[data-failed]{display:flex;flex-direction:column;align-items:center;justify-content:center;gap:var(--xui-spacing-sm);box-sizing:border-box;padding:0 var(--xui-spacing-md);background:var(--xui-color-muted);color:var(--xui-color-mutedForeground);font-size:12px;line-height:16px;text-align:center}
.xui-Markdown-image[data-failed]>svg{width:20px;height:20px;opacity:.6}
.xui-md-chip{display:inline-flex;align-items:center;gap:var(--xui-spacing-xs);box-sizing:border-box;height:min(var(--xui-control-badge),1lh);max-width:100%;padding:0 var(--xui-spacing-sm);border-radius:var(--xui-radius-full);border-style:solid;border-width:0;vertical-align:middle;white-space:nowrap;text-decoration:none;color:inherit;cursor:pointer}
.xui-md-glue{white-space:nowrap}
.xui-md-glue>.xui-md-chip{max-width:calc(100% - var(--xui-md-glue,0ch))}
.xui-md-chip>svg{flex-shrink:0;width:var(--xui-control-iconSm);height:var(--xui-control-iconSm)}
.xui-md-chip>.xui-Markdown-chipIdent{display:block;flex-shrink:0;font-family:var(--xui-font-mono);white-space:nowrap}
.xui-md-chip>.xui-Chip-label{display:block;min-width:0;overflow:hidden;text-overflow:ellipsis}
.xui-Markdown-attachment{margin:0 0 var(--xui-spacing-sm)}
.xui-Markdown-attachment[data-attachment="video"]{width:min(100%,320px)}
[data-xui-c="Chart"].xui-el{flex-direction:column;gap:var(--xui-spacing-xs);min-width:0}
.xui-Chart-legend,.xui-Chart-title{flex-shrink:0}
[data-xui-c="Chart"].xui-el>svg{width:100%;display:block}
.xui-Chart-legend{display:flex;flex-wrap:wrap;gap:var(--xui-spacing-sm);font-size:var(--xui-type-size-xs);color:var(--xui-color-mutedForeground)}
.xui-Chart-legend>span{display:inline-flex;align-items:center;gap:var(--xui-spacing-xxs)}
.xui-Chart-legend i{display:inline-block;width:8px;height:8px;border-radius:2px}
.xui-Chart-title{font-weight:var(--xui-type-weight-medium)}
[data-xui-c="TreeGuides"].xui-el{flex-direction:row;align-self:stretch;flex-shrink:0}
[data-xui-c="TreeGuides"].xui-el{overflow:visible}
.xui-tree-col{position:relative;align-self:stretch;flex-shrink:0;overflow:visible}
.xui-tree-col>.xui-TreeGuides-line{position:absolute;background:currentColor;display:block;padding:0;margin:0;box-sizing:border-box}
.xui-tree-col>.xui-TreeGuides-line[data-elbow]{background:none;border-style:solid;border-color:currentColor;border-top-width:0;border-right-width:0}
[data-xui-c="Unknown"].xui-el{flex-direction:column;gap:var(--xui-spacing-xxs)}
[data-xui-c="Box"][data-pressable="true"].xui-el{cursor:pointer}
.xui-layer{position:fixed;inset:0;contain:layout;z-index:52;pointer-events:none;overflow:visible}
.xui-layer>*{pointer-events:auto}
.xui-sr-only{position:absolute;width:1px;height:1px;padding:0;margin:-1px;overflow:hidden;clip:rect(0,0,0,0);white-space:nowrap;border:0}

.xui-calendar-row{display:contents}
.xui-calendar-cell{display:flex;align-items:center;justify-content:center}
.xui-calendar-day-label{position:relative}
/* #VAPP-282: today = the recipe ring (isToday), outside days the recipe dim (outside); the event dot: 4 x 4, centred, 1 px over the day's bottom; on the selected day primaryForeground. An inline grid sits at the start, sized to its seven columns. */
.xui-DatePicker-day{position:relative}
.xui-calendar-mark{position:absolute;left:50%;bottom:1px;width:4px;height:4px;margin-left:-2px;border-radius:9999px;background:var(--xui-color-primary);pointer-events:none}
.xui-calendar-mark[data-tone="success"]{background:var(--xui-color-success)}
.xui-calendar-mark[data-tone="warning"]{background:var(--xui-color-warning)}
.xui-calendar-mark[data-tone="danger"]{background:var(--xui-color-destructive)}
.xui-calendar-mark[data-tone="info"]{background:var(--xui-color-info)}
.xui-calendar-mark[data-tone="neutral"]{background:var(--xui-color-mutedForeground)}
.xui-DatePicker-day[data-xs~="selected"]>.xui-calendar-mark{background:var(--xui-color-primaryForeground)}
.xui-DatePicker-calendar[data-r-inline="true"]{align-self:flex-start}
.xui-DateRangePicker-day{position:relative}
.xui-DateRangePicker-range{position:absolute;inset:0;border-radius:inherit}
.xui-DateRangePicker-day[data-range]{background:var(--xui-color-accent)}
.xui-calendar-nav{color:inherit}
[data-xui-c="Form"].xui-el{flex-direction:column}
.xui-form-fields{display:contents;border:0;margin:0;padding:0;min-width:0}
.xui-Form-summary{display:flex;flex-direction:column}
.xui-form-summary-list{margin:0;padding-inline-start:1.2em}
.xui-Input-error,.xui-Textarea-error,.xui-NumberField-error,.xui-ChipInput-error,.xui-FileUpload-error,.xui-Select-error,.xui-Checkbox-error,.xui-Switch-error,.xui-Radio-error,.xui-DatePicker-error,.xui-DateRangePicker-error,.xui-TimePicker-error{display:flex;flex-direction:column;gap:2px}
[data-xui-numberfield]{display:flex;flex-direction:row;align-items:center;gap:var(--xui-spacing-xxs);min-width:0}
.xui-NumberField-input{flex:1 1 auto;min-width:0;width:100%;border:0;outline:none;background:transparent;color:inherit;font:inherit;padding:0;text-align:start;font-variant-numeric:tabular-nums}
.xui-NumberField-decrement,.xui-NumberField-increment,.xui-ChipInput-remove,.xui-FileUpload-remove,.xui-Toast-close,.xui-CodeBlock-copy{display:inline-flex;align-items:center;justify-content:center;flex-shrink:0;padding:0;cursor:pointer}
.xui-NumberField-decrement>svg,.xui-NumberField-increment>svg,.xui-ChipInput-remove>svg,.xui-FileUpload-remove>svg,.xui-Toast-close>svg,.xui-CodeBlock-copy>svg{width:16px;height:16px}
.xui-NumberField-decrement:disabled,.xui-NumberField-increment:disabled{opacity:.4;pointer-events:none}
.xui-NumberField-unit{flex-shrink:0}
[data-xui-chipfield]{display:flex;flex-direction:row;flex-wrap:wrap;align-items:center;cursor:text}
.xui-chip-list{display:contents;list-style:none;margin:0;padding:0}
.xui-ChipInput-chip{display:inline-flex;align-items:center;flex-shrink:0;outline:none}
.xui-ChipInput-input{flex:1 1 80px;min-width:80px;border:0;outline:none;background:transparent;color:inherit;font:inherit;padding:0;height:var(--xui-type-lineHeight-sm)}
.xui-ChipInput-suggestions{display:flex;flex-direction:column;border:1px solid var(--xui-color-border);border-radius:var(--xui-radius-md);background:var(--xui-color-popover);color:var(--xui-color-popoverForeground);padding:var(--xui-spacing-xs);box-shadow:var(--xui-shadow-md)}
.xui-ChipInput-suggestion{display:flex;align-items:center;padding:var(--xui-spacing-xs) var(--xui-spacing-sm);border-radius:var(--xui-radius-sm);cursor:pointer}
.xui-ChipInput-suggestion[data-active]{background:var(--xui-color-accent);color:var(--xui-color-accentForeground)}
.xui-FileUpload-dropzone{display:flex;flex-direction:column;align-items:center;justify-content:center;text-align:center;cursor:pointer;outline:none}
.xui-FileUpload-dropzone[aria-disabled="true"]{cursor:default}
.xui-FileUpload-icon{display:inline-flex}
.xui-FileUpload-icon>svg{width:100%;height:100%}
.xui-FileUpload-title{font-weight:var(--xui-type-weight-medium)}
.xui-file-list{display:flex;flex-direction:column;gap:var(--xui-spacing-xs);list-style:none;margin:0;padding:0}
.xui-FileUpload-file{display:flex;flex-direction:row;align-items:center}
.xui-FileUpload-fileIcon{display:inline-flex;flex-shrink:0;opacity:.7}
.xui-FileUpload-fileIcon>svg{width:16px;height:16px}
.xui-FileUpload-browse{display:inline-flex;align-items:center;justify-content:center;white-space:nowrap;flex-shrink:0;height:var(--xui-control-buttonSm)}
.xui-FileUpload-fileName{flex:1 1 auto;min-width:0;overflow:clip;text-overflow:ellipsis;white-space:nowrap}
[data-xui-c="CodeBlock"].xui-el{flex-direction:column;min-width:0;overflow:clip}
.xui-CodeBlock-header{display:flex;flex-direction:row;align-items:center;justify-content:space-between}
.xui-CodeBlock-copy>svg{width:12px;height:12px}
.xui-codeblock-scroll{overflow:auto;min-width:0;outline:none}
.xui-codeblock-scroll[data-max-lines]{max-height:calc(var(--xui-code-lines) * 1lh)}
.xui-codeblock-pre{margin:0;padding:0;font:inherit;white-space:pre;tab-size:2;min-width:max-content}
.xui-codeblock-scroll[data-wrap="true"]>.xui-codeblock-pre{white-space:pre-wrap;overflow-wrap:anywhere;min-width:0}
.xui-codeblock-pre>code{font:inherit;display:block}
.xui-CodeBlock-line{display:flex;flex-direction:row}
.xui-codeblock-text{flex:0 1 auto;min-width:0}
.xui-CodeBlock-gutter{box-sizing:content-box;display:flex;flex-direction:row;justify-content:flex-end;flex-shrink:0;user-select:none}
.xui-CodeBlock-lineNumber{display:block}
.xui-codeblock-scroll{min-height:0}
.xui-CodeBlock-line{position:relative}
a.xui-CodeBlock-lineNumber{color:inherit;text-decoration:none;cursor:pointer;outline:none;border-radius:2px}
.xui-codeblock-gap{display:block}
.xui-CodeBlock-blame{display:flex;flex-direction:row;align-items:center;flex-shrink:0;width:${CODE_BLOCK_GEOMETRY.blameWidth}px;min-width:0;user-select:none;white-space:nowrap}
.xui-CodeBlock-blame[data-border]::before{content:"";position:absolute;top:0;inset-inline:0;border-top:1px solid;border-top-color:inherit;pointer-events:none}
.xui-CodeBlock-blame[data-compact="true"]{width:${CODE_BLOCK_GEOMETRY.blameCompactWidth}px}
.xui-CodeBlock-blameAvatar{display:flex;flex-shrink:0;width:${CODE_BLOCK_GEOMETRY.blameAvatar}px;height:${CODE_BLOCK_GEOMETRY.blameAvatar}px;overflow:hidden}
.xui-codeblock-avatar{display:flex;align-items:center;justify-content:center;width:100%;height:100%;border-radius:inherit;background:var(--xui-color-muted);color:var(--xui-color-mutedForeground);font-size:var(--xui-type-size-xs);text-transform:uppercase;user-select:none}
.xui-CodeBlock-blameAuthor{flex:1 1 auto;min-width:0;overflow:clip;text-overflow:ellipsis}
.xui-CodeBlock-blameAge{margin-inline-start:auto;flex-shrink:0}
${CI_CSS}
${DIFF_GRAPH_CSS}
[data-xui-c="Table"].xui-el{flex-direction:column;min-width:0;overflow:auto}
.xui-Table-header{display:flex;flex-direction:column}
.xui-Table-header[data-sticky="true"]{position:sticky;top:0;z-index:1}
.xui-table-row,.xui-Table-row{display:grid;align-items:stretch;min-width:0}
.xui-table-body{display:flex;flex-direction:column;position:relative}
.xui-table-check{display:flex;align-items:center;justify-content:center;min-width:0}
.xui-Table-headerCell,.xui-Table-cell{display:flex;flex-direction:row;align-items:center;min-width:0;overflow:clip;text-overflow:ellipsis;white-space:nowrap;gap:var(--xui-spacing-xs)}
.xui-Table-cell{white-space:normal;overflow-wrap:anywhere}
.xui-Table-cell[data-truncate="true"]{white-space:nowrap}
.xui-table-text{min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.xui-Table-headerCell[data-r-align="end"],.xui-Table-cell[data-r-align="end"]{justify-content:flex-end;text-align:end}
.xui-Table-headerCell[data-r-align="center"],.xui-Table-cell[data-r-align="center"]{justify-content:center;text-align:center}
.xui-Table-cell[data-type="number"]{font-variant-numeric:tabular-nums}
.xui-Table-cell>svg{width:16px;height:16px}
.xui-Table-row{outline:none}
.xui-Table-row:focus-visible{box-shadow:inset 0 0 0 ${FOCUS_RING.width}px var(--xui-color-ring)}
.xui-Table-row[tabindex]{cursor:pointer}
.xui-table-sort{display:inline-flex;align-items:center;gap:var(--xui-spacing-xxs);padding:0;margin:0;border:0;background:transparent;color:inherit;font:inherit;cursor:pointer;min-width:0}
.xui-Table-headerCell[data-r-align="end"]>.xui-table-sort{flex-direction:row}
.xui-Table-sortIcon{display:inline-flex;flex-shrink:0}
.xui-Table-sortIcon>svg{width:100%;height:100%}
.xui-Table-empty{display:flex;justify-content:center}
.xui-table-badge{display:inline-flex;align-items:center;height:var(--xui-control-badge);padding:0 var(--xui-spacing-sm);border-radius:var(--xui-radius-full);background:var(--xui-color-secondary);color:var(--xui-color-secondaryForeground);font-size:var(--xui-type-size-xs)}
.xui-chart-plot{position:relative;width:100%;min-width:0;flex:1 1 0%;min-height:0;overflow:visible}
.xui-chart-svg{border-radius:var(--xui-radius-sm);position:absolute;top:0;left:0;display:block;overflow:visible;outline:none}
.xui-Chart-grid{opacity:.7}
.xui-Chart-tooltip{display:flex;flex-direction:column;gap:2px;z-index:2;min-width:120px;white-space:nowrap}
.xui-chart-tip-row{display:inline-flex;align-items:center;gap:var(--xui-spacing-xxs)}
.xui-chart-tip-row>i{display:inline-block;width:8px;height:8px;border-radius:2px}
.xui-Chart-valueLabel{fill:currentColor}
[data-xui-c="Chart"][data-kind="sparkline"].xui-el{gap:0}
.xui-Image-fallback{display:flex;align-items:center;justify-content:center;position:absolute;inset:0}
.xui-Image-fallback>svg{width:var(--xui-control-iconLg);height:var(--xui-control-iconLg)}
[data-xui-c="Image"][data-state="loading"].xui-el{background:var(--xui-color-muted)}
.xui-carousel-controls{display:flex;align-items:center;justify-content:center}
.xui-carousel-controls>.xui-carousel-dots{padding-top:0}
.xui-carousel-nav{display:inline-flex;align-items:center;justify-content:center;flex-shrink:0;padding:0;cursor:pointer}
.xui-carousel-nav:disabled{pointer-events:none}
.xui-carousel-nav>svg{width:var(--xui-control-iconSm);height:var(--xui-control-iconSm)}
.xui-menu-label{flex:1 1 auto;min-width:0}
.xui-Menu-shortcut{margin-inline-start:auto;padding-inline-start:var(--xui-spacing-lg)}
.xui-Menu-check{display:inline-flex;align-items:center;justify-content:center;flex-shrink:0}
.xui-Menu-check svg,.xui-Menu-submenuIndicator>svg{width:100%;height:100%}
.xui-Menu-submenuIndicator{display:inline-flex;margin-inline-start:auto;flex-shrink:0}
.xui-Menu-identifier,.xui-Menu-detail{flex-shrink:0;white-space:nowrap}
.xui-Menu-preview{z-index:53;display:flex;flex-direction:column;box-sizing:border-box;outline:none}
.xui-Menu-preview>.xui-menu-preview-surface{align-self:stretch;min-width:0}
.xui-Select-searchbox>svg{width:16px;height:16px;flex-shrink:0;color:var(--xui-color-mutedForeground)}
.xui-Select-listbox>.xui-Select-item{flex-shrink:0}
.xui-Select-searchfield{flex:1 1 auto;align-self:stretch;min-width:0;margin:0;padding:0;outline:none;border:0;background:transparent;color:inherit;font:inherit}
.xui-Select-listbox,.xui-TimePicker-listbox{display:flex;flex-direction:column;outline:none;overflow:auto;max-height:280px}
.xui-Select-content{gap:var(--xui-spacing-xs)}
.xui-Select-listbox{max-height:256px}
.xui-Select-content[data-r-trigger-variant="button"] :is(.xui-Select-listbox,[data-radix-select-viewport]){display:flex;flex-direction:column;gap:${LAYOUT_CONSTANTS.selectButtonItemGap}px}
.xui-Select-empty{display:block}
.xui-TimePicker-list{min-width:var(--radix-popover-trigger-width)}
[data-xui-c="Toast"].xui-el{flex-direction:row;align-items:flex-start;width:min(360px,calc(100vw - 32px));pointer-events:auto}
.xui-Toast-icon{display:inline-flex;flex-shrink:0}
.xui-Toast-icon>svg{width:100%;height:100%}
.xui-toast-text{display:flex;flex-direction:column;gap:2px;flex:1 1 auto;min-width:0}
.xui-Toast-action{display:inline-flex;align-items:center;flex-shrink:0;cursor:pointer;white-space:nowrap}
.xui-toast-layer{position:fixed;bottom:var(--xui-spacing-lg);left:50%;transform:translateX(-50%);z-index:60;display:flex;flex-direction:column;align-items:center;gap:var(--xui-spacing-sm);pointer-events:none;width:max-content;max-width:calc(100vw - 32px)}
.xui-toast-layer>:nth-last-child(n+4){display:none}
.xui-Popover-content[data-open-on="hover"]{pointer-events:auto}
@keyframes xui-overlay-out{to{opacity:0}}
@keyframes xui-pop-in{from{opacity:0;scale:var(--xui-scale-popoverFrom,.96)}}
@keyframes xui-pop-out{to{opacity:0}}
@keyframes xui-slide-bottom-in{from{translate:0 100%}}
@keyframes xui-slide-bottom-out{to{translate:0 100%}}
@keyframes xui-slide-top-in{from{translate:0 -100%}}
@keyframes xui-slide-top-out{to{translate:0 -100%}}
@keyframes xui-slide-left-in{from{translate:-100% 0}}
@keyframes xui-slide-left-out{to{translate:-100% 0}}
@keyframes xui-slide-right-in{from{translate:100% 0}}
@keyframes xui-slide-right-out{to{translate:100% 0}}
@keyframes xui-toast-in{from{opacity:0;translate:0 12px}}
@keyframes xui-accordion-open{from{height:0}to{height:var(--radix-accordion-content-height)}}
@keyframes xui-accordion-close{from{height:var(--radix-accordion-content-height)}to{height:0}}
.xui-Popover-content,.xui-Tooltip-content,.xui-Menu-content,.xui-Select-content,.xui-DatePicker-calendar,.xui-DateRangePicker-calendar,.xui-TimePicker-list{transform-origin:var(--radix-popper-transform-origin)}
.xui-Popover-content[data-state="open"],.xui-Tooltip-content[data-state$="open"],.xui-Menu-content[data-state="open"],.xui-Select-content[data-state="open"],.xui-DatePicker-calendar[data-state="open"],.xui-DateRangePicker-calendar[data-state="open"],.xui-TimePicker-list[data-state="open"],.xui-Dialog-content[data-state="open"]{animation:xui-pop-in var(--xui-motion-standard) var(--xui-ease-decelerate,ease-out)}
[data-xui-c="Button"].xui-el:active:not(:disabled,[data-r-variant="link"],[data-r-variant="ghost"]){scale:var(--xui-scale-press,1)}
.xui-Popover-content[data-state="closed"],.xui-Tooltip-content[data-state="closed"],.xui-Menu-content[data-state="closed"],.xui-Select-content[data-state="closed"],.xui-DatePicker-calendar[data-state="closed"],.xui-DateRangePicker-calendar[data-state="closed"],.xui-TimePicker-list[data-state="closed"],.xui-Dialog-content[data-state="closed"]{animation:xui-pop-out var(--xui-motion-fast) var(--xui-ease-accelerate,ease-in) forwards}
.xui-Dialog-overlay[data-state="open"],.xui-Drawer-overlay[data-state="open"]{animation:xui-fade-in var(--xui-motion-standard) var(--xui-ease-decelerate,ease-out)}
.xui-Dialog-overlay[data-state="closed"],.xui-Drawer-overlay[data-state="closed"]{animation:xui-overlay-out var(--xui-motion-standard) var(--xui-ease-accelerate,ease-in) forwards}
.xui-Drawer-content[data-side="bottom"][data-state="open"]{animation:xui-slide-bottom-in var(--xui-motion-slow) var(--xui-ease-decelerate,ease-out)}
.xui-Drawer-content[data-side="bottom"][data-state="closed"]{animation:xui-slide-bottom-out var(--xui-motion-standard) var(--xui-ease-accelerate,ease-in) forwards}
.xui-Drawer-content[data-side="top"][data-state="open"]{animation:xui-slide-top-in var(--xui-motion-slow) var(--xui-ease-decelerate,ease-out)}
.xui-Drawer-content[data-side="top"][data-state="closed"]{animation:xui-slide-top-out var(--xui-motion-standard) var(--xui-ease-accelerate,ease-in) forwards}
.xui-Drawer-content[data-side="left"][data-state="open"]{animation:xui-slide-left-in var(--xui-motion-slow) var(--xui-ease-decelerate,ease-out)}
.xui-Drawer-content[data-side="left"][data-state="closed"]{animation:xui-slide-left-out var(--xui-motion-standard) var(--xui-ease-accelerate,ease-in) forwards}
.xui-Drawer-content[data-side="right"][data-state="open"]{animation:xui-slide-right-in var(--xui-motion-slow) var(--xui-ease-decelerate,ease-out)}
.xui-Drawer-content[data-side="right"][data-state="closed"]{animation:xui-slide-right-out var(--xui-motion-standard) var(--xui-ease-accelerate,ease-in) forwards}
.xui-Accordion-content[data-state="open"]{animation:xui-accordion-open var(--xui-motion-standard) var(--xui-ease-standard,ease)}
.xui-Accordion-content[data-state="closed"]{animation:xui-accordion-close var(--xui-motion-standard) var(--xui-ease-standard,ease)}
.xui-Tabs-content[data-state="active"]{animation:xui-fade-in var(--xui-motion-fast) var(--xui-ease-decelerate,ease-out)}
[data-xui-c="Toast"][data-state="open"].xui-el{animation:xui-toast-in var(--xui-motion-standard) var(--xui-ease-decelerate,ease-out)}
[data-xui-c="Toast"][data-state="closed"].xui-el{animation:xui-overlay-out var(--xui-motion-standard) var(--xui-ease-accelerate,ease-in) forwards}
.xui-accordion-title{display:inline-flex;align-items:baseline;gap:var(--xui-spacing-xs);min-width:0}
.xui-Collapsible-chevron.xui-el{transition:transform var(--xui-motion-fast) var(--xui-ease-standard,ease)}
${SHIMMER_CSS}
}
@media (prefers-reduced-motion: reduce){@layer xui-base{.xui-surface *,.xui-surface *::before,.xui-surface *::after{animation-duration:0ms !important;animation-delay:0ms !important;animation-iteration-count:1 !important;transition-duration:0ms !important;scroll-behavior:auto !important}${REDUCED_EXTRA}}}
.xui-surface[data-xui-motion="reduce"] *,.xui-surface[data-xui-motion="reduce"] *::after{animation-duration:0ms !important;animation-delay:0ms !important;animation-iteration-count:1 !important;transition-duration:0ms !important}
${REDUCED_EXTRA.replace(/\.xui-surface /g, `.xui-surface[data-xui-motion="reduce"] `)}
${INLINE_OVERLAYS_CSS}
.xui-codeblock-pre,.xui-codeblock-pre>code,.xui-log-rows,.xui-Markdown-code,.xui-Markdown-codeBlock,.xui-Select-item[data-mono],.xui-Markdown-chipIdent{font-variant-ligatures:none}
@layer xui-part{.xui-Dialog-content[data-r-size="panel"][data-xui-sheet]{border-radius:0;border-width:0;padding:env(safe-area-inset-top,0px) env(safe-area-inset-right,0px) env(safe-area-inset-bottom,0px) env(safe-area-inset-left,0px)}.xui-Markdown-quote{border-top-width:0;border-right-width:0;border-bottom-width:0;padding-right:0}.xui-md>:is(ul,ol):first-child>li:first-child{margin-top:0}.xui-md>:is(ul,ol):last-child>li:last-child{margin-bottom:0}}`
