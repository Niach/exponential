package com.exponential.app.navigation

import com.exponential.app.domain.SettingsDialog
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** #EXP-2549: a settings dialog page id (+ team, sub) → the phone route it opens. */
class SettingsPageRouteTest {
    @Test
    fun `personal pages`() {
        assertEquals("server/acc", Routes.settingsPage("account", "t1", "acc"))
        assertNull(Routes.settingsPage("account", "t1", null))
        assertEquals(Routes.ASSISTANT_SETTINGS, Routes.settingsPage("assistant", null, "acc"))
        assertEquals(Routes.NOTIFICATION_SETTINGS, Routes.settingsPage("notifications", null, "acc"))
        assertEquals(Routes.SECURITY, Routes.settingsPage("security", null, "acc"))
        assertEquals(Routes.ABOUT, Routes.settingsPage("about", null, "acc"))
    }

    @Test
    fun `an own device's page`() {
        assertEquals(Routes.deviceSettingsPage("d-mac"), Routes.settingsPage(SettingsDialog.devicePageId("d-mac"), "t1", "acc"))
    }

    @Test
    fun `team pages and their sub-pages`() {
        assertEquals(Routes.teamSettings("t1", "members"), Routes.settingsPage("members", "t1", "acc"))
        assertEquals(Routes.teamSettings("t1", "boards"), Routes.settingsPage("all-boards", "t1", "acc"))
        assertNull(Routes.settingsPage("members", null, "acc"))
        assertEquals(Routes.promptSettings("p-1"), Routes.settingsPage("prompts", "t1", "acc", "p-1"))
        assertEquals(Routes.promptNew("t1"), Routes.settingsPage("prompts", "t1", "acc", "new"))
        assertEquals(Routes.agentSettings("a-1"), Routes.settingsPage("agents", "t1", "acc", "a-1"))
        assertEquals(Routes.mcpActivity("t1"), Routes.settingsPage("mcp", "t1", "acc", "activity"))
        assertEquals(Routes.skillSettings("s-1"), Routes.settingsPage("skills", "t1", "acc", "s-1"))
        assertEquals(Routes.teamSettings("t1", "boards"), Routes.settingsPage("boards", "t1", "acc", "b-1"))
    }

    @Test
    fun `a link through the dialog's links lands on its route`() {
        val target = SettingsDialog.linkTarget("/t/acme/settings/prompts/p-1", isOwner = false, currentTeam = null)!!
        assertEquals(Routes.promptSettings("p-1"), Routes.settingsPage(target.page!!, "t1", "acc", target.sub))
        val list = SettingsDialog.linkTarget("/t/acme/settings", isOwner = true, currentTeam = null)!!
        assertNull(list.page)
    }

    @Test
    fun `the Settings entry pushes the page last open in the run`() {
        val memory = SettingsDialog.PageMemory()
        // The first open in a run = the list alone.
        assertNull(Routes.settingsEntry("acc", memory))
        memory.record("notifications", null)
        assertEquals(Routes.NOTIFICATION_SETTINGS, Routes.settingsEntry("acc", memory))
        memory.record("members", "t1")
        assertEquals(Routes.teamSettings("t1", "members"), Routes.settingsEntry("acc", memory))
        memory.record("account", null)
        assertEquals("server/acc", Routes.settingsEntry("acc", memory))
        assertNull(Routes.settingsEntry(null, memory))
        memory.record(SettingsDialog.devicePageId("d-mac"), null)
        assertEquals(Routes.deviceSettingsPage("d-mac"), Routes.settingsEntry("acc", memory))
    }
}
