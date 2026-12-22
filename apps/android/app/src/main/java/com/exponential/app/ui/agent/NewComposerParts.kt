package com.exponential.app.ui.agent

import androidx.activity.compose.BackHandler
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.wrapContentHeight
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.IconButton
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.layout.layout
import com.exponential.app.domain.IssueDraftPage
import kotlin.math.roundToInt
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import com.exponential.app.ui.components.GlassComposer
import com.exponential.app.ui.components.GlassSheetDefaults
import com.exponential.app.ui.components.ScrimColor
import com.exponential.app.ui.theme.DesignTokens
import com.exponential.app.ui.theme.LocalReduceMotion
import kotlinx.coroutines.launch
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
import com.exponential.app.domain.NewComposer
import com.exponential.app.ui.ci.CiSurface
import com.exponential.app.ui.components.ComposerSubmitButton
import com.exponential.app.ui.components.ComposerToolButton
import com.exponential.app.ui.components.GenUiSelect
import com.exponential.app.ui.components.GenUiTab
import com.exponential.app.ui.components.GenUiTabsBar
import com.exponential.app.ui.components.GenUiTabsVariant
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
// composer: the genUI Tabs and `···`, THE BOX (the Issue tab's title, the ONE
// text, `+` and the primary action pinned bottom right, never shrinking), and
// the quiet row of Selects UNDER the box (each ellipsizing, then scrolling
// behind a fade); a docked sheet for a chat tab, full screen for Issue.

/** The ONE call site of the tabs' genUI variant: `quiet` (the sliding indicator). */
internal const val NEW_COMPOSER_TABS_VARIANT = GenUiTabsVariant.QUIET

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
    /** #EXP-2746: a phone's tab (cloud-device.json `kindIcons.phone`). */
    val PHONE: String get() = com.exponential.app.domain.CloudDevice.kindIcon("phone")
    const val AGENT = "bot"
    /** A repository Select's options (concept settings-repositories). */
    const val REPOSITORY = "github"
    /** A pinned model's read-only value (concept coding-assistant). */
    const val MODEL = "sparkles"
}

/** A phone tab's label, capped so three tabs fit the row. */
internal fun shortTabLabel(label: String): String =
    if (label.length <= TAB_LABEL_MAX) label else label.take(TAB_LABEL_MAX - 1).trimEnd() + "…"

private const val TAB_LABEL_MAX = 12

/**
 * The top row: THE genUI Tabs (`quiet`), the devices after a divider
 * (`separatorBefore` on the first device, new-composer.json). [icons] = each
 * tab's glyph, [iconColors] = an agent's colour on its glyph.
 */
@Composable
internal fun NewComposerTabsRow(
    tabs: List<NewComposer.Tab>,
    selected: String,
    icons: Map<String, String>,
    onPick: (String) -> Unit,
    modifier: Modifier = Modifier,
    iconColors: Map<String, String> = emptyMap(),
) {
    GenUiTabsBar(
        tabs = tabs.map { tab ->
            GenUiTab(
                value = tab.value,
                label = shortTabLabel(tab.label),
                icon = icons[tab.value],
                iconColor = iconColors[tab.value],
                separatorBefore = tab.separatorBefore,
            )
        },
        selected = selected,
        onSelect = onPick,
        modifier = modifier.testTag(NewComposer.TestIds.TABS),
        variant = NEW_COMPOSER_TABS_VARIANT,
        surfaceId = "new-composer-tabs",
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
    /** #EXP-2746: a row shown but not pickable (a local model the phone
     *  does not hold). */
    val disabled: Boolean = false,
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
                    if (o.disabled) put("disabled", true)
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

/**
 * #EXP-2782: a composer's Account pick (the New composer's device tab, a
 * session's quiet row) = THE AccountPicker (EXP-1021), never a Select of
 * emails: its own pill trigger in the row, its sheet's rows with each
 * login's usage (5h / week / model). A lone login opens nothing; [enabled]
 * false = the pill dimmed, [description] saying why. [initiallyOpen] = a
 * styleguide specimen showing the sheet.
 */
@Composable
internal fun ComposerAccountPicker(
    options: List<com.exponential.app.ui.components.picker.AccountPickerOption>,
    value: String?,
    onChange: (String) -> Unit,
    testTag: String,
    enabled: Boolean = true,
    description: String? = null,
    maxWidth: androidx.compose.ui.unit.Dp = FIELD_MAX,
    initiallyOpen: Boolean = false,
) {
    if (options.isEmpty()) return
    var open by remember(initiallyOpen) { mutableStateOf(initiallyOpen) }
    // No current login reported = the label, the agent's mark.
    val current = options.firstOrNull { it.key == value }
        ?: com.exponential.app.ui.components.picker.AccountPickerOption(key = "", agent = options.first().agent, email = ACCOUNT_LABEL)
    com.exponential.app.ui.components.picker.AccountPicker(
        options = options,
        value = value,
        onChange = onChange,
        open = open,
        onOpenChange = { open = it },
        trigger = { show ->
            com.exponential.app.ui.components.picker.AccountPickerPillTrigger(
                option = current,
                onOpen = if (options.size > 1 || value == null) show else null,
                enabled = enabled,
                modifier = Modifier.widthIn(max = maxWidth).testTag(testTag),
                contentDescription = description ?: "$ACCOUNT_LABEL: ${current.email}",
            )
        },
    )
}

/** The team filter (genUI Select multiple): All teams first, the teams under `Teams`. */
internal fun teamFilterProps(teams: List<NewComposer.NamedTeam>, filter: List<String>?, images: Map<String, String?> = emptyMap()): JsonObject =
    fieldSelectProps(
        name = "teams",
        label = NewComposer.Copy.TEAMS,
        value = filter?.joinToString(",") ?: NewComposer.ALL,
        options = listOf(FieldOption(NewComposer.Copy.ALL_TEAMS, NewComposer.ALL)) +
            teams.map { FieldOption(it.name, it.id, section = NewComposer.Copy.TEAMS, image = images[it.id]) },
        multiple = true,
        countLabel = NewComposer.Copy.TEAMS_COUNT,
        placeholder = NewComposer.Copy.ALL_TEAMS,
    )

/** #EXP-2772 (design-systems.json `composerPick`): the Design row's sheet,
 *  titled `copy.title`, the published systems by name, then None. */
internal fun designPickProps(pick: com.exponential.app.domain.DesignSystemPick.Pick): JsonObject =
    fieldSelectProps(
        name = "designSystem",
        label = com.exponential.app.domain.DesignSystemPick.TITLE,
        value = pick.value,
        options = pick.options.map { FieldOption(it.label, it.value) },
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
 * #EXP-2696 plan v4 (new-composer.json BOTTOM ROW): THE quiet row of Selects
 * UNDER a composer's box, outside its border: each Select ellipsizes
 * ([NewComposerField]'s cap), then the row scrolls behind a trailing fade.
 * A new [fadeKey] (the picked tab) fades the row in again (`motion.switchMs`,
 * reduced motion = instant). The New composer and the session reply composer
 * (and the app editor's, the same composer) wear it alike.
 */
@Composable
internal fun ComposerSelectsRow(
    modifier: Modifier = Modifier,
    fadeKey: Any? = null,
    testTag: String = NewComposer.TestIds.BOTTOM_ROW,
    content: @Composable RowScope.() -> Unit,
) {
    val reduce = LocalReduceMotion.current
    val alpha = remember { Animatable(1f) }
    var seen by remember { mutableStateOf(fadeKey) }
    LaunchedEffect(fadeKey) {
        if (fadeKey == seen) return@LaunchedEffect
        seen = fadeKey
        if (reduce) return@LaunchedEffect alpha.snapTo(1f)
        alpha.snapTo(0f)
        alpha.animateTo(1f, tween(NewComposer.SWITCH_MS, easing = DesignTokens.Motion.Ease.Standard))
    }
    val scroll = rememberScrollState()
    Row(
        modifier = modifier
            .fillMaxWidth()
            .graphicsLayer { this.alpha = alpha.value }
            .trailingFade(scroll.canScrollForward)
            .horizontalScroll(scroll)
            .testTag(testTag),
        horizontalArrangement = Arrangement.spacedBy(2.dp),
        verticalAlignment = Alignment.CenterVertically,
        content = content,
    )
}

/** `motion.presentMs` as THE one spring (critically damped, settling in
 *  about that long: stiffness = (2π / d)², SwiftUI's `spring(duration:)`). */
private fun <T> presentSpring() = spring<T>(
    dampingRatio = 1f,
    stiffness = ((2 * Math.PI) / (NewComposer.PRESENT_MS / 1000.0)).let { (it * it).toFloat() },
)

/** The sheet's resting height before it was ever measured (a composer opened on Issue). */
private const val SHEET_FALLBACK_FRACTION = 0.45f

/** The sheet's text: at least about three lines, then it grows to this cap and scrolls. */
private val SHEET_FIELD_MIN = 88.dp
private val SHEET_FIELD_MAX = 240.dp

/**
 * THE New composer on a phone (new-composer.json PRESENTATION, plan v4,
 * [NewComposer.presentation]): a chat tab is a DOCKED SHEET over the page it
 * was opened on (bottom-anchored on the keyboard, rounded top, the page
 * dimmed behind it); the Issue tab alone is FULL SCREEN. Switching between
 * them grows the sheet into the page and back (`motion.presentMs`, one
 * spring; reduced motion = instant). Top: the genUI Tabs and `···` (the
 * overflow tabs, the team filter, Discard draft: [more]); THE BOX holds the
 * Issue title, the ONE text, then `+` and the primary action pinned bottom
 * right; the field Selects stand in the quiet row UNDER the box
 * ([ComposerSelectsRow]). The full-screen Issue page wears THE round Back
 * and `New issue` over the tabs ([PageHeader]). Back, a tap on the dimmed
 * page: [onBack] (never discards). Everything is the caller's state.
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
    /** Back closes (false while a menu over the field takes it). */
    backEnabled: Boolean = true,
    /** Slides up on first show (the styleguide stands still). */
    animateIn: Boolean = true,
    /** The `+`'s anchored add-file menu. */
    plusAnchor: @Composable () -> Unit = {},
    /** An agent tab's colour on its glyph (`iconColor`, by tab value). */
    tabIconColors: Map<String, String> = emptyMap(),
    /** The pending files, the field's error, the starting row (under the text). */
    strip: @Composable () -> Unit = {},
    /** What stands over the box (the `@`/`:` rows, a caption). */
    above: @Composable () -> Unit = {},
    /** The `#IDENT` chips' vocabulary (null = plain text). */
    chipRefs: com.exponential.app.ui.markdown.IssueRefHandler? = null,
    /** The row under the box: its Selects ([NewComposerField]). */
    fields: @Composable RowScope.() -> Unit,
) {
    val reduce = LocalReduceMotion.current
    val selectedKind = (tabs.visible + tabs.overflow).firstOrNull { it.value == tabs.selected }?.kind ?: NewComposer.TabKind.Issue
    val full = NewComposer.presentation(NewComposer.FormFactor.Phone, expanded = false, kind = selectedKind) ==
        NewComposer.Presentation.Fullscreen
    // 0 = the docked sheet, 1 = the full-screen page (one spring between).
    val grow = remember { Animatable(if (full) 1f else 0f) }
    LaunchedEffect(full) {
        val target = if (full) 1f else 0f
        if (reduce) grow.snapTo(target) else grow.animateTo(target, presentSpring())
    }
    // 0 = off screen below, 1 = presented: slides in, slides out before [onBack].
    val shown = remember { Animatable(if (animateIn && !reduce) 0f else 1f) }
    LaunchedEffect(Unit) { if (shown.value < 1f) shown.animateTo(1f, presentSpring()) }
    val scope = rememberCoroutineScope()
    val currentOnBack by rememberUpdatedState(onBack)
    var closing by remember { mutableStateOf(false) }
    val close: () -> Unit = {
        if (!closing) {
            closing = true
            scope.launch {
                if (!reduce) shown.animateTo(0f, presentSpring())
                currentOnBack()
            }
        }
    }
    BackHandler(enabled = backEnabled && !closing) { close() }

    var sheetHeight by remember { mutableIntStateOf(0) }
    val density = LocalDensity.current
    val statusTop = WindowInsets.statusBars.getTop(density)
    BoxWithConstraints(modifier = modifier.fillMaxSize()) {
        val maxPx = constraints.maxHeight
        val p = grow.value
        // The page behind, dimmed (a tap = Back). Gone under the full page.
        Box(
            modifier = Modifier
                .fillMaxSize()
                .graphicsLayer { alpha = shown.value }
                .background(ScrimColor)
                .pointerInput(Unit) { detectTapGestures { close() } },
        )
        val radius = GlassSheetDefaults.CornerRadius * (1f - p)
        val shape = RoundedCornerShape(topStart = radius, topEnd = radius)
        val stretched = p > 0f
        Column(
            modifier = Modifier
                .align(Alignment.BottomCenter)
                .fillMaxWidth()
                .graphicsLayer { translationY = (1f - shown.value) * size.height }
                .then(
                    when {
                        // Settled: the sheet hugs its content; the page fills.
                        p <= 0f -> Modifier.wrapContentHeight()
                        p >= 1f -> Modifier.fillMaxHeight()
                        else -> {
                            val from = sheetHeight.takeIf { it > 0 } ?: (maxPx * SHEET_FALLBACK_FRACTION).toInt()
                            Modifier.height(with(density) { (from + (maxPx - from) * p).toDp() })
                        }
                    },
                )
                .onSizeChanged { if (grow.value <= 0f) sheetHeight = it.height }
                .clip(shape)
                .background(GlassSheetDefaults.ContainerColor, shape)
                // Swallows taps so the scrim under the sheet never closes it.
                .pointerInput(Unit) { detectTapGestures { } }
                .navigationBarsPadding()
                .imePadding()
                .testTag(NewComposer.TestIds.ROOT),
        ) {
            // The status bar's height grows in with the page.
            Spacer(Modifier.height(with(density) { (statusTop * p).toDp() }))
            // The full-screen Issue page's header: THE round Back and the
            // title (iOS NewComposerView `header`); the chat-tab sheet has
            // none. It grows and fades in with the page (Back keeps the draft).
            if (p > 0f) {
                PageHeader(
                    title = IssueDraftPage.HEADER,
                    onBack = close,
                    buttons = false,
                    modifier = Modifier
                        .clipToBounds()
                        .layout { measurable, constraints ->
                            val placeable = measurable.measure(constraints)
                            layout(placeable.width, (placeable.height * p).roundToInt()) { placeable.place(0, 0) }
                        }
                        .graphicsLayer { alpha = p },
                )
            }
            Row(
                modifier = Modifier.fillMaxWidth().padding(start = 12.dp, end = 4.dp, top = (12f - 10f * p).dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                NewComposerTabsRow(
                    tabs = tabs.visible,
                    selected = tabs.selected,
                    icons = tabIcons,
                    iconColors = tabIconColors,
                    onPick = onPickTab,
                    modifier = Modifier.weight(1f),
                )
                Box {
                    IconButton(
                        onClick = { onMoreOpenChange(true) },
                        modifier = Modifier.testTag(NewComposer.TestIds.MORE),
                    ) {
                        Icon(
                            ExpIcons.uiMore,
                            contentDescription = NewComposer.Copy.MORE,
                            tint = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
                        )
                    }
                    GlassDropdownMenu(expanded = moreOpen, onDismissRequest = { onMoreOpenChange(false) }) {
                        more { onMoreOpenChange(false) }
                    }
                }
            }
            above()
            GlassComposer(
                modifier = Modifier
                    .padding(start = 12.dp, end = 12.dp, top = 8.dp)
                    .then(if (stretched) Modifier.weight(1f) else Modifier),
                leading = if (title != null) {
                    {
                        IssueTitleField(
                            text = title,
                            onChange = onTitleChange,
                            placeholder = NewComposer.Copy.TITLE_PLACEHOLDER,
                            modifier = titleModifier
                                // On the text's own inset (the field's 16 dp).
                                .padding(start = 16.dp, end = 16.dp, top = 12.dp)
                                .testTag(NewComposer.TestIds.TITLE),
                        )
                    }
                } else {
                    null
                },
                submit = {
                    Row(verticalAlignment = Alignment.CenterVertically) {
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
                },
            ) {
                GlassTextField(
                    value = field,
                    onValueChange = { next -> onFieldChange(chipBackspace(field, next, chipRefs)) },
                    visualTransformation = remember(chipRefs) { ComposerChipTransformation(chipRefs) },
                    modifier = Modifier
                        .fillMaxWidth()
                        .then(if (stretched) Modifier.weight(1f) else Modifier.heightIn(min = SHEET_FIELD_MIN, max = SHEET_FIELD_MAX))
                        .testTag(NewComposer.TestIds.FIELD)
                        .then(fieldModifier),
                    placeholder = placeholder,
                    bordered = false,
                )
                Column(modifier = Modifier.fillMaxWidth().padding(horizontal = 4.dp)) { strip() }
            }
            ComposerSelectsRow(
                modifier = Modifier.padding(start = 12.dp, end = 12.dp, top = 4.dp, bottom = 8.dp),
                fadeKey = tabs.selected,
                content = fields,
            )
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
    // #EXP-2608: off the main thread through the page's own core index (the
    // first frame at once, so the page never opens empty).
    val index = com.exponential.app.ui.components.rememberIssueIndex(issues)
    val rows = com.exponential.app.ui.components.rememberRankedOffMain(issues, query) { index.rank(issues, query) }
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
