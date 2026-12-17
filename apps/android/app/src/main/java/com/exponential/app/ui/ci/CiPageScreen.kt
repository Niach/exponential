package com.exponential.app.ui.ci

import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.layout.Column
import androidx.compose.material3.Scaffold
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import androidx.hilt.navigation.compose.hiltViewModel
import androidx.lifecycle.ViewModel
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewModelScope
import at.exponential.domain.ffi.DcException
import com.exponential.app.data.auth.AuthRepository
import com.exponential.app.data.ci.CiPageSource
import com.exponential.app.data.db.DatabaseHolder
import com.exponential.app.data.db.PullRequestEntity
import com.exponential.app.data.db.accountDatabaseFlow
import com.exponential.app.data.db.scopedQuery
import com.exponential.app.domain.CiPage
import com.exponential.app.domain.CiPageView
import com.exponential.app.domain.NavBadges
import com.exponential.app.domain.perfTrace
import com.exponential.app.ui.components.BottomBarInset
import com.exponential.app.ui.components.PageHeader
import com.exponential.app.ui.components.PinnedHeaderColumn
import com.exponential.app.ui.components.rememberTickingNow
import dagger.hilt.android.lifecycle.HiltViewModel
import java.time.Instant
import javax.inject.Inject
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.stateIn
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull

// #EXP-2172 (fixtures/ci-page.json, view `ci`): THE CI page, the PHONE
// layout, as the genUI tree web builds ([CiPageView.ciRunsTree]) painted by
// the core catalog. The screen adds the platform's title and back above it.
// #EXP-2665: ONE runs list under Status / Repository / Branch / Event pickers.

/** What a press on the page opens. */
sealed interface CiPageTarget {
    data class Run(val runId: String) : CiPageTarget
    /** #EXP-2214: Open log of our job = the run page with `?job=`. */
    data class Job(val runId: String, val jobId: String) : CiPageTarget
    /** #EXP-2214: Open log of a forge's job. */
    data class Url(val url: String) : CiPageTarget
    data class PullRequest(val rootSessionId: String?, val url: String) : CiPageTarget
    data class Runner(val deviceRowId: String) : CiPageTarget
}

private fun str(o: JsonObject?, key: String) = (o?.get(key) as? JsonPrimitive)?.contentOrNull

/** The opening events a CI tree fires (the CI page's and the repo page's
 *  CI tab): a run, a pull request. */
internal fun ciOpenTarget(name: String, context: JsonObject?, payload: JsonObject?, pullRequests: List<PullRequestEntity>): CiPageTarget? =
    when (name) {
        CiPageView.Events.OPEN_RUN -> (str(context, "run") ?: str(payload, "id"))?.let(CiPageTarget::Run)
        CiPageView.Events.OPEN_PR -> str(context, "pr")?.let { id ->
            pullRequests.firstOrNull { it.id == id }?.let { CiPageTarget.PullRequest(it.rootSessionId, it.url) }
        }
        else -> null
    }

/**
 * #EXP-2172: THE CI page's state: the synced inputs ([CiPageSource]) and
 * (#EXP-2665) the runs list's filter.
 */
@HiltViewModel
class CiPageViewModel @Inject constructor(
    private val auth: AuthRepository,
    private val holder: DatabaseHolder,
    private val source: CiPageSource,
) : ViewModel() {
    // #EXP-2782 (no active account): the page lists every signed-in server's
    // CI ([CiPageSource]); a row opens on the server it came from ([accountOf]).
    private val pullRequests: StateFlow<List<PullRequestEntity>> =
        com.exponential.app.data.db.allAccountsQuery(auth, holder) { it.pullRequestDao().observeAll() }
            .stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyList())

    /** #EXP-2782: the server [target] opens on (null = the default). */
    suspend fun accountOf(target: CiPageTarget): String? = when (target) {
        is CiPageTarget.Run -> source.accountOf(target.runId)
        is CiPageTarget.Job -> source.accountOf(target.runId)
        is CiPageTarget.PullRequest -> target.rootSessionId?.let(source::accountOf)
        is CiPageTarget.Runner -> com.exponential.app.data.db.accountHolding(auth, holder) { db ->
            db.deviceDao().observeAll().first().any { it.id == target.deviceRowId }
        }
        else -> null
    }

    /** Null until the first read. */
    val input: StateFlow<CiPage.Input?> = source.input.stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), null)

    private val _filter = MutableStateFlow(CiPage.RunsFilter())
    val filter: StateFlow<CiPage.RunsFilter> = _filter

    /** A tree event → the new filter, or what it opens. */
    fun onEvent(name: String, context: JsonObject?, payload: JsonObject?): CiPageTarget? {
        CiPageView.filterAfter(_filter.value, name, str(payload, "value"))?.let {
            _filter.value = it
            return null
        }
        return ciOpenTarget(name, context, payload, pullRequests.value)
    }
}

/** #EXP-2665 nav-badges.json destination `ci`: the More menu's CI row (and
 *  the More cell's sum) = the running jobs, muted; none at 0. */
@HiltViewModel
class CiBadgeViewModel @Inject constructor(source: CiPageSource) : ViewModel() {
    val badge: StateFlow<NavBadges.Badge> = source.badge.stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), NavBadges.NONE)
}

/** The route's screen. */
@Composable
fun CiPageScreen(
    onBack: (() -> Unit)?,
    onOpen: (CiPageTarget) -> Unit,
    viewModel: CiPageViewModel = hiltViewModel(),
) {
    val input by viewModel.input.collectAsStateWithLifecycle()
    val filter by viewModel.filter.collectAsStateWithLifecycle()
    // Durations of running runs move with the clock.
    val live = input?.runs?.any { it.state == "pending" } == true
    val now = rememberTickingNow(live)
    CiPageContent(
        input = input?.copy(now = Instant.ofEpochMilli(now).toString()),
        state = CiPageView.State(filter = filter, phone = true),
        onBack = onBack,
        onEvent = { name, context, payload -> viewModel.onEvent(name, context, payload)?.let(onOpen) },
    )
}

/** The viewer's clock offset from UTC at [nowMs]. */
internal fun utcOffsetMinutes(nowMs: Long): Int =
    java.util.TimeZone.getDefault().getOffset(nowMs) / 60_000

/** The stateless page ([input] null = not read yet: nothing below the title). */
@Composable
fun CiPageContent(
    input: CiPage.Input?,
    state: CiPageView.State,
    onBack: (() -> Unit)?,
    onEvent: (name: String, context: JsonObject?, payload: JsonObject?) -> Unit,
    modifier: Modifier = Modifier,
) {
    // #EXP-2169 ("one look"): THE Devices page's frame (its More-menu
    // sibling): the pinned page header over the scrolling body, the same
    // 16 inset and bottom clearance.
    Scaffold(modifier = modifier, containerColor = Color.Transparent) { padding ->
        PinnedHeaderColumn(
            modifier = Modifier.padding(padding).fillMaxSize(),
            header = { PageHeader(title = CiPage.Copy.TITLE, onBack = onBack) },
        ) {
            if (input == null) return@PinnedHeaderColumn
            // #EXP-2452: ONE recompute per input or state change, ONE call into
            // the domain core (perfTrace `CiPage.recompute`); a core failure keeps
            // the last good page. The rows stay in the core between recomputes
            // (CiPage.Index): a clock tick or a picker change crosses no rows.
            val last = remember { arrayOfNulls<JsonObject>(1) }
            val index = remember { CiPage.Index() }
            DisposableEffect(index) { onDispose { index.close() } }
            val tree = remember(input, state) {
                perfTrace("CiPage.recompute") {
                    try {
                        CiPageView.ciRunsTree(state, CiPageView.snapshot(input, state, index)).also { last[0] = it }
                    } catch (_: DcException) {
                        last[0]
                    }
                }
            } ?: return@PinnedHeaderColumn
            Column(
                modifier = Modifier
                    .fillMaxSize()
                    .verticalScroll(rememberScrollState())
                    .padding(start = 16.dp, end = 16.dp, top = 4.dp, bottom = BottomBarInset)
                    .testTag(CiPage.TestIds.PAGE),
            ) {
                CiSurface(surfaceId = "ci-page", tree = tree, modifier = Modifier.fillMaxWidth(), onAction = onEvent)
            }
        }
    }
}
