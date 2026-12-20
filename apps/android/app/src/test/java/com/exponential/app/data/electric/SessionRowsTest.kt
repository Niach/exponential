package com.exponential.app.data.electric

import io.ktor.client.HttpClient
import io.ktor.client.engine.mock.MockEngine
import io.ktor.client.engine.mock.respond
import io.ktor.http.HttpStatusCode
import io.ktor.http.Url
import io.ktor.http.headersOf
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

// #EXP-2744: the phone syncs the session ROOTS whole and reads the children
// as subsets of `/api/shapes/sessions` (`log=changes_only`).
class SessionRowsTest {
    private val json = Json { ignoreUnknownKeys = true; isLenient = true; explicitNulls = false }

    private fun row(id: String, parent: String?, root: String, updated: String) =
        """{"key":"\"public\".\"sessions\"/\"$id\"","headers":{"operation":"insert"},"value":{"id":"$id","team_id":"t","parent_id":${parent?.let { "\"$it\"" } ?: "null"},"root_id":"$root","depth":"${if (parent == null) 0 else 1}","user_id":"u","status":"idle","shared":"true","updated_at":"$updated","created_at":"2026-12-01T00:00:00Z"}}"""

    @Test
    fun `the roots sync whole, the children stream changes only`() {
        assertEquals("/api/shapes/session-roots", SessionShapes.ROOTS_PATH)
        assertEquals("/api/shapes/sessions", SessionShapes.CHILDREN_PATH)
        assertEquals(mapOf("log" to "changes_only"), SessionShapes.CHILDREN_PARAMS)
        // From `-1` Electric would replay the whole change log.
        assertEquals("now", SessionShapes.CHILDREN_START)
        // A roots re-snapshot replaces the roots and keeps every loaded child.
        assertEquals("DELETE FROM sessions WHERE parent_id IS NULL", SessionShapes.ROOTS_REFETCH_SQL)
    }

    @Test
    fun `the live children, a tree and rows by id are subset reads`() {
        assertEquals("\"parent_id\" IS NOT NULL AND \"ended_at\" IS NULL", SessionShapes.LIVE.where)
        assertEquals(emptyMap<String, String>(), SessionShapes.LIVE.params)
        assertEquals(SessionShapes.Subset("\"root_id\" = \$1", mapOf("1" to "r")), SessionShapes.tree("r"))

        // `id` is a uuid column: a non-id would fail the whole read (400).
        fun id(n: Int) = "00000000-0000-4000-8000-%012d".format(n)
        val reads = SessionShapes.ids((250 downTo 1).map(::id) + id(1) + "" + "not-an-id")
        assertEquals(listOf(100, 100, 50), reads.map { it.params.size })
        assertTrue(reads[0].where.startsWith("\"id\" IN (\$1, \$2, "))
        assertTrue(reads[0].where.endsWith("\$100)"))
        assertEquals(id(1), reads[0].params["1"])
        assertEquals(emptyList<Any>(), SessionShapes.ids(listOf("abc", "")))

        val query = SessionShapes.query(SessionShapes.tree("r")).toMap()
        assertEquals("-1", query["offset"])
        assertEquals("changes_only", query["log"])
        assertEquals("r", json.parseToJsonElement(query.getValue("subset__params")).jsonObject["1"]?.jsonPrimitive?.content)
        assertNull(SessionShapes.query(SessionShapes.LIVE).toMap()["subset__params"])
    }

    @Test
    fun `a tree read asks the children's shape and keeps its inserts`() = runBlocking {
        var seen: Url? = null
        var bearer: String? = null
        val engine = MockEngine { request ->
            seen = request.url
            bearer = request.headers["Authorization"]
            respond(
                """{"metadata":{"xmin":"1"},"data":[${row("c1", "r", "r", "2026-12-02T00:00:00Z")},${row("c2", "c1", "r", "2026-12-03T00:00:00Z")}]}""",
                HttpStatusCode.OK,
                headersOf("Content-Type", "application/json"),
            )
        }
        val rows = SessionShapes.fetch(HttpClient(engine), "http://test/", "token", SessionShapes.tree("r")).use { body ->
            ArrayList<com.exponential.app.data.db.SessionEntity>().also { out -> body.open().use { SessionShapes.forEachRow(json, it) { row -> out.add(row) } } }
        }
        assertEquals(listOf("c1", "c2"), rows.map { it.id })
        assertEquals("r", rows[0].parentId)
        assertEquals("/api/shapes/sessions", seen!!.encodedPath)
        assertEquals("changes_only", seen!!.parameters["log"])
        assertEquals("\"root_id\" = \$1", seen!!.parameters["subset__where"])
        assertEquals("Bearer token", bearer)
    }

    @Test
    fun `a failed read throws, a mangled body too`() {
        val engine = MockEngine { respond("", HttpStatusCode.InternalServerError) }
        assertThrows(kotlinx.io.IOException::class.java) {
            runBlocking { SessionShapes.fetch(HttpClient(engine), "http://test", "token", SessionShapes.LIVE) }
        }
        assertThrows(kotlinx.io.IOException::class.java) { SessionShapes.rows(json, "<html>") }
        assertEquals(emptyList<Any>(), SessionShapes.rows(json, """{"metadata":{},"data":[]}"""))
        assertThrows(kotlinx.io.IOException::class.java) { SessionShapes.rows(json, "  ") }
        assertThrows(kotlinx.io.IOException::class.java) { SessionShapes.rows(json, """{"data":[${row("c", "r", "r", "2026-12-02T00:00:00Z")},""") }
    }

    // #ERR-54 / ANDROID-49: a subset body streams row by row, whatever the
    // order of its keys, and keeps only the inserts.
    @Test
    fun `a subset body streams its inserts in order`() {
        val update = """{"key":"x","headers":{"operation":"update"},"value":{"id":"u"}}"""
        val body = """ {"data":[${row("c1", "r", "r", "2026-12-02T00:00:00Z")},$update,${row("c2", "c1", "r", "2026-12-03T00:00:00Z")}],"metadata":{"xmin":"1","xip_list":[]},"extra":1}"""
        val seen = ArrayList<String>()
        SessionShapes.forEachRow(json, body.byteInputStream()) { seen.add(it.id) }
        assertEquals(listOf("c1", "c2"), seen)
        assertEquals(listOf("c1"), SessionShapes.rows(json, "\n[${row("c1", "r", "r", "2026-12-02T00:00:00Z")}]").map { it.id })
    }

    @Test
    fun `a big subset body is spooled, not held`() = runBlocking {
        val many = (1..2_000).joinToString(",") { row("c$it", "r", "r", "2026-12-02T00:00:00Z") }
        val engine = MockEngine { respond("""{"metadata":{},"data":[$many]}""", HttpStatusCode.OK) }
        var count = 0
        SessionShapes.fetch(HttpClient(engine), "http://test", "token", SessionShapes.tree("r")).use { body ->
            body.open().use { SessionShapes.forEachRow(json, it) { count++ } }
        }
        assertEquals(2_000, count)
    }

    @Test
    fun `a read never replaces a newer row the stream wrote`() {
        val older = SessionShapes.rows(json, "[${row("c", "r", "r", "2026-12-02T00:00:00Z")}]").single()
        val newer = SessionShapes.rows(json, "[${row("c", "r", "r", "2026-12-03T00:00:00Z")}]").single()
        assertTrue(SessionShapes.replaces(null, older))
        assertTrue(SessionShapes.replaces(older, newer))
        assertTrue(SessionShapes.replaces(newer, newer))
        assertFalse(SessionShapes.replaces(newer, older))
    }
}
