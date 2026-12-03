package com.exponential.app.data.db

import androidx.sqlite.db.SupportSQLiteDatabase
import java.lang.reflect.Proxy
import kotlinx.serialization.json.Json
import org.junit.Assert.assertEquals
import org.junit.Test

/** #EXP-2305 (device-sharing.json): v141 adds `devices.runner_team_ids`,
 *  refetching ONLY the devices shape; the uuid[] decodes like
 *  `shared_team_ids`. */
class RunnerTeamsMigrationTest {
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
    fun `v141 adds devices runner_team_ids and refetches only devices`() {
        assertEquals(140, MIGRATION_140_141.startVersion)
        assertEquals(141, MIGRATION_140_141.endVersion)
        val statements = mutableListOf<String>()
        MIGRATION_140_141.migrate(recording(statements))
        assertEquals(
            listOf(
                "ALTER TABLE `devices` ADD COLUMN `runner_team_ids` TEXT NOT NULL DEFAULT '[]'",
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
    fun `a device row decodes runner_team_ids, an older row none`() {
        val row = json.decodeFromString(
            DeviceEntity.serializer(),
            """{"id": "r1", "user_id": "u1", "device_id": "d1", "runner_team_ids": "{t1,t2}"}""",
        )
        assertEquals(listOf("t1", "t2"), row.runnerTeamIds)
        val older = json.decodeFromString(DeviceEntity.serializer(), """{"id": "r1", "user_id": "u1", "device_id": "d1"}""")
        assertEquals(emptyList<String>(), older.runnerTeamIds)
    }
}
