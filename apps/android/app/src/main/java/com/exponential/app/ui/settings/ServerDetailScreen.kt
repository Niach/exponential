package com.exponential.app.ui.settings

import androidx.activity.compose.LocalActivity
import com.exponential.app.domain.Appearance
import com.exponential.app.ui.components.PickerValueRow
import com.exponential.app.ui.components.picker.Picker
import com.exponential.app.ui.components.picker.PickerItem
import com.exponential.app.ui.components.picker.PickerMode
import com.exponential.app.ui.theme.AppMode
import com.exponential.app.ui.components.SettingsBand
import com.exponential.app.ui.components.SettingsFilterRow
import com.exponential.app.ui.components.settingsBodyArrangement
import com.exponential.app.ui.components.settingsRowShown

import androidx.compose.foundation.layout.statusBarsPadding
import com.exponential.app.ui.components.PageHeader
import com.exponential.app.ui.components.PinnedScaffold
import com.exponential.app.domain.FeedbackStates
import com.exponential.app.domain.Voice
import androidx.compose.ui.platform.testTag
import com.exponential.app.ui.components.Blocking
import com.exponential.app.ui.components.PickerRow
import com.exponential.app.ui.components.SectionHeader
import com.exponential.app.ui.components.SwitchRow
import com.exponential.app.Observability
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import android.app.Activity
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.hilt.navigation.compose.hiltViewModel
import androidx.credentials.CreatePublicKeyCredentialRequest
import androidx.credentials.CreatePublicKeyCredentialResponse
import androidx.credentials.CredentialManager
import androidx.credentials.exceptions.CreateCredentialCancellationException
import androidx.credentials.exceptions.CreateCredentialException
import androidx.credentials.exceptions.CreateCredentialNoCreateOptionException
import androidx.credentials.exceptions.CreateCredentialProviderConfigurationException
import androidx.credentials.exceptions.CreateCredentialUnsupportedException
import android.util.Log
import kotlinx.coroutines.CancellationException
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.exponential.app.data.api.AuthApi
import com.exponential.app.data.api.SessionNotFreshException
import com.exponential.app.data.api.StepUpRefusedException
import com.exponential.app.domain.StepUp
import androidx.credentials.GetCredentialRequest
import androidx.credentials.GetPublicKeyCredentialOption
import androidx.credentials.PublicKeyCredential
import androidx.credentials.exceptions.GetCredentialCancellationException
import com.exponential.app.data.api.AuthWire
import com.exponential.app.data.api.SignInMethodsDto
import com.exponential.app.data.api.UsersApi
import com.exponential.app.data.api.isTransportMessage
import com.exponential.app.data.api.trpcErrorMessage
import com.exponential.app.data.auth.AuthRepository
import com.exponential.app.data.auth.ServerAccount
import com.exponential.app.data.db.DatabaseHolder
import com.exponential.app.data.db.UserEntity
import com.exponential.app.data.electric.SyncManager
import com.exponential.app.data.enet.EnetNodeManager
import com.exponential.app.data.push.PushTokenManager
import com.exponential.app.ui.components.DangerZoneSection
import com.exponential.app.ui.components.FailedAction
import com.exponential.app.ui.components.FailedActionToast
import com.exponential.app.ui.components.UserAvatar
import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.ui.theme.TextEmphasis
import com.exponential.app.ui.theme.glassGroup
import dagger.hilt.android.lifecycle.HiltViewModel
import javax.inject.Inject
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.launch
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import java.net.URI
import com.exponential.app.ui.components.PromptAlert
import com.exponential.app.ui.components.pageEnd
import com.exponential.app.domain.Prompts

/** Web's name for a passkey made on an Android device (`suggestedPasskeyName`). */
private const val PASSKEY_NAME = "Android phone"

/**
 * EXP-1554: the creation options' `rp.id` must be the host of the instance we
 * asked (the login path's [com.exponential.app.ui.auth.passkeyRpIdMatchesInstance]
 * rule, read from where creation options carry it).
 */
internal fun passkeyRpMatchesInstance(instanceUrl: String, requestJson: String): Boolean {
    val host = runCatching { URI(instanceUrl).host }.getOrNull()?.trim()?.trimEnd('.')?.lowercase()
        ?.takeIf { it.isNotEmpty() } ?: return false
    val rpId = runCatching {
        Json.parseToJsonElement(requestJson).jsonObject["rp"]?.jsonObject?.get("id")?.jsonPrimitive?.contentOrNull
    }.getOrNull()?.trim()?.trimEnd('.')?.lowercase()?.takeIf { it.isNotEmpty() } ?: return false
    return rpId == host
}

/**
 * EXP-1637: what a failed Add passkey says. The server's own sentence when it
 * answered; the actionable Credential Manager outcomes in our words; the rest
 * is framework jargon, so the toast's title alone (iOS parity).
 */
internal fun addPasskeyFailure(e: Exception): FailedAction = FailedAction(
    "add",
    "the passkey",
    when (e) {
        is CreateCredentialCancellationException -> "Passkey registration was cancelled."
        is CreateCredentialNoCreateOptionException,
        is CreateCredentialProviderConfigurationException,
        is CreateCredentialUnsupportedException,
        -> "No passkey provider is available. Set up a password manager in your phone's settings."
        is CreateCredentialException -> null
        else -> e.message?.takeIf { it.isNotBlank() }
    },
)

@HiltViewModel
class ServerDetailViewModel @Inject constructor(
    private val auth: AuthRepository,
    private val databaseHolder: DatabaseHolder,
    private val syncManager: SyncManager,
    private val usersApi: UsersApi,
    private val pushTokenManager: PushTokenManager,
    private val enetNodeManager: EnetNodeManager,
    private val authApi: AuthApi,
    private val composerDrafts: com.exponential.app.data.composer.ComposerDrafts,
    private val chatStores: com.exponential.app.data.chatstore.ChatStoreManager,
    screenHandle: androidx.lifecycle.SavedStateHandle,
) : ViewModel() {
    /** #EXP-2782: the account this screen shows: its route's, else the default. */
    private val screenAccountId: kotlinx.coroutines.flow.StateFlow<String?> =
        com.exponential.app.data.auth.screenAccountId(auth, screenHandle)

    val accounts: StateFlow<List<ServerAccount>> = auth.accounts
    val defaultAccountId: StateFlow<String?> = screenAccountId

    /**
     * EXP-311: the account's own synced `users` row — it carries the profile
     * image the account store doesn't. Emits null until the shape lands.
     */
    fun userFor(accountId: String): Flow<UserEntity?> {
        val userId = auth.accounts.value.firstOrNull { it.id == accountId }?.userId
            ?: return flowOf(null)
        return databaseHolder.database(forAccountId = accountId).userDao().observeById(userId)
    }

    // Account teardown must NOT run in viewModelScope: the callers pop the nav
    // entry right after invoking it, which clears this ViewModel and cancels
    // viewModelScope — the awaited network unregister at the head of the flow
    // would be cancelled mid-flight and take the whole sign-out (removeAccount,
    // cache deletion) down with it. Same main dispatcher as viewModelScope, but
    // process-lifetime so teardown always completes; every job here is bounded
    // (the unregister is timeout-capped, the rest is local work).
    private val teardownScope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)

    /**
     * The account's stored timezone (null = unset, shown as "UTC", web
     * parity) and whether it has loaded — the row waits for the read, so it
     * never flashes a wrong zone.
     */
    var timezone by mutableStateOf<String?>(null)
        private set
    var timezoneLoaded by mutableStateOf(false)
        private set

    fun loadTimezone(accountId: String) {
        viewModelScope.launch {
            runCatching { usersApi.timezone(accountId) }
                .onSuccess {
                    timezone = it
                    timezoneLoaded = true
                }
        }
    }

    /** An explicit pick: optimistic, reverted when the server refuses it. */
    fun pickTimezone(accountId: String, zone: String) {
        val previous = timezone
        timezone = zone
        viewModelScope.launch {
            runCatching { usersApi.setTimezone(accountId, zone, onlyIfUnset = false) }
                .onFailure { timezone = previous }
        }
    }

    var deletingAccount by mutableStateOf(false)
        private set
    var deleteAccountError by mutableStateOf<String?>(null)

    /**
     * Store policy (Play "Delete account" / App Store 5.1.1(v)): deletion must
     * be initiable in-app. Server-side deletion first; only on success tear
     * down the local account + cache (mirrors the remove() path).
     */
    fun deleteAccount(accountId: String, onDeleted: () -> Unit) {
        if (deletingAccount) return
        deletingAccount = true
        teardownScope.launch {
            try {
                usersApi.deleteAccount(accountId)
            } catch (e: Exception) {
                deleteAccountError = trpcErrorMessage(e, "")
                deletingAccount = false
                return@launch
            }
            // No push-token unregister here: deleting the user server-side
            // cascades their fcm_tokens rows away (and their installs).
            enetNodeManager.signOut(accountId, revoke = false, forget = true)
            // #EDE-114 (chat-store.json SIGN-OUT): the account's chat store goes with it.
            chatStores.signOut(accountId)
            composerDrafts.signOut(accountId)
            syncManager.signOut(accountId)
            auth.removeAccount(accountId)
            databaseHolder.deleteFiles(accountId)
            deletingAccount = false
            onDeleted()
        }
    }

    fun signOut(accountId: String) {
        // EXP-1275 (D8.5): signing out runs behind the blocking overlay.
        teardownScope.launch { Blocking.whileBlocking(FeedbackStates.BLOCKING_SIGN_OUT) {
            // Capture URL + token BEFORE removeAccount drops the row.
            val account = auth.accounts.value.firstOrNull { it.id == accountId }
            val instanceUrl = account?.instanceUrl
            val token = account?.token
            // Awaited before removeAccount drops the credentials the
            // unregister request authenticates with.
            pushTokenManager.unregisterToken(accountId)
            enetNodeManager.signOut(accountId, revoke = true)
            // Revoke the server session AFTER the unregister (which needs it
            // live) and BEFORE the token drops locally (REV2-15).
            if (instanceUrl != null && token != null) authApi.signOut(instanceUrl, token)
            // #EDE-114 (chat-store.json SIGN-OUT): a deliberate sign-out deletes the account's chat store.
            chatStores.signOut(accountId)
            composerDrafts.signOut(accountId)
            syncManager.signOut(accountId)
            auth.removeAccount(accountId)
            // Keep the server URL around so the user can hit Reauthenticate
            // without re-typing it — `setInstanceUrl` re-adds the entry with
            // a fresh `token == null` row.
            if (instanceUrl != null) auth.setInstanceUrl(instanceUrl)
        } }
    }

    // ---- EXP-1126: sign-in methods ------------------------------------------
    // Every call names the SCREEN's accountId: this screen can show an account
    // that is not the active one.

    var methods by mutableStateOf<SignInMethodsState>(SignInMethodsState.Loading)
        private set

    /** The provider whose link is being started (the row reads "Redirecting…"). */
    var linkingProvider by mutableStateOf<String?>(null)
        private set

    /** A link outcome or email change, raised once as a success toast. */
    var methodsNotice by mutableStateOf<String?>(null)

    /** FEED-79: the section's failed action (load, link, remove, email change), raised once as a toast. */
    var failure by mutableStateOf<FailedAction?>(null)

    /** A removal in flight (unlink or passkey); the pill spins in its dialog. */
    var removing by mutableStateOf(false)
        private set

    var changeEmail by mutableStateOf<ChangeEmailState?>(null)
        private set

    private var methodsAccountId: String? = null

    init {
        // The oauth-return deep link (MainActivity) finishes a link attempt;
        // the initial StateFlow value is not an outcome.
        viewModelScope.launch {
            auth.linkResult.drop(1).collect { result ->
                val id = methodsAccountId ?: return@collect
                if (result.accountId != null && result.accountId != id) return@collect
                linkingProvider = null
                val name = (methods as? SignInMethodsState.Ready)?.methods?.providers
                    ?.firstOrNull { it.id == result.providerId }?.name ?: result.providerId
                if (result.error != null) {
                    failure = FailedAction("link", name ?: "the sign-in method", result.error)
                } else {
                    methodsNotice = "$name is now linked."
                }
                loadMethods(id)
            }
        }
    }

    fun loadMethods(accountId: String) {
        methodsAccountId = accountId
        viewModelScope.launch {
            try {
                methods = SignInMethodsState.Ready(usersApi.signInMethods(accountId))
            } catch (e: Exception) {
                // Keep a loaded list on a failed refresh; a failed first load
                // draws nothing in the section. FEED-79: the list loads on its
                // own (on open, after a change), so no toast.
                if (methods !is SignInMethodsState.Ready) methods = SignInMethodsState.Error
            }
        }
    }

    /**
     * Link a provider: mint a ticket for this account's session, remember the
     * attempt, and hand the link-mode start URL to [open] (a Custom Tab). The
     * result comes back through the oauth-return deep link → [AuthRepository.linkResult].
     */
    fun startLink(accountId: String, providerId: String, open: (String) -> Unit) {
        if (linkingProvider != null) return
        val baseUrl = auth.accounts.value.firstOrNull { it.id == accountId }?.instanceUrl ?: return
        linkingProvider = providerId
        viewModelScope.launch {
            try {
                val ticket = usersApi.mintSignInLinkTicket(accountId, providerId)
                val challenge = auth.beginLinkAttempt(accountId, providerId)
                open(AuthWire.linkStartUrl(baseUrl, ticket.ticket, providerId, challenge))
            } catch (e: Exception) {
                val name = (methods as? SignInMethodsState.Ready)?.methods?.providers
                    ?.firstOrNull { it.id == providerId }?.name ?: providerId
                failure = FailedAction("link", name, trpcErrorMessage(e, "")) {
                    startLink(accountId, providerId, open)
                }
            } finally {
                // The Custom Tab owns the flow now; a user who closes it without
                // finishing must not be left with a stuck "Redirecting…" row.
                linkingProvider = null
            }
        }
    }

    fun unlink(accountId: String, providerId: String, onDone: () -> Unit) =
        remove(onDone, unlinkFailure(providerId)) {
            usersApi.unlinkSignInMethod(accountId, providerId)
            loadMethods(accountId)
        }

    fun deletePasskey(accountId: String, id: String, onDone: () -> Unit) =
        remove(onDone, "remove" to "the passkey") {
            usersApi.deletePasskey(accountId, id)
            loadMethods(accountId)
        }

    /** EXP-1554: an Add passkey ceremony in flight; the band's pill spins. */
    var addingPasskey by mutableStateOf(false)
        private set

    /**
     * EXP-1554 Add passkey (web `PasskeysSection` handleAdd): the creation
     * options for this account's session, the platform authenticator signs
     * them, the attestation goes back. Named as web names an Android device.
     * Every outcome but success is the failed action toast ([addPasskeyFailure]),
     * a cancellation too: Credential Manager also answers one when it never
     * showed a sheet (EXP-1637; web toasts it as well). Options for any rp but this instance are refused, the same
     * guard as the login path ([passkeyRpIdMatchesInstance]).
     */
    fun addPasskey(accountId: String, activity: Activity?) {
        if (addingPasskey) return
        val account = auth.accounts.value.firstOrNull { it.id == accountId }
        if (activity == null || account?.token == null) {
            failure = addPasskeyFailure(IllegalStateException(""))
            return
        }
        viewModelScope.launch { runGated(accountId, activity) { addPasskeyOnce(accountId, activity) } }
    }

    /** One Add passkey attempt; `true` = the fresh-session gate refused it. */
    private suspend fun addPasskeyOnce(accountId: String, activity: Activity): Boolean {
        val account = auth.accounts.value.firstOrNull { it.id == accountId }
        val token = account?.token ?: return false.also { failure = addPasskeyFailure(IllegalStateException("")) }
        val baseUrl = account.instanceUrl
        addingPasskey = true
        try {
            val options = authApi.passkeyRegistrationOptions(baseUrl, token, PASSKEY_NAME).getOrThrow()
            if (!passkeyRpMatchesInstance(baseUrl, options.requestJson)) {
                throw IllegalStateException("")
            }
            val result = CredentialManager.create(activity)
                .createCredential(activity, CreatePublicKeyCredentialRequest(options.requestJson))
            val responseJson = (result as? CreatePublicKeyCredentialResponse)?.registrationResponseJson
                ?: throw IllegalStateException("")
            authApi.verifyPasskeyRegistration(baseUrl, token, options.cookies, responseJson, PASSKEY_NAME).getOrThrow()
            loadMethods(accountId)
        } catch (e: CancellationException) {
            throw e
        } catch (e: SessionNotFreshException) {
            return true
        } catch (e: Exception) {
            Log.w("Passkey", "Add passkey failed: ${e.javaClass.simpleName}")
            failure = addPasskeyFailure(e)
        } finally {
            addingPasskey = false
        }
        return false
    }

    // ── #EXP-2143 follow-up: "Confirm it's you" (fixtures/step-up.json) ──────
    // A SESSION_NOT_FRESH refusal opens the step-up sheet over Settings; the
    // proof marks THIS session fresh (no sign-out, the bearer token stays) and
    // the refused action runs again by itself.

    var stepUp by mutableStateOf(StepUp.State())
        private set
    var stepUpEmail by mutableStateOf("")
        private set
    private var stepUpAccountId: String? = null
    private var stepUpPending: (suspend () -> Boolean)? = null

    private fun stepUpDispatch(event: StepUp.Event): StepUp.State {
        stepUp = StepUp.reduce(stepUp, event)
        return stepUp
    }

    /** Run a gated action; a refusal opens the sheet, a proof resumes it. */
    private suspend fun runGated(accountId: String, activity: Activity, action: suspend () -> Boolean) {
        if (!action()) {
            stepUpDispatch(StepUp.Event.Done)
            return
        }
        val account = auth.accounts.value.firstOrNull { it.id == accountId }
        var methods = emptyList<StepUp.Method>()
        if (!stepUp.retried && account?.token != null) {
            authApi.stepUpMethods(account.instanceUrl, account.token).onSuccess {
                methods = it.methods
                stepUpEmail = it.email
            }
        }
        val next = stepUpDispatch(StepUp.Event.Refused(StepUp.NOT_FRESH, methods))
        if (next.action == StepUp.Action.Failed) {
            stepUpPending = null
            failure = FailedAction("add", "the passkey", next.error ?: StepUp.NOT_FRESH_COPY)
            stepUpDispatch(StepUp.Event.Done)
            return
        }
        stepUpAccountId = accountId
        stepUpPending = { runGated(accountId, activity, action); false }
        if (next.method == StepUp.Method.Email) stepUpSendCode()
    }

    fun stepUpSendCode() {
        val account = auth.accounts.value.firstOrNull { it.id == stepUpAccountId } ?: return
        val token = account.token ?: return
        viewModelScope.launch {
            authApi.stepUpSendCode(account.instanceUrl, token).onFailure { e ->
                stepUpDispatch(StepUp.Event.Submit)
                stepUpDispatch(StepUp.Event.Rejected((e as? StepUpRefusedException)?.code ?: "INTERNAL"))
            }
        }
    }

    fun stepUpChoose(method: StepUp.Method) {
        val before = stepUp.method
        val next = stepUpDispatch(StepUp.Event.Choose(method))
        if (next.method == StepUp.Method.Email && before != StepUp.Method.Email) stepUpSendCode()
    }

    fun stepUpCancel() {
        stepUpPending = null
        stepUpDispatch(StepUp.Event.Cancel)
        stepUpDispatch(StepUp.Event.Done)
    }

    /** Prove it: the passkey ceremony, the mailed code or the password. */
    fun stepUpSubmit(secret: String, activity: Activity?) {
        val current = stepUp
        val method = current.method ?: return
        if (current.sheet != StepUp.Sheet.Open) return
        val account = auth.accounts.value.firstOrNull { it.id == stepUpAccountId } ?: return
        val token = account.token ?: return
        val baseUrl = account.instanceUrl
        stepUpDispatch(StepUp.Event.Submit)
        viewModelScope.launch {
            val proof: Result<Unit> = when (method) {
                StepUp.Method.Email -> authApi.stepUpVerifyCode(baseUrl, token, secret.trim())
                StepUp.Method.Password -> authApi.stepUpPassword(baseUrl, token, secret)
                StepUp.Method.Passkey -> stepUpPasskeyProof(baseUrl, token, activity)
            }
            proof.onSuccess {
                stepUpDispatch(StepUp.Event.Proved)
                val resume = stepUpPending
                stepUpPending = null
                resume?.invoke()
            }.onFailure { e ->
                stepUpDispatch(StepUp.Event.Rejected((e as? StepUpRefusedException)?.code ?: "INTERNAL"))
            }
        }
    }

    private suspend fun stepUpPasskeyProof(baseUrl: String, token: String, activity: Activity?): Result<Unit> {
        if (activity == null) return Result.failure(StepUpRefusedException("PASSKEY_FAILED"))
        val options = authApi.stepUpPasskeyOptions(baseUrl, token).getOrElse { return Result.failure(it) }
        if (!com.exponential.app.ui.auth.passkeyRpIdMatchesInstance(baseUrl, options.requestJson)) {
            return Result.failure(StepUpRefusedException("PASSKEY_FAILED"))
        }
        val responseJson = try {
            val credential = CredentialManager.create(activity).getCredential(
                activity,
                GetCredentialRequest(listOf(GetPublicKeyCredentialOption(options.requestJson))),
            ).credential
            (credential as? PublicKeyCredential)?.authenticationResponseJson
        } catch (e: CancellationException) {
            throw e
        } catch (e: GetCredentialCancellationException) {
            return Result.failure(StepUpRefusedException(StepUp.CANCELLED))
        } catch (e: Exception) {
            null
        } ?: return Result.failure(StepUpRefusedException("PASSKEY_FAILED"))
        return authApi.stepUpPasskey(baseUrl, token, options.cookies, responseJson)
    }

    /** Web parity: the password row is "removed", a provider "unlinked". */
    private fun unlinkFailure(providerId: String): Pair<String, String> {
        val provider = (methods as? SignInMethodsState.Ready)?.methods?.providers?.firstOrNull { it.id == providerId }
        return if (provider?.kind == "password") "remove" to "the password" else "unlink" to (provider?.name ?: providerId)
    }

    // A refusal (PRECONDITION_FAILED: the last way in) carries the server's
    // own message: the toast's description (FEED-79); the dialog closes.
    private fun remove(onDone: () -> Unit, failed: Pair<String, String>, call: suspend () -> Unit) {
        if (removing) return
        removing = true
        viewModelScope.launch {
            try {
                call()
                onDone()
            } catch (e: Exception) {
                failure = FailedAction(failed.first, failed.second, trpcErrorMessage(e, ""))
                onDone()
            } finally {
                removing = false
            }
        }
    }

    fun openChangeEmail() {
        changeEmail = ChangeEmailState()
    }

    fun dismissChangeEmail() {
        changeEmail = null
    }

    /** Step 1: mail a code to the new address (also "Resend code"). */
    fun sendEmailChangeCode(accountId: String, newEmail: String) {
        val state = changeEmail ?: return
        if (state.sending || state.verifying) return
        val email = newEmail.trim()
        val current = (methods as? SignInMethodsState.Ready)?.methods?.email
            ?: auth.accounts.value.firstOrNull { it.id == accountId }?.userEmail
        if (current != null && email.equals(current, ignoreCase = true)) {
            changeEmail = state.copy(error = "That is already your email.")
            return
        }
        val account = auth.accounts.value.firstOrNull { it.id == accountId } ?: return
        val token = account.token ?: return
        changeEmail = state.copy(sending = true, error = null)
        viewModelScope.launch {
            val result = authApi.requestEmailChange(account.instanceUrl, token, email)
            val latest = changeEmail ?: return@launch
            changeEmail = result.fold(
                onSuccess = { latest.copy(step = ChangeEmailStep.Code, newEmail = email, sending = false, error = null) },
                onFailure = { failed ->
                    // A refused address stays under its field; a call that never
                    // reached the server is a toast (FEED-79).
                    val message = failed.message
                    if (isTransportFailure(message)) {
                        failure = FailedAction("send", "the code", message) { sendEmailChangeCode(accountId, email) }
                        latest.copy(sending = false)
                    } else {
                        latest.copy(sending = false, error = message ?: "Couldn't send the code.")
                    }
                },
            )
        }
    }

    /** Step 2: redeem the code, then re-read the session for the new identity. */
    fun confirmEmailChange(accountId: String, code: String) {
        val state = changeEmail ?: return
        if (state.sending || state.verifying) return
        val account = auth.accounts.value.firstOrNull { it.id == accountId } ?: return
        val token = account.token ?: return
        changeEmail = state.copy(verifying = true, error = null)
        viewModelScope.launch {
            val result = authApi.changeEmail(account.instanceUrl, token, state.newEmail, code.trim())
            if (result.isFailure) {
                val message = result.exceptionOrNull()?.message
                if (isTransportFailure(message)) {
                    changeEmail = changeEmail?.copy(verifying = false)
                    failure = FailedAction("change", "the email", message)
                } else {
                    changeEmail = changeEmail?.copy(verifying = false, error = message ?: "Couldn't change the email.")
                }
                return@launch
            }
            val info = authApi.fetchSession(accountId)
            auth.updateIdentity(accountId, info?.email ?: state.newEmail, info?.name)
            changeEmail = null
            methodsNotice = "Your email is now ${info?.email ?: state.newEmail}."
            loadMethods(accountId)
        }
    }

    /** [AuthApi]'s email-change calls answer a transport failure with these. */
    private fun isTransportFailure(message: String?): Boolean =
        isTransportMessage(message) || message == "Network error"

    /** "Use a different email": back to the address step. */
    fun backToEmailAddress() {
        changeEmail = changeEmail?.copy(step = ChangeEmailStep.Address, error = null)
    }

    fun reauthenticate(instanceUrl: String) {
        auth.setInstanceUrl(instanceUrl)
    }

    fun remove(accountId: String) {
        teardownScope.launch {
            // Capture URL + token BEFORE removeAccount drops the row.
            val account = auth.accounts.value.firstOrNull { it.id == accountId }
            val instanceUrl = account?.instanceUrl
            val token = account?.token
            pushTokenManager.unregisterToken(accountId)
            enetNodeManager.signOut(accountId, revoke = true)
            // Revoke the server session AFTER the unregister (which needs it
            // live) and BEFORE the token drops locally (REV2-15).
            if (instanceUrl != null && token != null) authApi.signOut(instanceUrl, token)
            chatStores.signOut(accountId)
            composerDrafts.signOut(accountId)
            syncManager.signOut(accountId)
            auth.removeAccount(accountId)
            databaseHolder.deleteFiles(accountId)
        }
    }
}

/** EXP-1126: the sign-in methods load. */
sealed interface SignInMethodsState {
    data object Loading : SignInMethodsState
    data class Ready(val methods: SignInMethodsDto) : SignInMethodsState
    /** A failed first load: the section stays empty (the toast says why). */
    data object Error : SignInMethodsState
}

enum class ChangeEmailStep { Address, Code }

/** The change-email sheet's state machine (web `ChangeEmailDialog` twin). */
data class ChangeEmailState(
    val step: ChangeEmailStep = ChangeEmailStep.Address,
    val newEmail: String = "",
    val sending: Boolean = false,
    val verifying: Boolean = false,
    val error: String? = null,
)

// iOS-parity server detail: glass-grouped sections over the shared
// AppBackground, mirroring SettingsScreen's grouped-card row pattern.
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ServerDetailScreen(
    accountId: String,
    onBack: () -> Unit,
    /** NEW-67: Settings → Personal → Voice (`voice.json`). */
    onOpenVoice: () -> Unit = {},
    viewModel: ServerDetailViewModel = hiltViewModel(),
) {
    PinnedScaffold(
        topBar = {
            PageHeader(
                title = "Account",
                onBack = onBack,
                modifier = Modifier.statusBarsPadding(),
            )
        },
    ) { padding ->
        Column(
            modifier = Modifier
                .padding(padding)
                .fillMaxSize()
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 16.dp, vertical = 8.dp)
                .pageEnd(),
        ) {
            ServerDetailBody(accountId = accountId, onLeave = onBack, viewModel = viewModel)
        }
    }
}

/**
 * #EXP-2549: the Account page's content without its top bar or scroll — the
 * page itself, and what the settings search draws in filter mode. [onLeave]
 * = the account went (signed out, removed, deleted).
 */
@Composable
fun ServerDetailBody(
    accountId: String,
    onLeave: () -> Unit,
    viewModel: ServerDetailViewModel = hiltViewModel(),
) {
    val onBack = onLeave
    val accounts by viewModel.accounts.collectAsStateWithLifecycle()
    val account = accounts.firstOrNull { it.id == accountId }
    // EXP-311: the synced users row carries the profile image for the avatar.
    val user by remember(accountId) { viewModel.userFor(accountId) }
        .collectAsStateWithLifecycle(initialValue = null)
    var showRemoveConfirm by remember { mutableStateOf(false) }
    var showDeleteAccountConfirm by remember { mutableStateOf(false) }

    run {
        Column(
            modifier = Modifier.fillMaxWidth(),
            verticalArrangement = settingsBodyArrangement(20.dp),
        ) {
            com.exponential.app.ui.components.SettingsPageLead()
            // Signed in: the ACCOUNT identity (avatar + "Firstname Lastname" +
            // email, EXP-311), web's account header: on the page, on no card
            // (EXP-1676). Signed out the server block stays, so the row remains
            // identifiable.
            if (account != null && account.token != null && !account.userEmail.isNullOrBlank()) {
                // #EXP-2549: the identity reads as the Name + Email rows.
                val identity = account.userName?.takeIf { it.isNotBlank() } ?: user?.name.orEmpty()
                SettingsBand { SettingsFilterRow("Name", "$identity Email ${account.userEmail}") {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(12.dp),
                    modifier = Modifier.fillMaxWidth().padding(vertical = 4.dp),
                ) {
                    // Prefer the login-time name, then the synced users row
                    // (accounts persisted before the name was captured);
                    // name-less accounts (Apple sign-in) fall back to the
                    // email for the title/initials (EXP-331 iOS parity).
                    val name = account.userName?.takeIf { it.isNotBlank() }
                        ?: user?.name?.takeIf { it.isNotBlank() }
                        ?: account.userEmail.orEmpty()
                    UserAvatar(user = user, nameOrEmail = name, size = 48.dp, userId = account.userId)
                    Column(modifier = Modifier.weight(1f)) {
                        Text(
                            name,
                            style = MaterialTheme.typography.titleMedium.copy(letterSpacing = 0.sp),
                            color = MaterialTheme.colorScheme.onSurface,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                        val email = account.userEmail
                        if (!email.isNullOrBlank() && email != name) {
                            Text(
                                email,
                                style = MaterialTheme.typography.bodyMedium,
                                color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
                    }
                }
                } }
            } else {
                SettingsBand(Modifier.fillMaxWidth().glassGroup().padding(vertical = 4.dp)) {
                    if (!settingsRowShown(account?.displayName.orEmpty(), if (account?.token == null) "Signed out" else "Signed in")) return@SettingsBand
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(horizontal = 16.dp, vertical = 12.dp),
                    ) {
                        Icon(
                            ExpIcons.settingsServers,
                            contentDescription = null,
                            modifier = Modifier.size(22.dp),
                            tint = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
                        )
                        Spacer(Modifier.width(12.dp))
                        Column(modifier = Modifier.weight(1f)) {
                            Text(
                                account?.displayName.orEmpty(),
                                style = MaterialTheme.typography.bodyMedium,
                                color = MaterialTheme.colorScheme.onSurface,
                            )
                            Text(
                                if (account?.token == null) "Signed out" else "Signed in",
                                style = MaterialTheme.typography.labelSmall,
                                color = if (account?.token == null) {
                                    MaterialTheme.colorScheme.tertiary
                                } else {
                                    MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary)
                                },
                            )
                        }
                    }
                }
            }

            // Pinned ×4: Timezone right under the identity card, a picker row.
            if (account?.token != null) {
                LaunchedEffect(accountId, account.token) { viewModel.loadTimezone(accountId) }
                if (viewModel.timezoneLoaded) {
                    val current = viewModel.timezone ?: "UTC"
                    val zones = remember(current) { timezoneOptions(current) }
                    SettingsBand(Modifier.fillMaxWidth().glassGroup()) {
                        PickerRow(
                            label = "Timezone",
                            value = current,
                            options = zones,
                            selected = current,
                            optionLabel = { it },
                            onSelect = { viewModel.pickTimezone(accountId, it) },
                        )
                    }
                }
            }

            // S-3: Voice left Personal: its block lives on the Assistant page
            // (agent-settings.json `assistant`).

            // EXP-1126: how this account signs in — only with a live session;
            // the ACTIVE account's is Settings › Security (#EXP-2109).
            val defaultAccountId by viewModel.defaultAccountId.collectAsStateWithLifecycle()
            if (account?.token != null && account.id != defaultAccountId) {
                LaunchedEffect(accountId, account.token) { viewModel.loadMethods(accountId) }
                SignInMethodsSection(accountId = accountId, viewModel = viewModel)
            }

            // #EXP-2976: hidden until every client can show it (appearance.json `available`).
            if (Appearance.AVAILABLE) AppearanceRow()

            // #LOGS-2: web's Account › Privacy, per device (not per account).
            val sendDiagnostics by Observability.sendDiagnostics.collectAsStateWithLifecycle()
            PrivacySection(sendDiagnostics, Observability::setSendDiagnostics)

            // Actions card.
            SettingsBand(Modifier.fillMaxWidth().glassGroup().padding(vertical = 4.dp)) {
                if (account?.token != null) {
                    ActionRow(
                        icon = ExpIcons.navSignOut,
                        title = "Sign out",
                        onClick = {
                            viewModel.signOut(accountId)
                            onBack()
                        },
                    )
                } else {
                    val url = account?.instanceUrl
                    ActionRow(
                        icon = ExpIcons.uiSignIn,
                        title = "Reauthenticate",
                        enabled = url != null,
                        onClick = {
                            if (url != null) {
                                viewModel.reauthenticate(url)
                                onBack()
                            }
                        },
                    )
                }
                // The bundled cloud can never be removed — "Remove server" is a
                // custom-server affordance only (iOS parity, EXP-331).
                if (account?.isCloud != true) {
                    ActionRow(
                        icon = ExpIcons.uiDelete,
                        title = "Remove server",
                        tint = MaterialTheme.colorScheme.error,
                        onClick = { showRemoveConfirm = true },
                    )
                }
            }

            // EXP-1554: web's Danger zone, THE destructive button trailing.
            // Store policy (Play "Delete account" / App Store 5.1.1(v)):
            // account deletion must be initiable in-app.
            if (account?.token != null) {
                DangerZoneSection(
                    description = "Permanently delete your account and every team where nobody else has joined.",
                    label = "Delete account",
                    onClick = { showDeleteAccountConfirm = true },
                    enabled = !viewModel.deletingAccount,
                    loading = viewModel.deletingAccount,
                    buttonModifier = Modifier.testTag("account-delete"),
                )
            }
        }
    }

    if (showDeleteAccountConfirm) {
        PromptAlert(
            prompt = Prompts.DeleteAccount.prompt(account?.displayName ?: "this server"),
            onDismiss = { showDeleteAccountConfirm = false },
            handlers = mapOf(
                "delete" to {
                    showDeleteAccountConfirm = false
                    viewModel.deleteAccount(accountId) { onBack() }
                },
            ),
        )
    }

    // EXP-1031 / FEED-79: a failed delete is an error toast, consumed at once.
    FailedActionToast(viewModel.deleteAccountError, "delete", "the account", onShown = { viewModel.deleteAccountError = null })

    if (showRemoveConfirm) {
        PromptAlert(
            prompt = Prompts.RemoveServer.prompt(account?.displayName ?: "this server"),
            onDismiss = { showRemoveConfirm = false },
            handlers = mapOf(
                "remove" to {
                    showRemoveConfirm = false
                    viewModel.remove(accountId)
                    onBack()
                },
            ),
        )
    }
}

/** #EXP-2976: Light / Dark / System, for this phone. */
@Composable
internal fun AppearanceRow() {
    val activity = LocalActivity.current ?: return
    SettingsBand(Modifier.fillMaxWidth()) {
        Column(Modifier.fillMaxWidth().glassGroup()) {
            Picker(
                items = Appearance.entries.map { PickerItem(value = it.value, label = it.label) },
                mode = PickerMode.Single,
                value = setOf(AppMode.choice.value),
                onChange = { picked -> picked.firstOrNull()?.let { AppMode.choose(activity, Appearance.parse(it)) } },
                title = Appearance.LABEL,
            ) { open ->
                PickerValueRow(
                    label = Appearance.LABEL,
                    value = AppMode.choice.label,
                    onClick = open,
                    modifier = Modifier.testTag(Appearance.ROW_TAG),
                )
            }
        }
    }
}

/** #LOGS-2: Account › Privacy, the device's "Send diagnostics" toggle. */
@Composable
internal fun PrivacySection(sendDiagnostics: Boolean, onSendDiagnosticsChange: (Boolean) -> Unit) {
    SettingsBand(Modifier.fillMaxWidth()) {
        SectionHeader("Privacy")
        Column(Modifier.fillMaxWidth().glassGroup()) {
            SwitchRow(
                title = "Send diagnostics",
                checked = sendDiagnostics,
                onCheckedChange = onSendDiagnosticsChange,
                modifier = Modifier.testTag("send-diagnostics"),
            )
        }
    }
}

// One tappable action row inside a glass section: leading icon + title (iOS
// settingsRow, same pattern as SettingsScreen).
@Composable
private fun ActionRow(
    icon: ImageVector,
    title: String,
    enabled: Boolean = true,
    tint: Color? = null,
    onClick: () -> Unit,
) {
    if (!settingsRowShown(title)) return
    Row(
        verticalAlignment = Alignment.CenterVertically,
        modifier = Modifier
            .fillMaxWidth()
            .clickable(enabled = enabled, onClick = onClick)
            .padding(horizontal = 16.dp, vertical = 12.dp),
    ) {
        Icon(
            icon,
            contentDescription = null,
            modifier = Modifier.size(22.dp),
            tint = tint ?: MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
        )
        Spacer(Modifier.width(12.dp))
        Text(
            title,
            style = MaterialTheme.typography.bodyMedium,
            color = tint ?: MaterialTheme.colorScheme.onSurface,
        )
    }
}


/** Every IANA zone the runtime knows, sorted; a stored zone it lacks still lists. */
internal fun timezoneOptions(current: String): List<String> {
    val zones = java.time.ZoneId.getAvailableZoneIds()
        .filter { '/' in it || it == "UTC" }
        .sorted()
    return if (current in zones) zones else listOf(current) + zones
}
