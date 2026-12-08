package com.exponential.app.domain

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** #EXP-2549: Settings › Notifications' email card (web `EmailNotificationsCard`). */
class NotificationEmailTest {
    private fun prefs(
        emailEnabled: Boolean = true,
        digest: String? = null,
        transport: Boolean = true,
        typePrefs: Map<String, Boolean>? = null,
        allowAgentMessages: Boolean? = null,
    ) = NotificationEmail.prefs(emailEnabled, typePrefs, digest, 8, allowAgentMessages, transport)

    @Test
    fun `the index's email rows are the card's`() {
        val index = SettingsDialogTables.INDEX.getValue("notifications").map { it.label }.toSet()
        val card = setOf(NotificationEmail.EMAIL_LABEL, NotificationEmail.DELIVERY_LABEL, NotificationEmail.SEND_TIME_LABEL, NotificationEmail.AGENTS_LABEL) +
            NotificationEmail.TYPE_ROWS.map { it.label }
        for (label in listOf("Email notifications", "Delivery", "Send time", "Messages from teammates' agents")) assertTrue(label, label in card)
        assertTrue(index.filter { it !in setOf("Personal Assistant", "Temporary sessions") }.all { it in card })
        assertEquals(listOf("Hourly digest", "Daily digest"), NotificationEmail.DIGESTS.map { it.second })
        assertEquals("Hourly digest · Daily digest", SettingsDialogTables.INDEX.getValue("notifications").first { it.label == "Delivery" }.description)
    }

    @Test
    fun `server prefs read with web's defaults`() {
        val read = prefs()
        assertEquals(NotificationEmail.DIGEST_OFF, read.digest)
        assertTrue(read.allowAgentMessages)
        assertTrue(NotificationEmail.typeOn(read, "issue_comment"))
        assertFalse(NotificationEmail.typeOn(prefs(typePrefs = mapOf("issue_comment" to false)), "issue_comment"))
        assertFalse(prefs(allowAgentMessages = false).allowAgentMessages)
        assertEquals(NotificationEmail.DIGEST_OFF, prefs(digest = "weekly").digest)
    }

    @Test
    fun `a type switch writes the whole map`() {
        val after = NotificationEmail.withType(prefs(typePrefs = mapOf("pr_opened" to false)), "issue_comment", false)
        assertEquals(mapOf("pr_opened" to false, "issue_comment" to false), after.typePrefs)
    }

    @Test
    fun `delivery and send time follow the transport, the switch and the cadence`() {
        assertFalse(NotificationEmail.digestDisabled(prefs()))
        assertTrue(NotificationEmail.digestDisabled(prefs(emailEnabled = false)))
        assertTrue(NotificationEmail.digestDisabled(prefs(transport = false)))
        assertTrue(NotificationEmail.emailDisabled(prefs(transport = false)))
        assertFalse(NotificationEmail.showSendTime(prefs()))
        assertTrue(NotificationEmail.showSendTime(prefs(digest = "daily")))
        assertEquals(24, NotificationEmail.HOURS.size)
        assertEquals("9:00", NotificationEmail.hourLabel(9))
        assertEquals("Daily digest", NotificationEmail.digestLabel("daily"))
    }
}
