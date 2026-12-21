package com.exponential.app.ui.components

import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import com.exponential.app.domain.IssueIndex
import com.exponential.app.domain.IssueSearch
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/**
 * #EXP-2608: a picker's own [IssueIndex], filled with [pool] beside it on
 * `Dispatchers.Default` (again whenever [pool] changes) and closed with the
 * picker. Until it holds [pool], [IssueIndex.rank] answers in Kotlin.
 * [pool] must be a stable list (a remembered or collected one): the core
 * answers only for the very list it was filled with.
 */
@Composable
fun <T : IssueSearch.Row> rememberIssueIndex(pool: List<T>): IssueIndex<T> {
    val index = remember { IssueIndex<T>() }
    DisposableEffect(index) { onDispose { index.close() } }
    LaunchedEffect(index, pool) {
        withContext(Dispatchers.Default) { runCatching { index.sync(pool) } }
    }
    return index
}

/**
 * #EXP-2608: a picker's ranked rows, off the main thread. The FIRST frame
 * ranks synchronously (the sheet never opens empty); each later change of
 * [keys] (the query, the pool) ranks on `Dispatchers.Default` while the
 * previous rows stay on screen, and a newer change cancels the older wait.
 * [rank] runs with the values of the composition whose keys changed, so a
 * value read inside it but left out of [keys] (EXP-241's checked rows) is
 * taken only when a key changes.
 */
@Composable
fun <R> rememberRankedOffMain(vararg keys: Any?, rank: () -> R): R {
    val state = remember { mutableStateOf(rank()) }
    // The keys [state] was ranked for: the first launch (and any launch whose
    // keys came back to them) has nothing to do.
    val ranked = remember { arrayOf<Array<out Any?>>(keys) }
    LaunchedEffect(*keys) {
        if (sameKeys(ranked[0], keys)) return@LaunchedEffect
        state.value = withContext(Dispatchers.Default) { rank() }
        ranked[0] = keys
    }
    return state.value
}

/** A string key by value (a query), any other by identity (a pool). */
private fun sameKeys(a: Array<out Any?>, b: Array<out Any?>): Boolean =
    a.size == b.size && a.indices.all { a[it] === b[it] || (a[it] is String && a[it] == b[it]) }
