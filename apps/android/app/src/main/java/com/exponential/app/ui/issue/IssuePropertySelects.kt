package com.exponential.app.ui.issue

import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Modifier
import com.exponential.app.domain.IssuePriority
import com.exponential.app.domain.IssuePropertySelect
import com.exponential.app.domain.ResolvedIssueStatus
import com.exponential.app.ui.components.GenUiSelect

// #EXP-2628 (issue-property-select.json): an issue's Status, Priority and
// Estimate are picked through THE genUI Select ([GenUiSelect]) over the props
// `domain/IssuePropertySelect` builds, never a hand-built sheet. Every host
// (the property chips and rows, the create chips, the board's bulk + inline
// edits) draws its own chip/row and mounts one of these while its pick is
// open: no trigger of its own, the Select's phone sheet opens at once and
// [onDismiss] runs when it closes.

/** A resolved team status row as the Select's input (the resolved glyph, the builtin key). */
fun ResolvedIssueStatus.toSelectStatus(): IssuePropertySelect.Status =
    IssuePropertySelect.Status(id = id, name = name, icon = iconName, color = colorHex, builtinKey = builtinKey?.wire)

/** The Status pick over [statuses] (the rows the surface offers, display order). */
@Composable
fun StatusSelect(
    statuses: List<ResolvedIssueStatus>,
    value: String?,
    onPick: (ResolvedIssueStatus) -> Unit,
    onDismiss: () -> Unit,
    modifier: Modifier = Modifier,
    title: String? = null,
) {
    val props = remember(statuses, value, title) {
        IssuePropertySelect.statusProps(statuses.map { it.toSelectStatus() }, value, title = title)
    }
    val rows = rememberUpdatedState(statuses)
    val pick = rememberUpdatedState(onPick)
    PropertySelect("status-select", props, modifier, onDismiss) { raw ->
        rows.value.firstOrNull { it.id == raw }?.let(pick.value)
    }
}

/** The Priority pick (contract display order). */
@Composable
fun PrioritySelect(
    value: IssuePriority?,
    onPick: (IssuePriority) -> Unit,
    onDismiss: () -> Unit,
    modifier: Modifier = Modifier,
    title: String? = null,
) {
    val props = remember(value, title) { IssuePropertySelect.priorityProps(value?.wire, title) }
    val pick = rememberUpdatedState(onPick)
    PropertySelect("priority-select", props, modifier, onDismiss) { raw ->
        if (raw.isNotEmpty()) pick.value(IssuePriority.fromWire(raw))
    }
}

/** The Estimate pick on the team's [scale]; null = cleared (No estimate). */
@Composable
fun EstimateSelect(
    scale: String,
    value: Int?,
    onPick: (Int?) -> Unit,
    onDismiss: () -> Unit,
    modifier: Modifier = Modifier,
    title: String? = null,
) {
    val props = remember(scale, value, title) { IssuePropertySelect.estimateProps(scale, value, title) }
    val pick = rememberUpdatedState(onPick)
    PropertySelect("estimate-select", props, modifier, onDismiss) { raw ->
        pick.value(IssuePropertySelect.estimateChange(raw))
    }
}

@Composable
private fun PropertySelect(
    surfaceId: String,
    props: kotlinx.serialization.json.JsonObject,
    modifier: Modifier,
    onDismiss: () -> Unit,
    onChange: (String) -> Unit,
) {
    val dismiss = rememberUpdatedState(onDismiss)
    GenUiSelect(
        surfaceId = surfaceId,
        props = props,
        onChange = onChange,
        modifier = modifier,
        open = true,
        hidden = true,
        onOpenChange = { if (!it) dismiss.value() },
        node = surfaceId.removeSuffix("-select"),
    )
}
