package com.exponential.app.data.auth

/** New account list + active id produced by [resolveAccounts]. */
internal data class AccountResolution(
    val accounts: List<ServerAccount>,
    val activeId: String,
)

/**
 * Pure state machine behind [AccountStore.resolveActiveAccount]. A login has
 * just resolved a `userId` for `instanceUrl`; fold that into the stored
 * accounts keeping data per-user:
 *
 *  - **Same user, already resolved** (an account with the per-user id exists):
 *    update its token/fields in place — no wipe, its cached DB keeps syncing.
 *  - **New user on this server** (no per-user account yet): drop the pending
 *    URL-only record and add a fresh per-user account, so the new user gets a
 *    fresh DB file (`exponential-<perUserId>-v2.db`) — the first user's file,
 *    under its own id, is untouched.
 *
 * The pending URL-only record never carried a token, so no pipeline ever wrote
 * to its DB; discarding it loses nothing. Active is always the per-user id.
 */
internal fun resolveAccounts(
    accounts: List<ServerAccount>,
    instanceUrl: String,
    userId: String,
    token: String,
    email: String?,
    name: String?,
    isAdmin: Boolean,
    onboardingCompletedAt: String?,
    onboardingKnown: Boolean,
    now: Long,
): AccountResolution {
    val pendingId = ServerAccount.makeId(instanceUrl)
    val resolvedId = ServerAccount.makeId(instanceUrl, userId)
    val existingResolved = accounts.firstOrNull { it.id == resolvedId }

    val merged = (existingResolved ?: ServerAccount(id = resolvedId, instanceUrl = instanceUrl)).copy(
        id = resolvedId,
        instanceUrl = instanceUrl,
        token = token,
        sessionEnded = false,
        userEmail = email,
        userName = name,
        userId = userId,
        isAdmin = isAdmin,
        onboardingCompletedAt = onboardingCompletedAt,
        onboardingKnown = onboardingKnown,
        lastUsedAt = now,
    )

    // Keep every other account; replace the (possibly pre-existing) resolved
    // record and drop the pending URL-only one this login consumed.
    val kept = accounts.filter { it.id != resolvedId && it.id != pendingId }
        .map { if (it.instanceUrl == instanceUrl) it.copy(sessionEnded = false) else it }
    return AccountResolution(accounts = kept + merged, activeId = resolvedId)
}

/**
 * Ids of stale signed-out rows to drop so one instance is never listed twice
 * (product rule: a server appears at most once in the servers list).
 *
 * A server-side account that was deleted and signed up again mints a NEW
 * userId, so the re-login writes a SECOND per-user row for the same instance
 * while the dead-session fix leaves the first one signed out (token cleared,
 * row kept).
 *
 * Removable = tokenless AND not active AND another row on the SAME instance is
 * signed in. So a signed-in row, the active row and the row a login just wrote
 * are never touched; a lone signed-out row survives as the re-login affordance;
 * rows on different instances never dedupe each other.
 */
internal fun duplicateSignedOutAccountIds(
    accounts: List<ServerAccount>,
    activeId: String?,
): List<String> {
    // Instance identity is the stored URL string — the same value
    // ServerAccount.makeId hashes, normalized once in AuthRepository.
    val signedInUrls = accounts.filter { it.token != null }.map { it.instanceUrl }.toSet()
    return accounts
        .filter { it.token == null && it.id != activeId && it.instanceUrl in signedInUrls }
        .map { it.id }
}
