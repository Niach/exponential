package com.exponential.app.domain

/**
 * #EXP-2549: Settings › Notifications' email card ×4 — the web
 * `EmailNotificationsCard` (`apps/web/src/components/account/
 * email-notifications-card.tsx`) and the IDE's `notifications_prefs.rs`:
 * ONE group (Email notifications, the per-type switches, Messages from
 * teammates' agents), then the digest group (Delivery, and Send time while
 * the digest is daily). The fields are `notifications.emailPrefs` /
 * `updateEmailPrefs`'s.
 */
object NotificationEmail {
    data class TypeRow(val type: String, val label: String, val hint: String)

    const val EMAIL_LABEL = "Email notifications"
    const val EMAIL_HINT = "Notifications still unread are bundled into one digest email."
    const val AGENTS_LABEL = "Messages from teammates' agents"
    const val AGENTS_HINT = "Let other members' agents send you a notification over MCP. Your own agents can always reach you."
    const val DELIVERY_LABEL = "Delivery"
    const val DELIVERY_HINT = "How often the digest goes out."
    const val SEND_TIME_LABEL = "Send time"
    const val SEND_TIME_HINT = "Full hours only, in your timezone."
    const val NO_TRANSPORT = "Email sending is not configured on this server. Set AWS_SES_REGION or SMTP_HOST to enable it."

    const val DIGEST_OFF = "off"
    const val DIGEST_DAILY = "daily"

    /** The Delivery picker's options (value, label), in order. */
    val DIGESTS: List<Pair<String, String>> = listOf(DIGEST_OFF to "Hourly digest", DIGEST_DAILY to "Daily digest")

    /** Send time's options: full hours. */
    val HOURS: List<Int> = (0..23).toList()

    /** The per-type switches, web's `TYPE_ROWS` in order. */
    val TYPE_ROWS: List<TypeRow> = listOf(
        TypeRow("issue_created", "New feedback", "A new issue is filed in your team via the feedback widget."),
        TypeRow("issue_assigned", "Assigned to you", "Someone assigns an issue to you."),
        TypeRow("issue_comment", "Comments", "New comments on issues you're subscribed to."),
        TypeRow("issue_mention", "Mentions", "Someone @mentions you in a description or comment."),
        TypeRow("issue_status_changed", "Status changes", "An issue you're subscribed to changes status."),
        TypeRow("pr_opened", "Pull request opened", "A PR is opened for an issue you follow."),
        TypeRow("pr_merged", "Pull request merged", "A PR for an issue you follow is merged."),
        TypeRow("reporter_reply", "Reporter replies", "A widget reporter answered on an issue in your teams."),
        TypeRow("session_blocked", "Blocked sessions", "One of your coding sessions hits a rate limit."),
        TypeRow("agent_signed_out", "Signed-out agents", "One of your devices loses an agent login."),
    )

    data class Prefs(
        val emailEnabled: Boolean,
        val typePrefs: Map<String, Boolean>,
        /** [DIGEST_OFF] | [DIGEST_DAILY]. */
        val digest: String,
        val digestHour: Int,
        val allowAgentMessages: Boolean,
        val transportConfigured: Boolean,
    )

    /** The server's prefs as the card reads them (absent digest = hourly; absent agents pref = allowed). */
    fun prefs(
        emailEnabled: Boolean,
        typePrefs: Map<String, Boolean>?,
        digest: String?,
        digestHour: Int,
        allowAgentMessages: Boolean?,
        transportConfigured: Boolean,
    ): Prefs = Prefs(
        emailEnabled = emailEnabled,
        typePrefs = typePrefs.orEmpty(),
        digest = if (digest == DIGEST_DAILY) DIGEST_DAILY else DIGEST_OFF,
        digestHour = digestHour.coerceIn(0, 23),
        allowAgentMessages = allowAgentMessages != false,
        transportConfigured = transportConfigured,
    )

    /** Web `typePrefs[type] !== false`: missing = on. */
    fun typeOn(prefs: Prefs, type: String): Boolean = prefs.typePrefs[type] != false

    /** The WHOLE typePrefs map after one switch (web sends the merged map). */
    fun withType(prefs: Prefs, type: String, on: Boolean): Prefs = prefs.copy(typePrefs = prefs.typePrefs + (type to on))

    /** The email switches wait for a mail transport; Messages from teammates' agents never does. */
    fun emailDisabled(prefs: Prefs): Boolean = !prefs.transportConfigured

    /** Delivery + Send time: also off while email is off. */
    fun digestDisabled(prefs: Prefs): Boolean = !prefs.transportConfigured || !prefs.emailEnabled

    /** Send time shows only for the daily digest. */
    fun showSendTime(prefs: Prefs): Boolean = prefs.digest == DIGEST_DAILY

    fun digestLabel(value: String): String = DIGESTS.firstOrNull { it.first == value }?.second ?: DIGESTS.first().second

    fun hourLabel(hour: Int): String = "$hour:00"
}
