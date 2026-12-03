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
 * #EXP-2329: v141 adds the three design-system tables (index names = the
 * ones Room derives from the entities' `@Index`), nothing refetches. Plus
 * the wire decode of each shape's row (jsonb `draft`, text integers).
 */
class DesignSystemShapeTest {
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
    fun `v141 adds the design system tables and refetches nothing`() {
        assertEquals(140, MIGRATION_140_141.startVersion)
        assertEquals(141, MIGRATION_140_141.endVersion)
        val statements = mutableListOf<String>()
        MIGRATION_140_141.migrate(recording(statements))
        val tables = mapOf(
            "design_systems" to listOf("team_id", "name", "description", "draft", "revision", "published_version",
                "created_by_id", "updated_by_id", "created_at", "updated_at"),
            "design_system_versions" to listOf("design_system_id", "team_id", "number", "note", "published_by_id", "created_at"),
            "design_system_defaults" to listOf("team_id", "repository_id", "state", "design_system_id", "version_id",
                "set_by_id", "created_at", "updated_at"),
        )
        for ((table, columns) in tables) {
            val create = statements.single { it.startsWith("CREATE TABLE IF NOT EXISTS `$table`") }
            for (column in columns) assertTrue("$table.$column", create.contains("`$column`"))
            assertTrue(table, statements.any { it.contains("`index_${table}_team_id`") })
        }
        assertTrue(statements.any { it.contains("`index_design_system_versions_design_system_id`") })
        assertTrue(statements.none { it.contains("electric_offsets") })
    }

    @Test
    fun `the shape rows decode`() {
        val system = json.decodeFromString(
            DesignSystemEntity.serializer(),
            """
            {"id": "d1", "team_id": "t1", "name": "Brand", "description": "", "draft": {"format": 1, "theme": {"extends": "neutral"}},
             "revision": "3", "published_version": 2, "created_by_id": "u1", "updated_by_id": null,
             "created_at": "2026-12-02 10:00:00+00", "updated_at": "2026-12-02 10:00:00+00"}
            """.trimIndent(),
        )
        assertEquals(3, system.revision)
        assertEquals(2, system.publishedVersion)
        assertTrue(system.hasDraft)
        assertTrue(system.draft!!.contains("\"neutral\""))
        val published = json.decodeFromString(DesignSystemEntity.serializer(), """{"id": "d2", "draft": null}""")
        assertNull(published.draft)
        assertFalse(published.hasDraft)
        val version = json.decodeFromString(
            DesignSystemVersionEntity.serializer(),
            """{"id": "v1", "design_system_id": "d1", "team_id": "t1", "number": "2", "note": null, "published_by_id": "u1", "created_at": "x"}""",
        )
        assertEquals(2, version.number)
        val default = json.decodeFromString(
            DesignSystemDefaultEntity.serializer(),
            """{"id": "f1", "team_id": "t1", "repository_id": null, "state": "team", "design_system_id": "d1", "version_id": null}""",
        )
        assertNull(default.repositoryId)
        assertEquals("d1", default.designSystemId)
    }
}
