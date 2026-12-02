package com.exponential.app.data.db

import androidx.sqlite.db.SupportSQLiteDatabase
import java.lang.reflect.Proxy
import kotlinx.serialization.json.Json
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** #EXP-2248 (device-models.json): v140 adds `devices.models`, refetching
 *  ONLY the devices shape; the row keeps the jsonb as its raw text. */
class DeviceModelsMigrationTest {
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
    fun `v140 adds devices models and refetches only devices`() {
        assertEquals(139, MIGRATION_139_140.startVersion)
        assertEquals(140, MIGRATION_139_140.endVersion)
        val statements = mutableListOf<String>()
        MIGRATION_139_140.migrate(recording(statements))
        assertEquals(
            listOf(
                "ALTER TABLE `devices` ADD COLUMN `models` TEXT",
                "UPDATE `electric_offsets` SET `handle` = '', `offset` = '-1', `is_live` = 0, " +
                    "`needs_refetch` = 1 WHERE `shape` = 'devices'",
            ),
            statements,
        )
    }

    private val json = Json {
        ignoreUnknownKeys = true
        explicitNulls = false
        encodeDefaults = true
    }

    @Test
    fun `a device row keeps models as its json text`() {
        val row = json.decodeFromString(
            DeviceEntity.serializer(),
            """{"id": "r1", "user_id": "u1", "device_id": "d1", "models": {"dir": "d", "items": []}}""",
        )
        assertEquals("d", com.exponential.app.domain.DeviceModels.parse(row.models)?.dir)
        val older = json.decodeFromString(DeviceEntity.serializer(), """{"id": "r1", "user_id": "u1", "device_id": "d1"}""")
        assertNull(older.models)
    }
}
