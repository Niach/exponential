package com.exponential.app.ui.markdown

import androidx.compose.runtime.Composable
import androidx.compose.runtime.produceState
import com.exponential.app.domain.IssueRefMenu
import com.exponential.app.ui.components.rememberServerSearchHits
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/**
 * #EXP-2278 (issue-ref-menu.json) — THE `#` sheet's rows: [IssueRefHandler.menuSearch]
 * with the server's pass over every member team ([IssueRefHandler.searchMenuServer],
 * else the surface's own [IssueRefHandler.searchServer]).
 * #EXP-2562: ranked on Dispatchers.Default (the shared core's index, or the
 * Kotlin port until it holds the pool); the last rows stay until the next.
 */
@Composable
internal fun rememberIssueRefMenu(
    handler: IssueRefHandler?,
    query: String?,
): List<IssueRefMenu.Entry<IssueRefTarget>> {
    val hits = rememberServerSearchHits(query, handler?.let { it.searchMenuServer ?: it.searchServer })
    return produceState(emptyList(), handler, query, hits) {
        value = if (handler == null || query == null) emptyList() else withContext(Dispatchers.Default) { handler.menuSearch(query, hits) }
    }.value
}
