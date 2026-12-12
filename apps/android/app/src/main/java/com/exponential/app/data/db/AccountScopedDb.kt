package com.exponential.app.data.db

import android.database.sqlite.SQLiteBlobTooBigException
import com.exponential.app.Observability
import com.exponential.app.data.auth.AuthRepository
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.catch
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.flatMapLatest
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.map

/**
 * Reactive account scoping for per-screen ViewModels.
 *
 * ViewModels used to snapshot `auth.activeAccountId.value` + the Room instance
 * at construction, which raced account switches (the nav shell papered over it
 * with a `key(activeAccountId)` rebuild). Instead, derive the active account's
 * database as a Flow: every query chain hangs off it via [scopedQuery] /
 * `flatMapLatest`, so an account switch transparently re-scopes all live data
 * with no rebuild and no pending-handoff plumbing.
 */
fun accountDatabaseFlow(auth: AuthRepository, holder: DatabaseHolder): Flow<ExponentialDatabase?> =
    auth.activeAccountId
        .map { id -> id?.takeIf { it.isNotBlank() }?.let { holder.database(forAccountId = it) } }
        .distinctUntilChanged()

/**
 * Observe a query against the active account's DB, emitting [empty] while no
 * account is active and re-subscribing on account switch.
 */
@OptIn(ExperimentalCoroutinesApi::class)
fun <T> Flow<ExponentialDatabase?>.scopedQuery(
    empty: T,
    query: (ExponentialDatabase) -> Flow<T>,
): Flow<T> = flatMapLatest { db ->
    if (db == null) {
        flowOf(empty)
    } else {
        query(db).catch { e ->
            when {
                isClosedDatabase(db, e) -> emit(empty)
                e is SQLiteBlobTooBigException -> {
                    // #ERR-52: a synced row too big for a CursorWindow
                    // degrades the screen to empty instead of killing the app.
                    Observability.nonFatal("scopedQuery", "a row is too big to read; showing none", e)
                    emit(empty)
                }
                else -> throw e
            }
        }
    }
}

/**
 * #EXP-1599: a query that was in flight while its account's database closed
 * (a login sweeping the pending account's DB, a removed or switched account).
 * The scoping above is about to move on to the new database; the stale one
 * reads as empty instead of throwing "connection pool has been closed" into a
 * ViewModel's scope, which killed the app (state chains run off the main
 * thread since #1540, so they race the close).
 */
internal fun isClosedDatabase(db: ExponentialDatabase, e: Throwable): Boolean =
    e is IllegalStateException && !db.isOpen
