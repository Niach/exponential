package com.exponential.app.ui.onboarding

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.exponential.app.data.api.AuthApi
import com.exponential.app.data.api.TeamsApi
import com.exponential.app.data.api.trpcErrorMessage
import com.exponential.app.data.auth.AuthRepository
import com.exponential.app.data.auth.SessionInvalidator
import com.exponential.app.data.db.DatabaseHolder
import com.exponential.app.domain.TeamSetup
import com.exponential.app.ui.components.FailedAction
import com.exponential.app.ui.components.OwnDevices
import dagger.hilt.android.lifecycle.HiltViewModel
import javax.inject.Inject
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull

/**
 * First run (EXP-188 + EXP-725), since #EXP-2277 the `first` or `join` entry
 * of THE team setup flow ([TeamSetupFlow], team-setup.json). This resolves
 * WHICH flow runs and where: [TeamSetup.entry] over the default team
 * (`teams.getDefault`, which never creates): no team = first; a team the
 * person OWNS = a resumed first; a team they only belong to (a claimed email
 * invite, EXP-630) = join. A wizard opened on an existing team starts at
 * [TeamSetup.resumeStep]. An invite link opened mid-wizard switches the flow
 * to its join entry ([TeamSetupViewModel.openInvite]).
 *
 * `onboarding.complete` is stamped by the first board and again by the done
 * step's Open, which also flips the local flag that swaps this screen out
 * (AppNavHost's needsOnboarding gate). The server backfills
 * onboardingCompletedAt for users who already have a board in a team
 * (lib/auth/onboarding.ts); [start]'s reconcile picks that up.
 */
@HiltViewModel
class OnboardingViewModel @Inject constructor(
    private val auth: AuthRepository,
    private val authApi: AuthApi,
    private val teamsApi: TeamsApi,
    private val holder: DatabaseHolder,
    private val sessionInvalidator: SessionInvalidator,
    private val ownDevices: OwnDevices,
    screenHandle: androidx.lifecycle.SavedStateHandle,
) : ViewModel() {
    /** #EXP-2782: the account this screen shows: its route's, else the default. */
    private val screenAccountId: kotlinx.coroutines.flow.StateFlow<String?> =
        com.exponential.app.data.auth.screenAccountId(auth, screenHandle)
    /** #EXP-2782: the viewer's userId on this screen's server. */
    private val screenUserId: kotlinx.coroutines.flow.StateFlow<String?> =
        com.exponential.app.data.auth.screenUserId(auth, screenAccountId)
    /** #EXP-2782: the viewer's userEmail on this screen's server. */
    private val screenUserEmail: kotlinx.coroutines.flow.StateFlow<String?> =
        com.exponential.app.data.auth.screenUserEmail(auth, screenAccountId)


    val accountId: StateFlow<String?> = screenAccountId
    val userEmail: StateFlow<String?> = screenUserEmail

    /** The flow to run, null while it resolves. */
    private val _start = MutableStateFlow<TeamSetupStart?>(null)
    val start: StateFlow<TeamSetupStart?> = _start.asStateFlow()

    /** FEED-79: the resolve runs on open, so its failure is quiet (Retry). */
    private val _loadFailed = MutableStateFlow(false)
    val loadFailed: StateFlow<Boolean> = _loadFailed.asStateFlow()

    /** Only a failed Retry tap toasts. */
    private val _failure = MutableStateFlow<FailedAction?>(null)
    val failure: StateFlow<FailedAction?> = _failure.asStateFlow()

    fun clearFailure() {
        _failure.value = null
    }

    private val _done = MutableStateFlow(false)
    val done: StateFlow<Boolean> = _done.asStateFlow()

    // The ViewModel outlives a sign-out → sign-in as ANOTHER account inside
    // one session, so [start] drops the previous account's state first.
    private var boundAccountId: String? = null
    private var jobs: List<Job> = emptyList()

    fun start(accountId: String?) {
        if (accountId == boundAccountId && _start.value != null) return
        jobs.forEach { it.cancel() }
        boundAccountId = accountId
        _start.value = null
        _done.value = false
        _loadFailed.value = false
        if (accountId == null) return
        jobs = listOf(reconcile(accountId), resolve(accountId, retried = false))
    }

    fun retry() {
        val accountId = boundAccountId ?: return
        jobs = jobs + resolve(accountId, retried = true)
    }

    /** Re-read the session so an account the server already counts as
     *  onboarded leaves this screen. */
    private fun reconcile(accountId: String): Job = viewModelScope.launch {
        val completedAt = runCatching { authApi.fetchSession(accountId)?.onboardingCompletedAt }.getOrNull()
        if (isActive && completedAt != null) {
            auth.markOnboardingCompleted(completedAt)
            _done.value = true
        }
    }

    private fun resolve(accountId: String, retried: Boolean): Job = viewModelScope.launch {
        _loadFailed.value = false
        runCatching {
            val team = teamsApi.getDefault(accountId) ?: return@runCatching TeamSetupStart(
                entry = TeamSetup.Entry.First,
                step = captureStep(),
            )
            val db = holder.database(forAccountId = accountId)
            runCatching { db.teamDao().upsert(team) }
            val userId = screenUserId.value
            // The synced rows may still be landing on a cold start; read what is there.
            val members = withTimeoutOrNull(3_000) { db.teamMemberDao().observeByTeam(team.id).first { it.isNotEmpty() } }.orEmpty()
            val invites = db.teamInviteDao().observeByTeam(team.id).first().filter { it.acceptedAt == null }
            val boards = db.boardDao().observeByTeam(team.id).first()
            val mine = withTimeoutOrNull(1_500) { ownDevices.flow().first { it != null } }.orEmpty()
            // An unsynced roster reads as "not the owner": the join steps
            // never create a board in someone else's team.
            val owns = members.any { it.userId == userId && it.role == "owner" }
            val entry = TeamSetup.entry(pendingInvite = false, hasTeam = true, ownsTeam = owns, onboarded = false)
                ?: TeamSetup.Entry.First
            val step = TeamSetup.resumeStep(
                entry,
                hasBoard = boards.isNotEmpty(),
                hasPeople = invites.isNotEmpty() || members.any { it.userId != userId },
                hasDevices = mine.any { it.isServer && team.id in it.sharedTeamIds } ||
                    (entry == TeamSetup.Entry.First && mine.isNotEmpty()),
            )
            TeamSetupStart(entry = entry, step = captureStep() ?: step, teamId = team.id, teamName = team.name)
        }.onSuccess {
            if (isActive) _start.value = it
        }.onFailure {
            if (!isActive) return@onFailure
            _loadFailed.value = true
            if (retried) _failure.value = FailedAction("load", "your teams", trpcErrorMessage(it, "")) { retry() }
        }
    }

    /** Capture-only ([OnboardingTestHooks]): park the wizard on a step. */
    private fun captureStep(): TeamSetup.Step? =
        OnboardingTestHooks.startStep?.let { if (it == "invite") "people" else it }?.let(TeamSetup.Step::of)

    /**
     * The wizard's escape hatch. Its route replaces the whole back stack and
     * hides the bottom bar, so an account the server refuses needs a way
     * out: the SAME local sign-out an invalidated session performs.
     */
    fun signOut() {
        val accountId = screenAccountId.value ?: return
        sessionInvalidator.signOut(accountId)
    }
}
