package com.exponential.app.ui.components

import com.exponential.app.data.db.CloudBusyCount
import com.exponential.app.data.db.CloudDeviceEntity
import com.exponential.app.data.db.CloudStarterRow
import com.exponential.app.domain.CloudDevice
import java.time.Instant
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** #EXP-2369: the synced cloud_devices rows → the seam's views. */
class LiveCloudDeviceSourceTest {
    private val now = Instant.parse("2026-12-10T12:00:00Z")

    private fun row(
        id: String = "c1",
        userId: String = "u-me",
        deviceRowId: String? = "d-row-1",
        state: String = "running",
        periodStart: String = "2026-12-03 00:00:00+00",
        starterRepositoryId: String? = null,
        step: String? = "booting",
    ) = CloudDeviceEntity(
        id = id,
        userId = userId,
        deviceRowId = deviceRowId,
        tier = "m",
        state = state,
        queued = true,
        step = step,
        periodStart = periodStart,
        activeSeconds = 44640,
        diskBytes = 3_100_000_000,
        starterRepositoryId = starterRepositoryId,
    )

    @Test
    fun `a row maps column for column, periodEnd one month after period_start`() {
        val view = cloudDeviceView(row(), busySessions = 2, now = now)
        assertEquals(
            CloudDevice.View("m", "running", true, "booting", 44640, 3_100_000_000, 2, "2027-01-03T00:00:00Z"),
            view,
        )
        // The ISO form (a tRPC-era write) reads the same.
        assertEquals("2027-01-03T00:00:00Z", cloudDeviceView(row(periodStart = "2026-12-03T00:00:00.000Z"), 0, now).periodEnd)
    }

    @Test
    fun `Electric's Postgres text period_start (6 fraction digits, +00) parses, never falls back`() {
        assertEquals(
            "2026-12-29T17:59:18Z",
            cloudDeviceView(row(periodStart = "2026-11-29 17:59:18.729658+00"), 0, now).periodEnd,
        )
    }

    @Test
    fun `mine is the signed-in person's row, views key by the devices row id`() {
        val rows = listOf(row(), row(id = "c2", userId = "u-mate", deviceRowId = "d-row-2", state = "suspended"))
        val busy = listOf(CloudBusyCount("d-row-1", 3))
        val snap = CloudDeviceSnapshot.of("acc", "u-me", rows, busy, now)
        assertEquals("c1", snap.mineId)
        assertEquals(3, snap.mine?.busySessions)
        assertEquals(setOf("d-row-1", "d-row-2"), snap.views.keys)
        assertEquals(0, snap.views.getValue("d-row-2").busySessions)
        assertEquals("suspended", snap.views.getValue("d-row-2").state)
    }

    @Test
    fun `a deleted row is no device, a teammate's row is not mine`() {
        val deleted = CloudDeviceSnapshot.of("acc", "u-me", listOf(row(state = "deleted")), emptyList(), now)
        assertNull(deleted.mine)
        assertTrue(deleted.views.isEmpty())
        val mate = CloudDeviceSnapshot.of("acc", "u-me", listOf(row(userId = "u-mate")), emptyList(), now)
        assertNull(mate.mine)
        assertNull(mate.mineId)
        assertEquals(setOf("d-row-1"), mate.views.keys)
        // Not yet registered (no devices row): mine, but no device to badge.
        val creating = CloudDeviceSnapshot.of("acc", "u-me", listOf(row(deviceRowId = null, state = "creating")), emptyList(), now)
        assertEquals("creating", creating.mine?.state)
        assertTrue(creating.views.isEmpty())
    }

    @Test
    fun `isCloud reads the row, never the kind`() {
        val source = SpecimenCloudDeviceSource(null, mapOf("d-row-1" to CloudDevice.Specimen.page))
        assertTrue(source.isCloud("d-row-1"))
        assertFalse(source.isCloud("d-row-2"))
        assertFalse(source.isCloud(null))
    }

    @Test
    fun `#EXP-2372 the starter rides the own row until its machine ran a session`() {
        val starter = CloudStarterRow("c1", "r-hello", "t-acme", "acme", "m-cloud", sessions = 0)
        val own = row(step = null, starterRepositoryId = "r-hello")
        val snap = CloudDeviceSnapshot.of("acc", "u-me", listOf(own), emptyList(), now, listOf(starter))
        assertEquals(CloudStarter("r-hello", "t-acme", "exp://acme/hello", "m-cloud"), snap.starter)
        // The first session started (ended ones count): no first prompt.
        assertNull(CloudDeviceSnapshot.of("acc", "u-me", listOf(own), emptyList(), now, listOf(starter.copy(sessions = 1))).starter)
        // No starter repository on the row (not the team's owner).
        assertNull(CloudDeviceSnapshot.of("acc", "u-me", listOf(row(step = null)), emptyList(), now, listOf(starter)).starter)
        // Not registered yet (no machine to pick).
        assertNull(CloudDeviceSnapshot.of("acc", "u-me", listOf(own), emptyList(), now, listOf(starter.copy(machineId = null))).starter)
        // A teammate's row is never mine.
        assertNull(CloudDeviceSnapshot.of("acc", "u-me", listOf(row(userId = "u-mate", starterRepositoryId = "r-hello")), emptyList(), now, listOf(starter)).starter)
    }
}
