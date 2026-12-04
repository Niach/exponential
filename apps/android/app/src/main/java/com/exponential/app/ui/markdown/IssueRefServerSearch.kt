package com.exponential.app.ui.markdown

import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import com.exponential.app.domain.IssueRefMenu
import com.exponential.app.ui.components.rememberServerSearchHits

/**
 * #EXP-2278 (issue-ref-menu.json) — THE `#` sheet's rows: [IssueRefHandler.menuSearch]
 * with the server's pass over every member team ([IssueRefHandler.searchMenuServer],
 * else the surface's own [IssueRefHandler.searchServer]).
 */
@Composable
internal fun rememberIssueRefMenu(
    handler: IssueRefHandler?,
    query: String?,
): List<IssueRefMenu.Entry<IssueRefTarget>> {
    val hits = rememberServerSearchHits(query, handler?.let { it.searchMenuServer ?: it.searchServer })
    return remember(handler, query, hits) {
        if (handler == null || query == null) emptyList() else handler.menuSearch(query, hits)
    }
}
