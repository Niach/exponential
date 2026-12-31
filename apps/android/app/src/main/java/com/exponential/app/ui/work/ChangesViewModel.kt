package com.exponential.app.ui.work

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.exponential.app.data.api.PullFile
import com.exponential.app.data.api.PullRequestsApi
import com.exponential.app.data.api.TrpcException
import com.exponential.app.data.api.trpcErrorMessage
import com.exponential.app.data.auth.AuthRepository
import com.exponential.app.data.db.DatabaseHolder
import com.exponential.app.data.db.PullRequestEntity
import com.exponential.app.data.db.PullRequestIssueEntity
import com.exponential.app.data.db.accountDatabaseFlow
import com.exponential.app.data.db.scopedQuery
import com.exponential.app.domain.DiffViewed
import com.exponential.app.domain.MergeFailure
import com.exponential.app.domain.MergeTrain
import com.exponential.app.domain.SeenHeads
import dagger.assisted.Assisted
import dagger.assisted.AssistedFactory
import dagger.assisted.AssistedInject
import dagger.hilt.android.lifecycle.HiltViewModel
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.first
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
    /** [headSha] = the commit the files of [pullRequestId] are of. */
    data class Loaded(
        val pullRequestId: String,
        val files: List<PullFile>,
        val headSha: String? = null,
    ) : ChangesLoadState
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

    /** #EXP-3000: the commits the approval names, read when its confirm opens. */
    private var approval = MergeTrain.ApprovalCall()

    /** The PRs that approval lands. */
    private var landing: List<MergeTrain.LandingPr> = emptyList()

    /** Whether [actionError] offers Retry (not over a commit nobody saw yet). */
    var actionRetryable = true
        private set

    /** What one press sends: the `stack` flag, the commits it names and the PRs
     *  it lands. */
    private data class MergeAttempt(
        val stack: Boolean,
        val seen: MergeTrain.ApprovalCall,
        val lands: List<MergeTrain.LandingPr>,
    )

    /** The last one, so a toast's Retry replays it and never a newer approval. */
    private var lastAttempt: MergeAttempt? = null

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
        viewModelScope.launch {
            // Old by now (an approval was refused, another view showed another
            // commit), or asked for again after a failed load.
            SeenHeads.events.collect { event ->
                if (event.pullRequestId != pullRequestId) return@collect
                val shown = _load.value
                val again = SeenHeads.loadsAgain(
                    pullRequestId,
                    event.change,
                    headSha = (shown as? ChangesLoadState.Loaded)?.headSha,
                    failed = shown is ChangesLoadState.Failed,
                )
                // A refused commit's files don't stay on show until the answer.
                if (event.change == SeenHeads.Change.Refused) _load.value = ChangesLoadState.Loading
                if (again) refresh()
            }
        }
    }

    /**
     * The person asked to approve [landing] (bottom first; one PR unless
     * [stack]): the commits the call names, or the PR whose changes they look
     * at first (`approvalCall`). [mergePr] sends what this answered last.
     */
    suspend fun openApproval(landing: List<MergeTrain.LandingPr>, stack: Boolean): MergeTrain.ApprovalCall {
        this.landing = landing
        val db = dbFlow.first()
        val prs = landing.map { pr ->
            val checks = try {
                db?.pullRequestCheckDao()?.observeByPullRequest(pr.id)?.first().orEmpty()
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                emptyList()
            }
            MergeTrain.ApprovalPr(pr.id, SeenHeads.of(pr.id), checks.map { it.headSha })
        }
        return MergeTrain.approvalCall(prs, stack).also { approval = it }
    }

    /** Reads the files; the ones on show stay until the answer. */
    fun refresh() {
        readSeq += 1
        val read = readSeq
        val known = _marks.value.settledMarks
        if (_load.value is ChangesLoadState.Failed) _load.value = ChangesLoadState.Loading
        viewModelScope.launch {
            try {
                val accountId = screenAccountId.value
                    ?: throw IllegalStateException("No active account")
                val answer = pullRequestsApi.files(accountId, pullRequestId)
                if (read != readSeq) return@launch
                val rows = answer.files.map { DiffViewed.File(it.viewKey, it.viewed) }
                _marks.update { it.loaded(rows, answer.complete, known) }
                _load.value = ChangesLoadState.Loaded(
                    pullRequestId,
                    answer.files.map { file ->
                        PullFile(
                            filename = file.path,
                            status = "modified",
                            additions = file.additions,
                            deletions = file.deletions,
                            patch = file.patch,
                        )
                    },
                    answer.headSha,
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
    fun mergePr(stack: Boolean = false) = merge(MergeAttempt(stack, approval, landing))

    private fun merge(attempt: MergeAttempt) {
        if (_merging.value || _closing.value) return
        lastAttempt = attempt
        val (stack, seen, lands) = attempt
        viewModelScope.launch {
            val accountId = screenAccountId.value ?: return@launch
            _merging.value = true
            _actionError.value = null
            _actionErrorFrom.value = null
            runCatching {
                pullRequestsApi.merge(
                    accountId,
                    pullRequestId,
                    stack = if (stack) true else null,
                    headSha = seen.headSha,
                    heads = seen.heads,
                )
            }
                .onSuccess { result ->
                    val refusal = result.error
                    actionRetryable = true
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
                    // Another commit is newest by now: the server's message, and
                    // that PR's changes load again; the person looks first.
                    val old = (t as? TrpcException)?.code == "CONFLICT"
                    if (old) {
                        MergeTrain.approvalRefused(t.message.orEmpty(), lands).forEach(SeenHeads::refused)
                    }
                    actionRetryable = !old
                    _actionError.value = failure.message
                    _actionErrorFrom.value = PrAction.Merge
                }
            _merging.value = false
        }
    }

    /** The refusal toast's Retry: the SAME merge again. */
    fun retryMerge() {
        lastAttempt?.let(::merge)
    }
}
