package com.exponential.app.ui.settings

import androidx.compose.foundation.layout.statusBarsPadding
import com.exponential.app.ui.components.PageHeader
import com.exponential.app.ui.components.PinnedScaffold
import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.ui.theme.ExpMono
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.hilt.navigation.compose.hiltViewModel
import androidx.lifecycle.ViewModel
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewModelScope
import com.exponential.app.data.auth.AuthRepository
import com.exponential.app.data.electric.SyncStats
import com.exponential.app.ui.components.EmptyState
import com.exponential.app.ui.components.SectionHeader
import com.exponential.app.ui.components.pageEnd
import com.exponential.app.ui.theme.DesignTokens
import com.exponential.app.ui.theme.TextEmphasis
import com.exponential.app.ui.theme.glassRow
import dagger.hilt.android.lifecycle.HiltViewModel
import javax.inject.Inject
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.flowOn

@OptIn(ExperimentalCoroutinesApi::class)
@HiltViewModel
class SyncDiagnosticsViewModel @Inject constructor(
    auth: AuthRepository,
    stats: SyncStats,
    screenHandle: androidx.lifecycle.SavedStateHandle,
) : ViewModel() {
    /** #EXP-2782: the account this screen shows: its route's, else the default. */
    private val screenAccountId: kotlinx.coroutines.flow.StateFlow<String?> =
        com.exponential.app.data.auth.screenAccountId(auth, screenHandle)

    // The active account's shapes, sorted by name (parity with iOS, which only
    // shows the active account).
    val shapes: StateFlow<List<SyncStats.ShapeStatus>> =
        combine(screenAccountId, stats.state) { accountId, all ->
            all[accountId]?.values?.sortedBy { it.shape } ?: emptyList()
        }.flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyList())
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SyncDiagnosticsScreen(
    onBack: () -> Unit,
    viewModel: SyncDiagnosticsViewModel = hiltViewModel(),
) {
    val shapes by viewModel.shapes.collectAsStateWithLifecycle()

    PinnedScaffold(
        topBar = {
            PageHeader(
                title = "Sync Diagnostics",
                onBack = onBack,
                modifier = Modifier.statusBarsPadding(),
            )
        },
    ) { padding ->
        if (shapes.isEmpty()) {
            Box(Modifier.padding(padding).fillMaxSize()) {
                EmptyState(title = "No active sync", icon = ExpIcons.uiRefresh)
            }
            return@PinnedScaffold
        }
        LazyColumn(
            modifier = Modifier.padding(padding).fillMaxSize(),
            contentPadding = PaddingValues(16.dp).pageEnd(),
            verticalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            item {
                SectionHeader("Electric Shapes")
                Spacer(Modifier.size(8.dp))
            }
            items(shapes, key = { it.shape }) { status ->
                ShapeRow(status)
            }
            item {
                Spacer(Modifier.size(12.dp))
                Text(
                    "Live polling status for each Electric shape on the active account.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
                )
            }
        }
    }
}

@Composable
private fun ShapeRow(status: SyncStats.ShapeStatus) {
    // The dot reflects CURRENT health, not the lifetime error tally: a long-gone
    // transient blip (errorCount > 0 but consecutiveErrors == 0) reads as healthy.
    val isUnauthorized = status.phase == "unauthorized"
    val recoverBlue = DesignTokens.Semantic.Blue
    val dot = when {
        isUnauthorized -> DesignTokens.Semantic.Red      // persistent auth failure
        status.consecutiveErrors > 0 -> DesignTokens.Semantic.Orange // currently failing
        status.recovering -> recoverBlue                 // auto-recovering
        status.phase == "live" -> DesignTokens.Semantic.Green        // healthy
        status.phase == "initial" -> recoverBlue         // initial sync
        else -> DesignTokens.Semantic.Neutral            // idle
    }
    val phaseLabel = if (isUnauthorized) "unauthorized" else status.phase
    val tertiary = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary)
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .glassRow()
            .padding(horizontal = 12.dp, vertical = 10.dp),
        verticalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Box(Modifier.size(10.dp).background(dot, CircleShape))
            Spacer(Modifier.width(12.dp))
            Column(Modifier.weight(1f)) {
                Text(
                    status.shape,
                    style = MaterialTheme.typography.bodyMedium.copy(fontFamily = ExpMono),
                    color = MaterialTheme.colorScheme.onSurface,
                )
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    Text(
                        phaseLabel,
                        style = MaterialTheme.typography.labelSmall,
                        color = tertiary,
                    )
                    if (status.recovering) {
                        Text(
                            "recovering",
                            style = MaterialTheme.typography.labelSmall,
                            color = recoverBlue,
                        )
                    }
                    if (status.schemaError) {
                        Text(
                            "schema",
                            style = MaterialTheme.typography.labelSmall,
                            color = MaterialTheme.colorScheme.error,
                        )
                    }
                    // What the last completed poll cost (EXP-304). A live hold
                    // legitimately sits at ~60s, so only the request kinds that
                    // are supposed to answer quickly are worth reading here.
                    if (status.lastPollMs >= 0 && status.lastPollKind != null &&
                        status.lastPollKind != "live"
                    ) {
                        Text(
                            "${status.lastPollKind} ${status.lastPollMs}ms",
                            style = MaterialTheme.typography.labelSmall.copy(
                                fontFamily = ExpMono,
                            ),
                            color = tertiary,
                        )
                    }
                }
            }
            Column(horizontalAlignment = Alignment.End) {
                Text(
                    "${status.rowsApplied} rows",
                    style = MaterialTheme.typography.labelMedium.copy(fontFamily = ExpMono),
                    color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
                )
                // Show a count only while the shape is CURRENTLY failing. A genuinely
                // failing shape still surfaces a non-zero count + colored dot here.
                if (isUnauthorized) {
                    Text(
                        "unauthorized",
                        style = MaterialTheme.typography.labelSmall.copy(fontFamily = ExpMono),
                        color = MaterialTheme.colorScheme.error,
                    )
                } else if (status.consecutiveErrors > 0) {
                    Text(
                        "${status.consecutiveErrors} errors",
                        style = MaterialTheme.typography.labelSmall.copy(fontFamily = ExpMono),
                        color = MaterialTheme.colorScheme.error,
                    )
                }
            }
        }
        // Current-health error message (cleared on the next successful poll).
        status.lastError?.let { message ->
            Text(
                message,
                style = MaterialTheme.typography.labelSmall.copy(fontFamily = ExpMono),
                color = MaterialTheme.colorScheme.error,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
        }
        // Benign notes: tolerant-apply column drops + undecodable rows.
        if (status.droppedColumns.isNotEmpty()) {
            Text(
                "dropped: ${status.droppedColumns.sorted().joinToString(", ")}",
                style = MaterialTheme.typography.labelSmall,
                color = tertiary,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
        }
        if (status.decodeDrops > 0) {
            Text(
                "${status.decodeDrops} row(s) skipped (client older than server)",
                style = MaterialTheme.typography.labelSmall,
                color = tertiary,
            )
        }
    }
}
