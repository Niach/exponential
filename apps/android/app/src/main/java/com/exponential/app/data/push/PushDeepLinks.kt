package com.exponential.app.data.push

import com.exponential.app.data.auth.ServerAccount
import com.exponential.app.domain.InboxRoute
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive

/**
 * Pure routing rules for a tapped push, shared by the two delivery paths: the
 * foreground [FcmService] (which builds the PendingIntent) and the background
 * tap MainActivity receives as launcher-intent extras once the FCM SDK rendered
 * the notification itself.
 *
 * The payload carries its recipient's SERVER user id so multi-account clients
 * can open the notification under the account it belongs to. Android used to
 * drop the deep link whenever that wasn't the active account (REV2-81), which
 * reads as a broken notification; the id now resolves to a signed-in account
 * and the tap switches to it first (the same thing a verified App Link into
 * another account's issue already does).
 */
object PushDeepLinks {

    /** Push `type` of an agent's message (EXP-801) — issue-less, lives in the inbox. */
    const val TYPE_AGENT_MESSAGE = "agent_message"

    /** Push `type` of a blocked coding run (EXP-980) — issue-less, carries a run. */
    const val TYPE_SESSION_BLOCKED = "session_blocked"

    /** Push `type` of a lost agent login (#EXP-1534) — team-less, carries a device. */
    const val TYPE_AGENT_SIGNED_OUT = "agent_signed_out"

    /** Query param carrying the push's recipient through the deep link. */
    const val PARAM_USER_ID = "userId"

    /** EXP-933: query param naming the Work screen face an issue link opens on. */
    const val PARAM_FACE = "face"

    /** EXP-1241: `exponential://issue/{id}?comment={commentId}` scrolls the
     *  issue to that comment (web `?comment=`). */
    const val PARAM_COMMENT = "comment"

    /** waiting-cards.json DEEP LINKS: a session push's card (its
     *  `messageId`), the card's `cardKind` and the tree's `rootId`. */
    const val PARAM_CARD = "card"
    const val PARAM_CARD_KIND = "cardKind"
    const val PARAM_ROOT = "rootId"

    /** The [PARAM_FACE] value of the Guide face (EXP-1251). */
    const val FACE_GUIDE = "guide"

    sealed interface Target {
        data class Issue(val id: String) : Target

        /** EXP-933: an `agent_message` about an issue — the issue's Work
         *  screen on its Guide face, where the run's report lives. */
        data class IssueGuide(val id: String) : Target

        /** The session an issue-less push names (a wall, EXP-980; an
         *  agent's decision or an @mention, #EXP-1456); [card] = the
         *  question / plan it is about (waiting-cards.json DEEP LINKS). */
        data class Session(val id: String, val card: Card? = null) : Target

        /** #EXP-1534: the Devices page with this device's (devices row id) settings open. */
        data class Device(val deviceId: String) : Target

        /** #VAPP-356: an app's own notification: the app on its screen. */
        data class App(val app: InboxRoute.AppTarget) : Target

        /** The My Work inbox — where an agent's message renders (EXP-801). */
        data object Inbox : Target
    }

    /** The card a session push is about: [plan] = a plan card (its page). */
    data class Card(val messageId: String, val rootId: String?, val plan: Boolean)

    /** The push data's card ([NotificationActions] keys + [QuestionPush.ROOT_ID_KEY]), else null. */
    fun card(messageId: String?, cardKind: String?, rootId: String?): Card? =
        messageId?.takeIf { it.isNotEmpty() }?.let {
            Card(it, rootId?.takeIf { root -> root.isNotEmpty() }, plan = cardKind == "plan")
        }

    /**
     * What a tapped push should open, or null when it carries no target — the
     * inbox row's rule (#EXP-1456, fixtures/inbox-route.json). Any push naming
     * an issue opens it (a `reporter_reply`, SLOP-4, included); an
     * `agent_message` naming an issue (EXP-933) opens that issue's Results.
     * An issue-less `agent_message` or `session_blocked` naming a session
     * opens THAT session (an Assistant's decision, an @mention, a wall); one
     * without (a broadcast, a pruned run) lands in the inbox, where its row
     * lives. #EXP-1534: an `agent_signed_out` naming a device opens that
     * device's settings; one without (the device was removed) the inbox.
     * #VAPP-356: an app's own ([app]) opens the app on its screen.
     */
    fun target(
        type: String?,
        issueId: String?,
        sessionId: String? = null,
        deviceId: String? = null,
        card: Card? = null,
        app: InboxRoute.AppTarget? = null,
    ): Target? = when (val row = InboxRoute.inboxRowTarget(type, issueId, sessionId, deviceId, app)) {
        is InboxRoute.RowTarget.Issue -> if (row.results) Target.IssueGuide(row.issueId) else Target.Issue(row.issueId)
        is InboxRoute.RowTarget.Session -> Target.Session(row.sessionId, card)
        is InboxRoute.RowTarget.Device -> Target.Device(row.deviceId)
        is InboxRoute.RowTarget.App -> Target.App(row.app)
        InboxRoute.RowTarget.None ->
            if (type == TYPE_AGENT_MESSAGE || type == TYPE_SESSION_BLOCKED || type == TYPE_AGENT_SIGNED_OUT) {
                Target.Inbox
            } else {
                null
            }
    }

    /**
     * The `exponential://` link for [target]. [targetUserId] rides along so the
     * MainActivity end of the hop can switch accounts before navigating —
     * without it a cross-account tap would resolve the id against the wrong
     * account's local database.
     */
    fun uri(target: Target, targetUserId: String?): String {
        val base = when (target) {
            is Target.Issue -> "exponential://issue/${target.id}"
            is Target.IssueGuide -> "exponential://issue/${target.id}?$PARAM_FACE=$FACE_GUIDE"
            is Target.Session -> "exponential://session/${target.id}" + (target.card?.let { card ->
                "?$PARAM_CARD=${percentEncode(card.messageId)}" +
                    (if (card.plan) "&$PARAM_CARD_KIND=plan" else "") +
                    (card.rootId?.let { "&$PARAM_ROOT=${percentEncode(it)}" } ?: "")
            } ?: "")
            is Target.Device -> "exponential://device/${target.deviceId}"
            is Target.App -> "exponential://app/${target.app.appId}" + (target.app.screen?.let { screen ->
                "?${InboxRoute.PushAppKeys.SCREEN}=${percentEncode(screen)}" +
                    "&${InboxRoute.PushAppKeys.PARAMS}=${percentEncode(JsonObject(target.app.params.mapValues { JsonPrimitive(it.value) }).toString())}"
            } ?: "")
            Target.Inbox -> "exponential://inbox"
        }
        if (targetUserId.isNullOrEmpty()) return base
        val separator = if ('?' in base) '&' else '?'
        return "$base$separator$PARAM_USER_ID=${percentEncode(targetUserId)}"
    }

    // URI-style percent-encoding (never form-style): the reader is
    // Uri.getQueryParameter, which decodes `%XX` but leaves `+` literal.
    private fun percentEncode(value: String): String = buildString {
        for (byte in value.toByteArray(Charsets.UTF_8)) {
            val char = byte.toInt().toChar()
            val unreserved = (char in 'a'..'z') || (char in 'A'..'Z') ||
                (char in '0'..'9') || char in "-._~"
            if (unreserved) append(char) else append('%').append("%02X".format(byte))
        }
    }

    /** Which account a tapped push opens on. #EXP-2782: no switch: its
     *  screen opens on that server, nothing else moves. */
    sealed interface Account {
        /** The default account: no user hint, or it already matches. */
        data object Default : Account

        /** Another signed-in account: the screen opens on it. */
        data class Other(val id: String) : Account

        /** No signed-in account owns it (signed out since it was sent) — drop. */
        data object Unknown : Account
    }

    fun resolveAccount(
        accounts: List<ServerAccount>,
        defaultAccountId: String?,
        targetUserId: String?,
    ): Account {
        // Servers predating the hint (and every non-push producer of these
        // links) omit the user id: the default account, as before.
        if (targetUserId.isNullOrEmpty()) return Account.Default
        val candidates = accounts.filter { it.token != null && it.userId == targetUserId }
        if (candidates.any { it.id == defaultAccountId }) return Account.Default
        // The same user signed into two servers resolves to the one they used
        // last — either way the notification opens somewhere it exists.
        val fallback = candidates.maxByOrNull { it.lastUsedAt } ?: return Account.Unknown
        return Account.Other(fallback.id)
    }
}
