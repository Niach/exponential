# genUI: Diff and Graph (#EDE-358)

The two pieces eDE's shell documents lacked (#EDE-298 gap list): the
Assistant chat's edit cards and the issue view's PR diff draw `Diff`, the
issue view's blocks graph draws `Graph`. Both are the app's look today,
lifted into the catalogue: `Diff` = the app's `FileDiffCard` (web `@exp/ui`,
the IDE's `crates/ui/src/diff.rs`), `Graph` = the app's `WaveGraph` (web
`@exp/ui`, the IDE's `issue_graph.rs`). This file is the CONTRACT: what each
renderer (React, Solid, the web component, SwiftUI, Compose, gpui)
implements. Everything here is locked by a fixture or a test.

The pure rules are written ONCE per language: TypeScript (`src/diff.ts`,
`src/graph.ts`, the reference), Rust (`eui-core` `diff_view.rs`, `graph.rs`:
gpui), Swift (`ExponentialUIPrimitives` `DiffModel.swift`,
`GraphLayout.swift`) and Kotlin (`primitives` `DiffModel.kt`,
`GraphLayout.kt`), each replaying `fixtures/diff.json` and
`fixtures/graph.json`. Painters never re-derive them.

| area | change | source of truth | locked by |
|---|---|---|---|
| `Diff` | NEW native (data, not lite) | `core.catalog.json`, `style.json diff`, `src/diff.ts` | `diff.json`, `catalog-components.json`, `src/diff.test.ts` (= the app's `parsePatch`) |
| `Graph` | NEW native (data, not lite) | `core.catalog.json`, `style.json graph`, `src/graph.ts` | `graph.json`, `catalog-components.json`, `src/graph.test.ts` (= the app's `issue-graph-geometry.json`) |
| enums | `diffStatus` added\|removed\|modified\|renamed\|copied, `diffPhase` ready\|pending\|done\|failed, `graphRing` primary\|destructive | `core.catalog.json` | generated |
| shapes | `graphNode` {id, title?, identifier?, icon?, iconColor?, wave, lane, ring?}, `graphEdge` {from, to, tone?, dashed?} | `core.catalog.json` | generated |
| strings | `unchangedLines` "{count} unchanged lines", `unchangedLine` "1 unchanged line", `diffFailed` "failed", `diffBinary`, `diffEmptyAdded`, `diffRemoved`, `diffRenamed`, `diffCopied`, `diffNoText` (the app's no-hunks notes), `diffLineAdded` "added", `diffLineRemoved` "removed" (what an add/del row reads first), `graph` "Graph" | `strings.json` | generated |
| recipes | Diff parts `root header letter dir base previousPath additions deletions failed chevron body gap hunk line gutter sign code token note`, props `status kind phase open flush`; Graph parts `root node icon identifier title edge`, props `ring tone compact` | `recipes.json`, `themes/neutral.theme.json` | `theme-recipes.json` |

## 1. Diff (`src/diff.ts`)

`Diff(patch~, path~, previousPath~, status~, language, phase~, open~, flush, maxLines, on: {change})`.

`patch` = ONE file's hunks (GitHub's PullFile `patch`): `@@` headers,
signed lines, `\` notes. Headers outside hunks are ignored (the path and
status come beside the patch, as on GitHub).

**Model.** `diffModel(patch)` → `{additions, deletions, binary, rows}`,
`rows[i]` = `{kind, old, new, text, count}`:

- a `gap` row before every hunk that skips context: before the first,
  `newStart − 1`; between two, `next.newStart − (prev.newStart +
  prev.newLines)`; only when > 0; `count` = that number, `text` "";
- a `hunk` row = the verbatim `@@` line;
- `add` (new number), `del` (old number), `context` (both), bounded by the
  header's counts (a missing count = 1); an EMPTY line inside the counts is
  an empty context line; `meta` = a `\` note (no numbers, never counted);
- a line past the counts (or an unsigned line inside them) ends the hunk;
  a malformed `@@` line is skipped with its body; numbers saturate at
  2147483647; before any hunk `Binary files …` / `GIT binary patch` sets
  `binary`. Not a string or "" = no rows.

`diffNote(model, status)` = the strings.json id a Diff without rows shows:
binary → `diffBinary`, else by status: added `diffEmptyAdded`, removed
`diffRemoved`, renamed `diffRenamed`, copied `diffCopied`, else
`diffNoText`. `diffPathParts(path)` = `{dir (with its trailing /), base}`.
`diffCountLabels` = `+N` and `−M` (U+2212). `DIFF_STATUS_LETTER` = A D M R C.

**Paint** (geometry `style.json diff`: headerHeight 28, lineHeight 18,
gutterWidth 40, signWidth 16, paddingX 12; colours = the recipes, the
app's diff palette, theme-invariant like the app's):

1. `root`: a column, the recipe's border + radius (`flush`: none), clips
   its corners; `phase: failed` tints it destructive.
2. `header`: one row `headerHeight` tall, `paddingX` both sides, `gap`
   8, items centred: `letter` (12 px wide, centred, by `status`), the path
   = `dir` (muted, it truncates first, at its START: `…/cache/`) then
   `base` (never truncated before `dir` is gone), `previousPath` as
   `← {previousPath}` (muted, truncates) when set, a flexible space, then
   `additions` " " `deletions` (only `phase: ready`), `failed`
   (`$string.diffFailed`, only `phase: failed`), then `chevron`
   (`ui-chevron-down`, 14 px; only `ready` and `pending`; `open` rotates it
   180°; `pending` dims it). While the body shows, the header draws a
   hairline under it (recipe `borderColor`).
   The header is pressable only at `phase: ready`: a press flips `open`
   (a bound `open` is written) and fires `change {open}`. States: `hover`.
3. `body` (only `phase: ready` and `open`): mono, `lineHeight` per row,
   2 px above and below. No rows: ONE `note` line (`$string.<diffNote>`,
   sans). Else every row in order:
   - `gap`: the `gap` part, `$string.unchangedLine` when count = 1, else
     `$string.unchangedLines` with `{count}`; its text stays at the
     visible start while the body scrolls sideways;
   - `hunk`: the `hunk` part, the text verbatim;
   - `meta`: a `line` (kind `meta`) whose `code` is the note, italic,
     `paddingX` before it, no numbers;
   - `add` / `del` / `context`: a `line` (its `kind` fills the row) of
     `gutter` old number, `gutter` new number (each `gutterWidth`, right
     aligned, tabular, the recipe's horizontal padding as the inset), the
     `sign` (`signWidth`, centred: `+`, `−` U+2212, or nothing), then
     `code` (whitespace kept, tabs 4 wide) and `paddingX` after the
     widest line.
   Code colour: the language = `language`, else `codeLanguageForPath(path)`;
   with a language and ≤ 1500 rows every line is tokenized ON ITS OWN with
   the CodeBlock tokenizer and painted through the `token` recipe (by
   token kind); without one, `code` takes its `kind` colour (add green,
   del rose, context muted, meta italic muted).
   Every row is as wide as the widest (the body scrolls sideways as one);
   `maxLines` caps the body at `maxLines × lineHeight + 4` and it scrolls
   vertically past that.
4. a11y: root `group` named the path; the header a `button` with
   `expanded`, named the path then `+N −M`; the gutters and the sign are
   hidden from the reader, an add row reads `$string.diffLineAdded` and a del row
   `$string.diffLineRemoved` before its text.

## 2. Graph (`src/graph.ts`)

`Graph(nodes~, edges~, orientation, compact, value~, on: {select})`.

`graphLayout(nodes, edges, {orientation, compact})` → `{orientation, width,
height, nodes, edges}`, geometry `style.json graph` (= the app's
`issue-graph-geometry.json`: nodeWidth 176, compactNodeWidth 112,
nodeHeight 28, waveGap 24, laneGap 12, inset 4, edgeWidth 1.25,
ringWidth 1):

1. Dropped: a node without a non-empty string `id` or a repeated one (the
   first wins); an edge naming an unknown node, a self edge, a repeated
   (from, to) (the first wins). Order = input order.
2. `wave` / `lane`: a finite number floored, negatives and anything else 0.
   `title` defaults to the id; `identifier`, `icon`, `iconColor` = non-empty
   strings or null; `ring` = `primary` | `destructive` or null; edge `tone`
   = a `tone` value or `neutral`, `dashed` = exactly `true`.
3. `vertical` (default): waves are rows, lanes columns: x = inset + lane ×
   (w + laneGap), y = inset + wave × (h + waveGap); `horizontal`: x =
   inset + wave × (w + waveGap), y = inset + lane × (h + laneGap). w =
   `compactNodeWidth` with `compact`, else `nodeWidth`. The box = the
   furthest node + `inset`; no nodes = 0 × 0.
4. Edges as cubics `[x, y]`: vertical from the upstream's bottom-middle to
   the node's top-middle, bend = dy / 2 when dy > 0 else max(waveGap / 2,
   |dy| / 2), c1 = start + (0, bend), c2 = end − (0, bend); horizontal from
   right-middle to left-middle, the same on x.

**Paint.** The leaf is `width × height`; past its box it scrolls (both
axes). Edges first, behind the nodes: the cubic, `edgeWidth` stroke in
the `edge` recipe colour (by `tone`: neutral = `$color.borderStrong`,
danger = destructive, success, primary, warning, info), round caps,
`dashed` = a 4 on, 3 off dash. Then every node at (x, y), w × h: the
`node` recipe (card fill, hairline border, radius 6, horizontal padding
8, gap 6; `ring` recolours the border primary/destructive), a row centred
vertically: `icon` (14 px, `iconColor` when set), `identifier` (muted
xs, never shrinks), `title` (xs, truncates with an ellipsis); `compact`
drops the title (no identifier: the title stays). States: `hover`,
`focus` (focus-visible), `selected` (the node whose id = `value`). A press
(or Enter / Space) writes a bound `value` and fires `select {id}`.
a11y: root `group` named `$string.graph`; every node a `button` named
`identifier title` (title alone without one), `selected` = the value
node; edges decorative; Tab order = input order.

## 3. Per-renderer checklist

Every renderer: (1) replay `diff.json` + `graph.json` (web: the TS
reference; gpui: `eui-core`; Swift/Kotlin: their primitives port); (2)
paint `Diff` and `Graph` from the parts above with the theme's recipes;
(3) the events and two-way writes; (4) a11y; (5) the specimens render
(`exponential-ui-diff`, `exponential-ui-graph`) and the snapshot baselines
are re-recorded; (6) the conformance suites stay conformant (`catalog`:
every enum/boolean case of both paints, no `Unknown`).

The kitchen sink does NOT hold Diff or Graph yet (the coverage tests
exempt them, as LogView and JobGraph). No `views.json` entries yet.
