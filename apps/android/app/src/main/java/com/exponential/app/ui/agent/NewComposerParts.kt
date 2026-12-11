package com.exponential.app.ui.agent

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.dp
import com.exponential.app.domain.Chats
import com.exponential.app.domain.ComposerMenu
import com.exponential.app.domain.IssueSearch
import com.exponential.app.domain.NewComposer
import com.exponential.app.ui.ci.CiSurface
import com.exponential.app.ui.components.ComposerSubmitButton
import com.exponential.app.ui.components.ComposerToolButton
import com.exponential.app.ui.components.GenUiSelect
import com.exponential.app.ui.components.GlassDropdownMenu
import com.exponential.app.ui.components.GlassMenuItem
import com.exponential.app.ui.components.GlassPill
import com.exponential.app.ui.components.GlassTextField
import com.exponential.app.ui.components.PageHeader
import com.exponential.app.ui.components.PageHeaderCircle
import com.exponential.app.ui.components.PillMode
import com.exponential.app.ui.components.SearchListPanel
import com.exponential.app.ui.components.picker.PickerItem
import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.ui.issue.IssueTitleField
import com.exponential.app.ui.markdown.ISSUE_SEARCH_PLACEHOLDER
import com.exponential.app.ui.markdown.IssueSearchRowBody
import com.exponential.app.ui.theme.TextEmphasis
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonObject

// #EXP-2696: THE New composer's pieces (new-composer.json), stateless so the
// screen ([NewComposerScreen]) and the styleguide specimens draw the same
// page: the top bar (Back · `···`), the genUI Tabs under it, the Issue tab's
// title, the ONE text field filling the page, and the bottom row standing on
// the keyboard: the field Selects (shrinking, then scrolling behind a fade),
// then `+` and the primary action pinned right, never shrinking.

/**
 * The ONE call site of the tabs' genUI variant: `quiet` (the sliding
 * indicator) lands with genUI's own PR; until then the `pill` variant.
 */
internal const val NEW_COMPOSER_TABS_VARIANT = "pill"

private const val TAB_CHANGE = "new-composer-tab"

/** The widest one bottom-row Select gets before it ellipsizes. */
private val FIELD_MAX = 220.dp

/** What a field's trigger reads (the picked option's selected label, else
 *  its label; a multi pick's count; else the placeholder). */
internal fun fieldTriggerText(props: JsonObject): String {
    fun str(o: JsonObject, k: String) = (o[k] as? JsonPrimitive)?.content
    val value = str(props, "value").orEmpty()
    val options = (props["options"] as? JsonArray).orEmpty().mapNotNull { it as? JsonObject }
    val multiple = str(props, "multiple") == "true"
    val picked = if (multiple) value.split(',').filter { it.isNotEmpty() } else listOf(value).filter { it.isNotEmpty() }
    val chosen = options.filter { str(it, "value") in picked }
    return when {
        chosen.size == 1 -> str(chosen[0], "selectedLabel") ?: str(chosen[0], "label").orEmpty()
        chosen.size > 1 -> str(props, "countLabel")?.replace("{count}", chosen.size.toString()) ?: chosen.joinToString(", ") { str(it, "label").orEmpty() }
        else -> str(props, "placeholder") ?: str(props, "label").orEmpty()
    }
}

/** Whether the trigger draws the picked option's glyph. */
private fun fieldTriggerIcon(props: JsonObject): Boolean {
    val value = (props["value"] as? JsonPrimitive)?.content ?: return false
    return (props["options"] as? JsonArray).orEmpty().mapNotNull { it as? JsonObject }
        .any { (it["value"] as? JsonPrimitive)?.content == value && it["icon"] != null }
}

/** The tab glyphs (genUI registry names): Issue, the Assistant, a device; an agent's own icon. */
internal object NewComposerGlyphs {
    const val ISSUE = "square-pen"
    const val ASSISTANT = "sparkles"
    const val DEVICE = "monitor"
    const val AGENT = "bot"
}

/** A phone tab's label, capped so three tabs fit the row. */
internal fun shortTabLabel(label: String): String =
    if (label.length <= TAB_LABEL_MAX) label else label.take(TAB_LABEL_MAX - 1).trimEnd() + "…"

private const val TAB_LABEL_MAX = 12

private fun tabsNode(id: String, tabs: List<NewComposer.Tab>, selected: String, icons: Map<String, String>) = buildJsonObject {
    put("id", id)
    put("component", "Tabs")
    putJsonObject("props") {
        put("variant", NEW_COMPOSER_TABS_VARIANT)
        put("value", selected)
        put(
            "tabs",
            JsonArray(
                tabs.map { tab ->
                    buildJsonObject {
                        put("label", tab.label)
                        put("value", tab.value)
                        icons[tab.value]?.let { put("icon", it) }
                    }
                },
            ),
        )
    }
    putJsonObject("on") { putJsonObject("change") { putJsonObject("event") { put("name", TAB_CHANGE) } } }
}

/**
 * The top row: genUI Tabs (one group per divider: the devices stand after a
 * vertical Separator), the selection shared. [icons] = each tab's glyph.
 */
@Composable
internal fun NewComposerTabsRow(
    tabs: List<NewComposer.Tab>,
    selected: String,
    icons: Map<String, String>,
    onPick: (String) -> Unit,
    modifier: Modifier = Modifier,
) {
    // ONE Tabs node (one selection): the genUI Tabs has no divider yet, so the
    // devices follow the agents in the same row (new-composer.json
    // `separatorBefore` returns with the `quiet` variant).
    val tree = remember(tabs, selected, icons) {
        tabsNode("tabs", tabs.map { it.copy(label = shortTabLabel(it.label)) }, selected, icons)
    }
    val pick = rememberUpdatedState(onPick)
    CiSurface(
        surfaceId = "new-composer-tabs",
        tree = tree,
        modifier = modifier.testTag(NewComposer.TestIds.TABS),
        onAction = { name, _, payload ->
            if (name != TAB_CHANGE) return@CiSurface
            (payload?.get("value") as? JsonPrimitive)?.content?.let { pick.value(it) }
        },
    )
}

/** One option of a bottom-row Select. */
internal data class FieldOption(
    val label: String,
    val value: String,
    val icon: String? = null,
    val iconColor: String? = null,
    val section: String? = null,
    val image: String? = null,
    /** The trigger's text once chosen (`Opus · High`). */
    val selectedLabel: String? = null,
)

/**
 * A bottom-row field as THE genUI Select's props, `triggerVariant: subtle`;
 * [readOnly] = muted plain text, no chevron, never opens (new-composer.json).
 */
internal fun fieldSelectProps(
    name: String,
    label: String,
    value: String,
    options: List<FieldOption>,
    readOnly: Boolean = false,
    multiple: Boolean = false,
    countLabel: String? = null,
    placeholder: String = label,
): JsonObject = buildJsonObject {
    put("triggerVariant", "subtle")
    put("name", name)
    put("label", label)
    put("title", label)
    put("placeholder", placeholder)
    put("value", value)
    if (multiple) put("multiple", true)
    countLabel?.let { put("countLabel", it) }
    if (readOnly) put("readOnly", true)
    put(
        "options",
        JsonArray(
            options.map { o ->
                buildJsonObject {
                    put("label", o.label)
                    put("value", o.value)
                    o.icon?.let { put("icon", it) }
                    o.iconColor?.let { put("iconColor", it) }
                    o.section?.let { put("section", it) }
                    o.image?.let { put("image", it) }
                    o.selectedLabel?.let { put("selectedLabel", it) }
                }
            },
        ),
    )
}

/** A Select builder's props re-dressed for the bottom row (subtle, maybe read-only). */
internal fun JsonObject.asField(readOnly: Boolean = false): JsonObject =
    JsonObject(this + ("triggerVariant" to JsonPrimitive("subtle")) + (if (readOnly) mapOf("readOnly" to JsonPrimitive(true)) else emptyMap()))

/** One bottom-row field: THE genUI Select, capped so the row shrinks first. */
@Composable
internal fun NewComposerField(
    id: String,
    props: JsonObject,
    onChange: (String) -> Unit = {},
    /** A read-only field's reason (TalkBack / long-press only). */
    description: String? = null,
    maxWidth: androidx.compose.ui.unit.Dp = FIELD_MAX,
    testTag: String = "${NewComposer.TestIds.BOTTOM_ROW}-$id",
) {
    val label = (props["label"] as? JsonPrimitive)?.content
    GenUiSelect(
        surfaceId = "new-composer-$id",
        props = props,
        onChange = onChange,
        modifier = Modifier.widthIn(max = maxWidth).testTag(testTag),
        description = description ?: label,
        node = id,
    )
}

/** The team filter (genUI Select multiple): All teams first, the teams under `Teams`. */
internal fun teamFilterProps(teams: List<NewComposer.NamedTeam>, filter: List<String>?, images: Map<String, String?> = emptyMap()): JsonObject =
    fieldSelectProps(
        name = "teams",
        label = NewComposer.Copy.TEAMS,
        value = filter?.joinToString(",") ?: NewComposer.ALL,
        options = listOf(FieldOption(NewComposer.Copy.ALL_TEAMS, NewComposer.ALL, icon = "users")) +
            teams.map { FieldOption(it.name, it.id, section = NewComposer.Copy.TEAMS, image = images[it.id]) },
        multiple = true,
        countLabel = NewComposer.Copy.TEAMS_COUNT,
        placeholder = NewComposer.Copy.ALL_TEAMS,
    )

/** The Select's comma list after a press, as the ONE pick it made ([NewComposer.teamFilterPick]). */
internal fun teamFilterChange(current: List<String>?, raw: String, teamIds: List<String>): List<String>? {
    val before = current?.toSet() ?: setOf(NewComposer.ALL)
    val after = raw.split(',').filter { it.isNotEmpty() }.toSet()
    val pick = (after - before).firstOrNull() ?: (before - after).firstOrNull() ?: return current
    // Unchecking All while it is the filter checks nothing new: stay.
    if (pick == NewComposer.ALL && current == null) return null
    return NewComposer.teamFilterPick(current, pick, teamIds)
}

/** The fade the field row scrolls behind (its trailing edge). */
private fun Modifier.trailingFade(on: Boolean): Modifier = if (!on) this else this
    .graphicsLayer(compositingStrategy = CompositingStrategy.Offscreen)
    .drawWithContent {
        drawContent()
        drawRect(
            brush = Brush.horizontalGradient(0.88f to Color.Black, 1f to Color.Transparent),
            blendMode = BlendMode.DstIn,
        )
    }

/**
 * THE New composer's phone page (presentation `fullscreen`): pushed, the top
 * bar's Back closes (never discards), `···` holds the overflow tabs, the team
 * filter and Discard draft ([more]). Everything is the caller's state.
 */
@Composable
internal fun NewComposerPage(
    tabs: NewComposer.Tabs,
    tabIcons: Map<String, String>,
    onPickTab: (String) -> Unit,
    onBack: () -> Unit,
    /** The `···` menu's rows ([moreOpen] while it shows). */
    more: @Composable (close: () -> Unit) -> Unit,
    moreOpen: Boolean,
    onMoreOpenChange: (Boolean) -> Unit,
    /** The Issue tab's title (null on the other tabs). */
    title: String?,
    onTitleChange: (String) -> Unit,
    field: TextFieldValue,
    onFieldChange: (TextFieldValue) -> Unit,
    placeholder: String,
    action: NewComposer.Action,
    actionLabel: String,
    actionEnabled: Boolean,
    sending: Boolean,
    onAction: () -> Unit,
    onPlus: () -> Unit,
    modifier: Modifier = Modifier,
    fieldModifier: Modifier = Modifier,
    titleModifier: Modifier = Modifier,
    plusEnabled: Boolean = true,
    /** The `+`'s anchored add-file menu. */
    plusAnchor: @Composable () -> Unit = {},
    /** The pending files, the field's error, the starting row (under the text). */
    strip: @Composable () -> Unit = {},
    /** What stands over the bottom row (the `@`/`:` rows, a caption). */
    above: @Composable () -> Unit = {},
    /** The `#IDENT` chips' vocabulary (null = plain text). */
    chipRefs: com.exponential.app.ui.markdown.IssueRefHandler? = null,
    /** The bottom row's Selects ([NewComposerField]). */
    fields: @Composable RowScope.() -> Unit,
) {
    Column(
        modifier = modifier
            .fillMaxSize()
            .statusBarsPadding()
            .navigationBarsPadding()
            .imePadding()
            .testTag(NewComposer.TestIds.ROOT),
    ) {
        PageHeader(
            title = Chats.Copy.TABS["new"] ?: "New",
            onBack = onBack,
            buttons = false,
            actions = null,
            ownActions = {
                Box {
                    PageHeaderCircle(
                        ExpIcons.uiMore,
                        NewComposer.Copy.MORE,
                        onClick = { onMoreOpenChange(true) },
                        modifier = Modifier.testTag(NewComposer.TestIds.MORE),
                    )
                    GlassDropdownMenu(expanded = moreOpen, onDismissRequest = { onMoreOpenChange(false) }) {
                        more { onMoreOpenChange(false) }
                    }
                }
            },
        )
        NewComposerTabsRow(
            tabs = tabs.visible,
            selected = tabs.selected,
            icons = tabIcons,
            onPick = onPickTab,
            modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp),
        )
        if (title != null) {
            IssueTitleField(
                text = title,
                onChange = onTitleChange,
                placeholder = NewComposer.Copy.TITLE_PLACEHOLDER,
                modifier = titleModifier
                    .padding(start = 20.dp, end = 20.dp, top = 16.dp)
                    .testTag(NewComposer.TestIds.TITLE),
            )
        }
        GlassTextField(
            value = field,
            onValueChange = { next -> onFieldChange(chipBackspace(field, next, chipRefs)) },
            visualTransformation = remember(chipRefs) { ComposerChipTransformation(chipRefs) },
            modifier = Modifier
                .weight(1f)
                .fillMaxWidth()
                .padding(horizontal = 4.dp, vertical = 4.dp)
                .testTag(NewComposer.TestIds.FIELD)
                .then(fieldModifier),
            placeholder = placeholder,
            bordered = false,
        )
        Column(modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp)) { strip() }
        above()
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(start = 12.dp, end = 8.dp, top = 4.dp, bottom = 8.dp)
                .testTag(NewComposer.TestIds.BOTTOM_ROW),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            // The field row shrinks (each Select ellipsizes), then scrolls
            // behind a fade; the action cluster after it never shrinks.
            val fieldsScroll = rememberScrollState()
            Row(
                modifier = Modifier
                    .weight(1f)
                    .trailingFade(fieldsScroll.canScrollForward)
                    .horizontalScroll(fieldsScroll),
                horizontalArrangement = Arrangement.spacedBy(2.dp),
                verticalAlignment = Alignment.CenterVertically,
                content = fields,
            )
            Box {
                ComposerToolButton(
                    ExpIcons.uiAdd,
                    contentDescription = ComposerMenu.PLUS_LABEL,
                    onClick = onPlus,
                    enabled = plusEnabled && !sending,
                    modifier = Modifier.testTag(NewComposer.TestIds.PLUS),
                )
                plusAnchor()
            }
            when (action) {
                NewComposer.Action.Create -> GlassPill(
                    actionLabel,
                    onClick = if (actionEnabled) onAction else null,
                    mode = PillMode.Action,
                    primary = true,
                    loading = sending,
                    modifier = Modifier
                        .padding(start = 4.dp)
                        .alpha(if (actionEnabled || sending) 1f else 0.5f)
                        .testTag(NewComposer.TestIds.ACTION),
                )
                NewComposer.Action.Send -> ComposerSubmitButton(
                    ExpIcons.uiSubmit,
                    contentDescription = actionLabel,
                    onClick = onAction,
                    enabled = actionEnabled,
                    sending = sending,
                    modifier = Modifier.testTag(NewComposer.TestIds.ACTION),
                )
            }
        }
    }
}

/** A `···` row: an overflow tab, the team filter, Discard draft. */
@Composable
internal fun NewComposerMoreRow(
    label: String,
    onClick: () -> Unit,
    icon: androidx.compose.ui.graphics.vector.ImageVector? = null,
    value: String? = null,
    destructive: Boolean = false,
    modifier: Modifier = Modifier,
) {
    GlassMenuItem(
        text = { Text(label, maxLines = 1) },
        onClick = onClick,
        leadingIcon = icon?.let { glyph -> { Icon(glyph, contentDescription = null) } },
        trailing = value?.let { v ->
            {
                Text(
                    v,
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
                    maxLines = 1,
                )
            }
        },
        destructive = destructive,
        modifier = modifier,
    )
}

/** The glyph of a tab as a menu row draws it. */
internal fun newComposerTabGlyph(tab: NewComposer.Tab, assistant: Boolean): androidx.compose.ui.graphics.vector.ImageVector = when (tab.kind) {
    NewComposer.TabKind.Issue -> ExpIcons.navCreateIssue
    NewComposer.TabKind.Device -> ExpIcons.uiDevice
    NewComposer.TabKind.Agent -> if (assistant) ExpIcons.codingAssistant else ExpIcons.settingsAgents
}

/**
 * + › Issue on the New composer (the Context multi-pick): THE issue search
 * list, checking a row splices its `#IDENT` chip into the text, unchecking
 * takes it out; the checks = the refs the text holds.
 */
@Composable
internal fun NewComposerContextPage(
    issues: List<IssueOption>,
    text: String,
    onToggle: (IssueOption, Boolean) -> Unit,
) {
    var query by remember { mutableStateOf("") }
    val checked = remember(issues, text) {
        issues.filter { Regex("(^|\\s)#${Regex.escape(it.identifier)}(?![\\w-])").containsMatchIn(text) }.map { it.id }.toSet()
    }
    val rows = remember(issues, query) { IssueSearch.rank(issues, query, exclude = emptySet()) }
    val byId = remember(rows) { rows.associateBy { it.id } }
    val items = remember(rows) { rows.map { PickerItem(value = it.id, label = it.title, keywords = listOf(it.identifier, it.title)) } }
    Column(modifier = Modifier.fillMaxWidth().testTag("new-composer-context")) {
        SearchListPanel(
            query = query,
            onQueryChange = { query = it },
            placeholder = ISSUE_SEARCH_PLACEHOLDER,
            items = items,
            value = checked,
            onPick = { item -> byId[item.value]?.let { onToggle(it, item.value !in checked) } },
            emptyText = "No matching issues",
            renderItem = { item -> byId[item.value]?.let { IssueSearchRowBody(it.identifier, it.title, it.glyph) } },
        )
    }
}

/** `#IDENT` taken out of [value] (the chip and the one space after it). */
internal fun removeIssueRef(value: TextFieldValue, identifier: String): TextFieldValue {
    val pattern = Regex("(^|\\s)#${Regex.escape(identifier)}(?![\\w-]) ?")
    val match = pattern.find(value.text) ?: return value
    val keep = match.groupValues[1]
    val text = value.text.replaceRange(match.range, keep)
    val caret = value.selection.start.coerceAtMost(text.length)
    return TextFieldValue(text, androidx.compose.ui.text.TextRange(caret))
}

/** The value a read-only field shows (a single option = its own value). */
internal fun readOnlyField(name: String, label: String, text: String?, icon: String? = null): JsonObject {
    val shown = text?.takeIf { it.isNotBlank() } ?: "—"
    return fieldSelectProps(name, label, shown, listOf(FieldOption(shown, shown, icon = icon)), readOnly = true)
}

/**
 * #EXP-2696 (new-composer.json TEXT): a known `#IDENT` in the field is an
 * INLINE CHIP: the token in mono on the issue-ref pill's fill (offsets stay
 * 1:1, so the caret and the autocomplete see the text as typed). The stored
 * text stays the bare GFM token; Backspace takes the whole chip
 * ([chipBackspace]).
 */
internal class ComposerChipTransformation(
    private val refs: com.exponential.app.ui.markdown.IssueRefHandler?,
) : androidx.compose.ui.text.input.VisualTransformation {
    override fun filter(text: androidx.compose.ui.text.AnnotatedString): androidx.compose.ui.text.input.TransformedText {
        val tokens = CHIP_TOKEN.findAll(text.text).filter { refs?.resolve(it.groupValues[1]) != null }.toList()
        if (tokens.isEmpty()) return androidx.compose.ui.text.input.TransformedText(text, androidx.compose.ui.text.input.OffsetMapping.Identity)
        val annotated = androidx.compose.ui.text.buildAnnotatedString {
            append(text)
            for (token in tokens) {
                addStyle(
                    androidx.compose.ui.text.SpanStyle(
                        background = com.exponential.app.ui.markdown.MdStyle.IssueRefBg,
                        color = com.exponential.app.ui.markdown.MdStyle.Text,
                        fontFamily = com.exponential.app.ui.theme.ExpMono,
                    ),
                    token.range.first,
                    token.range.last + 1,
                )
            }
        }
        return androidx.compose.ui.text.input.TransformedText(annotated, androidx.compose.ui.text.input.OffsetMapping.Identity)
    }

    override fun equals(other: Any?): Boolean = other is ComposerChipTransformation && other.refs === refs
    override fun hashCode(): Int = System.identityHashCode(refs)
}

private val CHIP_TOKEN = Regex("(?<![A-Za-z0-9_#])#([A-Za-z][A-Za-z0-9]*-[0-9]+)(?![A-Za-z0-9_-])")

/**
 * Backspace at a chip's end takes the WHOLE chip (new-composer.json): [next]
 * is one character shorter than [old] with the caret right after a known
 * `#IDENT` there; anything else passes through.
 */
internal fun chipBackspace(
    old: TextFieldValue,
    next: TextFieldValue,
    refs: com.exponential.app.ui.markdown.IssueRefHandler?,
): TextFieldValue {
    if (refs == null || !old.selection.collapsed || next.text.length != old.text.length - 1) return next
    val caret = old.selection.start
    if (caret <= 0 || next.text != old.text.removeRange(caret - 1, caret)) return next
    val token = CHIP_TOKEN.findAll(old.text).firstOrNull { it.range.last + 1 == caret } ?: return next
    if (refs.resolve(token.groupValues[1]) == null) return next
    val start = token.range.first
    return TextFieldValue(old.text.removeRange(start, caret), androidx.compose.ui.text.TextRange(start))
}
