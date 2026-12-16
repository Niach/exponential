package com.exponential.app.data.db

import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalContext
import com.exponential.app.data.auth.AuthRepository
import dagger.hilt.EntryPoint
import dagger.hilt.InstallIn
import dagger.hilt.android.EntryPointAccessors
import dagger.hilt.components.SingletonComponent
import javax.inject.Inject
import javax.inject.Singleton

/**
 * #EXP-2782 (no active account): what a row id from an every-server list
 * (a home widget, an app shortcut, a sharing shortcut) opens on: the signed-in
 * server whose database holds it (null = none; the caller falls back to the
 * default).
 */
@Singleton
class RowAccounts @Inject constructor(
    private val auth: AuthRepository,
    private val holder: DatabaseHolder,
) {
    suspend fun board(id: String): String? = boardAccount(auth, holder, id)
    suspend fun issue(id: String): String? = issueAccount(auth, holder, id)
    suspend fun session(id: String): String? = sessionAccount(auth, holder, id)
    suspend fun agent(id: String): String? = agentAccount(auth, holder, id)
}

@EntryPoint
@InstallIn(SingletonComponent::class)
internal interface RowAccountsEntryPoint {
    fun rowAccounts(): RowAccounts
}

/** The app's [RowAccounts], for composables. */
@Composable
fun applicationRowAccounts(): RowAccounts {
    val app = LocalContext.current.applicationContext
    return remember(app) { EntryPointAccessors.fromApplication(app, RowAccountsEntryPoint::class.java).rowAccounts() }
}
