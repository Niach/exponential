package com.exponential.app.ui.components

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.exponential.app.data.api.TeamInvitesApi
import com.exponential.app.data.api.trpcErrorMessage
import com.exponential.app.data.auth.AuthRepository
import com.exponential.app.domain.WebLinks
import dagger.hilt.android.lifecycle.HiltViewModel
import javax.inject.Inject
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch

/** What the invite-link creator renders (EXP-725). */
data class InviteLinkState(
    val inviteUrl: String? = null,
    val generating: Boolean = false,
    /** A refused create: raised once as a toast (FEED-79). */
    val failure: FailedAction? = null,
)

/**
 * The invite-link creator's state, shared by the first-run wizard's invite step
 * and team settings → Members. Both host it keyed on the team
 * (`hiltViewModel(key = "invite-link:$teamId")`) and call [bind].
 */
@HiltViewModel
class InviteLinkViewModel @Inject constructor(
    private val auth: AuthRepository,
    private val invitesApi: TeamInvitesApi,
    screenHandle: androidx.lifecycle.SavedStateHandle,
) : ViewModel() {
    /** #EXP-2782: the account this screen shows: its route's, else the default. */
    private val screenAccountId: kotlinx.coroutines.flow.StateFlow<String?> =
        com.exponential.app.data.auth.screenAccountId(auth, screenHandle)
    /** #EXP-2782: the viewer's instanceUrl on this screen's server. */
    private val screenInstanceUrl: kotlinx.coroutines.flow.StateFlow<String?> =
        com.exponential.app.data.auth.screenInstanceUrl(auth, screenAccountId)


    private val _state = MutableStateFlow(InviteLinkState())
    val state: StateFlow<InviteLinkState> = _state.asStateFlow()

    private var boundTeamId: String? = null

    /** Idempotent per team — a recomposition must not drop a minted link. */
    fun bind(teamId: String) {
        if (boundTeamId == teamId) return
        boundTeamId = teamId
        _state.value = InviteLinkState()
    }

    fun clearFailure() {
        _state.value = _state.value.copy(failure = null)
    }

    fun generate() {
        val teamId = boundTeamId ?: return
        if (_state.value.generating) return
        val accountId = screenAccountId.value ?: return
        viewModelScope.launch {
            _state.value = _state.value.copy(generating = true, failure = null)
            runCatching { invitesApi.create(accountId, teamId) }
                .onSuccess { token ->
                    _state.value = _state.value.copy(
                        generating = false,
                        inviteUrl = WebLinks.invite(screenInstanceUrl.value, token),
                    )
                }
                .onFailure { err ->
                    _state.value = _state.value.copy(
                        generating = false,
                        failure = FailedAction("create", "the invite link", trpcErrorMessage(err, "")),
                    )
                }
        }
    }
}
