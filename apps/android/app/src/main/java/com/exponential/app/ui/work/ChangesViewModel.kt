package com.exponential.app.ui.work

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.exponential.app.data.api.PullFile
import com.exponential.app.data.api.PullRequestsApi
import com.exponential.app.data.api.trpcErrorMessage
import com.exponential.app.data.auth.AuthRepository
import com.exponential.app.data.db.DatabaseHolder
import com.exponential.app.data.db.PullRequestEntity
import com.exponential.app.data.db.PullRequestIssueEntity
import com.exponential.app.data.db.accountDatabaseFlow
import com.exponential.app.data.db.scopedQuery
import com.exponential.app.domain.DiffViewed
import com.exponential.app.domain.MergeFailure
import dagger.assisted.Assisted
import dagger.assisted.AssistedFactory
import dagger.assisted.AssistedInject
import dagger.hilt.android.lifecycle.HiltViewModel
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.flowOn

// EXP-1291: ONE pull request (a `pull_requests` row) behind a
// Guide — its changed files (`pullRequests.files`) and the Merge / Close PR
// actions (`pullRequests.merge` / `.close`). No local writes: the merge /
// close echo arrives through the pull-requests shape.

sealed interface ChangesLoadState {
    data object Loading : ChangesLoadState
    data class Failed(val message: String) : ChangesLoadState
    data class Loaded(val files: List<PullFile>) : ChangesLoadState
}

@HiltViewModel(assistedFactory = ChangesViewModel.Factory::class)
class ChangesViewModel @AssistedInject constructor(
    /** Assisted: one model per pull request id. */
    @Assisted val pullRequestId: String,
    holder: DatabaseHolder,
    private val auth: AuthRepository,
    private val pullRequestsApi: PullRequestsApi,
    screenHandle: androidx.lifecycle.SavedStateHandle,
) : ViewModel() {
    /** #EXP-2782: the account this screen shows: its route's, else the default. */
    private val screenAccountId: kotlinx.coroutines.flow.StateFlow<String?> =
        com.exponential.app.data.auth.screenAccountId(auth, screenHandle)


    @AssistedFactory
    interface Factory {
        fun create(pullRequestId: String): ChangesViewModel
    }

    private val dbFlow = accountDatabaseFlow(screenAccountId, holder)

    val pullRequest: StateFlow<PullRequestEntity?> =
        dbFlow.scopedQuery<PullRequestEntity?>(null) { it.pullRequestDao().observeById(pullRequestId) }
            .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), null)

    /** How many issues the PR closes (the Close PR confirm's batch line). */
    val linkedIssueCount: StateFlow<Int> =
        dbFlow.scopedQuery(emptyList<PullRequestIssueEntity>()) {
            it.pullRequestIssueDao().observeByPullRequest(pullRequestId)
        }.map { it.size }
            .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), 0)

    private val _load = MutableStateFlow<ChangesLoadState>(ChangesLoadState.Loading)
    val load: StateFlow<ChangesLoadState> = _load

    /** #EXP-2975: the reader's viewed marks over the loaded files. */
    private val _marks = MutableStateFlow(DiffViewed.Marks())
    val marks: StateFlow<DiffViewed.Marks> = _marks

    /** A mark the server refused: the patch it names, whether it said viewed,
     *  and why. */
    data class MarkError(val key: String, val viewed: Boolean, val message: String)

    private val _markError = MutableStateFlow<MarkError?>(null)
    val markError: StateFlow<MarkError?> = _markError

    /** One write at a time (a fair lock), so a mark and its undo land in the
     *  order pressed. */
    private val writes = Mutex()

    /** The latest read; an older answer is dropped. */
    private var readSeq = 0

    private val _merging = MutableStateFlow(false)
    val merging: StateFlow<Boolean> = _merging
    private val _closing = MutableStateFlow(false)
    val closing: StateFlow<Boolean> = _closing
    private val _actionError = MutableStateFlow<String?>(null)
    val actionError: StateFlow<String?> = _actionError

    /** Which action produced [actionError] — merge and close share the caption. */
    enum class PrAction { Merge, Close }

    private val _actionErrorFrom = MutableStateFlow<PrAction?>(null)
    val actionErrorFrom: StateFlow<PrAction?> = _actionErrorFrom

    /** The last merge's [mergePr] `stack` flag, so a toast's Retry replays it. */
    private var lastMergeStack = false

    init {
        refresh()
        // A push moves the PR's checks, a retarget its base.
        viewModelScope.launch {
            pullRequest.filterNotNull()
                .map { Triple(it.base, it.state, it.checksState) }
                .distinctUntilChanged()
                .drop(1)
                .collect { refresh() }
        }
    }

    /** Reads the files; the ones on show stay until the answer. */
    fun refresh() {
        readSeq += 1
        val read = readSeq
        val known = _marks.value.settledMarks
        viewModelScope.launch {
            try {
                val accountId = screenAccountId.value
                    ?: throw IllegalStateException("No active account")
                val answer = pullRequestsApi.files(accountId, pullRequestId)
                if (read != readSeq) return@launch
                val rows = answer.files.map { DiffViewed.File(it.viewKey, it.viewed) }
                _marks.update { it.loaded(rows, answer.complete, known) }
                _load.value = ChangesLoadState.Loaded(
                    answer.files.map { file ->
                        PullFile(
                            filename = file.path,
                            status = "modified",
                            additions = file.additions,
                            deletions = file.deletions,
                            patch = file.patch,
                        )
                    },
                )
            } catch (t: Throwable) {
                if (t is CancellationException) throw t
                if (read == readSeq && _load.value !is ChangesLoadState.Loaded) {
                    _load.value = ChangesLoadState.Failed(trpcErrorMessage(t, ""))
                }
            }
        }
    }

    /** #EXP-2975: mark the file at [index] as viewed, or take the mark back. A
     *  refusal puts it back and lands in [markError]. */
    fun setViewed(index: Int, viewed: Boolean) {
        _marks.value.files.getOrNull(index)?.key?.let { setViewed(it, viewed) }
    }

    /** By patch: a refused mark's Retry, however the list moved since. */
    fun setViewed(key: String, viewed: Boolean) {
        val accountId = screenAccountId.value ?: return
        _marks.update { it.set(key, viewed) }
        val id = _marks.value.lastId
        viewModelScope.launch {
            writes.withLock {
                val failure = runCatching { pullRequestsApi.setFileViewed(accountId, pullRequestId, key, viewed) }
                    .exceptionOrNull()
                if (failure is CancellationException) throw failure
                _marks.update { it.settled(key, id, saved = failure == null) }
                if (failure != null) _markError.value = MarkError(key, viewed, trpcErrorMessage(failure, ""))
            }
        }
    }

    fun markErrorShown() {
        _markError.value = null
    }

    /**
     * Squash-merge the PR; [stack] = merge THROUGH it (a native stack). A
     * refusal lands in [actionError]; the server posts it into the chat too
     * (EXP-1391).
     */
    fun mergePr(stack: Boolean = false) {
        if (_merging.value || _closing.value) return
        lastMergeStack = stack
        viewModelScope.launch {
            val accountId = screenAccountId.value ?: return@launch
            _merging.value = true
            _actionError.value = null
            _actionErrorFrom.value = null
            runCatching { pullRequestsApi.merge(accountId, pullRequestId, stack = if (stack) true else null) }
                .onSuccess { result ->
                    val refusal = result.error
                    if (!result.merged && result.queued != true && !refusal.isNullOrBlank()) {
                        _actionError.value = refusal
                        _actionErrorFrom.value = PrAction.Merge
                    }
                }
                .onFailure { t ->
                    if (t is CancellationException) throw t
                    val failure = if (stack) {
                        MergeFailure.fromStack(t)
                    } else {
                        MergeFailure.from(t, "The pull request could not be merged")
                    }
                    _actionError.value = failure.message
                    _actionErrorFrom.value = PrAction.Merge
                }
            _merging.value = false
        }
    }

    /** The refusal toast's Retry: the SAME merge again. */
    fun retryMerge() = mergePr(stack = lastMergeStack)
}
