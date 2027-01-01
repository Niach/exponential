package com.exponential.app.data.push

import android.content.Context
import android.util.Log
import com.exponential.app.AppFront
import com.exponential.app.data.auth.AuthRepository
import com.exponential.app.data.auth.ServerAccount
import com.exponential.app.data.db.DatabaseHolder
import com.exponential.app.data.enet.EnetNodeManager
import com.exponential.app.domain.Chats
import com.exponential.app.domain.NavBadges
import com.exponential.app.domain.SessionTree
import com.exponential.app.ui.chats.needsYouRead
import dagger.hilt.android.qualifiers.ApplicationContext
import javax.inject.Inject
import javax.inject.Singleton
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch

/**
 * nav-badges.json THE OS APP ICON: the launcher's number = every signed-in
 * account's Needs you total ([needsYouRead], the Chats page's read), carried by
 * the app's summary notification ([PushNotifier]); never a notification of its own.
 *
 * #ERR-59: the count opens every chat of the account, and each push asked for
 * it in a hidden (often fresh) process. The database stands still while the
 * app is hidden, so it is counted once, as the app hides, and kept
 * ([AppIconCount]) until it is opened again.
 */
@Singleton
class AppIconBadge @Inject constructor(
    @ApplicationContext private val context: Context,
    private val auth: AuthRepository,
    private val holder: DatabaseHolder,
    private val nodes: EnetNodeManager,
) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    private val kept = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).let { prefs ->
        AppIconCount({ prefs.getString(KEY_COUNT, null) }, { prefs.edit().putString(KEY_COUNT, it).apply() })
    }

    /** The app hides, or a push cleared notifications: the count for the ones that stand and the pushes to come. */
    fun refresh() {
        scope.launch {
            val number = count()
            if (PushNotifier.hasSummary(context)) PushNotifier.setNumber(context, number)
        }
    }

    /** The app opens: its rows change from here on. */
    fun forget() = kept.forget()

    suspend fun count(): Int {
        val accounts = auth.accounts.value.filter { it.token != null }
        return kept.count(accounts.map { it.id }, inFront = { AppFront.inFront.value }) { read(accounts) }
    }

    private suspend fun read(accounts: List<ServerAccount>): AppIconCount.Read {
        var whole = true
        val number = NavBadges.appIconBadge(accounts.map { account ->
            try {
                needsYou(account)
            } catch (err: CancellationException) {
                throw err
            } catch (err: Exception) {
                Log.w(TAG, "needs you not read: ${err.javaClass.simpleName}")
                whole = false
                0
            }
        })
        return AppIconCount.Read(number, whole)
    }

    private suspend fun needsYou(account: ServerAccount): Int {
        val db = holder.database(forAccountId = account.id)
        suspend fun <T> read(flow: Flow<T>): T = flow.first()
        val sessions = read(db.sessionDao().observeAll())
        return needsYouRead(
            sessions = sessions.map(SessionTree::session),
            links = emptyList(),
            issues = emptyList(),
            messages = sessions.flatMap { Chats.digestMessages(it.id, Chats.parseDigest(it.digest), Chats.AgentTimes.None) },
            definitions = read(db.agentDefinitionDao().observeAll()).map(SessionTree::agentDefinition),
            teams = read(db.teamDao().observeAll()),
            me = account.userId,
            now = System.currentTimeMillis(),
        ).counts(nodes.trust.snapshot(account.id).installs).total
    }

    private companion object {
        const val TAG = "AppIconBadge"
        const val PREFS = "app_icon_badge"
        const val KEY_COUNT = "count"
    }
}
