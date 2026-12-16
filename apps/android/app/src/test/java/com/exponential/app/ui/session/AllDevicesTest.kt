package com.exponential.app.ui.session

import com.exponential.app.data.api.CloudEntitlement
import com.exponential.app.data.api.CloudStatus
import com.exponential.app.data.api.DeviceOwner
import com.exponential.app.data.api.SteerDevice
import com.exponential.app.data.sealed.InstallTrustSnapshot
import com.exponential.app.data.sealed.InstallTrustState
import com.exponential.app.data.sealed.TrustRow
import com.exponential.app.domain.CloudDevice
import com.exponential.app.ui.components.CloudDeviceSnapshot
import com.exponential.app.ui.components.cloudAccount
import com.exponential.app.ui.components.mergeCloudSnapshots
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/**
 * #EXP-2782 (no active account): the Devices page, its pending installs and
 * the cloud pieces read every signed-in server together; each row acts on
 * the server it came from.
 */
class AllDevicesTest {

    private fun device(id: String, mine: Boolean = true, rowId: String? = "row-$id") =
        SteerDevice(deviceId = id, rowId = rowId, owner = if (mine) null else DeviceOwner(id = "u", name = "Ann"))

    @Test
    fun `own devices of every server first, then the shared ones, each mapped to its server`() {
        val merged = mergeAccountDevices(
            listOf(
                "a" to listOf(device("a1"), device("a-shared", mine = false)),
                "b" to listOf(device("b1"), device("b-shared", mine = false)),
            ),
        )
        assertEquals(listOf("a1", "b1", "a-shared", "b-shared"), merged.devices!!.map { it.deviceId })
        assertEquals("a", merged.accounts["a1"])
        assertEquals("b", merged.accounts["b1"])
        assertEquals("b", merged.accounts["row-b1"])
        assertEquals("b", merged.accounts["b-shared"])
    }

    @Test
    fun `a daemon on two servers lists once, on the first server`() {
        val merged = mergeAccountDevices(
            listOf(
                "a" to listOf(device("same", rowId = "row-a")),
                "b" to listOf(device("same", rowId = "row-b"), device("b1")),
            ),
        )
        assertEquals(listOf("same", "b1"), merged.devices!!.map { it.deviceId })
        assertEquals("a", merged.accounts["same"])
        assertEquals("row-a", merged.devices!!.first().rowId)
    }

    @Test
    fun `one slow server never blanks the others, null only while none landed`() {
        assertNull(mergeAccountDevices(listOf("a" to null, "b" to null)).devices)
        val partial = mergeAccountDevices(listOf("a" to null, "b" to listOf(device("b1"))))
        assertEquals(listOf("b1"), partial.devices!!.map { it.deviceId })
        assertEquals(emptyList<SteerDevice>(), mergeAccountDevices(emptyList()).devices)
    }

    @Test
    fun `remote start is on when any server says so, off once all say no`() {
        assertEquals(true, mergeSteerEnabled(listOf("a", "b"), mapOf("a" to false, "b" to true)))
        assertEquals(null, mergeSteerEnabled(listOf("a", "b"), mapOf("a" to false)))
        assertEquals(false, mergeSteerEnabled(listOf("a", "b"), mapOf("a" to false, "b" to false)))
        assertEquals(false, mergeSteerEnabled(emptyList(), emptyMap()))
    }

    private fun row(id: String) = TrustRow(TrustRow.Kind.NewInstall, id, "ep-$id", "u", null, "code")

    @Test
    fun `pending installs of every server, own state from the first`() {
        val merged = mergeTrustSnapshots(
            listOf(
                "a" to InstallTrustSnapshot(InstallTrustState.Trusted, listOf(row("i1")), null),
                "b" to InstallTrustSnapshot(InstallTrustState.Waiting, listOf(row("i2"), row("i1")), "B-CODE"),
            ),
        )
        assertEquals(listOf("i1", "i2"), merged.snapshot.rows.map { it.installId })
        assertEquals(InstallTrustState.Trusted, merged.snapshot.state)
        assertEquals("a", merged.accounts["i1"])
        assertEquals("b", merged.accounts["i2"])
        assertEquals(InstallTrustSnapshot.NONE, mergeTrustSnapshots(emptyList()).snapshot)
    }

    private fun view(tier: String = "small") = CloudDevice.View(tier, "running", false, null, 0, 0, 0, "")

    @Test
    fun `the cloud device is the first server's that has one, views united`() {
        val merged = mergeCloudSnapshots(
            listOf(
                CloudDeviceSnapshot(accountId = "a", views = mapOf("r1" to view())),
                CloudDeviceSnapshot(accountId = "b", mineId = "c2", mine = view("large"), views = mapOf("r2" to view("large"))),
            ),
        )
        assertEquals("b", merged.accountId)
        assertEquals("c2", merged.mineId)
        assertEquals(setOf("r1", "r2"), merged.views.keys)
        // Its actions run there; without one, on the server granting a plan.
        assertEquals("b", cloudAccount(merged, emptyMap(), listOf("a", "b")))
        val none = mergeCloudSnapshots(listOf(CloudDeviceSnapshot(accountId = "a"), CloudDeviceSnapshot(accountId = "b")))
        val plan = mapOf("b" to CloudStatus(entitlement = CloudEntitlement("small")))
        assertEquals("b", cloudAccount(none, plan, listOf("a", "b")))
        assertEquals("a", cloudAccount(none, emptyMap(), listOf("a", "b")))
    }
}
