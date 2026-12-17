package com.exponential.app.ui.repo

import androidx.lifecycle.SavedStateHandle
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.exponential.app.data.ARG_TEAM
import com.exponential.app.data.screenTeamFlow
import com.exponential.app.data.api.CiApi
import com.exponential.app.data.api.RepoCiConfig
import com.exponential.app.data.api.RepoCiSettings
import com.exponential.app.data.api.RepoSettings
import com.exponential.app.data.api.RepositoriesApi
import com.exponential.app.data.api.TeamRepo
import com.exponential.app.data.api.trpcErrorMessage
import com.exponential.app.data.auth.AuthRepository
import com.exponential.app.data.db.DatabaseHolder
import com.exponential.app.data.db.CiRunEntity
import com.exponential.app.data.db.PullRequestEntity
import com.exponential.app.data.db.accountDatabaseFlow
import com.exponential.app.domain.DomainContract
import com.exponential.app.domain.RepoCi
import com.exponential.app.domain.RepoPage
import com.exponential.app.ui.components.FailedAction
import dagger.hilt.android.lifecycle.HiltViewModel
import javax.inject.Inject
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.async
import kotlinx.coroutines.flow.MutableStateFlow
import com.exponential.app.data.db.scopedQuery
import kotlinx.serialization.json.contentOrNull
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import com.exponential.app.domain.CodeView
import kotlinx.coroutines.flow.flatMapLatest
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.flowOn
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.launch

/** A synced PR as the repo page's folds read it. */
internal fun PullRequestEntity.toRepoPr() = RepoPage.Pr(
    id = id,
    number = number ?: 0,
    title = title,
    head = head,
    base = base,
    state = state,
    checksState = checksState,
)

/** A synced CI run / job as repo-ci.json's folds read them. */
internal fun CiRunEntity.toRepoCiRun() = RepoCi.Run(
    id = id,
    number = number ?: 0,
    name = name,
    sha = sha,
    ref = ref,
    trigger = trigger,
    state = state,
    startedAt = startedAt,
    completedAt = completedAt,
    conclusion = conclusion,
)


/** The repo page's server reads (repositories are never synced). */
data class RepoPageState(
    /** False until the first `repositories.list` returned. */
    val loaded: Boolean = false,
    val repo: TeamRepo? = null,
    /** null = still loading. */
    val branches: List<Pair<String, String>>? = null,
    /** ecode only; null = still loading (or a GitHub repo). */
    val settings: RepoSettings? = null,
    /** #EXP-1617 `ci.repoSettings`; null = still loading. */
    val ci: RepoCiSettings? = null,
    val busy: Boolean = false,
)

/**
 * #EXP-1616 THE REPO PAGE (repo-page.json): `repo/{repositoryId}?tab=`; the
 * repo row off `repositories.list`, its PRs off the synced `pull_requests`,
 * branches + settings over tRPC. A failed read or write = a toast.
 */
@OptIn(ExperimentalCoroutinesApi::class)
@HiltViewModel
class RepoPageViewModel @Inject constructor(
    savedStateHandle: SavedStateHandle,
    private val auth: AuthRepository,
    holder: DatabaseHolder,
    private val api: RepositoriesApi,
    private val ciApi: CiApi,
    ciPageSource: com.exponential.app.data.ci.CiPageSource,
    private val httpClient: io.ktor.client.HttpClient,
) : ViewModel() {
    /** #EXP-2782: the account this screen shows: its route's, else the default. */
    private val screenAccountId: kotlinx.coroutines.flow.StateFlow<String?> =
        com.exponential.app.data.auth.screenAccountId(auth, savedStateHandle)
    /** #EXP-2782: the viewer's userId on this screen's server. */
    private val screenUserId: kotlinx.coroutines.flow.StateFlow<String?> =
        com.exponential.app.data.auth.screenUserId(auth, screenAccountId)


    val repositoryId: String = savedStateHandle.get<String>("repositoryId").orEmpty()
    /** #EXP-2742: a link's focus (`pr` | `ref` | `sha`), null = none. */
    val focus: RepoPage.Focus? = savedStateHandle.get<String>("pr")?.toIntOrNull()?.let { RepoPage.Focus.Pull(it) }
        ?: savedStateHandle.get<String>("ref")?.takeIf { it.isNotEmpty() }?.let { RepoPage.Focus.Branch(it) }
        ?: savedStateHandle.get<String>("sha")?.takeIf { it.isNotEmpty() }?.let { RepoPage.Focus.Commit(it) }

    /** The route's `tab` param as given (repoTab re-reads it once the refs say
     *  whether a commit exists); a link's focus names its own tab. */
    val tabParam: String? = focus?.tab ?: savedStateHandle.get<String>("tab")
    val initialTab: String = RepoPage.repoTab(tabParam)

    private val dbFlow = accountDatabaseFlow(screenAccountId, holder)

    /** #EXP-2109: the team this screen shows ([screenTeamFlow]; no active team). */
    private val screenTeam: StateFlow<String?> =
        screenTeamFlow(dbFlow, savedStateHandle)
            .stateIn(viewModelScope, SharingStarted.Eagerly, savedStateHandle.get<String>(ARG_TEAM))

    /** The repo's synced PRs (every state; the folds keep the live ones). */
    val prs: StateFlow<List<PullRequestEntity>> = combine(dbFlow, screenTeam) { db, team -> db to team }
        .flatMapLatest { (db, team) ->
            if (db == null || team == null) flowOf(emptyList())
            else db.pullRequestDao().observeByTeam(team).map { rows -> rows.filter { it.repositoryId == repositoryId } }
        }
        .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyList())

    /** #EXP-1617 (repo-ci.json): the repo's synced CI runs (#EXP-2724: the
     *  required-check suggestions come from `ci.repoSettings`, no jobs read). */
    val ciRuns: StateFlow<List<RepoCi.Run>> = dbFlow
        .flatMapLatest { db ->
            if (db == null) flowOf(emptyList())
            else db.ciRunDao().observeByRepository(repositoryId).map { rows -> rows.map { it.toRepoCiRun() } }
        }
        .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyList())

    /** #EXP-2169 ("one look"; #EXP-2665 ci-page-view.json `runsCases` with
     *  a `repositoryId`): THE CI page's data for the CI tab
     *  ([CiPageView.ciRunsTree] scopes it to this repository; #EXP-2214 its
     *  name from the repositories shape, else the repo's full name). Null until read. */
    val ciPageInput: StateFlow<com.exponential.app.domain.CiPage.Input?> by lazy {
        combine(
            ciPageSource.input,
            _state.map { it.repo?.fullName }.distinctUntilChanged(),
        ) { input, name ->
            if (input.repos.any { it.id == repositoryId }) input
            else input.copy(repos = input.repos + com.exponential.app.domain.CiPage.Repo(repositoryId, name ?: ""))
        }.stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), null)
    }

    /** #EXP-2665: the CI tab's pickers (Status, Branch, Event). */
    private val _runsFilter = MutableStateFlow(com.exponential.app.domain.CiPage.RunsFilter())
    val runsFilter: StateFlow<com.exponential.app.domain.CiPage.RunsFilter> = _runsFilter

    private val prRows: StateFlow<List<com.exponential.app.data.db.PullRequestEntity>> =
        dbFlow.scopedQuery(emptyList<com.exponential.app.data.db.PullRequestEntity>()) { it.pullRequestDao().observeAll() }
            .stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyList())

    /** A CI tab event: a picker, else what it opens. */
    fun onRunsEvent(name: String, context: kotlinx.serialization.json.JsonObject?, payload: kotlinx.serialization.json.JsonObject?): com.exponential.app.ui.ci.CiPageTarget? {
        val value = (payload?.get("value") as? kotlinx.serialization.json.JsonPrimitive)?.contentOrNull
        com.exponential.app.domain.CiPageView.filterAfter(_runsFilter.value, name, value)?.let {
            _runsFilter.value = it
            return null
        }
        return com.exponential.app.ui.ci.ciOpenTarget(name, context, payload, prRows.value)
    }

    /** Owners own the default branch, the backups' Restore and the mirror. */
    val isOwner: StateFlow<Boolean> = combine(dbFlow, screenTeam, screenUserId) { db, team, user -> Triple(db, team, user) }
        .flatMapLatest { (db, team, user) ->
            if (db == null || team == null || user == null) flowOf(false)
            else db.teamMemberDao().observeByTeam(team).map { rows ->
                rows.any { it.userId == user && it.role == DomainContract.teamRoleOwner }
            }
        }
        .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), false)

    private val _state = MutableStateFlow(RepoPageState())
    val state: StateFlow<RepoPageState> = _state

    /** #EXP-2227: the account's server (raw urls, the media policy) and its bearer. */
    private fun account() = screenAccountId.value?.let { id -> auth.accounts.value.firstOrNull { it.id == id } }
    fun serverOrigin(): String? = account()?.instanceUrl?.trimEnd('/')
    fun serverToken(): String? = account()?.token

    /** `<origin>/t/<team slug>/repos/<repo slug>/` (Copy link), null until both slugs synced. */
    private val slugs: StateFlow<Pair<String, String>?> = combine(dbFlow, screenTeam) { db, team -> db to team }
        .flatMapLatest { (db, team) ->
            if (db == null || team == null) flowOf(null)
            else combine(db.teamDao().observeById(team), db.repositoryDao().observeById(repositoryId)) { t, r ->
                if (t == null || r == null || t.slug.isEmpty() || r.slug.isEmpty()) null else t.slug to r.slug
            }
        }
        .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.Eagerly, null)

    /** The team's slug once synced (an ecode repo's `exp://<team>/<name>` clone URL). */
    val teamSlug: StateFlow<String?> = slugs.map { it?.first }.stateIn(viewModelScope, SharingStarted.Eagerly, null)

    private val linkBase: String?
        get() {
            val origin = serverOrigin() ?: return null
            val (team, repo) = slugs.value ?: return null
            return "$origin/t/$team/repos/$repo/"
        }

    /** #EXP-2227 (code-view.json): the Code and Commits tabs. */
    val code = RepoCodeController(
        scope = viewModelScope,
        api = api,
        repositoryId = repositoryId,
        accountId = { screenAccountId.value },
        origin = ::serverOrigin,
        linkBase = { linkBase },
        fail = { _failure.value = it },
    )

    /** What Clone copies (web `cloneUrlOf`): the remote url, an Exponential repo's `exp://<team>/<name>`, else GitHub's https clone url. */
    fun cloneUrl(repo: TeamRepo, teamSlug: String?): String = when {
        !repo.remoteUrl.isNullOrEmpty() -> repo.remoteUrl
        repo.provider == RepoPage.PROVIDER_ECODE && teamSlug != null -> "exp://$teamSlug/${CodeView.baseName(repo.fullName)}"
        repo.provider == RepoPage.PROVIDER_ECODE -> ""
        else -> "https://github.com/${repo.fullName}.git"
    }

    /** Raw / Download of the shown file, with the session; a failure toasts. */
    suspend fun transferCode(context: android.content.Context, effect: CodeEffect) {
        try {
            when (effect) {
                is CodeEffect.Raw -> openCodeRaw(httpClient, context, effect.blob, serverOrigin(), serverToken())
                is CodeEffect.Download -> downloadCode(httpClient, context, effect.blob, serverOrigin(), serverToken())
                else -> Unit
            }
        } catch (t: Throwable) {
            if (t is CancellationException) throw t
            fail(if (effect is CodeEffect.Raw) "open" else "download", "the file", t)
        }
    }

    /** repo-ci.json: the repo's managers (the member who shared it, or a
     *  team owner) change its CI settings; for others every control is off. */
    val isManager: StateFlow<Boolean> = combine(isOwner, _state, screenUserId) { owner, s, user ->
        owner || (user != null && s.repo?.sharedBy?.id == user)
    }.stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), false)

    private val _failure = MutableStateFlow<FailedAction?>(null)
    val failure: StateFlow<FailedAction?> = _failure

    fun clearFailure() {
        _failure.value = null
    }

    private fun fail(verb: String, thing: String, error: Throwable, retry: (() -> Unit)? = null) {
        _failure.value = FailedAction(verb, thing, trpcErrorMessage(error, ""), retry = retry)
    }

    init {
        load()
    }

    fun load() {
        viewModelScope.launch {
            val accountId = screenAccountId.value
            val teamId = screenTeam.value
            if (accountId == null || teamId == null) {
                _state.value = _state.value.copy(loaded = true)
                return@launch
            }
            val repo = try {
                api.list(accountId, teamId).firstOrNull { it.id == repositoryId }
            } catch (t: Throwable) {
                if (t is CancellationException) throw t
                fail("load", "the repository", t) { load() }
                null
            }
            _state.value = _state.value.copy(loaded = true, repo = repo)
            if (repo != null) {
                code.start(
                    repo.defaultBranch,
                    ref = (focus as? RepoPage.Focus.Branch)?.ref,
                    commit = (focus as? RepoPage.Focus.Commit)?.sha,
                )
                loadDetails(accountId, repo)
            }
        }
    }

    private suspend fun loadDetails(accountId: String, repo: TeamRepo) {
        val ecode = repo.provider == RepoPage.PROVIDER_ECODE
        val branches = viewModelScope.async {
            try {
                if (ecode) api.branches(accountId, repo.id).map { it.name to it.sha }
                else api.listBranches(accountId, repo.id).map { it to "" }
            } catch (t: Throwable) {
                if (t is CancellationException) throw t
                fail("load", "the branches", t)
                emptyList()
            }
        }
        val settings = if (ecode) {
            viewModelScope.async {
                try {
                    api.settings(accountId, repo.id)
                } catch (t: Throwable) {
                    if (t is CancellationException) throw t
                    fail("load", "the repository settings", t)
                    null
                }
            }
        } else {
            null
        }
        val ci = viewModelScope.async {
            try {
                ciApi.repoSettings(accountId, repo.id)
            } catch (t: Throwable) {
                if (t is CancellationException) throw t
                fail("load", "the CI settings", t)
                RepoCiSettings()
            }
        }
        _state.value = _state.value.copy(branches = branches.await(), settings = settings?.await(), ci = ci.await())
    }

    /** One CI write (no busy lock, the toggles answer at once), then a
     *  re-read of `ci.repoSettings`; a failure toasts with Retry and puts
     *  the stored values back. */
    private fun ciAct(verb: String, thing: String, onDone: (Boolean) -> Unit = {}, block: suspend (accountId: String) -> Unit) {
        val accountId = screenAccountId.value ?: return onDone(false)
        viewModelScope.launch {
            val ok = try {
                block(accountId)
                true
            } catch (t: Throwable) {
                if (t is CancellationException) throw t
                fail(verb, thing, t) { ciAct(verb, thing, onDone, block) }
                false
            }
            val fresh = runCatching { ciApi.repoSettings(accountId, repositoryId) }.getOrNull()
            if (fresh != null) _state.value = _state.value.copy(ci = fresh)
            onDone(ok)
        }
    }

    private fun patchConfig(change: (RepoCiConfig) -> RepoCiConfig) {
        val ci = _state.value.ci ?: return
        _state.value = _state.value.copy(ci = ci.copy(config = change(ci.config)))
    }

    fun setRequiredChecks(checks: List<String>) {
        patchConfig { it.copy(requiredChecks = checks) }
        ciAct("save", "the required checks") { ciApi.setRepoConfig(it, repositoryId, requiredChecks = checks) }
    }

    fun setCiSwitch(switch: RepoCi.Switch, on: Boolean) {
        patchConfig {
            when (switch) {
                RepoCi.Switch.GithubStatuses -> it.copy(githubStatuses = on)
                RepoCi.Switch.ActionsRunners -> it.copy(actionsRunners = on)
                RepoCi.Switch.PullRequestSecrets -> it.copy(pullRequestSecrets = on)
            }
        }
        ciAct("save", "the CI settings") {
            when (switch) {
                RepoCi.Switch.GithubStatuses -> ciApi.setRepoConfig(it, repositoryId, githubStatuses = on)
                RepoCi.Switch.ActionsRunners -> ciApi.setRepoConfig(it, repositoryId, actionsRunners = on)
                RepoCi.Switch.PullRequestSecrets -> ciApi.setRepoConfig(it, repositoryId, pullRequestSecrets = on)
            }
        }
    }

    /** [onDone] = saved (the sheet closes) or not (it stays, the toast says why). */
    fun setSecret(name: String, value: String, onDone: (Boolean) -> Unit) =
        ciAct("save", "the secret", onDone) { ciApi.setSecret(it, repositoryId, name, value) }

    fun deleteSecret(name: String) =
        ciAct("delete", "the secret") { ciApi.deleteSecret(it, repositoryId, name) }

    /** One owner write, then a re-read; a failure toasts with Retry. */
    private fun act(verb: String, thing: String, block: suspend (accountId: String) -> Unit) {
        val accountId = screenAccountId.value ?: return
        _state.value = _state.value.copy(busy = true)
        viewModelScope.launch {
            try {
                block(accountId)
                val repo = _state.value.repo
                if (repo != null) {
                    val teamId = screenTeam.value
                    val fresh = teamId?.let { team ->
                        runCatching { api.list(accountId, team).firstOrNull { it.id == repo.id } }.getOrNull()
                    } ?: repo
                    _state.value = _state.value.copy(repo = fresh)
                    loadDetails(accountId, fresh)
                }
            } catch (t: Throwable) {
                if (t is CancellationException) throw t
                fail(verb, thing, t) { act(verb, thing, block) }
            } finally {
                _state.value = _state.value.copy(busy = false)
            }
        }
    }

    fun setDefaultBranch(branch: String) =
        act("set", "the default branch") { api.setDefaultBranch(it, repositoryId, branch) }

    /** #EXP-2176 (repo-page.json SYNC): the mode, its URL and (null = keep
     *  the stored one) the deploy token a non-GitHub remote needs. */
    fun setSync(mode: String, url: String?, token: String? = null) =
        act("save", "the sync") { api.setSync(it, repositoryId, mode, url, token) }

    fun restore(backupId: String) =
        act("restore", "the backup") { api.restore(it, repositoryId, backupId) }

    /** #EXP-2171: Remove (owners and the sharer, behind prompts.json
     *  `remove-repository`); boards defaulting to it keep none. */
    fun remove(onRemoved: () -> Unit) {
        val accountId = screenAccountId.value ?: return
        if (_state.value.busy) return
        _state.value = _state.value.copy(busy = true)
        viewModelScope.launch {
            try {
                api.remove(accountId, repositoryId)
                onRemoved()
            } catch (t: Throwable) {
                if (t is CancellationException) throw t
                fail("remove", "the repository", t) { remove(onRemoved) }
            } finally {
                _state.value = _state.value.copy(busy = false)
            }
        }
    }
}
