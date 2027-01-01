package com.exponential.app.ui.onboarding

import android.content.Context
import android.net.Uri
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.hilt.navigation.compose.hiltViewModel
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.exponential.app.data.ShellState
import com.exponential.app.data.api.BoardRepositoryChoice
import com.exponential.app.data.api.BoardsApi
import com.exponential.app.data.api.CreateTeamInput
import com.exponential.app.data.api.DevicesApi
import com.exponential.app.data.api.InvitePreview
import com.exponential.app.data.api.OnboardingApi
import com.exponential.app.data.api.RepositoriesApi
import com.exponential.app.data.api.SetupPerson
import com.exponential.app.data.api.SteerDevice
import com.exponential.app.data.api.TeamInvitesApi
import com.exponential.app.data.api.TeamRepo
import com.exponential.app.data.api.TeamsApi
import com.exponential.app.data.api.TrpcException
import com.exponential.app.data.api.trpcErrorMessage
import com.exponential.app.data.auth.AuthRepository
import com.exponential.app.data.auth.SessionInvalidator
import com.exponential.app.data.db.DatabaseHolder
import com.exponential.app.data.electric.SyncManager
import com.exponential.app.domain.TeamImage
import com.exponential.app.domain.TeamSetup
import com.exponential.app.domain.WebLinks
import com.exponential.app.domain.canonicalContentType
import com.exponential.app.ui.components.FailedAction
import com.exponential.app.ui.components.OwnDevices
import com.exponential.app.ui.markdown.MarkdownMediaUtils
import dagger.hilt.android.lifecycle.HiltViewModel
import dagger.hilt.android.qualifiers.ApplicationContext
import java.time.Instant
import javax.inject.Inject
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** The signed-in account a team setup host binds the flow to. */
@HiltViewModel
class SignedInAccountViewModel @Inject constructor(auth: AuthRepository,
    screenHandle: androidx.lifecycle.SavedStateHandle,) : ViewModel() {
    /** #EXP-2782: the account this screen shows: its route's, else the default. */
    private val screenAccountId: kotlinx.coroutines.flow.StateFlow<String?> =
        com.exponential.app.data.auth.screenAccountId(auth, screenHandle)
    /** #EXP-2782: the viewer's userEmail on this screen's server. */
    private val screenUserEmail: kotlinx.coroutines.flow.StateFlow<String?> =
        com.exponential.app.data.auth.screenUserEmail(auth, screenAccountId)

    val accountId: StateFlow<String?> = screenAccountId
    val userEmail: StateFlow<String?> = screenUserEmail
}

@Composable
fun rememberSignedInAccount(): SignedInAccountViewModel = hiltViewModel()

/** Where a team setup flow starts (the host's arguments). */
data class TeamSetupStart(
    val entry: TeamSetup.Entry,
    val step: TeamSetup.Step? = null,
    /** An existing team the wizard resumes on (id, name). */
    val teamId: String? = null,
    val teamName: String? = null,
    /** newTeam: the team the person came from (copy-from). */
    val sourceTeamId: String? = null,
    /** join: the invite link's token (null = paste one). */
    val inviteToken: String? = null,
)

/**
 * #EXP-2277 (team-setup.json): the state of the ONE first-run / new-team /
 * join flow (iOS `TeamSetupModel`). The rules are [TeamSetup]
 * (fixture-replayed); this holds the steps' inputs and runs their primaries.
 * Compose state, so the flow reads it directly; [start] binds it once.
 */
@HiltViewModel
class TeamSetupViewModel @Inject constructor(
    @ApplicationContext private val appContext: Context,
    private val auth: AuthRepository,
    private val teamsApi: TeamsApi,
    private val invitesApi: TeamInvitesApi,
    private val boardsApi: BoardsApi,
    private val repositoriesApi: RepositoriesApi,
    private val devicesApi: DevicesApi,
    private val onboardingApi: OnboardingApi,
    private val syncManager: SyncManager,
    private val holder: DatabaseHolder,
    private val ownDevicesSource: OwnDevices,
    private val shell: ShellState,
    private val sessionInvalidator: SessionInvalidator,
    screenHandle: androidx.lifecycle.SavedStateHandle,
) : ViewModel() {
    /** #EXP-2782: the account this screen shows: its route's, else the default. */
    private val screenAccountId: kotlinx.coroutines.flow.StateFlow<String?> =
        com.exponential.app.data.auth.screenAccountId(auth, screenHandle)
    /** #EXP-2782: the viewer's userId on this screen's server. */
    private val screenUserId: kotlinx.coroutines.flow.StateFlow<String?> =
        com.exponential.app.data.auth.screenUserId(auth, screenAccountId)
    /** #EXP-2782: the viewer's instanceUrl on this screen's server. */
    private val screenInstanceUrl: kotlinx.coroutines.flow.StateFlow<String?> =
        com.exponential.app.data.auth.screenInstanceUrl(auth, screenAccountId)


    sealed interface RepoChoice {
        data class Use(val repositoryId: String) : RepoChoice
        data object Hosted : RepoChoice
        data object Github : RepoChoice
        data object NoCode : RepoChoice
    }

    private var started: TeamSetupStart? = null
    var accountId: String? by mutableStateOf(null)
        private set

    var entry by mutableStateOf(TeamSetup.Entry.First)
        private set
    var step by mutableStateOf(TeamSetup.Step.Welcome)
        private set
    /** The team the flow sets up (null until the team step or the join ran). */
    var teamId: String? by mutableStateOf(null)
        private set
    var result by mutableStateOf(TeamSetup.Result(team = ""))
        private set
    var busy by mutableStateOf(false)
        private set
    /** The board step created its board (no going back to it). */
    private var boardCreated = false

    /** FEED-79: a failed action, one toast. */
    var failure: FailedAction? by mutableStateOf(null)
    fun clearFailure() { failure = null }

    // ── Team step ──
    var teamName by mutableStateOf("")
    /** The picked image, uploaded right after teams.create. */
    var teamImage: Uri? by mutableStateOf(null)
    var sourceTeamId: String? = null
        private set
    var sourceTeamName: String? by mutableStateOf(null)
        private set
    var offersCopyFrom by mutableStateOf(false)
        private set
    var copyFrom by mutableStateOf(true)
    /** FEED-79: a refused name, inline. */
    var teamError: String? by mutableStateOf(null)
        private set

    // ── Board step ──
    val board = CreateBoardFormState()
    var repoChoice: RepoChoice by mutableStateOf(RepoChoice.Hosted)
    var repos: List<TeamRepo> by mutableStateOf(emptyList())
        private set
    var reposLoading by mutableStateOf(true)
        private set
    var boardError: String? by mutableStateOf(null)
        private set
    val linkedRepositories: List<TeamRepo> get() = repos.filter { it.provider == "github" }

    // ── People step ──
    val emails = mutableStateListOf<String>()
    var emailText by mutableStateOf("")
    /** A failed invite keeps its chip with the error. */
    val emailErrors = mutableStateMapOf<String, String>()
    var suggestions: List<SetupPerson> by mutableStateOf(emptyList())
        private set
    val tickedPeople = mutableStateListOf<String>()
    var inviteUrl: String? by mutableStateOf(null)
        private set
    var linkCopied by mutableStateOf(false)

    // ── Devices step ──
    var ownDevices: List<SteerDevice> by mutableStateOf(emptyList())
        private set
    var devicesLoaded by mutableStateOf(false)
        private set
    /** null = the defaults ([TeamSetup.deviceRows]). */
    private var tickedDevices: List<String>? by mutableStateOf(null)
    private var devicesJob: Job? = null

    // ── Join step ──
    var inviteToken: String? by mutableStateOf(null)
        private set
    var invite: InvitePreview? by mutableStateOf(null)
        private set
    var inviteError: String? by mutableStateOf(null)
        private set
    var joinLink by mutableStateOf("")
    var joinError: String? by mutableStateOf(null)
        private set

    /** The devices step's server install snippet points here. */
    val instanceOrigin: String? get() = screenInstanceUrl.value

    // ── Done step ──
    var teamIconUrl: String? by mutableStateOf(null)
        private set

    /** Bind the flow once (a recomposition with the same start is a no-op). */
    fun start(accountId: String, start: TeamSetupStart) {
        if (started == start && this.accountId == accountId) return
        started = start
        this.accountId = accountId
        entry = start.entry
        step = start.step ?: TeamSetup.steps(start.entry).first()
        teamId = start.teamId
        result = TeamSetup.Result(team = start.teamName.orEmpty())
        sourceTeamId = start.sourceTeamId
        inviteToken = start.inviteToken
        start.teamName?.let(::defaultBoardName)
        if (start.teamId != null) loadRepos()
        if (start.entry == TeamSetup.Entry.NewTeam) loadCopyFrom()
        if (start.inviteToken != null) loadInvite()
        if (step == TeamSetup.Step.People) loadSuggestions()
        if (step == TeamSetup.Step.Done) loadTeamIcon()
        observeDevices()
    }

    // ── Navigation ──

    val steps: List<TeamSetup.Step> get() = TeamSetup.steps(entry)
    val progress: String? get() = TeamSetup.Copy.progress(entry, step)

    /** Back: never into a created team, a created board or the join. */
    val canGoBack: Boolean
        get() {
            // The welcome's Join a team returns to the welcome until joined.
            if (joinFromWelcome && step == TeamSetup.Step.Join) return teamId == null
            val index = steps.indexOf(step)
            if (index <= 0 || step == TeamSetup.Step.Done) return false
            return when (steps[index - 1]) {
                TeamSetup.Step.Team, TeamSetup.Step.Join -> teamId == null
                TeamSetup.Step.Board -> !boardCreated
                else -> true
            }
        }

    fun back() {
        if (!canGoBack) return
        if (joinFromWelcome && step == TeamSetup.Step.Join) {
            joinFromWelcome = false
            entry = TeamSetup.Entry.First
            step = TeamSetup.Step.Welcome
            return
        }
        step = steps[steps.indexOf(step) - 1]
    }

    private fun advance() {
        val index = steps.indexOf(step)
        if (index < 0 || index + 1 >= steps.size) return
        enter(steps[index + 1])
    }

    private fun enter(next: TeamSetup.Step) {
        step = next
        when (next) {
            TeamSetup.Step.People -> loadSuggestions()
            TeamSetup.Step.Done -> loadTeamIcon()
            else -> Unit
        }
    }

    fun skip() {
        if (TeamSetup.isSkippable(step) && !busy) advance()
    }

    /** The welcome's two choices. */
    fun chooseCreate() { step = TeamSetup.Step.Team }

    /** The first run's welcome switched to the join entry (Back returns). */
    private var joinFromWelcome = false

    fun chooseJoin() {
        joinFromWelcome = true
        entry = TeamSetup.Entry.Join
        step = TeamSetup.Step.Join
    }

    // ── Primary ──

    /** #EXP-2973: the empty people form only skips. */
    private val peopleNav get() = TeamSetup.peopleNav(inviteCount, linkCopied)

    val showSkip: Boolean
        get() = TeamSetup.isSkippable(step) && (step != TeamSetup.Step.People || peopleNav.skip)

    val showPrimary: Boolean
        get() = when (step) {
            TeamSetup.Step.Join -> !(inviteExpired || inviteUsed)
            TeamSetup.Step.People -> peopleNav.primary != null
            else -> true
        }

    val primaryLabel: String
        get() = when (step) {
            TeamSetup.Step.People -> peopleNav.primary.orEmpty()
            TeamSetup.Step.Devices -> TeamSetup.primaryLabel(step, newlySharedRows.size)
            TeamSetup.Step.Join -> TeamSetup.Copy.team(TeamSetup.Copy.Join.ACCEPT, invite?.teamName.orEmpty()).trim()
            else -> TeamSetup.primaryLabel(step, 0)
        }

    val primaryEnabled: Boolean
        get() = !busy && when (step) {
            TeamSetup.Step.Team -> teamName.isNotBlank()
            TeamSetup.Step.Board -> board.canCreate
            TeamSetup.Step.Join ->
                if (inviteToken != null) invite != null && !inviteExpired && !inviteUsed else joinLink.isNotBlank()
            else -> true
        }

    fun primary() {
        if (!primaryEnabled) return
        busy = true
        viewModelScope.launch {
            try {
                when (step) {
                    TeamSetup.Step.Team -> createTeam()
                    TeamSetup.Step.Board -> createBoard()
                    TeamSetup.Step.People -> sendInvites()
                    TeamSetup.Step.Devices -> shareDevices()
                    TeamSetup.Step.Join -> join()
                    else -> advance()
                }
            } finally {
                busy = false
            }
        }
    }

    // ── Team ──

    val slugPreview: String
        get() {
            val instance = screenInstanceUrl.value.orEmpty()
            // `{origin}/t/{slug}` without the scheme (host and any port).
            val host = runCatching { Uri.parse(instance).authority }.getOrNull() ?: instance
            return "$host/t/${TeamSetup.slugPreview(teamName)}"
        }

    /** newTeam: the source team's name and whether it has anything to copy. */
    private fun loadCopyFrom() {
        val accountId = accountId ?: return
        val source = sourceTeamId ?: return
        viewModelScope.launch {
            runCatching {
                val db = holder.database(forAccountId = accountId)
                val name = db.teamDao().observeById(source).first()?.name
                val repos = db.repositoryDao().observeByTeam(source).first().count { it.provider == "github" }
                val userId = screenUserId.value
                val devices = ownDevicesSource.flow().first { it != null }.orEmpty()
                    .count { it.isServer && source in it.sharedTeamIds && (userId == null || it.isMine) }
                sourceTeamName = name
                offersCopyFrom = name != null && TeamSetup.offersCopyFrom(repos, devices)
            }
        }
    }

    private val copiesFrom: String? get() = sourceTeamId?.takeIf { offersCopyFrom && copyFrom }

    private suspend fun createTeam() {
        val accountId = accountId ?: return
        teamError = null
        runCatching {
            teamsApi.create(accountId, CreateTeamInput(name = teamName.trim(), copyFromTeamId = copiesFrom))
        }.onSuccess { created ->
            runCatching { holder.database(forAccountId = accountId).teamDao().upsert(created.team) }
            teamId = created.team.id
            result = result.copy(team = created.team.name)
            defaultBoardName(created.team.name)
            // The upload path is owner-only, so it runs once the team exists;
            // a failed one is a toast and the flow goes on.
            teamImage?.let { uploadImage(accountId, created.team.id, it) }
            // Membership changed: every shape's where clause rotated.
            syncManager.restartPipeline(accountId)
            loadRepos()
            advance()
        }.onFailure {
            val message = trpcErrorMessage(it, "")
            if ((it as? TrpcException)?.code == "BAD_REQUEST") {
                teamError = message
            } else {
                failure = FailedAction("create", "the team", message)
            }
        }
    }

    private suspend fun uploadImage(accountId: String, teamId: String, uri: Uri) {
        runCatching {
            val bytes = withContext(Dispatchers.IO) {
                val known = MarkdownMediaUtils.querySize(appContext, uri)
                require(known == null || known <= TeamImage.Upload.MAX_BYTES) { "The image is too large" }
                requireNotNull(MarkdownMediaUtils.readBytes(appContext, uri)) { "The image could not be read" }
            }
            teamsApi.uploadIcon(
                accountId,
                teamId,
                bytes,
                MarkdownMediaUtils.guessFilename(appContext, uri),
                canonicalContentType(MarkdownMediaUtils.guessMimeType(appContext, uri)),
            )
        }.onSuccess { teamIconUrl = it }
            .onFailure { failure = FailedAction("upload", "the team image", trpcErrorMessage(it, it.message ?: "")) }
    }

    // ── Board ──

    private fun defaultBoardName(team: String) {
        if (board.prefixEdited || board.name.isNotEmpty()) return
        board.name = team
        board.prefix = derivePrefix(team)
    }

    fun onBoardNameChange(name: String) {
        board.name = name
        if (!board.prefixEdited) board.prefix = derivePrefix(name)
    }

    fun onBoardPrefixChange(prefix: String) {
        board.prefixEdited = true
        board.prefix = prefix.uppercase().take(4)
    }

    /** The team's repositories (newTeam's copy-from links them): the linked
     *  ones are listed first; the default is the first of them, else a new
     *  hosted one. */
    private fun loadRepos() {
        val accountId = accountId ?: return
        val teamId = teamId ?: return
        viewModelScope.launch {
            reposLoading = true
            repos = runCatching { repositoriesApi.list(accountId, teamId) }.getOrDefault(emptyList())
            reposLoading = false
            if (repoChoice == RepoChoice.Hosted) linkedRepositories.firstOrNull()?.let { repoChoice = RepoChoice.Use(it.id) }
        }
    }

    /** The hosted repository (name to id) a board try created. */
    private var hostedRepo: Pair<String, String>? = null

    private suspend fun createBoard() {
        val accountId = accountId ?: return
        val teamId = teamId ?: return
        boardError = null
        var repository: String? = null
        val choice: BoardRepositoryChoice? = when (val picked = repoChoice) {
            is RepoChoice.Use -> {
                repository = repos.firstOrNull { it.id == picked.repositoryId }?.fullName
                BoardRepositoryChoice.Registry(picked.repositoryId)
            }
            RepoChoice.Hosted -> {
                val name = TeamSetup.slugPreview(board.name)
                // #EXP-2766 (web parity): a repository a try created whose
                // board then failed is reused; creating it again only failed
                // on its own name and left the step stuck.
                val id = hostedRepo?.takeIf { it.first == name }?.second ?: runCatching {
                    repositoriesApi.createHosted(accountId, teamId, name, null, "main", null)
                }.getOrElse {
                    if (it is kotlinx.coroutines.CancellationException) throw it
                    failure = FailedAction("create", "the repository", trpcErrorMessage(it, ""))
                    return
                }.also { hostedRepo = name to it }
                repository = name
                BoardRepositoryChoice.Registry(id)
            }
            RepoChoice.Github -> board.repository.also { picked ->
                repository = when (picked) {
                    is BoardRepositoryChoice.Inline -> picked.fullName
                    is BoardRepositoryChoice.Registry -> repos.firstOrNull { it.id == picked.repositoryId }?.fullName
                    null -> null
                }
            }
            RepoChoice.NoCode -> null
        }
        runCatching {
            boardsApi.create(
                accountId = accountId,
                teamId = teamId,
                name = board.name.trim(),
                prefix = board.prefix.trim(),
                color = board.color,
                icon = board.iconName,
                repository = choice,
                defaultBranch = board.branch?.takeIf { repoChoice == RepoChoice.Github && choice != null },
            )
        }.onSuccess { created ->
            created.entity?.let { entity -> runCatching { holder.database(forAccountId = accountId).boardDao().upsert(entity) } }
            shell.rememberLastBoard(accountId, created.id)
            boardCreated = true
            result = result.copy(board = TeamSetup.Result.Board(board.prefix.trim(), repository))
            // The account is onboarded the moment a board exists (first).
            if (entry == TeamSetup.Entry.First) runCatching { onboardingApi.complete(accountId) }
            advance()
        }.onFailure { err ->
            val message = trpcErrorMessage(err, "")
            val field = boardCreateFieldError(message) ?: err.message?.let(::boardCreateFieldError)
            if (field != null) boardError = field else failure = FailedAction("create", "the board", message)
        }
    }

    // ── People ──

    private val tickedEmails: List<String>
        get() = suggestions.filter { it.userId in tickedPeople }.map { it.email.lowercase() }

    val inviteCount: Int
        get() = (emails + TeamSetup.parseInviteEmails(emailText, emails) + tickedEmails).toSet().size

    /** The field's text: a separator commits it into chips. */
    fun onEmailText(text: String) {
        emailText = text
        if (text.any { it == ',' || it == ' ' || it == '\n' || it == ';' }) commitEmailText()
    }

    fun commitEmailText() {
        val added = TeamSetup.parseInviteEmails(emailText, emails)
        if (added.isEmpty() && emailText.none { it == ',' || it == ' ' || it == '\n' || it == ';' }) return
        emails += added
        emailText = ""
    }

    fun removeEmail(email: String) {
        emails.remove(email)
        emailErrors.remove(email)
    }

    fun togglePerson(userId: String) {
        if (!tickedPeople.remove(userId)) tickedPeople += userId
    }

    private fun loadSuggestions() {
        val accountId = accountId ?: return
        val teamId = teamId ?: return
        if (entry != TeamSetup.Entry.NewTeam || suggestions.isNotEmpty()) return
        viewModelScope.launch {
            suggestions = runCatching { teamsApi.setupPeople(accountId, teamId) }.getOrDefault(emptyList())
        }
    }

    /** The invite link row: minted on the first press; the screen copies it. */
    fun inviteLink(onReady: (String) -> Unit) {
        val accountId = accountId ?: return
        val teamId = teamId ?: return
        inviteUrl?.let {
            onReady(it)
            linkCopied = true
            return
        }
        viewModelScope.launch {
            runCatching { invitesApi.create(accountId, teamId) }
                .onSuccess { token ->
                    val url = WebLinks.invite(screenInstanceUrl.value, token) ?: return@onSuccess
                    inviteUrl = url
                    onReady(url)
                    linkCopied = true
                }
                .onFailure { failure = FailedAction("create", "the invite link", trpcErrorMessage(it, "")) }
        }
    }

    private suspend fun sendInvites() {
        commitEmailText()
        val accountId = accountId ?: return
        val teamId = teamId ?: return
        val all = (emails + tickedEmails).distinct()
        if (all.isEmpty()) return advance()
        val failed = linkedMapOf<String, String>()
        var sent = 0
        for (email in all) {
            runCatching { invitesApi.createForEmail(accountId, teamId, email, null) }
                .onSuccess { sent += 1 }
                .onFailure { failed[email] = trpcErrorMessage(it, "") }
        }
        result = result.copy(invites = result.invites + sent)
        emailErrors.clear()
        emailErrors.putAll(failed)
        val keep = emails.filter { it in failed } + failed.keys.filter { it !in emails }.sorted()
        emails.clear()
        emails.addAll(keep)
        tickedPeople.retainAll { id -> suggestions.firstOrNull { it.userId == id }?.let { it.email.lowercase() in failed } == true }
        if (failed.isEmpty()) advance()
    }

    // ── Devices ──

    private fun observeDevices() {
        if (devicesJob != null) return
        devicesJob = viewModelScope.launch {
            ownDevicesSource.flow().collect { rows ->
                if (rows != null) {
                    ownDevices = rows
                    devicesLoaded = true
                }
            }
        }
    }

    val deviceRows: List<TeamSetup.DeviceRow>
        get() = TeamSetup.deviceRows(
            teamId = teamId.orEmpty(),
            sourceTeamId = if (entry == TeamSetup.Entry.NewTeam) copiesFrom else null,
            devices = ownDevices.map(TeamSetup.Device::of),
            ticked = tickedDevices,
        )

    fun device(id: String): SteerDevice? = ownDevices.firstOrNull { it.deviceId == id }

    fun setDevice(id: String, shared: Boolean) {
        val rows = deviceRows
        val ticked = (tickedDevices ?: rows.filter { it.checked }.map { it.deviceId }).toMutableSet()
        if (shared) ticked += id else ticked -= id
        tickedDevices = rows.map { it.deviceId }.filter { it in ticked }
    }

    private fun sharedWithTeam(id: String): Boolean {
        val teamId = teamId ?: return false
        return device(id)?.sharedTeamIds?.contains(teamId) == true
    }

    /** Ticked rows not shared with the team yet (the primary's count). */
    val newlySharedRows: List<TeamSetup.DeviceRow>
        get() = deviceRows.filter { it.checked && !sharedWithTeam(it.deviceId) }

    val anyDeviceTicked: Boolean get() = deviceRows.any { it.checked }

    private suspend fun shareDevices() {
        val accountId = accountId ?: return
        val teamId = teamId ?: return advance()
        val shared = mutableListOf<TeamSetup.Result.SharedDevice>()
        for (row in deviceRows) {
            if (row.checked == sharedWithTeam(row.deviceId)) continue
            val ok = runCatching { devicesApi.setShared(accountId, row.deviceId, teamId, row.checked) }
                .onFailure { failure = FailedAction("update", "sharing", trpcErrorMessage(it, "")) }
                .isSuccess
            if (!ok) return
            if (row.checked) device(row.deviceId)?.let { shared += TeamSetup.Result.SharedDevice(it.deviceLabel, row.badge) }
        }
        result = result.copy(devices = result.devices + shared)
        advance()
    }

    // ── Join ──

    val inviteExpired: Boolean
        get() = invite?.expiresAt?.let { runCatching { Instant.parse(it).isBefore(Instant.now()) }.getOrDefault(false) } == true

    val inviteUsed: Boolean get() = invite?.acceptedAt != null

    private fun loadInvite() {
        val accountId = accountId ?: return
        val token = inviteToken ?: return
        viewModelScope.launch {
            runCatching { invitesApi.getByToken(accountId, token) }
                .onSuccess { invite = it }
                .onFailure { inviteError = trpcErrorMessage(it, "Couldn't load the invite.") }
        }
    }

    private suspend fun join() {
        val accountId = accountId ?: return
        val token = inviteToken ?: WebLinks.extractInviteToken(joinLink) ?: run {
            joinError = "That doesn't look like an invite link or token."
            return
        }
        joinError = null
        runCatching {
            val preview = invite ?: runCatching { invitesApi.getByToken(accountId, token) }.getOrNull()
            val accepted = invitesApi.accept(accountId, token)
            runCatching { holder.database(forAccountId = accountId).teamDao().upsert(accepted.team) }
            syncManager.restartPipeline(accountId)
            accepted.team.id to (preview?.teamName ?: accepted.team.name)
        }.onSuccess { (id, name) ->
            teamId = id
            result = result.copy(team = name)
            advance()
        }.onFailure {
            val message = trpcErrorMessage(it, "Couldn't join the team")
            // An unknown token is the typed input's fault; anything else
            // (network, server) is a failed join.
            if ((it as? TrpcException)?.code == "NOT_FOUND") joinError = message
            else failure = FailedAction("join", "the team", message)
        }
    }

    // ── Done ──

    val doneRows: List<TeamSetup.DoneRow> get() = TeamSetup.doneRows(entry, result)

    private fun loadTeamIcon() {
        val accountId = accountId ?: return
        val teamId = teamId ?: return
        if (teamIconUrl != null) return
        viewModelScope.launch {
            teamIconUrl = runCatching { holder.database(forAccountId = accountId).teamDao().observeById(teamId).first()?.iconUrl }
                .getOrNull()
        }
    }

    /** The done step's Open (first / join): the server flag (a skipped board
     *  never stamped it), then the local flip that swaps the wizard out. */
    fun completeOnboarding(then: () -> Unit) {
        val accountId = accountId ?: return then()
        viewModelScope.launch {
            runCatching { onboardingApi.complete(accountId) }
            auth.markOnboardingCompleted(Instant.now().toString())
            then()
        }
    }

    /** The done step's Open (and newTeam's Close once the team exists): an
     *  account still in its first run finishes onboarding (a skipped board
     *  never stamped it; an invite accepted mid-wizard neither re-opens it). */
    fun finish(then: () -> Unit) {
        val active = auth.accounts.value.firstOrNull { it.id == accountId }
        if (active?.needsOnboarding == true) completeOnboarding(then) else then()
    }

    /** Every step's footer: the same local sign-out an invalidated session runs. */
    fun signOut() {
        val accountId = screenAccountId.value ?: return
        sessionInvalidator.signOut(accountId)
    }
}
