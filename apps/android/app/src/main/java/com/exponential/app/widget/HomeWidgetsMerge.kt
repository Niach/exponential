package com.exponential.app.widget

import com.exponential.app.data.db.BoardEntity
import com.exponential.app.data.db.TeamEntity
import com.exponential.app.domain.HomeWidgets

/** One status as a widget row draws it. */
internal data class WidgetStatusLook(val status: HomeWidgets.Status, val icon: String)

/** Everything the three widgets read; null `me` = signed out. */
internal data class WidgetData(
    val me: String?,
    val teams: List<TeamEntity>,
    val boards: List<BoardEntity>,
    val statuses: Map<String, WidgetStatusLook>,
    val issues: List<HomeWidgets.Issue>,
    val needsYou: List<HomeWidgets.NeedsYouInput>,
    /** #EXP-2760: the roots whose row this install could not open (no tree key). */
    val lockedRoots: Set<String>,
    /** [needsYou]'s cards' `createdAt`, index for index (the cross-server order). */
    val needsYouAt: List<String> = emptyList(),
) {
    companion object {
        val SIGNED_OUT = WidgetData(null, emptyList(), emptyList(), emptyMap(), emptyList(), emptyList(), emptySet())
    }
}

/**
 * #EXP-2782 (no active account): the widgets show every signed-in server.
 * Each server's [WidgetData] is read with ITS OWN viewer id; the merge
 * concatenates the rows (ids are uuids, so they never collide), sorts the
 * Needs you cards newest first across servers, and re-addresses each server's
 * "assigned to me" onto the merged [WidgetData.me] so My issues keeps every
 * server's own match. No signed-in part = signed out.
 */
internal fun mergeWidgetData(parts: List<WidgetData>): WidgetData {
    val signedIn = parts.filter { it.me != null }
    if (signedIn.isEmpty()) return WidgetData.SIGNED_OUT
    if (signedIn.size == 1) return signedIn.single()
    val me = signedIn.first().me!!
    val cards = signedIn.flatMap { part ->
        part.needsYou.mapIndexed { index, card -> card to part.needsYouAt.getOrElse(index) { "" } }
    }.sortedByDescending { it.second }
    return WidgetData(
        me = me,
        teams = signedIn.flatMap { it.teams },
        boards = signedIn.flatMap { it.boards },
        statuses = signedIn.fold(emptyMap()) { acc, part -> acc + part.statuses },
        issues = signedIn.flatMap { part ->
            part.issues.map { issue -> if (issue.assigneeId != null && issue.assigneeId == part.me) issue.copy(assigneeId = me) else issue }
        },
        needsYou = cards.map { it.first },
        lockedRoots = signedIn.fold(emptySet()) { acc, part -> acc + part.lockedRoots },
        needsYouAt = cards.map { it.second },
    )
}
