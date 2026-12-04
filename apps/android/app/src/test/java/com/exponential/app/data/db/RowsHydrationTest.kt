package com.exponential.app.data.db

import com.exponential.app.data.api.HttpClientModule
import com.exponential.app.data.electric.ShapeClient
import com.exponential.app.data.electric.ShapeMessage
import io.ktor.client.HttpClient
import io.ktor.client.engine.mock.MockEngine
import io.ktor.client.engine.mock.respond
import io.ktor.http.HttpStatusCode
import java.io.File
import java.math.BigDecimal
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.flowOf
import kotlinx.serialization.KSerializer
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * #EXP-2412 (domain core P1): replays `rows-hydration.json`
 * (`packages/domain-contract/fixtures/`) on the Room entities' decoders. A
 * case patches one column of its table's Electric-form base row; the row
 * travels as a shape `insert` message through [ShapeClient.decodeMessages]
 * with the production [Json] ([HttpClientModule.provideJson]), exactly as a
 * poll body would, and the probed column reads back off the entity. A row the
 * entity cannot decode is the shape client's decode drop. Today's
 * Android-only differences are the fixture's `platforms.android` overrides.
 */
class RowsHydrationTest {
    private sealed interface Outcome {
        data object Dropped : Outcome
        data object Decoded : Outcome
        data class Value(val value: JsonElement) : Outcome
    }

    private class NoOffsets : ElectricOffsetDao {
        override suspend fun get(shape: String): ElectricOffsetEntity? = null
        override fun observeIsLive(shape: String): Flow<Boolean?> = flowOf(null)
        override suspend fun upsert(item: ElectricOffsetEntity) {}
        override suspend fun clear() {}
    }

    private val json = HttpClientModule.provideJson()

    /** One insert through the real Electric message parsing. */
    private fun <T : Any> decode(table: String, serializer: KSerializer<T>, row: JsonObject): T? {
        var dropped = false
        val client = ShapeClient(
            client = HttpClient(MockEngine { respond("", HttpStatusCode.OK) }),
            baseUrlProvider = { "http://test" },
            tokenProvider = { "token" },
            shapeName = table,
            urlPath = "/api/shapes/$table",
            valueSerializer = serializer,
            offsetDao = NoOffsets(),
            json = json,
            onMessages = {},
            onDecodeDrop = { dropped = true },
        )
        val message = buildJsonObject {
            put("headers", buildJsonObject { put("operation", "insert") })
            put("key", "\"public\".\"$table\"/\"${row["id"]?.jsonPrimitive?.content}\"")
            put("value", row)
        }
        val messages = client.decodeMessages("[$message]")
        val insert = messages.filterIsInstance<ShapeMessage.Insert<T>>().singleOrNull()
        check(dropped == (insert == null)) { "a lost insert must be a decode drop" }
        return insert?.value
    }

    private fun str(value: String?): JsonElement = value?.let(::JsonPrimitive) ?: JsonNull
    private fun num(value: Number?): JsonElement = value?.let(::JsonPrimitive) ?: JsonNull
    private fun list(value: List<String>): JsonElement = buildJsonArray { value.forEach { add(JsonPrimitive(it)) } }

    /** A jsonb column kept as text: its JSON structure, else the string itself. */
    private fun jsonText(value: String?): JsonElement = when (value) {
        null -> JsonNull
        else -> runCatching { Json.parseToJsonElement(value) }.getOrNull() ?: JsonPrimitive(value)
    }

    private fun <T : Any> probe(table: String, serializer: KSerializer<T>, row: JsonObject, read: (T) -> JsonElement?): Outcome {
        val entity = decode(table, serializer, row) ?: return Outcome.Dropped
        return read(entity)?.let(Outcome::Value) ?: Outcome.Decoded
    }

    private fun hydrate(table: String, column: String, row: JsonObject): Outcome = when (table) {
        "issues" -> probe(table, IssueEntity.serializer(), row) { r ->
            when (column) {
                "status_id" -> str(r.statusId)
                "board_id" -> str(r.boardId)
                "description" -> str(r.description)
                "title" -> str(r.title)
                "estimate" -> num(r.estimate)
                "sort_order" -> num(r.sortOrder)
                "due_date" -> str(r.dueDate)
                "completed_at" -> str(r.completedAt)
                "created_at" -> str(r.createdAt)
                "status" -> str(r.status)
                "priority" -> str(r.priority)
                "source" -> str(r.source)
                else -> null
            }
        }
        "attachments" -> probe(table, AttachmentEntity.serializer(), row) { r ->
            when (column) {
                "size_bytes" -> num(r.sizeBytes)
                "as_file" -> JsonPrimitive(r.asFile)
                else -> null
            }
        }
        "users" -> probe(table, UserEntity.serializer(), row) { r ->
            when (column) {
                "email" -> str(r.email)
                "created_at" -> str(r.createdAt)
                else -> null
            }
        }
        "devices" -> probe(table, DeviceEntity.serializer(), row) { r ->
            when (column) {
                "active_sessions" -> num(r.activeSessions)
                "sandbox" -> JsonPrimitive(r.sandbox)
                "launch_defaults" -> jsonText(r.launchDefaults)
                "agents" -> jsonText(r.agents)
                "shared_team_ids" -> list(r.sharedTeamIds)
                "sandbox_hosts" -> list(r.sandboxHosts)
                else -> null
            }
        }
        else -> error("no Android entity wired for probe table $table")
    }

    /** JSON equality with numbers compared by value (`2` == `2.0`). */
    private fun same(a: JsonElement, b: JsonElement): Boolean = when {
        a is JsonNull || b is JsonNull -> a is JsonNull && b is JsonNull
        a is JsonArray && b is JsonArray -> a.size == b.size && a.indices.all { same(a[it], b[it]) }
        a is JsonObject && b is JsonObject -> a.keys == b.keys && a.keys.all { same(a.getValue(it), b.getValue(it)) }
        a is JsonPrimitive && b is JsonPrimitive -> when {
            a.isString || b.isString -> a.isString == b.isString && a.content == b.content
            a.booleanOrNull != null || b.booleanOrNull != null -> a.booleanOrNull == b.booleanOrNull
            else -> BigDecimal(a.content).compareTo(BigDecimal(b.content)) == 0
        }
        else -> false
    }

    private fun matches(outcome: Outcome, expect: JsonObject): Boolean = when (outcome) {
        Outcome.Dropped -> expect["dropped"]?.jsonPrimitive?.booleanOrNull == true
        Outcome.Decoded -> expect["decoded"]?.jsonPrimitive?.booleanOrNull == true
        is Outcome.Value -> expect["value"]?.let { same(outcome.value, it) } == true
    }

    private fun fixture(): JsonObject {
        val candidates = listOf(
            "../../../packages/domain-contract/fixtures/rows-hydration.json",
            "../../packages/domain-contract/fixtures/rows-hydration.json",
            "packages/domain-contract/fixtures/rows-hydration.json",
        )
        val file = candidates.map(::File).firstOrNull { it.isFile }
            ?: error("rows-hydration.json not found from ${File(".").absolutePath}")
        return Json.parseToJsonElement(file.readText()).jsonObject
    }

    @Test
    fun rowsHydrationReplaysOnTheEntities() {
        val fixture = fixture()
        val bases = fixture.getValue("baseRows").jsonObject
        val cases = fixture.getValue("families").jsonArray.flatMap { it.jsonObject.getValue("cases").jsonArray } +
            fixture.getValue("extraColumns").jsonArray
        assertTrue("${cases.size} cases", cases.size > 60)
        val failures = cases.map { it.jsonObject }.mapNotNull { case ->
            val table = case.getValue("table").jsonPrimitive.content
            val column = case.getValue("column").jsonPrimitive.content
            val base = bases.getValue(table).jsonObject
            val row = JsonObject(
                if (case.getValue("kind").jsonPrimitive.content == "missing") base - column
                else base + (column to case.getValue("wire")),
            )
            val override = (case["platforms"] as? JsonObject)?.get("android") as? JsonObject
            val expect = (override?.get("expect") ?: case.getValue("expect")).jsonObject
            val outcome = hydrate(table, column, row)
            if (matches(outcome, expect)) null
            else "${case.getValue("name").jsonPrimitive.content}: got $outcome, want $expect"
        }
        assertTrue("${failures.size} of ${cases.size} cases differ:\n${failures.joinToString("\n")}", failures.isEmpty())
    }

    @Test
    fun everyBaseRowDecodesAsIs() {
        val bases = fixture().getValue("baseRows").jsonObject
        for (table in listOf("issues", "attachments", "users", "devices")) {
            val outcome = hydrate(table, "", bases.getValue(table).jsonObject)
            assertTrue("$table: $outcome", outcome == Outcome.Decoded)
        }
    }
}
