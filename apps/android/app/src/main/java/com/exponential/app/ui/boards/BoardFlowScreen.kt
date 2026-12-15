package com.exponential.app.ui.boards

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import androidx.hilt.navigation.compose.hiltViewModel
import androidx.lifecycle.SavedStateHandle
import androidx.lifecycle.ViewModel
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewModelScope
import com.exponential.app.data.api.BoardsApi
import com.exponential.app.data.api.trpcErrorMessage
import com.exponential.app.data.auth.AuthRepository
import com.exponential.app.data.db.BoardEntity
import com.exponential.app.data.db.DatabaseHolder
import com.exponential.app.data.db.accountDatabaseFlow
import com.exponential.app.data.db.scopedQuery
import com.exponential.app.domain.BoardFlowView
import com.exponential.app.ui.ci.CiSurface
import com.exponential.app.ui.components.FailedAction
import com.exponential.app.ui.components.FailedActionToast
import com.exponential.app.ui.components.PageHeader
import com.exponential.app.ui.components.PinnedScaffold
import com.exponential.app.ui.components.SkeletonRows
import dagger.hilt.android.lifecycle.HiltViewModel
import javax.inject.Inject
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull

// #EXP-2583 (fixtures/board-flow.json): a board's Flow page, the board `…`'s
// Flow: the pushed header (back + "Flow · <board>") over THE genUI tree
// ([BoardFlowView]) of tRPC `boards.flow`.

@HiltViewModel
class BoardFlowViewModel @Inject constructor(
    savedStateHandle: SavedStateHandle,
    private val auth: AuthRepository,
    holder: DatabaseHolder,
    private val api: BoardsApi,
) : ViewModel() {
    /** #EXP-2782: the account this screen shows: its route's, else the default. */
    private val screenAccountId: kotlinx.coroutines.flow.StateFlow<String?> =
        com.exponential.app.data.auth.screenAccountId(auth, savedStateHandle)

    val boardId: String = savedStateHandle["boardId"] ?: ""

    val board: StateFlow<BoardEntity?> = accountDatabaseFlow(screenAccountId, holder)
        .scopedQuery(emptyList<BoardEntity>()) { it.boardDao().observeAll() }
        .map { boards -> boards.firstOrNull { it.id == boardId } }
        .stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), null)

    private val _weeks = MutableStateFlow(BoardFlowView.DEFAULT_WEEKS)
    val weeks: StateFlow<Int> = _weeks.asStateFlow()

    /** Null = loading the picked window. */
    private val _flow = MutableStateFlow<List<BoardFlowView.Week>?>(null)
    val flow: StateFlow<List<BoardFlowView.Week>?> = _flow.asStateFlow()

    private val _failure = MutableStateFlow<FailedAction?>(null)
    val failure: StateFlow<FailedAction?> = _failure.asStateFlow()

    init {
        load()
    }

    fun pick(weeks: Int) {
        if (weeks == _weeks.value || weeks !in BoardFlowView.WEEK_OPTIONS) return
        _weeks.value = weeks
        load()
    }

    fun clearFailure() {
        _failure.value = null
    }

    private fun load() {
        val accountId = screenAccountId.value ?: return
        val weeks = _weeks.value
        _flow.value = null
        viewModelScope.launch {
            runCatching { api.flow(accountId, boardId, weeks) }
                .onSuccess { result ->
                    if (_weeks.value == weeks) {
                        _flow.value = result.flow.map { BoardFlowView.Week(it.weekStart, it.created, it.closed, it.open) }
                    }
                }
                .onFailure { _failure.value = FailedAction("load", "the board's flow", trpcErrorMessage(it, ""), retry = ::load) }
        }
    }
}

@Composable
fun BoardFlowScreen(onBack: () -> Unit, viewModel: BoardFlowViewModel = hiltViewModel()) {
    val board by viewModel.board.collectAsStateWithLifecycle()
    val weeks by viewModel.weeks.collectAsStateWithLifecycle()
    val flow by viewModel.flow.collectAsStateWithLifecycle()
    val failure by viewModel.failure.collectAsStateWithLifecycle()
    FailedActionToast(failure, onShown = viewModel::clearFailure)
    PinnedScaffold(
        topBar = {
            PageHeader(
                title = board?.name?.let { "${BoardFlowView.TITLE} · $it" } ?: BoardFlowView.TITLE,
                onBack = onBack,
                leading = board?.let { { com.exponential.app.ui.components.BoardIcon(it, size = 24.dp) } },
                buttons = false,
                modifier = Modifier.statusBarsPadding(),
            )
        },
    ) { padding ->
        val rows = flow
        if (rows == null) {
            Column(Modifier.padding(padding)) { SkeletonRows(rows = 4) }
            return@PinnedScaffold
        }
        val tree = remember(rows, weeks) { BoardFlowView.tree(rows, weeks, phone = true) }
        Column(
            modifier = Modifier
                .padding(padding)
                .fillMaxSize()
                .verticalScroll(rememberScrollState())
                .padding(start = 16.dp, end = 16.dp, bottom = 24.dp)
                .testTag("board-flow-page"),
        ) {
            CiSurface(surfaceId = "board-flow-${viewModel.boardId}", tree = tree) { name, _, payload ->
                if (name == BoardFlowView.EVENT_WEEKS) {
                    (payload?.get("value") as? JsonPrimitive)?.contentOrNull?.toIntOrNull()?.let(viewModel::pick)
                }
            }
        }
    }
}
