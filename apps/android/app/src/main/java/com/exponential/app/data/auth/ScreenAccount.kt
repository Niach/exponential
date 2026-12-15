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
