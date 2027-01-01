package com.exponential.app.domain

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** #EXP-2919: the cases of `apps/web/src/lib/device-merge.test.ts`. */
class DesktopAppTest {
    @Test
    fun aServiceBesideTheDesktopAppCountsAsADesktop() {
        assertTrue(DesktopApp.isOn("desktop", emptyList()))
        assertTrue(DesktopApp.isOn("server", listOf("desktop-app")))
        assertFalse(DesktopApp.isOn("server", listOf("ci-runner")))
        assertFalse(DesktopApp.isOn("phone", listOf("desktop-app")))
        assertTrue(DesktopApp.isOnRow("server", """["acp","desktop-app"]"""))
        assertFalse(DesktopApp.isOnRow("server", null))
        assertEquals("desktop", DesktopApp.pickerKind("server", listOf("desktop-app")))
        assertEquals("server", DesktopApp.pickerKindOfRow("server", "[]"))
    }
}
