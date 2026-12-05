package com.exponential.app.ui.components.picker

import com.exponential.app.ui.theme.DesignTokens
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.sp
import com.exponential.app.ui.components.EmptyState
import at.exponential.ui.primitives.EmptyStateSize
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import com.exponential.app.domain.TreeGuide
import com.exponential.app.domain.TreeGuides
import com.exponential.app.ui.components.SidebarFolderTrailing
import com.exponential.app.ui.components.treeGuides
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.snapshotFlow
import kotlinx.coroutines.flow.first
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.draw.clip
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.exponential.app.ui.components.GlassSheet
import com.exponential.app.ui.components.GlassSheetDefaults
import com.exponential.app.ui.components.SearchListDefaults
import com.exponential.app.ui.components.SearchListInput
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.ui.graphics.Brush
import com.exponential.app.ui.components.SheetPrimaryAction
import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.ui.theme.GlassTokens
import com.exponential.app.ui.theme.TextEmphasis

/**
 * EXP-1029 contract, EXP-1021 implementation — THE picker primitive on
 * Android. One primitive per platform, typed pickers on top, the same names
 * everywhere: web `packages/ui/src/picker`, IDE `ui::picker`, iOS
 * `ExpUI/Sources/Picker` (`GlassPicker`).
 *
 * Presentation belongs to the primitive, never to the caller: on the phone
 * every picker is a bottom sheet ([com.exponential.app.ui.components.GlassSheet])
 * of PLAIN rows — no cards inside the sheet; a pick is marked by
 * [PickerDefaults.mark] and by nothing else; swipe down closes (the drag
 * handle is the sheet's only dismiss affordance, EXP-687). [search] adds the
 * filter field at the top. The trigger is whatever chip or button the caller
 * hands in; the primitive owns the sheet.
 *
 * That selection language IS what EXP-1021 asked for: the picker that links a
 * relation and the picker that batches issues finally look like one thing, so
 * the mark lives HERE and no caller can invent a second "this is picked"
 * idiom.
 *
 * `PickerContractTest` carries the presentation rules and the typed-picker
 * gate, under the same case names web/IDE/iOS use. Android's unit suite is
 * plain JVM (no Robolectric), so everything a rule can be decided by lives in
 * [PickerRules] / [PickerDefaults] as pure values rather than inside the
 * composable.
 */

/** One row of a picker. */
data class PickerItem<T>(
    /** The stable identity of the row; also what search matches on. */
    val value: T,
    /** What the row reads as; also the default search keyword. */
    val label: String,
    /** A leading glyph — an `AppIcons` vector, never a raw material icon. */
    val icon: ImageVector? = null,
    /** A colour for the glyph (a board's hex, a label's dot, a status tone). */
    val color: Color? = null,
    /** A muted second line or trailing note (an email, a branch age). */
    val description: String? = null,
    /** Rendered, never pickable. */
    val disabled: Boolean = false,
    /** Extra search terms (an identifier, an email). */
    val keywords: List<String> = emptyList(),
    /**
     * Multi mode only: what THIS row reads as when membership in the picker's
     * `value` is not the whole story — a bulk edit over rows that disagree
     * marks a label [PickerChecked.All] on all of them, [PickerChecked.Some]
     * on only some. When set it WINS over membership; absent (the ordinary
     * case) the state is derived from the set.
     */
    val checked: PickerChecked? = null,
    /** #EXP-1832: the tree level (0 = top, 1 = inside a folder): the row
     *  indents one level under the tree guides. */
    val depth: Int = 0,
    /** #EXP-1832: set = a FOLDER row (read-only sidebar folders): never
     *  picked, a press folds it ([Picker]'s `onToggleGroup`). */
    val folder: PickerFolder? = null,
    /** #EXP-2161: the muted heading this row's run of rows sits under (a
     *  team's devices in Runs on; web `PickerItem.section`). Rows without one
     *  come first, unheaded. */
    val section: String? = null,
    /** #EXP-2231: THE tag at the row's end (a shared device's sandbox
     *  badge; web `PickerItem.hint`). */
    val tag: PickerTag? = null,
) {
    /** The keywords the row matches on: the explicit ones, else its label. */
    val searchKeywords: List<String> get() = keywords.ifEmpty { listOf(label) }
}

/** #EXP-2231: a row's trailing tag (#EXP-2426: [com.exponential.app.ui.components.CatalogBadge]; [shield] = sandboxed). */
data class PickerTag(val text: String, val warning: Boolean = false, val shield: Boolean = false)

/** #EXP-1832: a folder row's state: its item count and whether it is open. */
data class PickerFolder(val count: Int, val open: Boolean)

/**
 * What a row reads as, once tri-state exists: a bulk edit is the one caller
 * whose rows can DISAGREE, and the highlight has to say so without growing a
 * checkbox column (EXP-1021 — no circles, on any surface).
 */
enum class PickerChecked {
    /** Nothing: the row paints nothing at all. */
    None,

    /** Some of what this row covers: the active wash alone (multi only). */
    Some,

    /** All of it: the wash PLUS the inset active stroke, or the check. */
    All,
}

/**
 * THE paint a picked row takes, one per arity. Web's `combobox-core` states
 * the rule for all four clients: "single — the picked row wears a trailing
 * `ui-check`; multi — …". EXP-1021 only ever changed the MULTI half (circles
 * → the row's own highlight), so the single half stays the check it has always
 * been on web and in the IDE.
 */
enum class PickerMark {
    /** An unpicked row paints nothing at all. */
    None,

    /** Single: the trailing muted check glyph, and nothing else moves. */
    Check,

    /** Multi, partial: the active row wash alone. */
    Wash,

    /** Multi, full: the wash PLUS the inset active stroke. */
    WashAndStroke,
}

enum class PickerMode {
    /** Closes on a pick; `onChange` gets the one value. */
    Single,

    /** Toggles without closing; `onChange` gets the whole new set. */
    Multi,
}

/**
 * The picker's decisions, as pure functions — what a row matches, what a tap
 * does, and whether it closes the sheet. They are the primitive's only
 * behaviour, so the JVM contract test can pin them without a renderer.
 */
/**
 * N-6 — where a picker's rows open. [Sheet] is the phone's bottom sheet;
 * [Inline] puts the SAME rows in the host's flow under the trigger (no
 * sheet), for a host that already is a surface and cannot afford a second
 * one — a form sheet's row: the trigger discloses the rows, the host grows
 * up to [PickerDefaults.InlineMaxHeight], a single pick folds them away. The
 * web's `presentation="inline"`, iOS `.inline`, the IDE's `inline()`.
 */
enum class PickerPresentation {
    Sheet,
    Inline,
}

/**
 * N-6 — THE HOST DECIDES: [com.exponential.app.ui.components.GlassSheet]
 * provides [PickerPresentation.Inline] to its content, so every picker inside
 * a sheet opens in the sheet's flow (the web's `DialogContent` rule, the IDE's
 * dialog windows). A picker's own `presentation` argument overrides it.
 */
val LocalPickerPresentation = compositionLocalOf { PickerPresentation.Sheet }

/**
 * N-14 — where an open picker's rows render (`picker-presentation.json`
 * `body`): [Surface] = the sheet; [RowSlot] = inline, under the WHOLE row host
 * ([InlinePickerRow]); [UnderTrigger] = inline, directly under the trigger at
 * the host's width.
 */
enum class PickerBody {
    Surface,
    RowSlot,
    UnderTrigger,
}

data class PickerPlacement(val presentation: PickerPresentation, val body: PickerBody)

/**
 * N-14 — THE placement rule, replayed against the fixture's `placementCases`
 * ×4: the host decides (inside a sheet = inline), a caller's [requested]
 * presentation wins, and an inline picker in a row host opens into the row's
 * slot. The fixture's `popover` is Android's [PickerPresentation.Sheet].
 */
fun pickerPlacement(
    inDialog: Boolean,
    inRow: Boolean,
    requested: PickerPresentation?,
): PickerPlacement {
    val presentation = requested ?: if (inDialog) PickerPresentation.Inline else PickerPresentation.Sheet
    val body = when {
        presentation == PickerPresentation.Sheet -> PickerBody.Surface
        inRow -> PickerBody.RowSlot
        else -> PickerBody.UnderTrigger
    }
    return PickerPlacement(presentation, body)
}

object PickerRules {

    /** #EXP-2161 (web `ComboboxList`): the rows in display order, the ones
     *  without a [PickerItem.section] first, then each section's run in
     *  first-seen order; the map names the heading drawn above a row index. */
    fun <T> sectioned(items: List<PickerItem<T>>): Pair<List<PickerItem<T>>, Map<Int, String>> {
        if (items.none { it.section != null }) return items to emptyMap()
        val plain = items.filter { it.section == null }
        val runs = LinkedHashMap<String, MutableList<PickerItem<T>>>()
        for (item in items) item.section?.let { runs.getOrPut(it) { mutableListOf() } += item }
        val ordered = plain.toMutableList()
        val headings = HashMap<Int, String>()
        for ((title, run) in runs) {
            headings[ordered.size] = title
            ordered += run
        }
        return ordered to headings
    }

    /** A row matches when ANY of its keywords contains the query. */
    fun matches(item: PickerItem<*>, query: String): Boolean {
        val q = query.trim()
        if (q.isEmpty()) return true
        return item.searchKeywords.any { it.contains(q, ignoreCase = true) }
    }

    /** The rows a query leaves; a blank query leaves the caller's order. */
    fun <T> filter(items: List<PickerItem<T>>, query: String): List<PickerItem<T>> =
        if (query.isBlank()) items else items.filter { matches(it, query) }

    /**
     * What a row reads as: its own [PickerItem.checked] when it carries one
     * (the bulk edit's tri-state), else plain membership in [value].
     */
    fun <T> checked(item: PickerItem<T>, value: Set<T>): PickerChecked =
        item.checked ?: if (item.value in value) PickerChecked.All else PickerChecked.None

    /** Single picks are a decision and close the sheet; multi toggles stay. */
    fun closesOnPick(mode: PickerMode): Boolean = mode == PickerMode.Single

    /**
     * The whole new selection a tap produces, or null when the row cannot be
     * picked at all (disabled rows render but never pick). Single mode REPLACES
     * the set; multi toggles membership.
     */
    fun <T> select(mode: PickerMode, current: Set<T>, item: PickerItem<T>): Set<T>? {
        if (item.disabled) return null
        return when (mode) {
            PickerMode.Single -> setOf(item.value)
            PickerMode.Multi ->
                if (item.value in current) current - item.value else current + item.value
        }
    }
}

/**
 * The picker sheet's pinned chrome — the row metrics and the ONE mark a picked
 * row takes, per arity. iOS/desktop mirror these; `PickerContractTest` pins them
 * the way `GlassSheetDefaultsTest` pins the sheet shell.
 */
object PickerDefaults {
    /** The 44dp minimum touch target every sheet row already wears. */
    val RowHeight: Dp = 44.dp

    /** N-6: the most an INLINE presentation's rows take before they scroll
     *  (web `max-h-72`, iOS `inlineMaxHeight`, the IDE's rows cap). */
    val InlineMaxHeight: Dp = 288.dp

    /** Rows line up with the sheet title's gutter (20dp = 8 outer + 12 inner). */
    val RowOuterPadding: Dp = 8.dp
    val RowInnerPadding: Dp = GlassSheetDefaults.HorizontalPadding - RowOuterPadding

    val IconSize: Dp = 18.dp

    /** A row with a colour but no glyph draws this dot — that IS a label row. */
    val DotSize: Dp = 10.dp

    /** The gap between the leading slot and the label. */
    val LeadingGap: Dp = 12.dp

    /** The row's corner — the app's list-row rung (`flatRow`'s own). */
    val RowRadius: Dp = GlassTokens.RowRadius

    /** The trailing check's box — the row's glyph size, so the two gutters agree. */
    val CheckSize: Dp = 16.dp

    /**
     * THE selection mark, decided by ARITY (EXP-957's rule, kept by all four
     * clients): a SINGLE pick wears a trailing check and nothing else moves; a
     * MULTI pick wears the row's own highlight — the wash, plus the inset
     * stroke when the row is FULL rather than partial — and never a circle
     * (EXP-1021). An unpicked row paints nothing at all either way, which is
     * what makes the list read as plain rows on the sheet instead of a stack
     * of cards.
     */
    fun mark(mode: PickerMode, checked: PickerChecked, checkMarks: Boolean = false): PickerMark = when {
        checked == PickerChecked.None -> PickerMark.None
        // The composer's search-list submenus: a pick is the trailing check.
        checkMarks -> PickerMark.Check
        // Tri-state is the bulk edit's, so it can only ever reach the multi
        // arm; a single pick is one value and is either it or not.
        mode == PickerMode.Single -> PickerMark.Check
        checked == PickerChecked.Some -> PickerMark.Wash
        else -> PickerMark.WashAndStroke
    }

    /**
     * The highlight's fill. The wash IS what `Modifier.flatRow(active)` (the
     * EXP-818 list row) lays down; named here so the contract test can pin the
     * paint without a renderer.
     */
    fun rowBackground(mark: PickerMark): Color =
        if (mark == PickerMark.Wash || mark == PickerMark.WashAndStroke) {
            GlassTokens.RowFillActive
        } else {
            Color.Transparent
        }

    /**
     * The second half of the highlight, and the ONLY thing that tells a FULL
     * row from a partial one: the inset active stroke (web's
     * `ring-glass-stroke-active`). A [PickerMark.Wash] row wears the wash
     * alone — "some of these, not all", said in paint rather than in a dash
     * glyph.
     */
    fun rowStroke(mark: PickerMark): Color =
        if (mark == PickerMark.WashAndStroke) GlassTokens.StrokeActive else Color.Transparent

    fun labelColor(enabled: Boolean): Color =
        Color.White.copy(alpha = if (enabled) 0.9f else TextEmphasis.Quaternary)
}

/**
 * THE picker: [trigger] renders the caller's chip or button and receives the
 * `open` callback to wire to its click; the sheet is the primitive's.
 *
 * [open] / [onOpenChange] make the sheet CONTROLLED, for the callers whose
 * picker is a state machine rather than a chip — the issue screens open their
 * sheets from a properties sheet that has already closed (two stacked bottom
 * sheets is a dead end on Android), so there is no trigger in composition to
 * open them. Uncontrolled ([open] null) is the ordinary case.
 */
@Composable
fun <T : Any> Picker(
    // The value IS the row's identity (the LazyColumn keys on it), so it can
    // never be null.
    items: List<PickerItem<T>>,
    mode: PickerMode,
    /** The current selection (at most one value in [PickerMode.Single]). */
    value: Set<T>,
    /** The whole new selection (one value in single mode). */
    onChange: (Set<T>) -> Unit,
    search: Boolean = false,
    emptyText: String? = null,
    /** The sheet's title. */
    title: String? = null,
    enabled: Boolean = true,
    /** The filter field's placeholder. */
    searchPlaceholder: String = "Search",
    /** Controlled open state; null = the primitive owns it. */
    open: Boolean? = null,
    onOpenChange: ((Boolean) -> Unit)? = null,
    /** Controlled filter text — for a caller that ranks with its own engine. */
    query: String? = null,
    onQueryChange: ((String) -> Unit)? = null,
    /**
     * False when [query] is ranked by the caller (EXP-892's engine) and the
     * rows arrive already filtered: the primitive then renders them verbatim.
     */
    filter: Boolean = true,
    /** Rendered under the rows — a "Create label" action row. */
    footer: (@Composable () -> Unit)? = null,
    /**
     * REPLACES the search field and the rows with an inline body (the icon
     * picker's swatch grid). The sheet, the trigger and the PICK stay the
     * primitive's: the body reports the value it was given through the `pick`
     * it receives, and the primitive folds it into the selection and closes
     * the sheet exactly as a row does. A panel can no more invent its own pick
     * than a row can invent its own highlight. [footer] still renders under it.
     */
    panel: (@Composable (pick: (T) -> Unit) -> Unit)? = null,
    /**
     * The SHEET's modifier — a caller's `testTag`, never layout. The sheet
     * belongs to the primitive, and the composer's two pickers are named by
     * the store-shot flow, so the tag has to ride in rather than wrap.
     */
    sheetModifier: Modifier = Modifier,
    /**
     * The sheet's pinned submit. A picker needs none — a single pick closes
     * and a multi pick is live the moment it is tapped — except where the
     * multi picker IS the screen (the composer's batch sheet, whose "Done" is
     * how a phone leaves it).
     */
    primaryAction: SheetPrimaryAction? = null,
    /**
     * Pinned UNDER the rows and above [primaryAction]: the composer's batch
     * guards ("Pick issues from a single repository per run."), which say why
     * a pick cannot start and must stay readable while the list scrolls.
     */
    caption: (@Composable () -> Unit)? = null,
    /**
     * #EXP-2321: pinned UNDER the search field and above the rows, shown
     * while searching too: the multi ScopePicker's shortcut chips.
     */
    header: (@Composable () -> Unit)? = null,
    /**
     * Replaces the row BODY, never its [PickerMark] or its click — so a custom
     * row can not invent a second "this is picked" idiom. The one caller is
     * the assignee picker's avatar (a picker glyph is an icon, never a photo).
     */
    renderItem: (@Composable RowScope.(item: PickerItem<T>) -> Unit)? = null,
    /**
     * The composer "+" menu's search-list submenus (composer-menu.json: MCP
     * servers, Skills, Teams) mark a MULTI pick with the trailing check, as
     * web, the IDE and iOS draw those rows; every other multi picker keeps
     * the row's own highlight.
     */
    checkMarks: Boolean = false,
    /** The caller's explicit presentation; null = the host decides (N-6). */
    presentation: PickerPresentation? = null,
    /**
     * #EXP-1832: the rows WITH the member's folders (folder rows + their
     * items at depth 1), shown while no query is typed; a query filters the
     * flat [items]. Null = [items] always.
     */
    groupedItems: List<PickerItem<T>>? = null,
    /** #EXP-1832: a folder row's press (folds / unfolds it). */
    onToggleGroup: ((T) -> Unit)? = null,
    trigger: @Composable (open: () -> Unit) -> Unit = {},
) {
    var internalOpen by remember { mutableStateOf(false) }
    var internalQuery by remember { mutableStateOf("") }
    val isOpen = open ?: internalOpen
    val setOpen: (Boolean) -> Unit = { next ->
        if (open == null) internalOpen = next
        // The query is the sheet's, not the picker's: a reopened sheet starts
        // on the full list rather than on whatever was typed last time.
        if (!next && query == null) internalQuery = ""
        onOpenChange?.invoke(next)
    }

    // N-14: the placement rule decides sheet / row slot / under the trigger.
    val rowSlot = LocalInlinePickerSlot.current
    val placement = pickerPlacement(
        inDialog = LocalPickerPresentation.current == PickerPresentation.Inline,
        inRow = rowSlot != null,
        requested = presentation,
    )
    val inline = placement.presentation == PickerPresentation.Inline
    val slotKey = remember { Any() }

    // N-6: inline, the trigger discloses AND folds; the sheet only opens
    // (its drag handle closes it). The trigger itself is the caller's and is
    // never wrapped (N-14): collapsed, it renders exactly as the sheet one.
    trigger { if (enabled) setOpen(if (inline) !isOpen else true) }

    if (!isOpen) return

    val currentQuery = query ?: internalQuery
    val (rows, headings) = remember(items, groupedItems, currentQuery, search, filter) {
        PickerRules.sectioned(
            when {
                groupedItems != null && currentQuery.isBlank() -> groupedItems
                search && filter -> PickerRules.filter(items, currentQuery)
                else -> items
            },
        )
    }
    val guides = remember(rows) { if (rows.any { it.depth > 0 }) TreeGuides.compute(rows.map { it.depth }) else null }

    // N-6: ONE body for both presentations — the sheet's content, or the
    // same column in the host's flow.
    val body: @Composable ColumnScope.() -> Unit = body@{
        if (panel != null) {
            // The panel is the ONE child here that may GROW, and only into
            // what the footer leaves: `GlassSheet` caps its column (85 % of
            // the screen on a fitted sheet), and an unweighted scrolling panel
            // is measured first against that whole cap — the footer beside it
            // then measures at maxHeight 0 and is simply not there. That is
            // how the icon picker's "No icon" reset vanished on every phone
            // (the board grid is taller than the cap on all of them).
            // `fill = false` so a SHORT panel still only takes what it needs.
            Box(modifier = Modifier.weight(1f, fill = false)) {
                panel { picked ->
                    // The panel hands back a VALUE; the rule that turns it into
                    // a selection is the same one a row goes through.
                    val next = PickerRules.select(mode, value, PickerItem(value = picked, label = ""))
                    if (next != null) {
                        onChange(next)
                        if (PickerRules.closesOnPick(mode)) setOpen(false)
                    }
                }
            }
            // A panel replaces the ROWS, never the footer: the icon picker's
            // "No icon" reset sits under its grid the way "Create label" sits
            // under the label rows.
            footer?.invoke()
            Spacer(Modifier.height(8.dp))
            return@body
        }
        if (search) {
            // SLOP-28 (EXP-1259 D4): THE search list's input row — the same
            // field the `#` sheet and the "+" menu's pages open with, the
            // muted result count trailing once a query is typed.
            SearchListInput(
                value = currentQuery,
                onValueChange = { next ->
                    if (query == null) internalQuery = next
                    onQueryChange?.invoke(next)
                },
                placeholder = searchPlaceholder,
                count = rows.size,
            )
        }
        header?.invoke()
        val listState = rememberLazyListState()
        Box(
            modifier = Modifier
                .fillMaxWidth()
                // A caption is PINNED under the rows, so the list gives way to
                // it instead of pushing it off the sheet.
                .then(if (caption != null) Modifier.weight(1f, fill = false) else Modifier),
        ) {
        LazyColumn(
            state = listState,
            modifier = Modifier.fillMaxWidth(),
        ) {
            if (rows.isEmpty() && emptyText != null) {
                // The same text stands in for "nothing to pick" and "nothing
                // matched" — one empty state, like every other client.
                // EXP-1274: the list-size empty state, no glyph (the picker's
                // own field is the call to action).
                item { EmptyState(title = emptyText, size = EmptyStateSize.List) }
            }
            itemsIndexed(rows, key = { _, row -> row.value }) { index, item ->
                headings[index]?.let { PickerSectionHeading(it) }
                PickerRow(
                    item = item,
                    mark = if (item.folder != null) PickerMark.None else PickerDefaults.mark(mode, PickerRules.checked(item, value), checkMarks),
                    guide = guides?.get(index),
                    onClick = {
                        if (item.folder != null) {
                            onToggleGroup?.invoke(item.value)
                            return@PickerRow
                        }
                        val next = PickerRules.select(mode, value, item) ?: return@PickerRow
                        onChange(next)
                        if (PickerRules.closesOnPick(mode)) setOpen(false)
                    },
                    body = renderItem,
                )
            }
            if (footer != null) item { footer() }
            item { Spacer(Modifier.height(8.dp)) }
        }
        // The search list's bottom fade while more rows sit below.
        if (search && listState.canScrollForward) {
            Box(
                Modifier
                    .align(Alignment.BottomCenter)
                    .fillMaxWidth()
                    .height(SearchListDefaults.FadeHeight)
                    .background(Brush.verticalGradient(listOf(Color.Transparent, GlassSheetDefaults.ContainerColor))),
            )
        }
        }
        if (caption != null) caption()
    }
    val inlineRows: @Composable () -> Unit = {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .heightIn(max = PickerDefaults.InlineMaxHeight),
            content = body,
        )
    }
    if (placement.body == PickerBody.RowSlot && rowSlot != null) {
        // N-14: the rows go UNDER THE WHOLE ROW, never beside the trigger in
        // the scrolling row. Claiming replaces another picker's rows; losing
        // the slot to one folds this picker; leaving composition (a fold, a
        // single pick) releases it, and the row is exactly as before.
        val latestRows = rememberUpdatedState(inlineRows)
        val latestSetOpen = rememberUpdatedState(setOpen)
        DisposableEffect(rowSlot, slotKey) {
            rowSlot.claim(slotKey) { latestRows.value() }
            onDispose { rowSlot.release(slotKey) }
        }
        LaunchedEffect(rowSlot, slotKey) {
            snapshotFlow { rowSlot.isShowing(slotKey) }.first { !it }
            latestSetOpen.value(false)
        }
    } else if (inline) {
        inlineRows()
    } else {
        GlassSheet(title = title, onDismiss = { setOpen(false) }, modifier = sheetModifier, primaryAction = primaryAction, content = body)
    }
}

/**
 * #EXP-2161: a run of rows' muted heading (a team's name over its devices),
 * web's cmdk group heading: `text-xs font-medium text-muted-foreground`,
 * level with the rows' text gutter.
 */
@Composable
internal fun PickerSectionHeading(title: String) {
    Text(
        title,
        // #EXP-2161: web's picker heading (genUI `Select/sectionHeading`):
        // 12/16, medium, muted, no tracking; 6 above and below, 8 between
        // the row before and the heading.
        style = MaterialTheme.typography.labelMedium.copy(
            fontSize = 12.sp,
            lineHeight = 16.sp,
            fontWeight = FontWeight.Medium,
            letterSpacing = 0.sp,
        ),
        color = DesignTokens.Palette.MutedForeground,
        maxLines = 1,
        overflow = TextOverflow.Ellipsis,
        modifier = Modifier
            .fillMaxWidth()
            .padding(
                start = PickerDefaults.RowOuterPadding + PickerDefaults.RowInnerPadding,
                end = PickerDefaults.RowOuterPadding + PickerDefaults.RowInnerPadding,
                top = 14.dp,
                bottom = 6.dp,
            ),
    )
}

/**
 * ONE picker row: the body under whichever [PickerMark] its arity calls for.
 * Plain on purpose — a picker row is never a card, on any surface — and the
 * mark is drawn HERE, outside [body], so a `renderItem` caller can replace the
 * row's contents without inventing a second "this is picked" idiom.
 */
@Composable
internal fun <T> PickerRow(
    item: PickerItem<T>,
    mark: PickerMark,
    onClick: () -> Unit,
    body: (@Composable RowScope.(PickerItem<T>) -> Unit)? = null,
    /**
     * SLOP-28: the search list's KEYBOARD row (the top one is preselected,
     * Enter/Tab pick it) — the active wash, never mistaken for a pick mark
     * because an unpicked search row paints nothing else.
     */
    highlighted: Boolean = false,
    /** #EXP-1832: the tree guide of a row inside a folder. */
    guide: TreeGuide? = null,
) {
    val shape = RoundedCornerShape(PickerDefaults.RowRadius)
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = PickerDefaults.RowOuterPadding, vertical = 1.dp)
            // The 44dp minimum is the HIGHLIGHT's height, so it goes above the
            // inner padding (`GlassSheetRow`'s own order): below it the padding
            // is added ON TOP of the minimum and the row stands ~18dp taller
            // than the sheet rows beside it.
            .defaultMinSize(minHeight = PickerDefaults.RowHeight)
            // Outside the clip, so the branch bridges the rows' 2dp gap.
            .treeGuides(guide, gap = 2.dp, base = PickerDefaults.RowInnerPadding)
            .clip(shape)
            .background(
                if (highlighted && mark == PickerMark.None) GlassTokens.RowFillActive else PickerDefaults.rowBackground(mark),
                shape,
            )
            .border(GlassTokens.Hairline, PickerDefaults.rowStroke(mark), shape)
            .clickable(enabled = !item.disabled, onClick = onClick)
            .padding(
                start = PickerDefaults.RowInnerPadding + (TreeGuides.INDENT_DP * item.depth).dp,
                end = PickerDefaults.RowInnerPadding,
                top = 8.dp,
                bottom = 8.dp,
            ),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (body != null) body(item) else PickerItemBody(item)
        item.folder?.let { folder ->
            Spacer(Modifier.width(PickerDefaults.LeadingGap))
            SidebarFolderTrailing(open = folder.open, count = folder.count)
        }
        if (mark == PickerMark.Check) {
            // The single arm's whole mark: muted, trailing, and the last thing
            // in the row — every body above ends in a `weight(1f)` column, so
            // it lands hard against the row's inner gutter (web's `ml-auto`).
            Spacer(Modifier.width(PickerDefaults.LeadingGap))
            Icon(
                ExpIcons.uiCheck,
                contentDescription = "Selected",
                modifier = Modifier.size(PickerDefaults.CheckSize),
                tint = Color.White.copy(alpha = TextEmphasis.Secondary),
            )
        }
    }
}

/**
 * A picker FOOTER row — the primitive's own row idiom for the one thing in a
 * picker sheet that is NOT an option: "Create new label “x”", "No icon". It
 * takes the rows' geometry so it lines up with them, and it never takes the
 * highlight, because it picks nothing. Callers hand it to [Picker]'s `footer`
 * instead of reaching for a sheet row from another surface — a second row
 * idiom inside the picker sheet is exactly what EXP-1021 removed.
 */
@Composable
fun PickerActionRow(
    label: String,
    onClick: () -> Unit,
    icon: ImageVector? = null,
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = PickerDefaults.RowOuterPadding, vertical = 1.dp)
            .defaultMinSize(minHeight = PickerDefaults.RowHeight)
            .clip(RoundedCornerShape(PickerDefaults.RowRadius))
            .clickable(onClick = onClick)
            .padding(horizontal = PickerDefaults.RowInnerPadding, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (icon != null) {
            Icon(
                icon,
                contentDescription = null,
                modifier = Modifier.size(PickerDefaults.IconSize),
                tint = Color.White.copy(alpha = TextEmphasis.Secondary),
            )
            Spacer(Modifier.width(PickerDefaults.LeadingGap))
        }
        Text(
            label,
            style = MaterialTheme.typography.bodyMedium,
            // An action reads muted beside the options it sits under.
            color = Color.White.copy(alpha = TextEmphasis.Secondary),
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

/**
 * THE row body: the dot or the tinted glyph, the label, the muted second line.
 * Public so a [Picker] `renderItem` can KEEP it and only prepend to it (the
 * assignee avatar), instead of redrawing a row of its own.
 */
@Composable
fun <T> RowScope.PickerItemBody(item: PickerItem<T>) {
    val glyph = item.icon
    if (glyph != null) {
        Icon(
            glyph,
            contentDescription = null,
            modifier = Modifier.size(PickerDefaults.IconSize),
            tint = item.color ?: Color.White.copy(alpha = TextEmphasis.Secondary),
        )
        Spacer(Modifier.width(PickerDefaults.LeadingGap))
    } else if (item.color != null) {
        // A colour without a glyph draws the row's DOT — that is how a label
        // row reads, without the caller ever choosing a shape.
        Box(
            modifier = Modifier.size(PickerDefaults.IconSize),
            contentAlignment = Alignment.Center,
        ) {
            Box(Modifier.size(PickerDefaults.DotSize).background(item.color, CircleShape))
        }
        Spacer(Modifier.width(PickerDefaults.LeadingGap))
    }
    Column(modifier = Modifier.weight(1f)) {
        Text(
            item.label,
            style = MaterialTheme.typography.bodyMedium,
            color = PickerDefaults.labelColor(enabled = !item.disabled),
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
        if (item.description != null) {
            Text(
                item.description,
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
    item.tag?.let { tag ->
        Spacer(Modifier.width(PickerDefaults.LeadingGap))
        // #EXP-2426: THE catalog outline Badge (device-sandbox.json THE BADGE).
        com.exponential.app.ui.components.CatalogBadge(
            id = "picker-tag-${item.value.hashCode().toUInt().toString(36)}",
            text = tag.text,
            icon = com.exponential.app.ui.components.sandboxBadgeIcon(tag.warning),
        )
    }
}
