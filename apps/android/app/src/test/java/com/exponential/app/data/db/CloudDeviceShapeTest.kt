package com.exponential.app.data.db

import androidx.sqlite.db.SupportSQLiteDatabase
import java.lang.reflect.Proxy
import kotlinx.serialization.json.Json
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * #EXP-2363: v143 adds the `cloud_devices` table (the 36th shape; the index
 * name = the one Room derives from the entity's `@Index`), nothing refetches.
 * Plus the wire decode of a shape row (pg boolean, text int / bigint).
 */
class CloudDeviceShapeTest {
    private fun recording(statements: MutableList<String>): SupportSQLiteDatabase =
        Proxy.newProxyInstance(
            SupportSQLiteDatabase::class.java.classLoader,
            arrayOf(SupportSQLiteDatabase::class.java),
        ) { _, method, args ->
            if (method.name == "execSQL") {
                statements += args!![0] as String
                null
            } else {
                error("unexpected ${method.name}")
            }
        } as SupportSQLiteDatabase

    // Mirrors HttpClientProvider's shared Json.
    private val json = Json {
        ignoreUnknownKeys = true
        explicitNulls = false
        encodeDefaults = true
    }

    @Test
    fun `v143 adds the cloud_devices table and refetches nothing`() {
        assertEquals(142, MIGRATION_142_143.startVersion)
        assertEquals(143, MIGRATION_142_143.endVersion)
        val statements = mutableListOf<String>()
        MIGRATION_142_143.migrate(recording(statements))
        assertTrue(statements.first().startsWith("CREATE TABLE IF NOT EXISTS `cloud_devices`"))
        for (column in listOf("user_id", "device_row_id", "tier", "state", "queued", "step", "image_version",
            "period_start", "active_seconds", "egress_bytes", "disk_bytes", "last_active_at", "created_at", "updated_at")) {
            assertTrue(column, statements.first().contains("`$column`"))
        }
        // The server-only columns stay behind the proxy's allowlist.
        for (column in listOf("host_id", "flags", "vm_state", "auth_session_id", "shared_team_ids")) {
            assertFalse(column, statements.first().contains("`$column`"))
        }
        assertTrue(statements.any { it.contains("`index_cloud_devices_user_id`") })
        assertTrue(statements.none { it.contains("electric_offsets") })
    }

    @Test
    fun `a cloud_devices row decodes`() {
        val row = json.decodeFromString(
            CloudDeviceEntity.serializer(),
            """
            {"id": "6f1c0b9e-2f4a-4c1e-9a55-0d6f3b2a7c10", "user_id": "u_8xK2pQ", "device_row_id": null,
             "tier": "m", "state": "running", "queued": "f", "step": null, "image_version": "2026.12.1",
             "period_start": "2026-12-01 00:00:00+00", "active_seconds": "3600", "egress_bytes": "5368709120",
             "disk_bytes": "21474836480", "last_active_at": "2026-12-03 09:15:00+00",
             "created_at": "2026-12-01 00:00:00+00", "updated_at": "2026-12-03 09:15:00+00"}
            """.trimIndent(),
        )
        assertEquals("m", row.tier)
        assertEquals("running", row.state)
        assertFalse(row.queued)
        assertNull(row.deviceRowId)
        assertEquals(3600, row.activeSeconds)
        assertEquals(5_368_709_120L, row.egressBytes)
        assertEquals(21_474_836_480L, row.diskBytes)
        assertEquals("2026.12.1", row.imageVersion)
        // Native JSON forms (tRPC) decode too.
        val native = json.decodeFromString(
            CloudDeviceEntity.serializer(),
            """{"id": "c2", "queued": true, "active_seconds": 12, "egress_bytes": 7, "state": "creating", "step": "boot"}""",
        )
        assertTrue(native.queued)
        assertEquals(12, native.activeSeconds)
        assertEquals(7L, native.egressBytes)
        assertEquals("boot", native.step)
        val bare = json.decodeFromString(CloudDeviceEntity.serializer(), """{"id": "c3"}""")
        assertEquals("creating", bare.state)
        assertEquals(0L, bare.diskBytes)
        assertNull(bare.lastActiveAt)
        assertNull(bare.starterRepositoryId)
        // #EXP-2372 (v145): the starter repository's id syncs.
        val starter = json.decodeFromString(
            CloudDeviceEntity.serializer(),
            """{"id": "c4", "starter_repository_id": "0b6f9a2e-1c3d-4e5f-8a7b-9c0d1e2f3a4b"}""",
        )
        assertEquals("0b6f9a2e-1c3d-4e5f-8a7b-9c0d1e2f3a4b", starter.starterRepositoryId)
    }
}
