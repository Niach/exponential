package com.exponential.app.ui.settings

import android.app.Activity
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.credentials.CredentialManager
import androidx.credentials.GetCredentialRequest
import androidx.credentials.GetPublicKeyCredentialOption
import androidx.credentials.PublicKeyCredential
import androidx.credentials.exceptions.GetCredentialCancellationException
import com.exponential.app.data.api.AuthApi
import com.exponential.app.data.api.StepUpRefusedException
import com.exponential.app.data.auth.AuthRepository
import com.exponential.app.domain.StepUp
import com.exponential.app.ui.auth.findActivity
import com.exponential.app.ui.auth.passkeyRpIdMatchesInstance
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

/**
 * #EXP-2143 follow-up: "Confirm it's you" (fixtures/step-up.json; web
 * `useStepUp`, iOS `StepUpModel`). [run] wraps an action behind the
 * fresh-session gate: a refusal opens [StepUpHost]'s sheet over the screen,
 * the proof marks THIS session fresh (no sign-out, the bearer token stays)
 * and the refused action runs again by itself.
 */
class StepUpController(
    private val auth: AuthRepository,
    private val authApi: AuthApi,
    private val scope: CoroutineScope,
) {
    var state by mutableStateOf(StepUp.State())
        private set
    var email by mutableStateOf("")
        private set
    private var accountId: String? = null
    private var pending: (suspend () -> Unit)? = null

    /** An action is on its way, up to its outcome or the open sheet: a second
     *  press runs nothing. */
    var busy by mutableStateOf(false)
        private set

    /** Bumped by [cancel]: what ran before it opens no sheet any more. */
    private var generation = 0

    private fun dispatch(event: StepUp.Event): StepUp.State {
        state = StepUp.reduce(state, event)
        return state
    }

    /**
     * Run a gated action for [accountId]; [action] answers `true` when the
     * gate refused it, else it handled its own outcome. Nothing to prove it
     * with = [onFailed] with the sentence to show.
     */
    suspend fun run(accountId: String, onFailed: (String) -> Unit, action: suspend () -> Boolean) {
        if (busy) return
        val mine = generation
        busy = true
        try {
            attempt(mine, accountId, onFailed, action)
        } finally {
            if (mine == generation) busy = false
        }
    }

    private suspend fun attempt(mine: Int, accountId: String, onFailed: (String) -> Unit, action: suspend () -> Boolean) {
        val refused = action()
        if (mine != generation) return
        if (!refused) {
            dispatch(StepUp.Event.Done)
            return
        }
        val account = auth.accounts.value.firstOrNull { it.id == accountId }
        var methods = emptyList<StepUp.Method>()
        if (!state.retried && account?.token != null) {
            authApi.stepUpMethods(account.instanceUrl, account.token).onSuccess {
                methods = it.methods
                email = it.email
            }
        }
        if (mine != generation) return
        val next = dispatch(StepUp.Event.Refused(StepUp.NOT_FRESH, methods))
        if (next.action == StepUp.Action.Failed) {
            pending = null
            onFailed(next.error ?: StepUp.NOT_FRESH_COPY)
            dispatch(StepUp.Event.Done)
            return
        }
        this.accountId = accountId
        pending = { run(accountId, onFailed, action) }
        if (next.method == StepUp.Method.Email) sendCode()
    }

    fun sendCode() {
        val account = auth.accounts.value.firstOrNull { it.id == accountId } ?: return
        val token = account.token ?: return
        scope.launch {
            authApi.stepUpSendCode(account.instanceUrl, token).onFailure { e ->
                dispatch(StepUp.Event.Submit)
                dispatch(rejection(e))
            }
        }
    }

    fun choose(method: StepUp.Method) {
        val before = state.method
        val next = dispatch(StepUp.Event.Choose(method))
        if (next.method == StepUp.Method.Email && before != StepUp.Method.Email) sendCode()
    }

    /** The sheet, or the screen that asked, was closed: the action is dropped. */
    fun cancel() {
        generation++
        busy = false
        pending = null
        dispatch(StepUp.Event.Cancel)
        dispatch(StepUp.Event.Done)
    }

    /** Prove it: the passkey ceremony, the mailed code or the password. */
    fun submit(secret: String, activity: Activity?) {
        val current = state
        val method = current.method ?: return
        if (current.sheet != StepUp.Sheet.Open) return
        val account = auth.accounts.value.firstOrNull { it.id == accountId } ?: return
        val token = account.token ?: return
        val baseUrl = account.instanceUrl
        dispatch(StepUp.Event.Submit)
        scope.launch {
            val proof: Result<Unit> = when (method) {
                StepUp.Method.Email -> authApi.stepUpVerifyCode(baseUrl, token, secret.trim())
                StepUp.Method.Password -> authApi.stepUpPassword(baseUrl, token, secret)
                StepUp.Method.Passkey -> passkeyProof(baseUrl, token, activity)
            }
            proof.onSuccess {
                dispatch(StepUp.Event.Proved)
                val resume = pending
                pending = null
                resume?.invoke()
            }.onFailure { e -> dispatch(rejection(e)) }
        }
    }

    private fun rejection(e: Throwable): StepUp.Event {
        val refused = e as? StepUpRefusedException
        return StepUp.Event.Rejected(refused?.code ?: "INTERNAL", refused?.serverMessage)
    }

    private suspend fun passkeyProof(baseUrl: String, token: String, activity: Activity?): Result<Unit> {
        if (activity == null) return Result.failure(StepUpRefusedException("PASSKEY_FAILED"))
        val options = authApi.stepUpPasskeyOptions(baseUrl, token).getOrElse { return Result.failure(it) }
        if (!passkeyRpIdMatchesInstance(baseUrl, options.requestJson)) {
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
}

/** The sheet of [stepUp] while it is open; compose it after the screen's own sheets. */
@Composable
internal fun StepUpHost(stepUp: StepUpController) {
    val context = LocalContext.current
    if (stepUp.state.sheet == StepUp.Sheet.Closed) return
    StepUpSheet(
        state = stepUp.state,
        email = stepUp.email,
        onChoose = stepUp::choose,
        onSubmit = { stepUp.submit(it, context.findActivity()) },
        onResend = stepUp::sendCode,
        onDismiss = stepUp::cancel,
    )
}
