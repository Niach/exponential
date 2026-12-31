package com.exponential.app.data.auth

import javax.inject.Inject
import javax.inject.Singleton
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.serialization.json.Json

private const val KEY_ACCOUNTS = "accounts"
private const val KEY_ACTIVE_ACCOUNT_ID = "active_account_id"

@Singleton
class AccountStore @Inject constructor(
    private val store: SecureStore,
) {
    private val json = Json { ignoreUnknownKeys = true; encodeDefaults = true }
    private val lock = Any()

    private val _accounts = MutableStateFlow<List<ServerAccount>>(emptyList())
    val accounts: StateFlow<List<ServerAccount>> = _accounts.asStateFlow()

    private val _defaultAccountId = MutableStateFlow<String?>(null)
    val defaultAccountId: StateFlow<String?> = _defaultAccountId.asStateFlow()

    init {
        synchronized(lock) {
            _accounts.value = loadAccounts()
            _defaultAccountId.value = store.get(KEY_ACTIVE_ACCOUNT_ID)
        }
    }

    val defaultAccount: ServerAccount?
        get() = _defaultAccountId.value?.let { id -> _accounts.value.firstOrNull { it.id == id } }

    fun upsertAndActivate(instanceUrl: String): ServerAccount {
        synchronized(lock) {
            val id = ServerAccount.makeId(instanceUrl)
            val now = System.currentTimeMillis()
            val existing = _accounts.value.firstOrNull { it.id == id }
            val updated = if (existing != null) {
                _accounts.value.map { if (it.id == id) it.copy(instanceUrl = instanceUrl, lastUsedAt = now) else it }
            } else {
                // Signing in again on a server that ended the session keeps saying so.
                val ended = _accounts.value.any { it.instanceUrl == instanceUrl && it.token == null && it.sessionEnded }
                _accounts.value + ServerAccount(id = id, instanceUrl = instanceUrl, sessionEnded = ended, lastUsedAt = now)
            }
            _accounts.value = updated
            _defaultAccountId.value = id
            persistLocked()
            return updated.first { it.id == id }
        }
    }

    // Persist a resolved login. `userId` is REQUIRED (the login flow fails
    // rather than call this with an unknown user): it drives the per-user
    // account identity via [resolveAccounts], which re-keys the active pending
    // account to the per-user id (fresh DB) or merges into the existing per-user
    // account (its cached DB resumes) — never sharing a DB across users.
    fun resolveActiveAccount(
        token: String,
        email: String?,
        name: String?,
        userId: String,
        isAdmin: Boolean,
        onboardingCompletedAt: String?,
        onboardingKnown: Boolean,
    ) {
        synchronized(lock) {
            val active = _defaultAccountId.value?.let { id -> _accounts.value.firstOrNull { it.id == id } }
            val instanceUrl = active?.instanceUrl ?: return
            val result = resolveAccounts(
                accounts = _accounts.value,
                instanceUrl = instanceUrl,
                userId = userId,
                token = token,
                email = email,
                name = name,
                isAdmin = isAdmin,
                onboardingCompletedAt = onboardingCompletedAt,
                onboardingKnown = onboardingKnown,
                now = System.currentTimeMillis(),
            )
            _accounts.value = result.accounts
            _defaultAccountId.value = result.activeId
            persistLocked()
        }
    }

    // Flip just the onboarding flag on a given account (after onboarding.complete),
    // leaving the token/session fields intact.
    fun setOnboardingCompletedAt(id: String, value: String?) {
        synchronized(lock) {
            _accounts.value = _accounts.value.map {
                if (it.id == id) it.copy(onboardingCompletedAt = value, onboardingKnown = true) else it
            }
            persistLocked()
        }
    }

    // EXP-1126: an email change re-reads the session and refreshes the stored
    // identity, leaving the token and everything else untouched.
    fun setIdentity(id: String, email: String?, name: String?) {
        synchronized(lock) {
            _accounts.value = _accounts.value.map {
                if (it.id == id) it.copy(userEmail = email ?: it.userEmail, userName = name ?: it.userName) else it
            }
            persistLocked()
        }
    }

    fun clearActiveToken() {
        synchronized(lock) {
            clearToken(_defaultAccountId.value ?: return)
        }
    }

    // Drop ONE account's token, active or not: the sign-out shape of a session
    // the server has already rejected (SessionInvalidator), which can land on
    // any signed-in account's background shape loops. The row itself stays, so
    // the login screen keeps its server and the cached DB resumes on re-login.
    //
    // [expected] non-null = compare-and-clear: the token is dropped only while
    // the account still holds exactly that one (a 401 answering an OLD bearer
    // must not sign out a login that happened since). #EXP-2873: only that one
    // is the server ending the session; a sign-out by hand takes the note back.
    fun clearToken(id: String, expected: String? = null) {
        synchronized(lock) {
            val account = _accounts.value.firstOrNull { it.id == id } ?: return
            if (expected != null && account.token != expected) return
            val ended = expected != null
            if (account.token == null && account.sessionEnded == ended) return
            _accounts.value = _accounts.value.map {
                if (it.id == id) it.copy(token = null, sessionEnded = ended) else it
            }
            persistLocked()
        }
    }

    fun remove(id: String) {
        synchronized(lock) {
            _accounts.value = _accounts.value.filterNot { it.id == id }
            if (_defaultAccountId.value == id) {
                _defaultAccountId.value = _accounts.value.maxByOrNull { it.lastUsedAt }?.id
            }
            persistLocked()
        }
    }

    // The accounts and the active id land in ONE synchronous edit: two async
    // `apply()`s could lose or split them on a process death right after a
    // sign-in (a token without its active id, or the reverse).
    private fun persistLocked() {
        store.setAll(
            mapOf(
                KEY_ACCOUNTS to json.encodeToString(_accounts.value),
                KEY_ACTIVE_ACCOUNT_ID to _defaultAccountId.value,
            ),
        )
    }

    private fun loadAccounts(): List<ServerAccount> {
        val raw = store.get(KEY_ACCOUNTS) ?: return emptyList()
        return runCatching {
            json.decodeFromString<List<ServerAccount>>(raw)
        }.getOrElse { emptyList() }
    }
}
