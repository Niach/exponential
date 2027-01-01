package com.exponential.app.domain

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive

// #EXP-1456: where an inbox row (and its push) opens ×4. An issue row opens
// its issue; an issue-less row naming a session opens that session (an
// agent's question or plan, a mention, a wall); #EXP-1534: an
// `agent_signed_out` row opens its device's settings; #VAPP-356: an app's own
// notification opens the app on its screen; [InboxRoute.sessionTarget] is
// the S-3 inter-session rule. Hand-ported from
// `packages/domain-contract/src/inbox-route.ts`, locked to
// `fixtures/inbox-route.json` by InboxRouteTest.

object InboxRoute {
    /** #VAPP-356: an app on one of its screens (null = its home). */
    data class AppTarget(val appId: String, val screen: String?, val params: Map<String, String> = emptyMap())

    sealed interface RowTarget {
        /** [results] = open the issue's Results face (an agent's message about it, EXP-933). */
        data class Issue(val issueId: String, val results: Boolean) : RowTarget
        data class Session(val sessionId: String) : RowTarget

        /** #EXP-1534: the Devices page with this device's (devices row id) settings open. */
        data class Device(val deviceId: String) : RowTarget

        /** #VAPP-356: an app's own notification: the app on its screen. */
        data class App(val app: AppTarget) : RowTarget
        data object None : RowTarget
    }

    /** #EXP-2974 NEEDS YOU FIRST (`needsYou`): the waiting questions and plans
     *  over the notifications. */
    object NeedsYouSpec {
        const val MAX = 2
        const val TITLE = "Needs you"
        const val VIEW_ALL = "View all"
        const val UPDATES = "Updates"
        const val PLAN = "Plan"
        const val QUESTION = "Question"
        const val SEPARATOR = " · "
        const val SECTION_ID = "inbox-needs-you"
        const val ROW_ID = "inbox-needs-you-row"
        const val VIEW_ALL_ID = "inbox-needs-you-all"
        const val UPDATES_ID = "inbox-updates"
    }

    data class NeedsYouRow(val messageId: String, val icon: String, val label: String, val title: String, val age: String)

    /** [count] = every listed waiting row, [rows] = the newest of them. */
    data class NeedsYouSection(val count: Int, val rows: List<NeedsYouRow>)

    /** The section of team [teamId]'s inbox (null = every team), null = none.
     *  [rows] = THE needs-you fold's, newest first; [teamOf] null = the
     *  Assistant's, listed in every team. */
    fun inboxNeedsYou(rows: List<NeedsYou.Row>, teamId: String?, teamOf: (NeedsYou.Row) -> String?): NeedsYouSection? {
        val listed = rows.filter { row -> teamId == null || teamOf(row).let { it == null || it == teamId } }
        if (listed.isEmpty()) return null
        return NeedsYouSection(
            count = listed.size,
            rows = listed.take(NeedsYouSpec.MAX).map { row ->
                val plan = row.kind == NeedsYou.Kind.Plan
                NeedsYouRow(
                    messageId = row.messageId,
                    icon = if (plan) Dock.Icons.PLAN else Dock.Icons.QUESTION,
                    label = listOf(if (plan) NeedsYouSpec.PLAN else NeedsYouSpec.QUESTION, row.chat.trim())
                        .filter { it.isNotEmpty() }.joinToString(NeedsYouSpec.SEPARATOR),
                    title = row.title,
                    age = row.age,
                )
            },
        )
    }

    /** The issue-less types an inbox lists. */
    private val SESSION_ROW_TYPES = setOf(
        DomainContract.notificationTypeAgentMessage,
        DomainContract.notificationTypeSessionBlocked,
    )

    fun inboxRowTarget(
        type: String?,
        issueId: String?,
        sessionId: String?,
        deviceId: String? = null,
        app: AppTarget? = null,
    ): RowTarget = when {
        !issueId.isNullOrEmpty() ->
            RowTarget.Issue(issueId, results = type == DomainContract.notificationTypeAgentMessage)
        type in SESSION_ROW_TYPES && !sessionId.isNullOrEmpty() -> RowTarget.Session(sessionId)
        type == DomainContract.notificationTypeAgentSignedOut && !deviceId.isNullOrEmpty() ->
            RowTarget.Device(deviceId)
        type == DomainContract.notificationTypeAgentMessage && app != null -> RowTarget.App(app)
        else -> RowTarget.None
    }

    /** The push data keys of an app's own notification (`pushAppKeys`). */
    object PushAppKeys {
        const val APP_ID = "appId"
        const val SCREEN = "appScreen"
        const val PARAMS = "appParams"
    }

    /** #VAPP-356: the app a row or a push names ([params] = a JSON object of texts; malformed = none), else null. */
    fun appTarget(appId: String?, screen: String?, params: String?): AppTarget? {
        if (appId.isNullOrEmpty()) return null
        val values = params?.let { runCatching { Json.parseToJsonElement(it) as? JsonObject }.getOrNull() }.orEmpty()
        return AppTarget(
            appId,
            screen?.takeIf { it.isNotEmpty() },
            values.mapNotNull { (name, value) ->
                (value as? JsonPrimitive)?.takeIf { it.isString }?.let { name to it.content }
            }.toMap(),
        )
    }

    /** #VAPP-356 (`pushAppCases`): the app screen a tapped push opens; null = no app's push. */
    fun pushAppTarget(data: Map<String, String>): AppTarget? =
        if (!data["issueId"].isNullOrEmpty() || !data["sessionId"].isNullOrEmpty()) null
        else appTarget(data[PushAppKeys.APP_ID], data[PushAppKeys.SCREEN], data[PushAppKeys.PARAMS])

    /**
     * #EXP-1987 (`listCases`): whether team [teamId]'s inbox (null = every
     * team) lists a row, its badge and Mark all read alike. [rowTeamId] = the
     * row's own team, else its issue's board's team (null = unknown);
     * [teamIds] = the synced teams rows (never a personal team).
     * `agent_signed_out` and a session row of a team the viewer does not sync
     * (the Assistant's chat in the personal team) list in every team.
     */
    fun inboxRowListed(
        type: String?,
        rowTeamId: String?,
        issueId: String?,
        teamId: String?,
        teamIds: Collection<String>,
    ): Boolean {
        val team = rowTeamId?.takeIf { it.isNotEmpty() }
        if (!issueId.isNullOrEmpty()) return team != null && (teamId == null || team == teamId)
        if (type == DomainContract.notificationTypeAgentSignedOut) return true
        if (type !in SESSION_ROW_TYPES) return false
        if (teamId == null) return true
        return team == teamId || team == null || team !in teamIds
    }

    sealed interface SessionTarget {
        /** The viewer's own agent conversation root: the agent's page (its channel). */
        data class Agent(val agentId: String) : SessionTarget

        /** A chat root ([sessionId] null) or a chat's child inside it. */
        data class Chat(val chatId: String, val sessionId: String?) : SessionTarget

        /** Anything else under an agent: the session on its own screen. */
        data class Session(val sessionId: String) : SessionTarget
    }

    /**
     * Where a session opens (S-3). [agentId] and [userId] are the ROOT's (a
     * child carries no agent: it resolves through its root); [rootId]
     * null/empty = the row is its own root. #EXP-1990: [groupChat] = the
     * root is its agent's group chat (`agents.groupChatId`): every member's
     * chat with the agent, so it opens the agent's page for every member.
     */
    fun sessionTarget(
        id: String,
        rootId: String?,
        agentId: String?,
        userId: String?,
        viewerId: String?,
        groupChat: Boolean = false,
    ): SessionTarget {
        val root = rootId?.takeIf { it.isNotEmpty() } ?: id
        if (!agentId.isNullOrEmpty()) {
            return if (root == id && (userId == viewerId || groupChat)) SessionTarget.Agent(agentId) else SessionTarget.Session(id)
        }
        return SessionTarget.Chat(root, if (root == id) null else id)
    }

    /** waiting-cards.json DEEP LINKS: where a jump INTO a session's message lands. */
    sealed interface Landing {
        /** THE plan page of the chat [rootId], on the plan [messageId]. */
        data class Plan(val rootId: String, val messageId: String) : Landing

        /** The chat [rootId]'s Conversation, the pending deep link on [messageId]. */
        data class Card(val rootId: String, val messageId: String) : Landing

        /** No card to reach: the session by [sessionTarget]. */
        data object Session : Landing
    }

    /**
     * An inbox row's or a push's jump into [messageId] (the push's
     * `messageId`, else the session's waiting card): a plan opens THE plan
     * page, a question its chat at the card (the chat lands a descendant's
     * card in that session, `waitingTarget`). [rootId] = the session's root
     * (synced, else the push's `rootId`); none = the session's own route. A
     * session opening on its own screen ([SessionTarget.Session]) keeps it.
     */
    fun landing(target: SessionTarget?, rootId: String?, messageId: String?, plan: Boolean): Landing {
        val root = rootId?.takeIf { it.isNotEmpty() } ?: return Landing.Session
        if (messageId.isNullOrEmpty()) return Landing.Session
        if (plan) return Landing.Plan(root, messageId)
        if (target is SessionTarget.Session) return Landing.Session
        return Landing.Card(root, messageId)
    }
}
