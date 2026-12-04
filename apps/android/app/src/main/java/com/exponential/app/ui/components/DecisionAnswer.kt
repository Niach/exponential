package com.exponential.app.ui.components

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.exponential.app.domain.DecisionCard
import com.exponential.app.domain.PendingAttachment
import com.exponential.app.ui.agent.ComposerAttachPicker
import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.ui.theme.DesignTokens

// #EXP-2382 (decision-card.json ANSWER MODE) ×Android: a waiting card's
// answer text fields are ONE tap row each; a tap puts THE session composer
// (SessionComposer, no second composer) into answer mode for that field: the
// answering chip over its field, the field = the card draft's text, the "+" =
// composer-menu surface `answer`, the strip = the card's staged files, Send =
// the field's step action. Host state, never synced.

/** Which card's which field the composer types (field = [DecisionCard.customField] or NOTES). */
data class AnswerTarget(val rowId: String, val field: String, val step: Int? = null)

/** What THE composer drives while it answers: published by the band's card. */
@Stable
class AnswerBinding(
    val rowId: String,
    val field: String,
    /** `copy.answering`'s label: the question prompt, else the card title. */
    val label: String,
    val draft: DecisionDraft,
    /** The card's picker (its picks stage into [draft] at [field]'s caret). */
    val picker: ComposerAttachPicker,
    val send: () -> Unit,
    val sendEnabled: Boolean,
    val sending: Boolean,
) {
    val value: TextFieldValue get() = draft.fields[this.field] ?: TextFieldValue()

    fun setValue(next: TextFieldValue) {
        draft.fields[field] = next
    }

    val attachments: List<PendingAttachment> get() = draft.attachments

    fun removeAttachment(index: Int) = draft.removeAttachment(index)
}

/** THE answer mode of this process (one composer types at a time). */
object DecisionAnswerMode {
    var target by mutableStateOf<AnswerTarget?>(null)
        private set

    /** The binding the band's card publishes for [target]; null = no card mounted. */
    var binding by mutableStateOf<AnswerBinding?>(null)
        private set

    /** Bumps on every start: the composer opens and takes focus. */
    var starts by mutableIntStateOf(0)
        private set

    /** A tap on an answer row (or the plan page's): the composer types it. */
    fun start(rowId: String, field: String, step: Int? = null) {
        val current = target
        if (current == null || current.rowId != rowId || current.field != field) binding = null
        target = AnswerTarget(rowId, field, step)
        starts++
    }

    /** Leave (only [rowId]'s, when given); the text stays in the draft. */
    fun leave(rowId: String? = null) {
        val current = target ?: return
        if (rowId != null && current.rowId != rowId) return
        target = null
        binding = null
    }

    fun answering(rowId: String, field: String): Boolean = target?.let { it.rowId == rowId && it.field == field } == true

    internal fun publish(next: AnswerBinding) {
        val current = target ?: return
        if (current.rowId != next.rowId || current.field != next.field) return
        binding = next
    }

    /** Tests: forget the mode. */
    fun reset() {
        target = null
        binding = null
    }
}

/** The field's text with the caret at its end (entering answer mode). */
internal fun DecisionDraft.caretAtEnd(field: String) {
    val value = fields[field] ?: return
    if (value.selection.collapsed && value.selection.end == value.text.length) return
    fields[field] = value.copy(selection = TextRange(value.text.length))
}

/** #EXP-2382: an answer text field in the card = ONE tap row (the option
 *  row's look): the `ui-edit` glyph, the typed text on one truncated line or
 *  the placeholder muted; a tap types it in THE composer (answer mode). */
@Composable
internal fun AnswerFieldRow(
    text: String,
    placeholder: String,
    label: String,
    active: Boolean,
    enabled: Boolean,
    testTag: String,
    onOpen: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val shape = RoundedCornerShape(DecisionCard.Layout.OPTION_ROW_RADIUS.dp)
    val (vertical, horizontal) = DecisionCard.Layout.OPTION_ROW_PADDING
    val muted = DesignTokens.Palette.MutedForeground
    Row(
        modifier = modifier
            .fillMaxWidth()
            .clip(shape)
            .background(if (active) DesignTokens.Palette.Muted else Color.Transparent, shape)
            .border(1.dp, if (active) DesignTokens.Palette.Ring else DesignTokens.Palette.Input, shape)
            .clickable(enabled = enabled, role = Role.Button, onClick = onOpen)
            .semantics { contentDescription = label }
            .padding(vertical = vertical.dp, horizontal = horizontal.dp)
            .testTag(testTag),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Icon(ExpIcons.uiEdit, contentDescription = null, modifier = Modifier.size(DecisionCard.Layout.RADIO.dp), tint = muted)
        Text(
            text.ifEmpty { placeholder },
            modifier = Modifier.weight(1f),
            style = MaterialTheme.typography.bodyMedium.copy(fontSize = 14.sp),
            color = if (text.isEmpty()) muted else MaterialTheme.colorScheme.onSurface,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

/** THE answering chip above the composer's field: `ui-edit`, `Answering:
 *  {label}` on one truncated line, the ghost X (`copy.leaveAnswer`). */
@Composable
internal fun AnsweringChip(label: String, onLeave: () -> Unit, modifier: Modifier = Modifier) {
    val muted = DesignTokens.Palette.MutedForeground
    Row(
        modifier = modifier
            .fillMaxWidth()
            .padding(start = 12.dp, end = 4.dp, top = 4.dp)
            .testTag(DecisionCard.TestIds.ANSWERING),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Icon(ExpIcons.uiEdit, contentDescription = null, modifier = Modifier.size(14.dp), tint = muted)
        Text(
            DecisionCard.answeringChip(label),
            modifier = Modifier.weight(1f),
            style = MaterialTheme.typography.labelSmall.copy(fontSize = 12.sp),
            color = muted,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
        Box(
            modifier = Modifier
                .size(32.dp)
                .clip(RoundedCornerShape(6.dp))
                .clickable(role = Role.Button, onClick = onLeave)
                .semantics { contentDescription = DecisionCard.Copy.LEAVE_ANSWER },
            contentAlignment = Alignment.Center,
        ) {
            Icon(ExpIcons.uiClose, contentDescription = null, modifier = Modifier.size(14.dp), tint = muted)
        }
    }
}
