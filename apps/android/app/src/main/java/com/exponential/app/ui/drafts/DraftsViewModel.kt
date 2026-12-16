package com.exponential.app.ui.drafts

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.exponential.app.data.api.IssueDraftsApi
import com.exponential.app.data.api.trpcErrorMessage
import com.exponential.app.data.screenTeamFlow
import com.exponential.app.data.auth.AuthRepository
import com.exponential.app.data.db.DatabaseHolder
import com.exponential.app.data.db.accountDatabaseFlow
import com.exponential.app.domain.DraftRow
import com.exponential.app.domain.IssueStatusResolver
import com.exponential.app.domain.teamDrafts
import com.exponential.app.domain.resolveDraftRows
import com.exponential.app.ui.components.FailedAction
import dagger.hilt.android.lifecycle.HiltViewModel
import javax.inject.Inject
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.flatMapLatest
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.launch
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.flowOn

/**
 * The board's Drafts chip (EXP-878): the unsent issue drafts of the board's
 * team on the active account, newest-edited first. A draft is
 * personal and each row names the board it will be filed on — which is also
 * why the join drops a draft whose board no longer resolves locally.
 */
@OptIn(ExperimentalCoroutinesApi::class)
@HiltViewModel
class DraftsViewModel @Inject constructor(
    savedStateHandle: androidx.lifecycle.SavedStateHandle,
    private val holder: DatabaseHolder,
    private val auth: AuthRepository,
    private val issueDraftsApi: IssueDraftsApi,
) : ViewModel() {
    /** #EXP-2782: the account this screen shows: its route's, else the default. */
    private val screenAccountId: kotlinx.coroutines.flow.StateFlow<String?> =
        com.exponential.app.data.auth.screenAccountId(auth, savedStateHandle)


    val drafts: StateFlow<List<DraftRow>> = accountDatabaseFlow(screenAccountId, holder)
        .flatMapLatest { db ->
            if (db == null) {
                flowOf(emptyList())
            } else {
                combine(
                    db.issueDraftDao().observeAll(),
                    db.boardDao().observeAll(),
                    db.issueStatusDao().observeAll(),
                    db.teamDao().observeAll(),
                    screenTeamFlow(flowOf(db), savedStateHandle),
                ) { drafts, boards, statuses, teams, teamId ->
                    resolveDraftRows(
                        drafts = teamDrafts(drafts, teamId),
                        boards = boards,
                        statusesByTeam = statuses
                            .groupBy { it.teamId }
                            .mapValues { (_, rows) -> IssueStatusResolver.teamStatuses(rows) },
                        teamsById = teams.associateBy { it.id },
                    )
                }
            }
        }
        .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyList())

    /**
     * Delete a draft from the list. Optimistic: the local row goes first so the
     * row leaves the list immediately, then the server; Electric re-delivers
     * the same delete on its next poll.
     */
    private val _failure = MutableStateFlow<FailedAction?>(null)
    val failure: StateFlow<FailedAction?> = _failure

    fun clearFailure() {
        _failure.value = null
    }

    fun delete(draftId: String) {
        viewModelScope.launch {
            val accountId = screenAccountId.value ?: return@launch
            runCatching { holder.database(forAccountId = accountId).issueDraftDao().deleteById(draftId) }
            runCatching { issueDraftsApi.delete(accountId, draftId) }
                .onFailure {
                    android.util.Log.w("DraftsViewModel", "Draft delete failed", it)
                    // FEED-79 (web drafts-list parity): a toast, no Retry.
                    _failure.value = FailedAction("discard", "the draft", trpcErrorMessage(it, ""))
                }
        }
    }
}
