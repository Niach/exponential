package com.exponential.app.ui.issue

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.exponential.app.data.api.trpcErrorMessage
import com.exponential.app.data.db.BoardEntity
import com.exponential.app.domain.IssueMove
import com.exponential.app.domain.IssueMovePreview
import com.exponential.app.domain.ScopePicker
import com.exponential.app.ui.components.GlassAlert
import com.exponential.app.ui.components.GlassAlertAction
import com.exponential.app.ui.components.SkeletonRows
import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.ui.theme.DesignTokens
import com.exponential.app.ui.theme.TextEmphasis

/**
 * #EXP-2274 (issue-move.json, the iOS `MoveBoardConfirm` mirror): the
 * CROSS-TEAM move's confirm, fed by `issues.movePreview`: To = Team › Board,
 * the "What changes" rows (skeletons while they load), the server's refusal
 * inline with the submit disabled.
 */
@Composable
internal fun MoveIssueDialog(
    identifier: String,
    team: String,
    board: BoardEntity,
    loadPreview: suspend (String) -> Result<IssueMovePreview>,
    userName: (String) -> String?,
    agentName: (String) -> String?,
    onMove: () -> Unit,
    onDismiss: () -> Unit,
) {
    var preview by remember(board.id) { mutableStateOf<IssueMovePreview?>(null) }
    var failure by remember(board.id) { mutableStateOf<String?>(null) }
    LaunchedEffect(board.id) {
        loadPreview(board.id)
            .onSuccess { preview = it }
            .onFailure { failure = trpcErrorMessage(it, "Couldn't load what changes") }
    }
    GlassAlert(
        title = IssueMove.title(identifier),
        onDismiss = onDismiss,
        trailing = listOf(
            GlassAlertAction("Cancel", onClick = onDismiss),
            GlassAlertAction(
                IssueMove.submit(team),
                onClick = onMove,
                primary = true,
                enabled = preview?.allowed == true,
                testTag = "issue-move-submit",
            ),
        ),
    ) {
        val refusal = preview?.message ?: failure
        Column(
            verticalArrangement = Arrangement.spacedBy(16.dp),
            modifier = Modifier.padding(vertical = 8.dp),
        ) {
            MoveRow(
                IssueMove.TO,
                ScopePicker.COPY_PAIR.replace("{team}", team).replace("{board}", board.name),
                Modifier.testTag("issue-move-to"),
            )
            val loaded = preview
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(
                    IssueMove.WHAT_CHANGES,
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
                )
                if (loaded != null) {
                    IssueMove.rows(loaded, userName, agentName).forEach { row ->
                        MoveRow(row.label, row.value, Modifier.testTag("issue-move-row-${row.id}"))
                    }
                } else if (refusal == null) {
                    // The rows' own inset cancelled: the bars start at the labels' edge.
                    SkeletonRows(Modifier.offset(x = (-12).dp), rows = 4, rowHeight = 22.dp, dot = false)
                }
            }
            if (refusal != null) {
                Row(
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    modifier = Modifier.fillMaxWidth().testTag("issue-move-refusal"),
                ) {
                    Icon(
                        ExpIcons.uiWarning,
                        contentDescription = null,
                        tint = DesignTokens.Semantic.Yellow,
                        modifier = Modifier.padding(top = 2.dp).size(16.dp),
                    )
                    Text(
                        refusal,
                        style = MaterialTheme.typography.bodyMedium,
                        color = DesignTokens.Semantic.Yellow,
                    )
                }
            }
        }
    }
}

@Composable
private fun MoveRow(label: String, value: String, modifier: Modifier = Modifier) {
    Row(
        horizontalArrangement = Arrangement.spacedBy(20.dp),
        verticalAlignment = Alignment.Top,
        modifier = modifier.fillMaxWidth().semantics(mergeDescendants = true) {},
    ) {
        Text(
            label,
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
        )
        Text(
            value,
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Primary),
            textAlign = TextAlign.End,
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f),
        )
    }
}
