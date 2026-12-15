package com.exponential.app.data.db

import com.exponential.app.data.auth.AuthRepository
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.catch
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.flatMapLatest
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.map

/**
 * #EXP-2782: no active account. Every signed-in server syncs into its own
 * database; what spans them all reads every one. Ids (teams, sessions,
 * issues …) are uuids, so the union of the servers' rows never collides.
 */

/** The signed-in accounts' ids, in the accounts' order. */
fun signedInAccountIds(auth: AuthRepository): Flow<List<String>> =
    auth.accounts.map { accounts -> accounts.filter { it.token != null }.map { it.id } }.distinctUntilChanged()

/** [query] over every signed-in account's database, as (account id, rows) pairs. */
@OptIn(ExperimentalCoroutinesApi::class)
fun <T> perAccountQuery(
    auth: AuthRepository,
    holder: DatabaseHolder,
    query: (ExponentialDatabase) -> Flow<List<T>>,
): Flow<List<Pair<String, List<T>>>> = signedInAccountIds(auth).flatMapLatest { ids ->
    if (ids.isEmpty()) {
        flowOf(emptyList())
    } else {
        combine(
            ids.map { id ->
                val db = holder.database(forAccountId = id)
                query(db).catch { e -> if (isClosedDatabase(db, e)) emit(emptyList()) else throw e }.map { id to it }
            },
        ) { it.toList() }
    }
}

/** [query] over every signed-in account's database, the rows together. */
fun <T> allAccountsQuery(
    auth: AuthRepository,
    holder: DatabaseHolder,
    query: (ExponentialDatabase) -> Flow<List<T>>,
): Flow<List<T>> = perAccountQuery(auth, holder, query).map { pairs -> pairs.flatMap { it.second } }

/** The signed-in account whose database holds the team [teamId] (null = none). */
suspend fun teamAccount(auth: AuthRepository, holder: DatabaseHolder, teamId: String): String? =
    auth.accounts.value.filter { it.token != null }.firstOrNull { account ->
        runCatching { holder.database(forAccountId = account.id).teamDao().observeById(teamId).first() != null }.getOrDefault(false)
    }?.id
