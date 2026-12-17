package com.exponential.app.data.auth

import androidx.compose.runtime.staticCompositionLocalOf
import androidx.lifecycle.SavedStateHandle
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

/**
 * #EXP-2782 (Danny: "we dont want any account switchers anywhere. NO ACTIVE
 * TEAM."): there is no active account. Every signed-in server syncs, the
 * lists show them all together, and a screen opened from a row shows THAT
 * row's server: the account rides the screen's route (its nav entry, see
 * `navigation/ScreenAccounts.kt`) as [SCREEN_ACCOUNT_KEY]. A screen nothing
 * names an account for (a tab root, a create flow) reads the default
 * ([AuthRepository.defaultAccountId]: the last server signed in), which no
 * control switches.
 */
const val SCREEN_ACCOUNT_KEY = "exp.screenAccount"

/** The account a view model's screen shows: its route's, else the default. */
fun screenAccountId(auth: AuthRepository, handle: SavedStateHandle?): StateFlow<String?> =
    handle?.get<String>(SCREEN_ACCOUNT_KEY)?.takeIf { it.isNotBlank() }
        ?.let { MutableStateFlow<String?>(it).asStateFlow() }
        ?: auth.defaultAccountId

/** The route's account for composables (null = the screen names none: the default). */
val LocalScreenAccount = staticCompositionLocalOf<String?> { null }

/** The account row [account] names (its current value). */
private fun AuthRepository.rowOf(account: StateFlow<String?>): ServerAccount? =
    account.value?.let { id -> accounts.value.firstOrNull { it.id == id } }

/** #EXP-2782: the viewer's user id on the screen's server. */
fun screenUserId(auth: AuthRepository, account: StateFlow<String?>): StateFlow<String?> =
    if (account === auth.defaultAccountId) auth.userId else MutableStateFlow(auth.rowOf(account)?.userId).asStateFlow()

/** #EXP-2782: the screen's server's instance URL. */
fun screenInstanceUrl(auth: AuthRepository, account: StateFlow<String?>): StateFlow<String?> =
    if (account === auth.defaultAccountId) auth.instanceUrl else MutableStateFlow(auth.rowOf(account)?.instanceUrl).asStateFlow()

/** #EXP-2782: the viewer's email on the screen's server. */
fun screenUserEmail(auth: AuthRepository, account: StateFlow<String?>): StateFlow<String?> =
    if (account === auth.defaultAccountId) auth.userEmail else MutableStateFlow(auth.rowOf(account)?.userEmail).asStateFlow()

/** #EXP-2782: whether the viewer administers the screen's server. */
fun screenIsAdmin(auth: AuthRepository, account: StateFlow<String?>): StateFlow<Boolean> =
    if (account === auth.defaultAccountId) auth.isAdmin else MutableStateFlow(auth.rowOf(account)?.isAdmin ?: false).asStateFlow()
