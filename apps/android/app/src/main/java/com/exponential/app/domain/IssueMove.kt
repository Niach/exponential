package com.exponential.app.domain

import com.exponential.app.data.db.IssueEventEntity
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive

/**
 * #EXP-2270 (issue-move.json OLD LINKS + PEOPLE): what an issue's `board_moved`
 * events still answer after the move. TS reference
 * `packages/domain-contract/src/issue-move.ts`.
 */
object IssueMove {
    private const val BOARD_MOVED = "board_moved"

    /** The issue an old link still names. [teamId] = the id of the link's
     *  team, null when it is not synced. [events] = those of synced issues. */
    fun movedIssueId(teamSlug: String, teamId: String?, identifier: String, events: List<IssueEventEntity>): String? =
        events.filter { it.type == BOARD_MOVED }
            .filter { event ->
                val payload = payload(event)
                payload.text("fromIdentifier").equals(identifier, ignoreCase = true) &&
                    if (teamId != null) {
                        (payload.text("fromTeamId") ?: event.teamId) == teamId
                    } else {
                        payload.text("fromTeamSlug").equals(teamSlug, ignoreCase = true)
                    }
            }
            .maxByOrNull { it.createdAt }
            ?.issueId

    /** The names an issue's moves snapshot for people who don't sync here. */
    fun movedPeople(events: List<IssueEventEntity>): Map<String, String> {
        val names = linkedMapOf<String, String>()
        for (event in events.filter { it.type == BOARD_MOVED }.sortedBy { it.createdAt }) {
            val people = payload(event)?.get("people") as? JsonObject ?: continue
            for (userId in people.keys) people.text(userId)?.let { names[userId] = it }
        }
        return names
    }

    private fun payload(event: IssueEventEntity): JsonObject? =
        event.payload?.let { runCatching { Json.parseToJsonElement(it) }.getOrNull() } as? JsonObject

    private fun JsonObject?.text(key: String): String? =
        (this?.get(key) as? JsonPrimitive)?.takeIf { it.isString }?.content?.takeIf { it.isNotBlank() }
}
