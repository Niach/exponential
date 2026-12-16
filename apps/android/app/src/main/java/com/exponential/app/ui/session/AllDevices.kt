package com.exponential.app.ui.session

import androidx.lifecycle.SavedStateHandle
import com.exponential.app.data.api.SteerDevice
import com.exponential.app.data.auth.AuthRepository
import com.exponential.app.data.auth.SCREEN_ACCOUNT_KEY
import com.exponential.app.data.db.signedInAccountIds
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.flatMapLatest
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.map

/**
 * #EXP-2782 (Danny: "we dont want any account switchers anywhere. NO ACTIVE
 * TEAM."): the Devices page lists every signed-in server's devices together;
 * a row's actions run on the server it came from ([AccountDevices.accounts]).
 */

/** The signed-in accounts, the default first (the lists' order, AppNavHost `accountIds`). */
fun signedInDefaultFirst(auth: AuthRepository): Flow<List<String>> =
    combine(signedInAccountIds(auth), auth.defaultAccountId) { ids, default ->
        ids.sortedBy { if (it == default) 0 else 1 }
    }.distinctUntilChanged()

/** The accounts a screen lists: its route's one, else every signed-in one. */
fun listedAccounts(auth: AuthRepository, handle: SavedStateHandle?): Flow<List<String>> =
    handle?.get<String>(SCREEN_ACCOUNT_KEY)?.takeIf { it.isNotBlank() }
        ?.let { flowOf(listOf(it)) }
        ?: signedInDefaultFirst(auth)

/** [listedAccounts]' value right now (a state's initial value: no empty first frame). */
fun listedAccountsNow(auth: AuthRepository, handle: SavedStateHandle?): List<String> =
    handle?.get<String>(SCREEN_ACCOUNT_KEY)?.takeIf { it.isNotBlank() }?.let { listOf(it) }
        ?: auth.accounts.value.filter { it.token != null }.map { it.id }
            .sortedBy { if (it == auth.defaultAccountId.value) 0 else 1 }

/** The viewer's user id on [accountId]'s server (its account row's). */
fun accountUserId(auth: AuthRepository, accountId: String): Flow<String?> =
    auth.accounts.map { rows -> rows.firstOrNull { it.id == accountId }?.userId }.distinctUntilChanged()

/** [part] over every account of [accounts], as (account id, value) pairs in that order. */
@OptIn(ExperimentalCoroutinesApi::class)
fun <T> perAccount(accounts: Flow<List<String>>, part: (String) -> Flow<T>): Flow<List<Pair<String, T>>> =
    accounts.flatMapLatest { ids ->
        if (ids.isEmpty()) flowOf(emptyList())
        else combine(ids.map { id -> part(id).map { id to it } }) { it.toList() }
    }

/** The merged list ([devices], null = nothing landed yet) and the server of
 *  each row, by its device id AND its synced row id. */
data class AccountDevices(
    val devices: List<SteerDevice>?,
    val accounts: Map<String, String> = emptyMap(),
)

/**
 * Every server's device list (in [parts]' order, the default first) as one:
 * the own devices of every server, then the teammates' shared ones. A device
 * id listed by two servers (one daemon signed in to both) shows once, on the
 * first server that lists it, so the list's keys never collide. null only
 * while NO server has landed its list: one slow server never blanks the
 * others (its rows join when they land).
 */
fun mergeAccountDevices(parts: List<Pair<String, List<SteerDevice>?>>): AccountDevices {
    if (parts.isEmpty()) return AccountDevices(emptyList())
    if (parts.all { it.second == null }) return AccountDevices(null)
    fun group(mine: Boolean) = parts.flatMap { (account, list) -> list.orEmpty().filter { it.isMine == mine }.map { account to it } }
    val seen = HashSet<String>()
    val accounts = LinkedHashMap<String, String>()
    val devices = ArrayList<SteerDevice>()
    for ((account, device) in group(mine = true) + group(mine = false)) {
        if (!seen.add(device.deviceId)) continue
        devices += device
        accounts[device.deviceId] = account
        device.rowId?.let { accounts.putIfAbsent(it, account) }
    }
    return AccountDevices(devices, accounts)
}

/** Remote start on any server: true if one says yes, false once all say no, else null (loading). */
fun mergeSteerEnabled(accounts: List<String>, enabled: Map<String, Boolean?>): Boolean? {
    if (accounts.isEmpty()) return false
    val values = accounts.map { enabled[it] }
    return when {
        values.any { it == true } -> true
        values.all { it == false } -> false
        else -> null
    }
}
