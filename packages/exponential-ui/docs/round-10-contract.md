# Round 10: quiet tabs, the sliding indicator, multi-pick menus (#EXP-2696)

The new composer's top row (Issue · Assistant · agents | devices | ···) is THE
genUI `Tabs`; its "+" is THE genUI `Menu`, Linear-like: picking context does
not close it. Every renderer (React, Solid, the Rust core + gpui, SwiftUI,
Compose) implements the whole round; the fixtures and specimens pin it.

## 1. Tabs `variant: "quiet"`

- `tabsVariant` gains `quiet`: no track (the `list` paints nothing), the
  selected tab's soft fill (exponential: `$color.ghostHover`, radius 9, the
  text brightening to `$color.foreground`; neutral: `$color.accent`).
- The row never wraps: wider than its box it **scrolls sideways** (the list
  is a horizontal scroller, `overflowX: auto`, no visible scrollbar on
  touch); the tabs keep their natural width (`flexShrink: 0`).
- `tab.icon` + the new `tab.iconColor` (a `$color` token or a bound
  host colour): tints the icon only (an agent's coloured avatar glyph); the
  label keeps the tab's colour.
- `tab.separatorBefore: true` = the `separator` part before that tab: a
  vertical hairline (recipe: 1 × 16, `$color.border`), centred on the row,
  `$spacing.xs` of margin on either side (layout, not recipe). Any variant
  may use it; it is no tab (no focus stop, not counted by the arrow keys).
- **Header only**: a Tabs with NO children draws no `content` part at all
  (no empty panel, no padding): `value` + `change` are the whole API.
- Everything else (keyboard roving, `change`, `count`, `closable`,
  `addable`) is the `pill` behaviour.

## 2. The sliding `indicator`

- Tabs (every variant: `pill`, `strip`, `quiet`) and Segmented (every
  variant: `segmented`, `toggles`, `outline`, `bar`, either orientation;
  `type: single` only) draw ONE `indicator` box behind the headers
  (`drawsIndicator`, `src/tab-indicator.ts`).
- Its box = the selected header's border box in the list's coordinates:
  the `tab` (Tabs pill/quiet), the `item` (a strip: tab + its ×), the
  `item` (Segmented) (`indicatorHeaderPart`).
- Its look = that header's recipe in the `selected` state, box keys only
  (backgroundColor, border width/colour, radii, boxShadow, backdropBlur).
  The selected header itself then paints NONE of them (transparent fill,
  transparent border, no shadow); its text/icon colours stay its own.
- A new target box (a new selection, a resize, a re-layout, a strip
  reorder) is reached by **sliding** from the box it shows now: x, y, width
  and height tween over `$motion.standard` (180 ms) on `$ease.standard`
  (`indicatorAt`, `fixtures/tab-indicator.json`). It never jumps; mid-slide
  retargets start from the current box. Reduced motion, the first paint,
  and no selection = no animation (no selection = no indicator).
- A swipeable Tabs' drag moves it with the finger (FEED-200's `thumb`, now
  this `indicator`), no transition while the finger is down.
- `type: multiple` Segmented: no indicator; each picked item paints its own
  `selected` fill as before.
- The phone screens bar (`packages/ui/src/phone-tab-bar.tsx`,
  `PhoneTabCapsule.swift`, `BottomNavBar.kt`) is the reference feel.
- Exponential theme: the Segmented `bar` now shows the selection as a pill
  (`$color.accent`, full radius; the bar padded 4) so it has something to
  slide.

Web: one absolutely positioned element per list (`position: absolute`,
`pointer-events: none`, z below the headers), `transform: translate(x, y)` +
`width`/`height`, `transition` on those over the theme's `motion.standard`
+ `ease.standard`, `transition: none` under `prefers-reduced-motion` and on
the first paint; a ResizeObserver on the list and the headers re-measures.

Natives (Rust core): the layout tree's `indicator` part (renamed from the
swipeable `thumb`) is built for every Tabs and single Segmented once the
headers are measured (the post-pass refit that measures the tab spans now
runs for every Tabs and Segmented), styled `transition: $motion.standard`,
`transitionEasing: $ease.standard`; painters tween its frame (x, y, w, h)
and transform with the node's transition (gpui `frame_changed`, SwiftUI
`.animation`, Compose `animate*AsState`), snapping under reduced motion.

## 3. Menu multi-pick and nesting

- `menuItem.keepOpen: true` on an action: picking it fires `select` and the
  menu STAYS open (multi-pick). `checkbox` and `switch` entries always stay
  open (unchanged). Anything else closes the whole menu as before.
- Submenus nest **two levels** (+ › MCP connectors › Add connector › list):
  a submenu's entry may itself be a `submenu`; hovering/pressing opens it
  beside its row; closing an outer one closes the inner.
- A `searchable` submenu keeps its search field at its TOP (the `head` /
  `search` parts) above the filtered rows, at either depth.
- Phones (the bottom action sheet): a submenu replaces the sheet's rows
  with its own, headed by a Back row (the new `back` part: the `Menu.back` glyph
  `ui-chevron-left` + `$string.back`, on the `item` look) that returns one level; a
  `keepOpen`/checkbox pick keeps the sheet up.

## Checklist per renderer

- [ ] quiet: no track, soft fill, icons + `iconColor`, separators, scrolls
- [ ] header only (no children = no content part)
- [ ] the indicator: Tabs ×3 variants, Segmented ×4 variants, slides 180 ms
      `$ease.standard`, reduced = instant, no jump on resize, replays
      `fixtures/tab-indicator.json`
- [ ] Menu: `keepOpen`, two nesting levels, searchable at the top, phone
      sheets with Back
- [ ] specimens `exponential-ui-tabs`, `-segmented`, `-menu` painted
