package com.exponential.app.data.api

import com.exponential.app.data.auth.AccountDeduplicator
import com.exponential.app.data.auth.AuthRepository
import com.exponential.app.data.auth.ServerAccount
import com.exponential.app.data.auth.SessionInvalidator
import io.ktor.client.HttpClient
import io.ktor.client.call.body
import io.ktor.client.request.get
import io.ktor.client.request.header
import io.ktor.client.request.parameter
import io.ktor.client.request.post
import io.ktor.client.request.setBody
import io.ktor.client.statement.bodyAsText
import io.ktor.http.ContentType
import io.ktor.http.contentType
import io.ktor.http.isSuccess
import javax.inject.Inject
import javax.inject.Singleton
import kotlinx.coroutines.delay
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import com.exponential.app.domain.StepUp

@Serializable
data class SignInRequest(val email: String, val password: String)

@Serializable
data class SignInResponse(val token: String? = null, val user: AuthUser? = null)

// EXP-857 one-time code login (Better Auth email-otp plugin). `type` is the
// plugin's own discriminator — "sign-in" mails a login code.
@Serializable
data class EmailOtpSendRequest(val email: String, val type: String = "sign-in")

// EXP-857 passkey verify answer: the token sits one level down, under `session`.
@Serializable
data class PasskeySession(val token: String? = null)

@Serializable
data class PasskeyVerifyResponse(val session: PasskeySession? = null, val user: AuthUser? = null)

@Serializable
data class AuthUser(
    val id: String,
    val email: String,
    val name: String? = null,
    val isAdmin: Boolean = false,
)

data class SessionInfo(
    val email: String,
    val userId: String,
    val name: String? = null,
    val isAdmin: Boolean,
    val onboardingCompletedAt: String? = null,
)

// EXP-1126: Better Auth email-otp's change-email pair.
@Serializable
data class RequestEmailChangeBody(val newEmail: String)

@Serializable
data class ChangeEmailBody(val newEmail: String, val otp: String)

@Serializable
data class DeviceApproveBody(val userCode: String)

/**
 * EXP-1169: how approving a CLI device code ended. [Refused.error] is Better
 * Auth's RFC 8628 `error` field (`expired_token`, `invalid_request`, ...),
 * null when the body carried none.
 */
sealed interface DeviceApproval {
    data object Approved : DeviceApproval
    data object AlreadyUsed : DeviceApproval
    data class Refused(val error: String?) : DeviceApproval
}

@Serializable
data class OauthExchangeRequest(
    val code: String,
    @SerialName("code_verifier") val codeVerifier: String,
)

@Serializable
data class OauthExchangeResponse(val token: String? = null)

sealed interface SignInResult {
    data class Success(val token: String, val email: String) : SignInResult
    data class Failure(val message: String) : SignInResult

    /**
     * EXP-1026: the one-time code belongs to an address with no account and no
     * name was sent — ask for it, then resubmit the SAME (unconsumed) code.
     */
    data object NameRequired : SignInResult
}

@Singleton
class AuthApi @Inject constructor(
    private val client: HttpClient,
    private val auth: AuthRepository,
    private val json: Json,
    private val sessionInvalidator: SessionInvalidator,
    private val accountDeduplicator: AccountDeduplicator,
) {
    suspend fun signInWithPassword(instanceUrl: String, email: String, password: String): SignInResult {
        val baseUrl = instanceUrl

        return try {
            val response = client.post("$baseUrl/api/auth/sign-in/email") {
                contentType(ContentType.Application.Json)
                // Better Auth's CSRF check 403s POSTs without an Origin header
                // (MISSING_OR_NULL_ORIGIN); send the instance's own origin like
                // a same-origin browser request would.
                header("Origin", baseUrl.trimEnd('/'))
                setBody(SignInRequest(email = email, password = password))
            }
            if (!response.status.isSuccess()) {
                // Rendered verbatim on the login screen — show Better Auth's
                // `message` field, never the raw response body (EXP-219).
                val message = authErrorMessage(response.bodyAsText())
                return SignInResult.Failure(message ?: "Sign-in failed (HTTP ${response.status.value})")
            }

            // Better Auth's email sign-in returns either { token, user } when bearer
            // plugin is enabled, or { user } with a Set-Cookie header. Try both.
            // Decode from text: proxies/dev servers may drop Content-Type, which
            // makes ktor's typed body() throw NoTransformationFoundException.
            val parsed: SignInResponse = json.decodeFromString(response.bodyAsText())
            if (parsed.token != null && parsed.user != null) {
                return if (completeLogin(baseUrl, parsed.token, parsed.user.id, parsed.user.email, parsed.user.isAdmin)) {
                    SignInResult.Success(parsed.token, parsed.user.email)
                } else {
                    SignInResult.Failure("Couldn't verify your account. Please try again.")
                }
            }

            // Fallback: read raw set-cookie value `better-auth.session_token=<token>`.
            val token = sessionTokenCookie(response.headers.getAll("set-cookie").orEmpty())

            if (token != null) {
                val resolvedEmail = parsed.user?.email ?: email
                if (completeLogin(baseUrl, token, parsed.user?.id, resolvedEmail, parsed.user?.isAdmin == true)) {
                    SignInResult.Success(token, resolvedEmail)
                } else {
                    SignInResult.Failure("Couldn't verify your account. Please try again.")
                }
            } else {
                SignInResult.Failure("Sign-in succeeded but no session token returned")
            }
        } catch (e: Exception) {
            SignInResult.Failure(trpcErrorMessage(e, "Network error"))
        }
    }

    /**
     * EXP-857 step 1 of the one-time code login: ask the server to mail a
     * one-time code. The server answers 200 even for an unknown address (it
     * never leaks account existence), so a success here only means "sent if it
     * could be". Failure carries the server's own `message` — it is rendered on
     * the login screen.
     */
    suspend fun sendSignInCode(instanceUrl: String, email: String): Result<Unit> {
        val baseUrl = instanceUrl
        return try {
            val response = client.post("$baseUrl/api/auth/email-otp/send-verification-otp") {
                contentType(ContentType.Application.Json)
                // Better Auth CSRF, exactly like signInWithPassword.
                header("Origin", baseUrl.trimEnd('/'))
                setBody(EmailOtpSendRequest(email = email))
            }
            if (!response.status.isSuccess()) {
                val text = response.bodyAsText()
                val message = AuthWire.sendCodeErrorMessage(
                    status = response.status.value,
                    message = authErrorMessage(text),
                )
                return Result.failure(SendCodeRefusedException(message, authErrorCode(text)))
            }
            Result.success(Unit)
        } catch (e: Exception) {
            Result.failure(IllegalStateException(trpcErrorMessage(e, "Network error")))
        }
    }

    /**
     * EXP-857 step 2: redeem the mailed code. Same `{ token, user }` /
     * Set-Cookie answer shape as [signInWithPassword], so the token extraction
     * and [completeLogin] hand-off are identical; only the error copy differs
     * (the code-specific wording in [AuthWire.otpErrorMessage]).
     */
    suspend fun signInWithEmailCode(
        instanceUrl: String,
        email: String,
        code: String,
        name: String? = null,
    ): SignInResult {
        val baseUrl = instanceUrl

        return try {
            val response = client.post("$baseUrl/api/auth/sign-in/email-otp") {
                contentType(ContentType.Application.Json)
                header("Origin", baseUrl.trimEnd('/'))
                // EXP-1026: an unknown address without `name` answers
                // NAME_REQUIRED instead of creating a nameless account.
                header(EmailCodeSignUp.ASK_NAME_HEADER, EmailCodeSignUp.ASK_NAME_VALUE)
                setBody(EmailCodeSignUp.requestBody(email = email, otp = code, name = name))
            }
            if (!response.status.isSuccess()) {
                val body = response.bodyAsText()
                if (EmailCodeSignUp.isNameRequired(response.status.value, authErrorCode(body))) {
                    return SignInResult.NameRequired
                }
                return SignInResult.Failure(
                    AuthWire.otpErrorMessage(authErrorCode(body), authErrorMessage(body)),
                )
            }

            val parsed: SignInResponse = json.decodeFromString(response.bodyAsText())
            val token = parsed.token ?: sessionTokenCookie(response.headers.getAll("set-cookie").orEmpty())
                ?: return SignInResult.Failure("Sign-in succeeded but no session token returned")
            val resolvedEmail = parsed.user?.email ?: email
            if (completeLogin(baseUrl, token, parsed.user?.id, resolvedEmail, parsed.user?.isAdmin == true)) {
                SignInResult.Success(token, resolvedEmail)
            } else {
                SignInResult.Failure("Couldn't verify your account. Please try again.")
            }
        } catch (e: Exception) {
            SignInResult.Failure(trpcErrorMessage(e, "Network error"))
        }
    }

    /**
     * EXP-857 passkey login, step 1: the WebAuthn request options, served
     * verbatim for CredentialManager plus the Set-Cookie pairs that carry the
     * signed challenge. The client's cookie jar is disabled, so those pairs are
     * replayed by hand on [verifyPasskeyAuthentication] — without them the
     * server answers CHALLENGE_NOT_FOUND.
     */
    suspend fun passkeyAuthenticationOptions(instanceUrl: String): Result<PasskeyOptions> {
        val baseUrl = instanceUrl
        return try {
            val response = client.get("$baseUrl/api/auth/passkey/generate-authenticate-options")
            if (!response.status.isSuccess()) {
                val message = authErrorMessage(response.bodyAsText())
                    ?: "Couldn't start the passkey login (HTTP ${response.status.value})"
                return Result.failure(IllegalStateException(message))
            }
            Result.success(
                PasskeyOptions(
                    requestJson = response.bodyAsText(),
                    cookies = AuthWire.setCookiePairs(response.headers.getAll("set-cookie").orEmpty()),
                ),
            )
        } catch (e: Exception) {
            Result.failure(IllegalStateException(trpcErrorMessage(e, "Network error")))
        }
    }

    /**
     * EXP-857 passkey login, step 2: post the assertion CredentialManager
     * produced. The answer is `{ session: { token }, user }`; the bearer plugin
     * also mirrors the token into a `set-auth-token` header, and the cookie
     * fallback of the password path still applies.
     */
    suspend fun verifyPasskeyAuthentication(
        instanceUrl: String,
        cookies: List<String>,
        responseJson: String,
    ): SignInResult {
        val baseUrl = instanceUrl
        return try {
            val response = client.post("$baseUrl/api/auth/passkey/verify-authentication") {
                contentType(ContentType.Application.Json)
                header("Origin", baseUrl.trimEnd('/'))
                if (cookies.isNotEmpty()) header("Cookie", AuthWire.cookieHeader(cookies))
                setBody(AuthWire.passkeyVerifyBody(json, responseJson))
            }
            if (!response.status.isSuccess()) {
                val message = authErrorMessage(response.bodyAsText())
                return SignInResult.Failure(message ?: "Passkey login failed (HTTP ${response.status.value})")
            }
            val parsed: PasskeyVerifyResponse = json.decodeFromString(response.bodyAsText())
            val token = parsed.session?.token
                ?: response.headers["set-auth-token"]?.takeIf { it.isNotBlank() }
                ?: sessionTokenCookie(response.headers.getAll("set-cookie").orEmpty())
                ?: return SignInResult.Failure("Passkey login succeeded but no session token returned")
            val resolvedEmail = parsed.user?.email
            if (completeLogin(baseUrl, token, parsed.user?.id, resolvedEmail, parsed.user?.isAdmin == true)) {
                SignInResult.Success(token, resolvedEmail ?: "")
            } else {
                SignInResult.Failure("Couldn't verify your account. Please try again.")
            }
        } catch (e: Exception) {
            SignInResult.Failure(trpcErrorMessage(e, "Network error"))
        }
    }

    /**
     * EXP-1554 Add passkey, step 1 (web `authClient.passkey.addPasskey`): the
     * WebAuthn creation options for the signed-in [token]'s user, plus the
     * Set-Cookie pairs carrying the signed challenge (replayed by hand on
     * [verifyPasskeyRegistration], as on the login path). The server refuses
     * a session older than a day (SESSION_NOT_FRESH): the message says so.
     */
    suspend fun passkeyRegistrationOptions(instanceUrl: String, token: String, name: String): Result<PasskeyOptions> {
        val baseUrl = instanceUrl
        return try {
            val response = client.get("$baseUrl/api/auth/passkey/generate-register-options") {
                header("Authorization", "Bearer $token")
                parameter("name", name)
            }
            if (!response.status.isSuccess()) {
                val body = response.bodyAsText()
                if (authErrorCode(body) == StepUp.NOT_FRESH) return Result.failure(SessionNotFreshException())
                val message = AuthWire.passkeyRegisterErrorMessage(authErrorCode(body), authErrorMessage(body))
                    ?: "Couldn't start adding the passkey (HTTP ${response.status.value})"
                return Result.failure(IllegalStateException(message))
            }
            Result.success(
                PasskeyOptions(
                    requestJson = response.bodyAsText(),
                    cookies = AuthWire.setCookiePairs(response.headers.getAll("set-cookie").orEmpty()),
                ),
            )
        } catch (e: Exception) {
            Result.failure(IllegalStateException(trpcErrorMessage(e, "Network error")))
        }
    }

    /** EXP-1554 Add passkey, step 2: post the attestation CredentialManager produced. */
    suspend fun verifyPasskeyRegistration(
        instanceUrl: String,
        token: String,
        cookies: List<String>,
        responseJson: String,
        name: String,
    ): Result<Unit> {
        val baseUrl = instanceUrl
        return try {
            val response = client.post("$baseUrl/api/auth/passkey/verify-registration") {
                contentType(ContentType.Application.Json)
                header("Origin", baseUrl.trimEnd('/'))
                header("Authorization", "Bearer $token")
                if (cookies.isNotEmpty()) header("Cookie", AuthWire.cookieHeader(cookies))
                setBody(AuthWire.passkeyRegisterBody(json, responseJson, name))
            }
            if (!response.status.isSuccess()) {
                val body = response.bodyAsText()
                if (authErrorCode(body) == StepUp.NOT_FRESH) return Result.failure(SessionNotFreshException())
                val message = AuthWire.passkeyRegisterErrorMessage(authErrorCode(body), authErrorMessage(body))
                return Result.failure(IllegalStateException(message ?: "Couldn't add the passkey (HTTP ${response.status.value})"))
            }
            Result.success(Unit)
        } catch (e: Exception) {
            Result.failure(IllegalStateException(trpcErrorMessage(e, "Network error")))
        }
    }

    /**
     * #EXP-2143 follow-up: "Confirm it's you" (fixtures/step-up.json). The
     * account's ways to prove it is them, in the server's order, and its
     * address (the code goes there).
     */
    suspend fun stepUpMethods(baseUrl: String, token: String): Result<StepUpMethods> = try {
        val response = client.get("${baseUrl.trimEnd('/')}/api/auth/step-up/methods") {
            header("Authorization", "Bearer $token")
        }
        val text = response.bodyAsText()
        if (!response.status.isSuccess()) {
            Result.failure(StepUpRefusedException(authErrorCode(text) ?: "HTTP_${response.status.value}"))
        } else {
            val obj = json.parseToJsonElement(text).jsonObject
            Result.success(
                StepUpMethods(
                    methods = obj["methods"]?.jsonArray.orEmpty()
                        .mapNotNull { StepUp.Method.fromWire(it.jsonPrimitive.content) },
                    email = obj["email"]?.jsonPrimitive?.contentOrNull.orEmpty(),
                ),
            )
        }
    } catch (e: Exception) {
        Result.failure(StepUpRefusedException("NETWORK"))
    }

    /** Mail a step-up code to the account's own address. */
    suspend fun stepUpSendCode(baseUrl: String, token: String): Result<Unit> =
        stepUpPost(baseUrl, token, "email/send", buildJsonObject { })

    /** Prove it with the mailed code: THIS session becomes fresh. */
    suspend fun stepUpVerifyCode(baseUrl: String, token: String, code: String): Result<Unit> =
        stepUpPost(baseUrl, token, "email/verify", buildJsonObject { put("code", JsonPrimitive(code)) })

    /** Prove it with the account's password: THIS session becomes fresh. */
    suspend fun stepUpPassword(baseUrl: String, token: String, password: String): Result<Unit> =
        stepUpPost(baseUrl, token, "password", buildJsonObject { put("password", JsonPrimitive(password)) })

    /**
     * Step 1 of a passkey proof: the authentication options for THIS account
     * (signed in, so `allowCredentials` lists its passkeys) + the challenge
     * cookie pairs, replayed on [stepUpPasskey].
     */
    suspend fun stepUpPasskeyOptions(baseUrl: String, token: String): Result<PasskeyOptions> = try {
        val response = client.get("${baseUrl.trimEnd('/')}/api/auth/passkey/generate-authenticate-options") {
            header("Authorization", "Bearer $token")
        }
        if (!response.status.isSuccess()) {
            Result.failure(StepUpRefusedException("PASSKEY_FAILED"))
        } else {
            Result.success(
                PasskeyOptions(
                    requestJson = response.bodyAsText(),
                    cookies = AuthWire.setCookiePairs(response.headers.getAll("set-cookie").orEmpty()),
                ),
            )
        }
    } catch (e: Exception) {
        Result.failure(StepUpRefusedException("NETWORK"))
    }

    /** Step 2: the assertion Credential Manager produced; THIS session becomes fresh. */
    suspend fun stepUpPasskey(baseUrl: String, token: String, cookies: List<String>, responseJson: String): Result<Unit> =
        try {
            stepUpPost(baseUrl, token, "passkey", AuthWire.passkeyVerifyBody(json, responseJson), cookies)
        } catch (e: Exception) {
            Result.failure(StepUpRefusedException("PASSKEY_FAILED"))
        }

    private suspend fun stepUpPost(
        baseUrl: String,
        token: String,
        path: String,
        body: JsonObject,
        cookies: List<String> = emptyList(),
    ): Result<Unit> = try {
        val response = client.post("${baseUrl.trimEnd('/')}/api/auth/step-up/$path") {
            contentType(ContentType.Application.Json)
            header("Origin", baseUrl.trimEnd('/'))
            header("Authorization", "Bearer $token")
            if (cookies.isNotEmpty()) header("Cookie", AuthWire.cookieHeader(cookies))
            setBody(body)
        }
        if (response.status.isSuccess()) {
            Result.success(Unit)
        } else {
            val text = response.bodyAsText()
            Result.failure(
                StepUpRefusedException(authErrorCode(text) ?: "HTTP_${response.status.value}", authErrorMessage(text)),
            )
        }
    } catch (e: Exception) {
        Result.failure(StepUpRefusedException("NETWORK"))
    }

    /**
     * `POST /api/auth/sign-out` — best-effort server-side session revocation
     * (desktop login.rs parity). Without it a leaked bearer token would survive
     * local sign-out for the full 60-day sliding session expiry. Local sign-out
     * must proceed even when this fails (offline sign-out is legal), so the
     * call is timeout-capped and never throws; callers await it AFTER the
     * push-token unregister (which still needs a live session) and BEFORE the
     * token is dropped locally.
     *
     * Deliberately NOT on the SessionInvalidator path: that token's session is
     * already gone, so revoking it could only fail, and its 401 answer never
     * reaches the invalidator (this call reports nothing) — a dead session can
     * never loop through here.
     */
    suspend fun signOut(baseUrl: String, token: String) {
        withTimeoutOrNull(SIGN_OUT_TIMEOUT_MS) {
            try {
                client.post("$baseUrl/api/auth/sign-out") {
                    contentType(ContentType.Application.Json)
                    // Same-origin Origin header as signInWithPassword — Better
                    // Auth's CSRF check 403s POSTs without one.
                    header("Origin", baseUrl.trimEnd('/'))
                    header("Authorization", "Bearer $token")
                    setBody("{}")
                }
            } catch (e: Exception) {
                // Best-effort: offline/unreachable servers must not block sign-out.
            }
        }
    }

    /**
     * EXP-1126 step 1 of an email change: mail a code to [newEmail]. Signed-in
     * (bearer) + same-origin Origin — Better Auth 403s POSTs without it.
     */
    suspend fun requestEmailChange(baseUrl: String, token: String, newEmail: String): Result<Unit> =
        emailChangeCall(baseUrl, token, "request-email-change", RequestEmailChangeBody(newEmail))

    /** EXP-1126 step 2: redeem the code; the account's email swaps on success. */
    suspend fun changeEmail(baseUrl: String, token: String, newEmail: String, otp: String): Result<Unit> =
        emailChangeCall(baseUrl, token, "change-email", ChangeEmailBody(newEmail, otp))

    private suspend inline fun <reified B : Any> emailChangeCall(
        baseUrl: String,
        token: String,
        endpoint: String,
        body: B,
    ): Result<Unit> = try {
        val response = client.post("${baseUrl.trimEnd('/')}/api/auth/email-otp/$endpoint") {
            contentType(ContentType.Application.Json)
            header("Origin", baseUrl.trimEnd('/'))
            header("Authorization", "Bearer $token")
            setBody(body)
        }
        if (response.status.isSuccess()) {
            Result.success(Unit)
        } else {
            val text = response.bodyAsText()
            val code = authErrorCode(text)
            Result.failure(
                if (code == StepUp.NOT_FRESH) {
                    SessionNotFreshException()
                } else {
                    IllegalStateException(AuthWire.otpErrorMessage(code, authErrorMessage(text)))
                },
            )
        }
    } catch (e: Exception) {
        Result.failure(IllegalStateException(trpcErrorMessage(e, "Network error")))
    }

    /**
     * EXP-1169: approve the code a CLI device login printed, as this signed-in
     * account (the /auth/device page's two calls). `GET /api/auth/device`
     * claims the code for this session first; approve refuses codes nobody
     * claimed. A code already answered reads [DeviceApproval.AlreadyUsed].
     * Throws on a transport failure.
     */
    suspend fun approveDeviceCode(accountId: String, userCode: String): DeviceApproval {
        val account = auth.accounts.value.firstOrNull { it.id == accountId }
            ?: throw IllegalStateException("No account $accountId")
        val baseUrl = account.instanceUrl.trimEnd('/')
        val claimed = client.get("$baseUrl/api/auth/device") {
            parameter("user_code", userCode)
            account.token?.let { header("Authorization", "Bearer $it") }
        }
        val claimedText = claimed.bodyAsText()
        if (!claimed.status.isSuccess()) return DeviceApproval.Refused(deviceErrorCode(claimedText))
        val status = runCatching {
            (json.parseToJsonElement(claimedText) as? JsonObject)
                ?.get("status")?.jsonPrimitive?.contentOrNull
        }.getOrNull()
        if (status == "approved" || status == "denied") return DeviceApproval.AlreadyUsed
        val approved = client.post("$baseUrl/api/auth/device/approve") {
            contentType(ContentType.Application.Json)
            header("Origin", baseUrl)
            account.token?.let { header("Authorization", "Bearer $it") }
            setBody(DeviceApproveBody(userCode))
        }
        if (!approved.status.isSuccess()) {
            return DeviceApproval.Refused(deviceErrorCode(approved.bodyAsText()))
        }
        return DeviceApproval.Approved
    }

    /** The RFC 8628 `error` of a Better Auth device endpoint's error body. */
    private fun deviceErrorCode(body: String): String? = runCatching {
        (json.parseToJsonElement(body) as? JsonObject)
            ?.get("error")?.jsonPrimitive?.contentOrNull
    }.getOrNull()?.takeIf { it.isNotBlank() }

    /**
     * Extract the user-presentable `message` from a Better Auth error body
     * (`{"code": "...", "message": "Invalid email or password"}`).
     */
    private fun authErrorMessage(body: String): String? = runCatching {
        (json.parseToJsonElement(body) as? JsonObject)
            ?.get("message")?.jsonPrimitive?.contentOrNull
    }.getOrNull()?.takeIf { it.isNotBlank() }

    /** The machine-readable `code` of a Better Auth error body (EXP-857 maps the OTP ones to copy). */
    private fun authErrorCode(body: String): String? = runCatching {
        (json.parseToJsonElement(body) as? JsonObject)
            ?.get("code")?.jsonPrimitive?.contentOrNull
    }.getOrNull()?.takeIf { it.isNotBlank() }

    /** `better-auth.session_token=<token>` out of raw Set-Cookie headers. */
    private fun sessionTokenCookie(cookies: List<String>): String? = cookies
        .firstOrNull { it.contains("session_token=", ignoreCase = true) }
        ?.let { Regex("""session_token=([^;]+)""").find(it)?.groupValues?.get(1) }

    // Redeem an oauth-return PKCE code for the session token (REV-13):
    // POST /api/mobile-oauth-exchange with the code from the deep link and the
    // in-memory verifier the attempt started with. Null on any failure
    // (unknown/expired/replayed code, wrong verifier, network) — the caller
    // surfaces a login error.
    suspend fun exchangeOauthCode(baseUrl: String, code: String, codeVerifier: String): String? {
        return try {
            val response = client.post("$baseUrl/api/mobile-oauth-exchange") {
                contentType(ContentType.Application.Json)
                setBody(OauthExchangeRequest(code = code, codeVerifier = codeVerifier))
            }
            if (!response.status.isSuccess()) return null
            val parsed: OauthExchangeResponse = json.decodeFromString(response.bodyAsText())
            parsed.token
        } catch (e: Exception) {
            null
        }
    }

    // Resolve the session (userId + onboarding + isAdmin) and persist the token
    // as a per-user account. A userId is MANDATORY — it keys the per-user
    // account, so without one (session read fails ×3 AND no id in the sign-in
    // body) we refuse to persist the token and return false, and the caller
    // surfaces a login error. Also captures the onboarding flag in the same step
    // so the nav gate never momentarily sees a returning user as "not onboarded".
    // The hints must come from the SAME credential being persisted (the
    // sign-in response that minted the token) — never from a stored account
    // row: a stale row's userId can belong to a different user than the token
    // and would key it (and every later sync) under the wrong per-user account
    // (REV-44). Paths without such a source pass null and fail closed.
    suspend fun completeLogin(
        baseUrl: String,
        token: String,
        userIdHint: String?,
        emailHint: String?,
        isAdminHint: Boolean,
    ): Boolean {
        var info: SessionInfo? = null
        var attempt = 0
        while (info == null && attempt < 3) {
            if (attempt > 0) delay(500)
            info = fetchSession(baseUrl, token)
            attempt++
        }
        val userId = info?.userId ?: userIdHint ?: return false
        // Preserve a returning user's onboarding flag if the session read failed
        // but a hint gave us the id, so we don't bounce them back into the wizard.
        val prior = auth.accounts.value.firstOrNull { it.id == ServerAccount.makeId(baseUrl, userId) }
        auth.setToken(
            token = token,
            email = info?.email ?: emailHint,
            name = info?.name,
            userId = userId,
            isAdmin = info?.isAdmin ?: isAdminHint,
            onboardingCompletedAt = info?.onboardingCompletedAt ?: prior?.onboardingCompletedAt,
            // Mark the flag authoritative only when the session read succeeded
            // (or it already was); a failed fetch must not start the wizard.
            onboardingKnown = info != null || prior?.onboardingKnown == true,
        )
        // A re-signup on this instance mints a new userId, so the row just
        // written is a SECOND one for the same server; drop the signed-out
        // predecessor it shadows.
        accountDeduplicator.prune()
        return true
    }

    // Session read for a STORED account, so the dead-session answer can be
    // acted on: Better Auth reports a rejected bearer as 2xx with a null
    // session (not a 401), which the old "any failure collapses to null" read
    // made indistinguishable from being offline — the account then 401'd
    // forever instead of being routed back to login.
    suspend fun fetchSession(accountId: String): SessionInfo? {
        val account = auth.accounts.value.firstOrNull { it.id == accountId } ?: return null
        val read = readSession(account.instanceUrl, account.token)
        if (read.statusCode != null) {
            sessionInvalidator.reportSessionRead(
                accountId = accountId,
                statusCode = read.statusCode,
                presentedToken = account.token,
                hasUser = read.hasUser,
            )
        }
        return read.info
    }

    // Core session read. Takes baseUrl + token explicitly so a login flow can
    // capture session fields (incl. onboardingCompletedAt) BEFORE persisting the
    // token, avoiding any window where the account looks "not onboarded".
    suspend fun fetchSession(baseUrl: String, token: String?): SessionInfo? =
        readSession(baseUrl, token).info

    /**
     * One `get-session` read. [statusCode] is null when the request never got an
     * answer (transport failure, timeout) — the case that must NEVER be read as
     * a dead session. A 2xx that carries no usable user leaves [info] null with
     * the status intact, which is the definitive dead-bearer signal.
     */
    private suspend fun readSession(baseUrl: String, token: String?): SessionRead {
        val response = try {
            client.get("$baseUrl/api/auth/get-session") {
                if (token != null) header("Authorization", "Bearer $token")
            }
        } catch (e: Exception) {
            return SessionRead(statusCode = null, info = null, hasUser = false)
        }
        val status = response.status.value
        if (!response.status.isSuccess()) {
            return SessionRead(statusCode = status, info = null, hasUser = false)
        }
        return try {
            val body = response.bodyAsText()
            val root = json.parseToJsonElement(body)
            // Better Auth answers a dead bearer with JSON `null` or an object
            // with no user; any other root (array, string, number) is a broken
            // response, not proof — drop the status so it can't invalidate a
            // live session (iOS parity).
            if (root !is JsonNull && root !is JsonObject) {
                return SessionRead(statusCode = null, info = null, hasUser = false)
            }
            val parsed = root as? JsonObject
            val user = parsed?.get("user") as? JsonObject
            val email = user?.get("email")?.jsonPrimitive?.contentOrNull
            val id = user?.get("id")?.jsonPrimitive?.contentOrNull
            // A user that IS there but decodes short is a broken payload, not a
            // dead session — hasUser keeps it out of the invalidating case.
            if (email == null || id == null) {
                return SessionRead(statusCode = status, info = null, hasUser = user != null)
            }
            val name = user["name"]?.jsonPrimitive?.contentOrNull
            val isAdmin = (user["isAdmin"]?.jsonPrimitive?.booleanOrNull) ?: false
            // better-auth additionalField (type date, input:false) — returned on
            // session reads as an ISO string or null, exactly like the web gate.
            val onboarding = user["onboardingCompletedAt"]?.jsonPrimitive?.contentOrNull
            SessionRead(
                statusCode = status,
                info = SessionInfo(
                    email = email,
                    userId = id,
                    name = name,
                    isAdmin = isAdmin,
                    onboardingCompletedAt = onboarding,
                ),
                hasUser = true,
            )
        } catch (e: Exception) {
            // An unparseable body is a broken response, not proof of anything:
            // drop the status so it can't invalidate a live session.
            SessionRead(statusCode = null, info = null, hasUser = false)
        }
    }

    private class SessionRead(
        val statusCode: Int?,
        val info: SessionInfo?,
        val hasUser: Boolean,
    )

    companion object {
        // Mirrors PushTokenManager.UNREGISTER_TIMEOUT_MS — both are awaited
        // best-effort network calls on the sign-out path.
        private const val SIGN_OUT_TIMEOUT_MS = 3_000L
    }
}

/** #EXP-2143 follow-up: the fresh-session gate refused (SESSION_NOT_FRESH); the step-up sheet answers it. */
class SessionNotFreshException : IllegalStateException(StepUp.NOT_FRESH)

/** A refused step-up call; [code] and [serverMessage] are the server's
 *  (fixtures/step-up.json `errors`, `serverMessage`). */
class StepUpRefusedException(val code: String, val serverMessage: String? = null) : IllegalStateException(code)

/** A refused sign-in code request: its sentence, and the server's [code]. */
class SendCodeRefusedException(message: String, val code: String?) : IllegalStateException(message)

/** The account's ways to prove it is them, in the server's order. */
data class StepUpMethods(val methods: List<StepUp.Method>, val email: String)
