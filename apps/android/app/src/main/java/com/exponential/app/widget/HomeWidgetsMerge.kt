package com.exponential.app.widget

import com.exponential.app.data.db.BoardEntity
import com.exponential.app.data.db.TeamEntity
import com.exponential.app.domain.Chats
import com.exponential.app.domain.HomeWidgets
import com.exponential.app.domain.ResultsTab
import com.exponential.app.domain.SessionTree
import com.exponential.app.domain.WireTimestamps
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull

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
    /** The cards' ages at [now] (the data may be hours old: the app hidden). */
    fun agedAt(now: Long): WidgetData = if (needsYou.isEmpty()) this else copy(
        needsYou = needsYou.mapIndexed { index, card ->
            val at = needsYouAt.getOrNull(index)?.let(WireTimestamps::parseEpochMs) ?: return@mapIndexed card
            card.copy(age = ResultsTab.age(at, now))
        },
    )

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

/**
 * #ERR-59: the sessions the Needs you rows are built from: each waiting
 * card's own, the origin a mirror names, and their roots. A hidden process
 * reads only these for the widget (nothing syncs while hidden, so no other
 * session can have a card), never every chat of the account.
 */
internal fun waitingSessionIds(sessions: List<SessionTree.Session>, messages: List<SessionTree.Message>): Set<String> {
    val rootOf = sessions.associate { it.id to it.rootId }
    val out = LinkedHashSet<String>()
    for (message in messages) {
        val card = message.card ?: continue
        if (message.answeredAt != null) continue
        if ((card["kind"] as? JsonPrimitive)?.contentOrNull !in Chats.WAITING_CARD_KINDS) continue
        val origin = (card["sessionId"] as? JsonPrimitive)?.contentOrNull
        for (id in listOfNotNull(message.sessionId, message.authorSessionId, origin)) {
            out += id
            rootOf[id]?.let { out += it }
        }
    }
    return out
}
