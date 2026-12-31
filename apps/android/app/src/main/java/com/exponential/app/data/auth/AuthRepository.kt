package com.exponential.app.data.auth

import com.exponential.app.data.db.DatabaseHolder
import javax.inject.Inject
import javax.inject.Singleton
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

@Singleton
class AuthRepository @Inject constructor(
    private val accountStore: AccountStore,
    private val databaseHolder: DatabaseHolder,
) {
    val accounts: StateFlow<List<ServerAccount>> = accountStore.accounts
    /** #EXP-2782: NOT an active account. No control switches it: it is the
     *  server last signed in (or being signed in to), the one a screen reads
     *  only when nothing names its own (a tab root, a create flow). Opened
     *  rows carry their own account (`screenAccountId`). */
    val defaultAccountId: StateFlow<String?> = accountStore.defaultAccountId

    // Effective fields are derived from the default account. We expose StateFlows so existing
    // call sites (HTTP clients, ShapeClient, SyncManager) keep working unchanged.
    private val _instanceUrl = MutableStateFlow(accountStore.defaultAccount?.instanceUrl)
    val instanceUrl: StateFlow<String?> = _instanceUrl.asStateFlow()

    private val _token = MutableStateFlow(accountStore.defaultAccount?.token)
    val token: StateFlow<String?> = _token.asStateFlow()

    /** #EXP-2873: the server ended the default account's session. */
    private val _sessionEnded = MutableStateFlow(accountStore.defaultAccount?.sessionEnded ?: false)
    val sessionEnded: StateFlow<Boolean> = _sessionEnded.asStateFlow()

    private val _userEmail = MutableStateFlow(accountStore.defaultAccount?.userEmail)
    val userEmail: StateFlow<String?> = _userEmail.asStateFlow()

    private val _userId = MutableStateFlow(accountStore.defaultAccount?.userId)
    val userId: StateFlow<String?> = _userId.asStateFlow()

    private val _isAdmin = MutableStateFlow(accountStore.defaultAccount?.isAdmin ?: false)
    val isAdmin: StateFlow<Boolean> = _isAdmin.asStateFlow()

    private val _onboardingCompletedAt = MutableStateFlow(accountStore.defaultAccount?.onboardingCompletedAt)
    val onboardingCompletedAt: StateFlow<String?> = _onboardingCompletedAt.asStateFlow()

    // A login failure that happened outside the login screen's own request (the
    // OAuth deep-link return is handled in MainActivity, not LoginViewModel).
    // The login screen mirrors + consumes this so a failed OAuth resolve shows
    // an error instead of silently dropping the user back on the login form.
    private val _loginError = MutableStateFlow<String?>(null)
    val loginError: StateFlow<String?> = _loginError.asStateFlow()

    fun reportLoginError(message: String) {
        _loginError.value = message
    }

    fun consumeLoginError() {
        _loginError.value = null
    }

    // The PKCE verifier of the in-flight OAuth attempt (REV-13). In-memory
    // only — never persisted: it lives exactly from the start-URL build (a
    // Custom Tab launch) to the oauth-return deep link. Last-start-wins,
    // mirroring the desktop's PendingOAuth: starting a new attempt replaces
    // the old verifier, whose stale code could no longer be redeemed anyway.
    private var pendingOauthVerifier: String? = null

    /** Begin an OAuth attempt: mint + hold a verifier, return its S256 challenge. */
    fun beginOauthAttempt(): String {
        // A login start replaces any pending link attempt (last-start-wins).
        pendingLink = null
        val verifier = OauthPkce.generateVerifier()
        pendingOauthVerifier = verifier
        return OauthPkce.challengeS256(verifier)
    }

    /** Read-and-clear the pending verifier (the code exchange is single-shot). */
    fun consumeOauthVerifier(): String? {
        val verifier = pendingOauthVerifier
        pendingOauthVerifier = null
        return verifier
    }

    /** EXP-1126: an in-flight sign-in-method LINK (the handoff's link mode). */
    data class PendingLink(val accountId: String, val providerId: String)

    /**
     * The outcome of the last link attempt. [seq] bumps on every finish so two
     * identical outcomes in a row still emit; the initial value (seq 0) is not
     * an outcome — collectors drop it.
     */
    data class LinkResult(
        val seq: Int = 0,
        val accountId: String? = null,
        val providerId: String? = null,
        val error: String? = null,
    )

    // In-memory only, like the verifier: a link return after process death has
    // nothing to finish, and its `linked=` deep link never touches a token.
    private var pendingLink: PendingLink? = null

    private val _linkResult = MutableStateFlow(LinkResult())
    val linkResult: StateFlow<LinkResult> = _linkResult.asStateFlow()

    /**
     * Begin a LINK attempt: mint + hold a verifier (the start route requires a
     * PKCE challenge even in link mode) and remember which account asked.
     * Last-start-wins with login attempts too — one Custom Tab at a time.
     */
    fun beginLinkAttempt(accountId: String, providerId: String): String {
        val challenge = beginOauthAttempt()
        pendingLink = PendingLink(accountId, providerId)
        return challenge
    }

    fun hasPendingLink(): Boolean = pendingLink != null

    /** End the pending link attempt with a linked [providerId] or an [error]. */
    fun finishLink(providerId: String?, error: String?) {
        val pending = pendingLink
        pendingOauthVerifier = null
        pendingLink = null
        _linkResult.value = LinkResult(
            seq = _linkResult.value.seq + 1,
            accountId = pending?.accountId,
            providerId = providerId ?: pending?.providerId,
            error = error,
        )
    }

    /** EXP-1126: persist a changed email (and name) after a session re-read. */
    fun updateIdentity(accountId: String, email: String?, name: String?) {
        accountStore.setIdentity(accountId, email, name)
        republish()
    }

    fun setInstanceUrl(url: String) {
        val normalized = normalizeBaseUrl(url)
        accountStore.upsertAndActivate(normalized)
        republish()
    }

    fun clearInstanceUrl() {
        val id = accountStore.defaultAccountId.value ?: return
        accountStore.remove(id)
        republish()
    }

    // `userId` is required: the login flow resolves it (session fetch + sign-in
    // body, retried) and fails the login rather than call this with a null user,
    // so the account can be keyed per-user. See [AccountStore.resolveActiveAccount].
    fun setToken(
        token: String,
        email: String?,
        userId: String,
        name: String? = null,
        isAdmin: Boolean = false,
        onboardingCompletedAt: String? = null,
        // Only true when onboardingCompletedAt was actually read from the server;
        // false keeps the account out of the wizard (legacy / unknown).
        onboardingKnown: Boolean = false,
    ) {
        val instanceUrl = accountStore.defaultAccount?.instanceUrl
        accountStore.resolveActiveAccount(
            token = token,
            email = email,
            name = name,
            userId = userId,
            isAdmin = isAdmin,
            onboardingCompletedAt = onboardingCompletedAt,
            onboardingKnown = onboardingKnown,
        )
        // The resolve just re-keyed this instance to its per-user id, dropping
        // the pending URL-only row — but the pending id's Room files may exist
        // (AppViewModel's always-on flows open the active account's DB while
        // the user sits on the login screen), and nothing else ever sweeps
        // them (REV-15). Delete them here, unconditionally per login: that
        // also heals orphans left behind by earlier builds. Guarded on the id
        // being row-less, so a legacy still-URL-keyed account is never wiped.
        if (instanceUrl != null) {
            val pendingId = ServerAccount.makeId(instanceUrl)
            if (accountStore.accounts.value.none { it.id == pendingId }) {
                databaseHolder.deleteFiles(pendingId)
            }
        }
        republish()
    }

    fun clearToken() {
        accountStore.clearActiveToken()
        republish()
    }

    // Sign a SPECIFIC account out locally (keeping its row). The active
    // account's token is what AppNavHost's needsAuth gate reads, so clearing it
    // routes to login; a background account just stops syncing.
    // [expected] non-null = compare-and-clear: only while the account still
    // holds that token (SessionInvalidator: a stale 401 keeps a newer login).
    fun clearToken(id: String, expected: String? = null) {
        accountStore.clearToken(id, expected)
        republish()
    }

    // Mark the active account onboarded (after onboarding.complete succeeds) so the
    // nav gate stops showing the wizard without needing a fresh session fetch.
    fun markOnboardingCompleted(completedAtIso: String) {
        val id = accountStore.defaultAccountId.value ?: return
        accountStore.setOnboardingCompletedAt(id, completedAtIso)
        republish()
    }

    fun removeAccount(id: String) {
        accountStore.remove(id)
        republish()
    }

    private fun republish() {
        val active = accountStore.defaultAccount
        _instanceUrl.value = active?.instanceUrl
        _token.value = active?.token
        _sessionEnded.value = active?.sessionEnded ?: false
        _userEmail.value = active?.userEmail
        _userId.value = active?.userId
        _isAdmin.value = active?.isAdmin ?: false
        _onboardingCompletedAt.value = active?.onboardingCompletedAt
    }

    private fun normalizeBaseUrl(input: String): String {
        val trimmed = input.trim().trimEnd('/')
        return if (trimmed.startsWith("http://") || trimmed.startsWith("https://")) {
            trimmed
        } else {
            "https://$trimmed"
        }
    }
}
