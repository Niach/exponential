package com.exponential.app.domain

import com.exponential.app.data.db.IssueEventEntity
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive

/**
 * #EXP-2274 (issue-move.json, #EXP-2255): `issues.movePreview`'s answer, the
 * cross-team move dialog's source. The server computes the plan in full even
 * when it refuses, so the dialog shows what would change beside why it cannot.
 */
@Serializable
data class IssueMovePreview(
    val allowed: Boolean,
    /** `sameBoard`, `liveSession`, `openPr` (issue-move.json `refusals`). */
    val refusal: String? = null,
    /** The refusal's words, shown inline. */
    val message: String? = null,
    val crossTeam: Boolean,
    val fromIdentifier: String,
    val identifier: String,
    val status: Status,
    val labels: Labels,
    val assignee: Assignee,
    val agent: Agent,
    val droppedSubscribers: List<Subscriber>,
    val droppedRelations: List<Relation>,
    val clearsDuplicateOf: DuplicateOf? = null,
    val clearedDuplicates: List<Duplicate>,
) {
    @Serializable
    data class Named(val name: String)

    /** [to] null = the target has no row for the anchor (clients render it). */
    @Serializable
    data class Status(val from: Named? = null, val to: Named? = null, val anchor: String)

    @Serializable
    data class Labels(val kept: List<Named>, val created: List<Named>)

    /** [change]: `kept`, `cleared` or `none`. */
    @Serializable
    data class Assignee(val userId: String? = null, val change: String)

    @Serializable
    data class Agent(val agentId: String? = null, val change: String)

    @Serializable
    data class Subscriber(val userId: String)

    @Serializable
    data class Relation(val id: String)

    @Serializable
    data class DuplicateOf(val issueId: String)

    @Serializable
    data class Duplicate(val id: String)
}

/**
 * #EXP-2270 (issue-move.json OLD LINKS + PEOPLE): what an issue's `board_moved`
 * events still answer after the move. TS reference
 * `packages/domain-contract/src/issue-move.ts`. #EXP-2274: and the cross-team
 * move dialog's copy and rows, ×4 the same.
 */
object IssueMove {
    private const val BOARD_MOVED = "board_moved"

    /** One "What changes" line. */
    data class Row(val id: String, val label: String, val value: String)

    private const val ARROW = "→"
    private const val UNASSIGNED = "Unassigned"

    const val TO = "To"
    const val WHAT_CHANGES = "What changes"
    fun title(identifier: String): String = "Move $identifier"
    fun submit(team: String): String = "Move to $team"

    /**
     * The rows in their fixed order: identifier, status, labels, assignee,
     * agent, dropped subscribers, dropped relations. A row with nothing to
     * say is left out.
     */
    fun rows(
        preview: IssueMovePreview,
        userName: (String) -> String? = { null },
        agentName: (String) -> String? = { null },
    ): List<Row> = buildList {
        add(Row("identifier", "Identifier", "${preview.fromIdentifier} $ARROW ${preview.identifier}"))
        val anchor = IssueStatus.fromWire(preview.status.anchor).label
        val from = preview.status.from?.name ?: anchor
        val to = preview.status.to?.name ?: anchor
        add(Row("status", "Status", if (from == to) from else "$from $ARROW $to"))
        val labels = preview.labels.kept.map { it.name } + preview.labels.created.map { "${it.name} (new)" }
        if (labels.isNotEmpty()) add(Row("labels", "Labels", labels.joinToString(", ")))
        keep(preview.assignee.change, preview.assignee.userId?.let(userName))
            ?.let { add(Row("assignee", "Assignee", it)) }
        keep(preview.agent.change, preview.agent.agentId?.let(agentName))
            ?.let { add(Row("agent", "Agent", it)) }
        if (preview.droppedSubscribers.isNotEmpty()) {
            add(Row("subscribers", "Subscribers", "${preview.droppedSubscribers.size} dropped"))
        }
        val relations = preview.droppedRelations.size +
            (if (preview.clearsDuplicateOf == null) 0 else 1) +
            preview.clearedDuplicates.size
        if (relations > 0) add(Row("relations", "Relations", "$relations dropped"))
    }

    private fun keep(change: String, who: String?): String? = when (change) {
        "kept" -> who ?: "Kept"
        "cleared" -> who?.let { "$it $ARROW $UNASSIGNED" } ?: "Cleared"
        else -> null
    }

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
