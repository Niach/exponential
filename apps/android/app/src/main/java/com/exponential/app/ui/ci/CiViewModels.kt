package com.exponential.app.ui.ci

import androidx.lifecycle.SavedStateHandle
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.exponential.app.data.api.CiApi
import com.exponential.app.data.api.PullRequestsApi
import com.exponential.app.data.api.RepositoriesApi
import com.exponential.app.data.api.trpcErrorMessage
import com.exponential.app.data.auth.AuthRepository
import com.exponential.app.data.db.CiJobEntity
import com.exponential.app.data.db.CiJobRunRow
import com.exponential.app.data.db.CiRunEntity
import com.exponential.app.data.db.DatabaseHolder
import com.exponential.app.data.db.DeviceEntity
import com.exponential.app.data.db.MergeTrainEntity
import com.exponential.app.data.db.MergeTrainEventEntity
import com.exponential.app.data.db.PullRequestEntity
import com.exponential.app.data.db.RepositoryEntity
import com.exponential.app.data.db.TeamMemberEntity
import com.exponential.app.data.db.UserEntity
import com.exponential.app.data.db.accountDatabaseFlow
import com.exponential.app.data.db.scopedQuery
import com.exponential.app.data.ci.toPageJob
import com.exponential.app.data.ci.toPagePr
import com.exponential.app.data.ci.toPageRepo
import com.exponential.app.data.ci.toPageRun
import com.exponential.app.data.ci.toPageTrain
import com.exponential.app.data.ci.toPageTrainEvent
import com.exponential.app.domain.CiPage
import com.exponential.app.domain.CiRun
import com.exponential.app.domain.CiRunView
import com.exponential.app.domain.PrChecks
import com.exponential.app.domain.RunnerSettings
import com.exponential.app.ui.components.FailedAction
import dagger.hilt.android.lifecycle.HiltViewModel
import javax.inject.Inject
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.flatMapLatest
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.flowOn
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.launch

/** The selected job's log as read so far ([complete] = no more reads). */
data class CiLogState(
    val jobId: String? = null,
    val text: String = "",
    val loaded: Boolean = false,
    val complete: Boolean = false,
)

/** A synced `ci_jobs` row as the page's [CiRun.Job] ([labels] = device row id → label). */
internal fun CiJobRunRow.toJob(labels: Map<String, String>): CiRun.Job = CiRun.Job(
    id = id,
    check = check,
    position = position ?: 0,
    status = status,
    conclusion = conclusion,
    reason = reason,
    runnerLabel = runnerDeviceId?.let { labels[it] },
    startedAt = startedAt,
    completedAt = completedAt,
    steps = CiRun.parseSteps(steps),
    // #EXP-2665: the JobGraph's columns.
    key = key.ifEmpty { null },
    needs = CiRun.parseNeeds(needs),
)

/** #EXP-2724: a `ci.runJobs` job as the synced projection the page reads. */
internal fun CiJobEntity.toRunRow() = CiJobRunRow(
    id = id,
    runId = runId,
    key = key,
    check = check,
    position = position,
    status = status,
    conclusion = conclusion,
    reason = reason,
    runnerDeviceId = runnerDeviceId,
    runsOn = runsOn,
    needs = needs,
    steps = steps,
    startedAt = startedAt,
    completedAt = completedAt,
    provider = provider,
)

internal fun CiRunEntity.toRun(): CiRun.Run = CiRun.Run(
    id = id,
    number = number ?: 0,
    name = name,
    state = state,
    error = error,
    sha = sha,
    startedAt = startedAt,
    completedAt = completedAt,
    ref = ref,
    provider = provider,
    externalUrl = externalUrl,
    externalAccess = externalAccess,
    title = title,
    createdAt = createdAt,
    conclusion = conclusion,
)

/**
 * #EXP-1617 / #EXP-1804 (ci-run.json): THE run page (`ci-run/{runId}?job=`).
 * The run and its jobs are synced rows (#EXP-2724: a finished run also reads
 * `ci.runJobs` once, shown as the union); the selected job's LOG is read on
 * demand (`ci.log`): once from 0, then from `nextOffset` every
 * [CiRun.LIVE_TAIL_MS] while it is not `complete`.
 */
@OptIn(ExperimentalCoroutinesApi::class)
@HiltViewModel
class CiRunViewModel @Inject constructor(
    savedStateHandle: SavedStateHandle,
    private val auth: AuthRepository,
    holder: DatabaseHolder,
    private val api: CiApi,
    private val repositoriesApi: RepositoriesApi,
    private val pullRequestsApi: PullRequestsApi,
) : ViewModel() {
    /** #EXP-2782: the account this screen shows: its route's, else the default. */
    private val screenAccountId: kotlinx.coroutines.flow.StateFlow<String?> =
        com.exponential.app.data.auth.screenAccountId(auth, savedStateHandle)


    val runId: String = savedStateHandle["runId"] ?: ""
    private val requestedJob: String? = savedStateHandle.get<String>("job")?.takeIf { it.isNotEmpty() }

    private val dbFlow = accountDatabaseFlow(screenAccountId, holder)

    /** Null while not synced (yet). */
    val run: StateFlow<CiRunEntity?> = dbFlow.scopedQuery(null as CiRunEntity?) { it.ciRunDao().observeById(runId) }
        .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), null)

    private val devices = dbFlow.scopedQuery(emptyList<DeviceEntity>()) { it.deviceDao().observeAll() }

    /** #EXP-2724: a finished run's jobs from `ci.runJobs` (in memory only). */
    private val fetchedJobs = MutableStateFlow<List<CiJobRunRow>>(emptyList())
    private var jobsAsked = false

    /** #EXP-2724 (ci-run.json DATA): the synced jobs, plus for a finished run
     *  the fetched ones by id (a synced row wins), in planner order. */
    private val runJobRows: StateFlow<List<CiJobRunRow>> = combine(
        dbFlow.scopedQuery(emptyList<CiJobRunRow>()) { it.ciJobDao().observeByRun(runId) },
        fetchedJobs,
        run.map { it?.state }.distinctUntilChanged(),
    ) { synced, fetched, state ->
        if (state == null || state == "pending" || fetched.isEmpty()) {
            synced
        } else {
            val ids = synced.mapTo(HashSet()) { it.id }
            (synced + fetched.filter { it.id !in ids })
                .sortedWith(compareBy<CiJobRunRow>({ it.position ?: Int.MIN_VALUE }, { it.id }))
        }
    }.flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyList())

    private fun loadRunJobs(run: CiRunEntity) {
        if (jobsAsked || run.state == "pending") return
        val accountId = screenAccountId.value ?: return
        jobsAsked = true
        viewModelScope.launch {
            runCatching { api.runJobs(accountId, run.id) }
                .onSuccess { jobs -> fetchedJobs.value = jobs.map { it.toRunRow() } }
                .onFailure {
                    if (it is CancellationException) throw it
                    jobsAsked = false
                }
        }
    }

    /** #EXP-2172: the run's pull request (number, base: the chip strip), when synced. */
    val pullRequest: StateFlow<CiRun.PullRequest?> = run.map { it?.pullRequestId }.distinctUntilChanged().flatMapLatest { id ->
        if (id == null) {
            flowOf(null)
        } else {
            dbFlow.scopedQuery(null as PullRequestEntity?) { it.pullRequestDao().observeById(id) }
                .map { pr -> pr?.number?.let { CiRun.PullRequest(it, pr.base) } }
        }
    }.stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), null)

    /** #EXP-2994: the live pull request of a run of our own (only our own
     *  runners' order can be changed). */
    private val livePr = run.map { row -> row?.pullRequestId?.takeIf { row.provider == "exponential" } }.distinctUntilChanged().flatMapLatest { id ->
        if (id == null) {
            flowOf(null)
        } else {
            dbFlow.scopedQuery(null as PullRequestEntity?) { it.pullRequestDao().observeById(id) }
                .map { pr -> pr?.takeIf { it.state == "open" || it.state == "draft" } }
        }
    }

    /** #EXP-2994: its pull request goes first, and who chose it. */
    val first: StateFlow<PrChecks.First?> = combine(
        livePr,
        dbFlow.scopedQuery(emptyList<UserEntity>()) { it.userDao().observeAll() },
    ) { pr, users ->
        if (pr?.checksFirstAt == null) null else PrChecks.First(users.firstOrNull { it.id == pr.checksFirstBy }?.name?.takeIf(String::isNotBlank))
    }.stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), null)

    /** #EXP-2994: the viewer owns the team and the checks are not done. */
    val mayFirst: StateFlow<Boolean> = combine(
        livePr,
        run.map { it?.teamId }.distinctUntilChanged().flatMapLatest { team ->
            if (team == null) flowOf(emptyList()) else dbFlow.scopedQuery(emptyList<TeamMemberEntity>()) { it.teamMemberDao().observeByTeam(team) }
        },
        com.exponential.app.data.auth.screenUserId(auth, savedStateHandle),
        run.map { it?.state == "pending" }.distinctUntilChanged(),
    ) { pr, members, user, pending ->
        pr != null && (pr.checksFirstAt != null || pending) && members.any { it.userId == user && it.role == "owner" }
    }.stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), false)

    /** #EXP-2172: the author's name (the users row of createdByUserId), when synced. */
    val author: StateFlow<String?> = combine(
        run.map { it?.createdByUserId }.distinctUntilChanged(),
        dbFlow.scopedQuery(emptyList<UserEntity>()) { it.userDao().observeAll() },
    ) { id, users -> users.firstOrNull { it.id == id }?.let { it.name?.takeIf(String::isNotBlank) ?: it.email } }
        .stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), null)

    /** #EXP-2214 (ci-page.json `ciRunContext`): why the run exists: its kind,
     *  a merge queue run's batch title and What happened to each of its PRs
     *  (its train, the train's history, the repository's PRs). */
    private val allPrs: StateFlow<List<PullRequestEntity>> =
        dbFlow.scopedQuery(emptyList<PullRequestEntity>()) { it.pullRequestDao().observeAll() }
            .stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyList())

    val context: StateFlow<CiPage.RunContext?> = run.flatMapLatest { row ->
        if (row == null) {
            flowOf(null)
        } else {
            val trainId = row.mergeTrainId?.takeIf { it.isNotEmpty() }
            combine(
                dbFlow.scopedQuery(emptyList<RepositoryEntity>()) { it.repositoryDao().observeAll() },
                allPrs,
                if (trainId == null) flowOf(emptyList<MergeTrainEntity>()) else dbFlow.scopedQuery(emptyList<MergeTrainEntity>()) { it.mergeTrainDao().observeById(trainId) },
                if (trainId == null) flowOf(emptyList<MergeTrainEventEntity>()) else dbFlow.scopedQuery(emptyList<MergeTrainEventEntity>()) { it.mergeTrainEventDao().observeByTrain(trainId) },
                runJobRows,
            ) { repos, prs, trains, events, jobs ->
                CiPage.runContext(
                    row.toPageRun(),
                    CiPage.Input(
                        repos = repos.map { it.toPageRepo() },
                        pullRequests = prs.filter { it.repositoryId == row.repositoryId || it.id == row.pullRequestId }.map { it.toPagePr() },
                        trains = trains.map { it.toPageTrain() },
                        trainEvents = events.map { it.toPageTrainEvent() },
                        jobs = jobs.map { it.toPageJob() },
                    ),
                )
            }
        }
    }.flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), null)

    /** #EXP-2214: a What happened row's pull request: its chat (root session) or its URL. */
    fun pullRequestTarget(id: String): CiPageTarget.PullRequest? =
        allPrs.value.firstOrNull { it.id == id }?.let { CiPageTarget.PullRequest(it.rootSessionId, it.url) }

    /** #EXP-2172 (phones): drilled into the selected job (its Card alone). */
    private val _jobOpen = MutableStateFlow(false)
    val jobOpen: StateFlow<Boolean> = _jobOpen

    fun openJob(jobId: String) {
        picked.value = jobId
        _jobOpen.value = true
    }

    fun closeJob() {
        _jobOpen.value = false
    }

    /** #EXP-2172: the repository's full name (null until its team's list is read). */
    private val _repository = MutableStateFlow<String?>(null)
    val repository: StateFlow<String?> = _repository
    private var repoAsked: String? = null

    private fun loadRepository(run: CiRunEntity) {
        if (repoAsked == run.repositoryId) return
        val accountId = screenAccountId.value ?: return
        repoAsked = run.repositoryId
        viewModelScope.launch {
            runCatching { repositoriesApi.list(accountId, run.teamId) }
                .onSuccess { repos -> _repository.value = repos.firstOrNull { it.id == run.repositoryId }?.fullName }
                .onFailure {
                    if (it is CancellationException) throw it
                    repoAsked = null
                }
        }
    }

    val jobs: StateFlow<List<CiRun.Job>> = combine(
        runJobRows,
        devices,
    ) { rows, devices ->
        val labels = devices.associate { it.id to it.label.ifBlank { it.deviceId } }
        rows.map { it.toJob(labels) }
    }.flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyList())

    /** The person's pick (`?job=`, then opening a job); null = the rule's pick. */
    private val picked = MutableStateFlow<String?>(requestedJob)

    /** The selected job: [CiRun.defaultJob] over the picked one. */
    val selectedJobId: StateFlow<String?> = combine(jobs, picked) { jobs, picked -> CiRun.defaultJob(jobs, picked) }
        .stateIn(viewModelScope, SharingStarted.Eagerly, null)

    private val _log = MutableStateFlow(CiLogState())
    val log: StateFlow<CiLogState> = _log

    private var tail: Job? = null

    init {
        viewModelScope.launch {
            selectedJobId.collect { jobId -> startTail(jobId) }
        }
        viewModelScope.launch {
            run.collect { row ->
                if (row != null) {
                    loadRepository(row)
                    loadRunJobs(row)
                }
            }
        }
    }

    private fun startTail(jobId: String?) {
        tail?.cancel()
        _log.value = CiLogState(jobId = jobId)
        if (jobId == null) return
        tail = viewModelScope.launch {
            var offset = 0L
            while (true) {
                val accountId = screenAccountId.value
                val read = accountId?.let { id ->
                    runCatching { api.log(id, jobId, offset) }
                        .onFailure { if (it is CancellationException) throw it }
                        .getOrNull()
                }
                if (read != null) {
                    offset = maxOf(offset, read.nextOffset)
                    _log.value = _log.value.copy(text = _log.value.text + read.text, loaded = true, complete = read.complete)
                    if (read.complete) break
                }
                delay(CiRun.LIVE_TAIL_MS)
            }
        }
    }

    private val _busy = MutableStateFlow<CiRunView.Busy?>(null)
    val busy: StateFlow<CiRunView.Busy?> = _busy

    private val _failure = MutableStateFlow<FailedAction?>(null)
    val failure: StateFlow<FailedAction?> = _failure
    fun claimFailure(failure: FailedAction): Boolean = _failure.compareAndSet(failure, null)

    /** The new run Re-run failed made: the page opens it. */
    private val _opened = MutableSharedFlow<String>(extraBufferCapacity = 1)
    val opened: SharedFlow<String> = _opened

    fun rerunFailed() {
        val accountId = screenAccountId.value ?: return
        viewModelScope.launch {
            _busy.value = CiRunView.Busy.Rerun
            runCatching { api.rerunFailed(accountId, runId) }
                .onSuccess { if (it != runId) _opened.tryEmit(it) }
                .onFailure { t ->
                    if (t is CancellationException) throw t
                    _failure.value = FailedAction("re-run", "the failed jobs", trpcErrorMessage(t, ""), retry = ::rerunFailed)
                }
            _busy.value = null
        }
    }

    /** #EXP-2172: Re-run all = `ci.rerun{failedOnly: false}`; ours opens the
     *  new run, a GitHub run stays (a new attempt of the same row). */
    fun rerunAll() {
        val accountId = screenAccountId.value ?: return
        viewModelScope.launch {
            _busy.value = CiRunView.Busy.RerunAll
            runCatching { api.rerun(accountId, runId, failedOnly = false) }
                .onSuccess { if (it != runId) _opened.tryEmit(it) }
                .onFailure { t ->
                    if (t is CancellationException) throw t
                    _failure.value = FailedAction("re-run", "the run", trpcErrorMessage(t, ""), retry = ::rerunAll)
                }
            _busy.value = null
        }
    }

    /** #EXP-2994: Run checks first | Stop running first. */
    fun runFirst(first: Boolean) {
        val accountId = screenAccountId.value ?: return
        val pullRequestId = run.value?.pullRequestId ?: return
        viewModelScope.launch {
            runCatching { pullRequestsApi.runFirst(accountId, pullRequestId, first) }
                .onSuccess { refused -> if (refused != null) _failure.value = FailedAction("update", "the order of the checks", refused) }
                .onFailure { t ->
                    if (t is CancellationException) throw t
                    _failure.value = FailedAction("update", "the order of the checks", trpcErrorMessage(t, ""), retry = { runFirst(first) })
                }
        }
    }

    fun cancel() {
        val accountId = screenAccountId.value ?: return
        viewModelScope.launch {
            _busy.value = CiRunView.Busy.Cancel
            runCatching { api.cancel(accountId, runId) }
                .onFailure { t ->
                    if (t is CancellationException) throw t
                    _failure.value = FailedAction("cancel", "the run", trpcErrorMessage(t, ""), retry = ::cancel)
                }
            _busy.value = null
        }
    }
}

/**
 * #EXP-1617 / #EXP-1804 (runner-settings.json): a device's CI runner section's
 * one write, `ci.setRunner`, the whole settings object per change.
 */
@HiltViewModel
class RunnerSettingsViewModel @Inject constructor(
    private val auth: AuthRepository,
    private val api: CiApi,
    screenHandle: androidx.lifecycle.SavedStateHandle,
) : ViewModel() {
    /** #EXP-2782: the account this screen shows: its route's, else the default. */
    private val screenAccountId: kotlinx.coroutines.flow.StateFlow<String?> =
        com.exponential.app.data.auth.screenAccountId(auth, screenHandle)


    private val _failure = MutableStateFlow<FailedAction?>(null)
    val failure: StateFlow<FailedAction?> = _failure
    fun claimFailure(failure: FailedAction): Boolean = _failure.compareAndSet(failure, null)

    /** `ci.setRunner` with the WHOLE object; a failure toasts and [onFailed]
     *  hands the caller its optimistic value back. */
    fun setRunner(deviceId: String, settings: RunnerSettings.Settings, onFailed: () -> Unit = {}) {
        val accountId = screenAccountId.value ?: return
        viewModelScope.launch {
            runCatching {
                api.setRunner(accountId, deviceId, settings)
            }.onFailure { t ->
                if (t is CancellationException) throw t
                onFailed()
                _failure.value = FailedAction("save", "the CI runner", trpcErrorMessage(t, ""), retry = { setRunner(deviceId, settings, onFailed) })
            }
        }
    }
}
