package com.exponential.app.data.db

import android.app.Application
import android.database.sqlite.SQLiteDatabase
import androidx.room.Room
import java.io.File
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

/**
 * #EXP-2430 (domain core P3a): Room's exported schemas (app/schemas, committed)
 * upgrade a REAL database in place. The test builds the v143 file exactly as
 * Room 143 left it (its exported CREATE statements and identity hash), puts
 * one row in every table, then opens it with the app's builder minus the
 * destructive fallback: a missing migration path, or a migrated schema Room's
 * validation rejects, throws instead of wiping. Every row must survive (no
 * table was dropped and recreated empty), and the file ends on
 * [ROOM_SCHEMA_VERSION] with that version's exported identity hash.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], application = Application::class)
class RoomSchemaMigrationTest {
    private val json = Json { ignoreUnknownKeys = true }

    private fun schemaFile(version: Int): File {
        val dir = "schemas/com.exponential.app.data.db.ExponentialDatabase"
        val candidates = listOf("$dir/$version.json", "app/$dir/$version.json", "apps/android/app/$dir/$version.json")
        return candidates.map(::File).firstOrNull { it.isFile }
            ?: error("Room schema $version not exported (from ${File(".").absolutePath}); build with ksp")
    }

    private fun schema(version: Int): JsonObject =
        json.parseToJsonElement(schemaFile(version).readText()).jsonObject.getValue("database").jsonObject

    private fun JsonObject.str(key: String): String = getValue(key).jsonPrimitive.content

    /** A value of the column's affinity for a NOT NULL column without a default. */
    private fun sample(affinity: String): Any = when (affinity) {
        "INTEGER" -> 0
        "REAL" -> 0.0
        else -> "x"
    }

    @Test
    fun `a real v143 database upgrades to the current version in place`() {
        val from = 143
        val context = RuntimeEnvironment.getApplication()
        val name = "room-schema-migration.db"
        context.deleteDatabase(name)
        val file = context.getDatabasePath(name).also { it.parentFile?.mkdirs() }
        val old = schema(from)
        val tables = old.getValue("entities").jsonArray.map { it.jsonObject }

        SQLiteDatabase.openOrCreateDatabase(file, null).use { db ->
            for (entity in tables) {
                val table = entity.str("tableName")
                db.execSQL(entity.str("createSql").replace("\${TABLE_NAME}", table))
                entity["indices"]?.jsonArray?.forEach { index ->
                    db.execSQL(index.jsonObject.str("createSql").replace("\${TABLE_NAME}", table))
                }
                // Quoted by hand: some columns are SQL keywords (ci_jobs.check).
                val values = linkedMapOf<String, Any>()
                entity.getValue("fields").jsonArray.map { it.jsonObject }.forEach { field ->
                    val required = field["notNull"]?.jsonPrimitive?.boolean == true && field["defaultValue"] == null
                    val primary = entity.getValue("primaryKey").jsonObject.getValue("columnNames").jsonArray
                        .any { it.jsonPrimitive.content == field.str("columnName") }
                    if (!required && !primary) return@forEach
                    val value = sample(field.str("affinity"))
                    values[field.str("columnName")] = if (value is String) "$table-row" else value
                }
                db.execSQL(
                    "INSERT INTO `$table` (${values.keys.joinToString { "`$it`" }}) VALUES (${values.keys.joinToString { "?" }})",
                    values.values.toTypedArray(),
                )
            }
            old.getValue("setupQueries").jsonArray.forEach { db.execSQL(it.jsonPrimitive.content) }
            db.version = from
        }

        val room = Room.databaseBuilder(context, ExponentialDatabase::class.java, name)
            .addMigrations(*EXPLICIT_MIGRATIONS)
            .allowMainThreadQueries()
            .build()
        try {
            val db = room.openHelper.writableDatabase
            assertEquals(ROOM_SCHEMA_VERSION, db.version)
            for (entity in tables) {
                val table = entity.str("tableName")
                db.query("SELECT COUNT(*) FROM `$table`").use { cursor ->
                    cursor.moveToFirst()
                    assertEquals("$table kept its row", 1, cursor.getInt(0))
                }
            }
            db.query("SELECT identity_hash FROM room_master_table WHERE id = 42").use { cursor ->
                cursor.moveToFirst()
                assertEquals(schema(ROOM_SCHEMA_VERSION).str("identityHash"), cursor.getString(0))
            }
            // #EXP-2710 (v149): the local columns no shape sends any more are gone.
            for ((table, column) in droppedAtV149) {
                db.query("SELECT name FROM pragma_table_info('$table')").use { cursor ->
                    val columns = buildList { while (cursor.moveToNext()) add(cursor.getString(0)) }
                    assertTrue("$table.$column dropped (has $columns)", column !in columns)
                }
            }
            db.query("SELECT name FROM sqlite_master WHERE type = 'index' AND name = 'index_team_invites_token'").use {
                assertEquals("the token index went with its column", 0, it.count)
            }
            // A migrated row reads back through a DAO into its generated entity.
            val team = runBlocking { room.teamDao().observeById("teams-row").first() }
            assertEquals("teams-row", team?.name)
        } finally {
            room.close()
            context.deleteDatabase(name)
        }
    }

    private val droppedAtV149 = listOf(
        "comments" to "kind",
        "issue_subscribers" to "email",
        "sessions" to "plan_mode",
        "team_invites" to "token",
    )

    @Test
    fun `the v149 schema no longer has the unsynced local columns`() {
        val v149 = schema(149).getValue("entities").jsonArray.map { it.jsonObject }.associateBy { it.str("tableName") }
        for ((table, column) in droppedAtV149) {
            val columns = v149.getValue(table).getValue("fields").jsonArray.map { it.jsonObject.str("columnName") }
            assertTrue("$table.$column", column !in columns)
            assertTrue("$table.$column was there at v148", column in schema(148).getValue("entities").jsonArray
                .map { it.jsonObject }.first { it.str("tableName") == table }.getValue("fields").jsonArray
                .map { it.jsonObject.str("columnName") })
        }
    }

    @Test
    fun `every Room version from the first exported one is committed`() {
        for (version in 143..ROOM_SCHEMA_VERSION) assertTrue("schemas/$version.json", schemaFile(version).isFile)
    }
}
