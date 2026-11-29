package com.exponential.app.data.db

import androidx.sqlite.db.SupportSQLiteDatabase
import java.lang.reflect.Proxy
import kotlinx.serialization.json.Json
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** #EXP-2231 (device-sandbox.json): v139 adds `devices.sandbox` +
 *  `sandbox_hosts` and `sessions.sandboxed`, refetching ONLY those two
 *  shapes; the rows decode them from Electric's text forms, tRPC's camelCase
 *  and their absence. */
class SandboxMigrationTest {
    /** A database that records every `execSQL` (nothing else is called). */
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

    @Test
    fun `v139 adds the sandbox columns and refetches only devices and sessions`() {
        assertEquals(138, MIGRATION_138_139.startVersion)
        assertEquals(139, MIGRATION_138_139.endVersion)
        val statements = mutableListOf<String>()
        MIGRATION_138_139.migrate(recording(statements))
        assertEquals(
            listOf(
                "ALTER TABLE `devices` ADD COLUMN `sandbox` INTEGER NOT NULL DEFAULT 0",
                "ALTER TABLE `devices` ADD COLUMN `sandbox_hosts` TEXT NOT NULL DEFAULT '[]'",
                "ALTER TABLE `sessions` ADD COLUMN `sandboxed` INTEGER NOT NULL DEFAULT 0",
                "UPDATE `electric_offsets` SET `handle` = '', `offset` = '-1', `is_live` = 0, " +
                    "`needs_refetch` = 1 WHERE `shape` IN ('devices', 'sessions')",
            ),
            statements,
        )
    }

    // Mirrors HttpClientProvider's shared Json.
    private val json = Json {
        ignoreUnknownKeys = true
        explicitNulls = false
        encodeDefaults = true
    }

    @Test
    fun `a device row decodes the sandbox and its hosts`() {
        val electric = json.decodeFromString(
            DeviceEntity.serializer(),
            """{"id": "r1", "user_id": "u1", "device_id": "d1", "sandbox": "true", "sandbox_hosts": "{registry.lan:5000,[fd00::12]:8080}"}""",
        )
        assertTrue(electric.sandbox)
        assertEquals(listOf("registry.lan:5000", "[fd00::12]:8080"), electric.sandboxHosts)
        val trpc = json.decodeFromString(
            DeviceEntity.serializer(),
            """{"id": "r1", "userId": "u1", "deviceId": "d1", "sandbox": false, "sandboxHosts": ["nas.home:443"]}""",
        )
        assertFalse(trpc.sandbox)
        assertEquals(listOf("nas.home:443"), trpc.sandboxHosts)
        val older = json.decodeFromString(DeviceEntity.serializer(), """{"id": "r1", "user_id": "u1", "device_id": "d1"}""")
        assertFalse(older.sandbox)
        assertEquals(emptyList<String>(), older.sandboxHosts)
    }

    @Test
    fun `a session row decodes sandboxed`() {
        assertTrue(json.decodeFromString(SessionEntity.serializer(), """{"id": "s1", "sandboxed": "t"}""").sandboxed)
        assertFalse(json.decodeFromString(SessionEntity.serializer(), """{"id": "s1"}""").sandboxed)
    }
}
