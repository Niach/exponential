package com.exponential.app.ui.components

import androidx.compose.animation.animateContentSize
import androidx.compose.animation.core.LinearOutSlowInEasing
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.tween
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.relocation.BringIntoViewRequester
import androidx.compose.foundation.relocation.bringIntoViewRequester
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.withFrameMillis
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.isCtrlPressed
import androidx.compose.ui.input.key.isMetaPressed
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.exponential.app.domain.DecisionCard
import com.exponential.app.ui.agent.ComposerAttachMenu
import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.ui.theme.DesignTokens
import com.exponential.app.ui.theme.LocalReduceMotion

// #EXP-2550 (decision-card.json INLINE ANSWER FIELD) ×Android: a waiting
// card's answer is typed IN THE CARD. Every answer text field (a question's
// or a plan question's free-text row, Review's notes) rests as ONE row in the
// option row's look and, on a tap, grows in place into a multi-line field
// (fieldMinLines..fieldMaxLines, then it scrolls) over `fieldExpandMs`; the
// text is the card's draft. THE session composer is never touched.

/** Which answer field of the card in view has focus (its key); the card
 *  pins its header to the headline's first line meanwhile. */
internal val LocalAnswerFocus = compositionLocalOf<MutableState<String?>?> { null }

/** The field's text with the caret at its end (a field expanding). */
internal fun DecisionDraft.caretAtEnd(field: String) {
    val value = fields[field] ?: return
    if (value.selection.collapsed && value.selection.end == value.text.length) return
    fields[field] = value.copy(selection = TextRange(value.text.length))
}

private val FIELD_TEXT_SIZE = 14.sp

/**
 * THE inline answer field of [draft]'s [field]. At rest: the `ui-edit`
 * glyph, the typed text on one truncated line (else [placeholder] muted),
 * test id [testTag]. A tap expands it in place (animated, reduce-motion
 * snaps) with the caret at the end and the keyboard up: `$color.muted` fill,
 * the hairline `$color.ring` while focused, [attach]'s paperclip at its
 * bottom-right. Blurred while empty, it collapses back. Keys: Enter = a
 * newline, Mod+Enter = [onPrimary], Escape = blur (the text stays). While
 * focused it keeps its caret line visible in the scrolling body.
 */
@OptIn(ExperimentalFoundationApi::class)
@Composable
internal fun AnswerField(
    draft: DecisionDraft,
    field: String,
    placeholder: String,
    label: String,
    enabled: Boolean,
    testTag: String,
    modifier: Modifier = Modifier,
    attach: DecisionAttach? = null,
    onPrimary: (() -> Unit)? = null,
) {
    val value = draft.fields[field] ?: TextFieldValue()
    var expanded by remember(field) { mutableStateOf(field in draft.expanded) }
    var hadFocus by remember(field) { mutableStateOf(false) }
    val interaction = remember { MutableInteractionSource() }
    val focused by interaction.collectIsFocusedAsState()
    val focusRequester = remember { FocusRequester() }
    val focusManager = LocalFocusManager.current
    val requester = remember { BringIntoViewRequester() }
    val focusHost = LocalAnswerFocus.current
    val reduce = LocalReduceMotion.current
    val shape = RoundedCornerShape(DecisionCard.Layout.OPTION_ROW_RADIUS.dp)
    val (vertical, horizontal) = DecisionCard.Layout.OPTION_ROW_PADDING
    val muted = DesignTokens.Palette.MutedForeground
    val style = MaterialTheme.typography.bodyMedium.copy(fontSize = FIELD_TEXT_SIZE)
    val menuOpen = attach?.menuAt(field) == true
    var layout by remember { mutableStateOf<TextLayoutResult?>(null) }
    var size by remember { mutableStateOf(IntSize.Zero) }
    val density = LocalDensity.current

    // A tap: the field takes focus (the keyboard) with the caret at the end.
    LaunchedEffect(expanded) {
        if (!expanded) return@LaunchedEffect
        draft.caretAtEnd(field)
        runCatching { focusRequester.requestFocus() }
    }
    LaunchedEffect(focused) {
        if (focused) {
            hadFocus = true
            draft.target = field
            draft.focused = field
            focusHost?.value = field
        } else {
            if (draft.focused == field) draft.focused = null
            if (focusHost?.value == field) focusHost.value = null
        }
    }
    androidx.compose.runtime.DisposableEffect(field) {
        onDispose {
            if (draft.focused == field) draft.focused = null
            if (focusHost?.value == field) focusHost.value = null
        }
    }
    // Blurred while empty (and no paperclip menu open): back to the row.
    LaunchedEffect(focused, menuOpen, value.text.isEmpty()) {
        if (expanded && hadFocus && !focused && !menuOpen && value.text.isEmpty()) {
            expanded = false
            hadFocus = false
        }
    }
    // KEYBOARD-SAFE: once the field has grown (and on every edit), the
    // scrolling body brings the caret line into view.
    LaunchedEffect(focused, value.text, value.selection, size) {
        if (!focused) return@LaunchedEffect
        // On the frame clock, never `delay`: the UI dispatcher has no Delay, so
        // a delay waits wall-clock time apart from the animations (#EXP-2559).
        val from = withFrameMillis { it }
        while (withFrameMillis { it } - from < DecisionCard.Layout.FIELD_EXPAND_MS) Unit
        // The caret's line (the field unscrolled inside), else the whole field.
        val padding = with(density) { vertical.dp.toPx() }
        val caret = layout?.takeIf { it.lineCount <= DecisionCard.Layout.FIELD_MAX_LINES }
            ?.let { runCatching { it.getCursorRect(value.selection.end.coerceIn(0, value.text.length)) }.getOrNull() }
        val rect = caret?.let { Rect(0f, it.top, size.width.toFloat(), it.bottom + padding * 2) }
            ?: Rect(0f, 0f, size.width.toFloat(), size.height.toFloat())
        runCatching { requester.bringIntoView(rect) }
    }

    val animation = if (reduce) snap<IntSize>() else tween(DecisionCard.Layout.FIELD_EXPAND_MS, easing = LinearOutSlowInEasing)
    Box(modifier.fillMaxWidth().animateContentSize(animation)) {
        if (!expanded) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .clip(shape)
                    .border(1.dp, DesignTokens.Palette.Input, shape)
                    // A keyboard focus (Tab) expands it too.
                    .onFocusChanged { if (it.isFocused && enabled) expanded = true }
                    .clickable(enabled = enabled, role = Role.Button) { expanded = true }
                    .semantics { contentDescription = label }
                    .padding(vertical = vertical.dp, horizontal = horizontal.dp)
                    .testTag(testTag),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                Icon(ExpIcons.uiEdit, contentDescription = null, modifier = Modifier.size(DecisionCard.Layout.RADIO.dp), tint = muted)
                Text(
                    value.text.ifEmpty { placeholder },
                    modifier = Modifier.weight(1f),
                    style = style,
                    color = if (value.text.isEmpty()) muted else MaterialTheme.colorScheme.onSurface,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        } else {
            val color = MaterialTheme.colorScheme.onSurface
            BasicTextField(
                value = value,
                onValueChange = { draft.fields[field] = it },
                enabled = enabled,
                textStyle = style.copy(color = color),
                cursorBrush = SolidColor(color),
                minLines = DecisionCard.Layout.FIELD_MIN_LINES,
                maxLines = DecisionCard.Layout.FIELD_MAX_LINES,
                interactionSource = interaction,
                onTextLayout = { layout = it },
                modifier = Modifier
                    .fillMaxWidth()
                    .focusRequester(focusRequester)
                    .bringIntoViewRequester(requester)
                    .onSizeChanged { size = it }
                    .onPreviewKeyEvent { event ->
                        if (event.type != KeyEventType.KeyDown) return@onPreviewKeyEvent false
                        when {
                            (event.key == Key.Enter || event.key == Key.NumPadEnter) && (event.isCtrlPressed || event.isMetaPressed) -> {
                                onPrimary?.invoke()
                                true
                            }
                            event.key == Key.Escape -> {
                                focusManager.clearFocus()
                                true
                            }
                            else -> false
                        }
                    }
                    .clip(shape)
                    .background(DesignTokens.Palette.Muted, shape)
                    .border(1.dp, if (focused) DesignTokens.Palette.Ring else DesignTokens.Palette.Input, shape)
                    .semantics { contentDescription = label }
                    .testTag(testTag),
                decorationBox = { inner ->
                    Row(
                        Modifier.padding(start = horizontal.dp, end = if (attach != null) 4.dp else horizontal.dp, top = vertical.dp, bottom = vertical.dp),
                        horizontalArrangement = Arrangement.spacedBy(10.dp),
                    ) {
                        Icon(
                            ExpIcons.uiEdit,
                            contentDescription = null,
                            modifier = Modifier.padding(top = 2.dp).size(DecisionCard.Layout.RADIO.dp),
                            tint = muted,
                        )
                        Box(Modifier.weight(1f)) {
                            if (value.text.isEmpty()) Text(placeholder, style = style, color = muted)
                            inner()
                        }
                        if (attach != null) {
                            Box(Modifier.align(Alignment.Bottom)) { DecisionAttachButton(attach, field, enabled) }
                        }
                    }
                },
            )
        }
    }
}

/** #EXP-2324: THE ghost icon-xs paperclip at an expanded answer field's
 *  bottom-right; its press opens the composer's Camera | Photos | File
 *  menu anchored at it (picks stage at this field's caret). */
@Composable
internal fun DecisionAttachButton(attach: DecisionAttach, field: String, enabled: Boolean) {
    Box {
        Box(
            modifier = Modifier
                .size(24.dp)
                .clip(RoundedCornerShape(6.dp))
                .clickable(enabled = enabled, role = Role.Button) { attach.open(field) }
                .semantics { contentDescription = DecisionCard.Copy.ATTACH }
                .testTag(DecisionCard.TestIds.ATTACH),
            contentAlignment = Alignment.Center,
        ) {
            Icon(ExpIcons.uiAttach, contentDescription = null, modifier = Modifier.size(14.dp), tint = DesignTokens.Palette.MutedForeground)
        }
        if (attach.menuAt(field)) ComposerAttachMenu(attach.picker)
    }
}
