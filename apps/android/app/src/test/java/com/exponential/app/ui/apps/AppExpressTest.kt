package com.exponential.app.ui.apps

import com.exponential.app.data.db.AppEntity
import com.exponential.app.domain.AppActions
import com.exponential.app.domain.Apps
import java.io.File
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test

/**
 * #VAPP-324: a synced app read as format 7 on the real
 * samples/apps/v7/time-tracker envelope (the desktop's `app_express.rs`
 * tests, same cases): the projection, the kind matching and a press → the
 * `apps.records.batch` writes + the `ui` effects.
 */
class AppExpressTest {
    private val app = "5f0b6c1e-0000-4000-8000-000000000001"
    private val entry = "0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0"
    private val inputs = AppExpress.RunInputs(1_794_000_000_000, "ab".repeat(32), "d1")

    private fun engine() {
        val dir = System.getProperty("jna.library.path").orEmpty()
        assumeTrue("the Engine's host library", listOf("dylib", "so").any { File(dir, "libeengine_ffi.$it").exists() })
    }

    private fun envelopeText(): String = File(System.getProperty("exponential.apps.timeTracker7")!!).readText()

    private fun projected(text: String = envelopeText()): AppExpress.Projected = AppExpress.project(text).getOrThrow()

    private fun obj(text: String): JsonObject = Json.parseToJsonElement(text).jsonObject

    private fun rows() = listOf(AppExpress.row(entry, "entry", """{"date":"2026-11-12","hours":7.5,"note":"Review","minutes":450}"""))

    /** The sample's `log` toast adds a Date to Text (`+ ' on ' + date`): engine 1
     *  refuses that (`typeMismatch`, a package bug fixed upstream); the toast without it. */
    private fun patchedLogToast(): String {
        val env = obj(envelopeText())
        fun patch(e: JsonElement, inToast: Boolean = false): JsonElement = when (e) {
            is JsonObject -> {
                val toast = inToast || (e["call"] as? JsonPrimitive)?.content == "toast"
                JsonObject(
                    e.mapValues { (k, v) ->
                        if (toast && k == "args") JsonObject((v as JsonObject) + ("message" to JsonPrimitive("'Logged ' + formatDuration(hours, 'h:mm')")))
                        else patch(v, false)
                    },
                )
            }
            is JsonArray -> JsonArray(e.map { patch(it) })
            else -> e
        }
        val body = env["body"]!!.jsonObject
        val actions = body["actions"]!!.jsonObject
        val log = actions["log"]!!.jsonObject
        val patchedLog = JsonObject(log + ("steps" to patch(log["steps"]!!)))
        return JsonObject(env + ("body" to JsonObject(body + ("actions" to JsonObject(actions + ("log" to patchedLog)))))).toString()
    }

    @Test
    fun `the time tracker projects a marked view`() {
        engine()
        val p = projected()
        val view = obj(p.viewJson)
        assertEquals(listOf("addProject", "edit", "log", "log_hours", "remove", "setTarget"), view["express"]!!.jsonObject["actions"]!!.jsonArray.map { it.jsonPrimitive.content })
        assertEquals(listOf("addProject", "edit", "log", "log_hours", "remove", "setTarget"), p.actions)
        assertNotNull(view["records"]!!.jsonObject["Entry"])
        val body = p.engineBody.jsonObject
        assertNull(body["exposes"])
        assertNotNull(body["actions"])
    }

    /** #FEED-433: the settings tab lists what the format 7 envelope declares, and never reads the format 6 package. */
    @Test
    fun `the settings tab lists the ops of the envelope's exponential port`() {
        engine()
        val env = obj(envelopeText())
        val body = env["body"]!!.jsonObject
        val port = obj("""{"kind":"exponential","ops":["notifications.push","issues.delete"]}""")
        val ports = JsonObject((body["ports"]?.jsonObject ?: JsonObject(emptyMap())) + ("exponential" to port))
        val envelope = JsonObject(env + ("body" to JsonObject(body + ("ports" to ports)))).toString()
        val row = AppEntity(
            id = app,
            teamId = "t1",
            slug = "tt",
            name = "Time tracker",
            packageJson = """{"formatVersion":6,"functions":["exponential_issues_create"]}""",
            express = envelope,
        )

        val published = row.toListEntry()
        val view = AppExpress.view(published.runningExpressJson)
        val declared = AppExpress.declaredActions(view)
        assertEquals(listOf("exponential_issues_delete", "exponential_notifications_push"), declared)
        assertEquals(listOf("exponential_notifications_push"), declared.filter(AppActions::actionGrantable))
        assertTrue(Apps.policyRows(view).any { it.kind == "Entry" })

        // Never published = the head's envelope; published = never the draft's.
        val draft = row.copy(express = null, expressDraft = envelope).toListEntry()
        assertEquals(declared, AppExpress.declaredActions(AppExpress.view(draft.runningExpressJson)))
        val ahead = row.copy(express = envelopeText(), expressDraft = envelope).toListEntry()
        assertEquals(emptyList<String>(), AppExpress.declaredActions(AppExpress.view(ahead.runningExpressJson)))
        // No envelope = no tools, whatever the format 6 package says.
        val none = row.copy(express = null).toListEntry()
        assertEquals(emptyList<String>(), AppExpress.declaredActions(AppExpress.view(none.runningExpressJson)))
    }

    @Test
    fun `a format 6 package is refused`() {
        engine()
        assertEquals("format", AppExpress.project("""{"formatVersion": 6, "id": "x", "templates": {}}""").exceptionOrNull()?.message)
        assertTrue(AppExpress.project("not json").isFailure)
    }

    @Test
    fun `stored kinds read under their format 7 names`() {
        assertEquals("Entry", AppExpress.kindName7("entry"))
        assertEquals("TimeEntry", AppExpress.kindName7("time_entry"))
        assertEquals("Entry", AppExpress.kindName7("Entry"))
        assertEquals("Ab2", AppExpress.kindName7("_ab2_"))
    }

    @Test
    fun `log inserts with the screen's number and runs the ui effects`() {
        engine()
        val args = obj("""{"date":"2026-11-13","hours":1.5,"note":"","project":""}""")
        val p = AppExpress.plan(app, projected(patchedLogToast()), rows(), "log", args, inputs).getOrThrow()
        assertEquals(1, p.writes.size)
        val w = p.writes[0]
        assertEquals("upsert", w["op"]!!.jsonPrimitive.content)
        assertEquals("Entry", w["kind"]!!.jsonPrimitive.content)
        assertEquals(1.5, w["data"]!!.jsonObject["hours"]!!.jsonPrimitive.content.toDouble(), 0.0)
        assertEquals("2026-11-13", w["data"]!!.jsonObject["date"]!!.jsonPrimitive.content)
        assertEquals(36, w["newId"]!!.jsonPrimitive.content.length)
        assertEquals(listOf("/draft/open" to JsonPrimitive(false)), p.sets)
        assertEquals(1, p.toasts.size)
        assertTrue(p.toasts.toString(), p.toasts[0].first.startsWith("Logged 1:30"))
    }

    @Test
    fun `edit and remove name the stored row`() {
        engine()
        val edit = AppExpress.plan(app, projected(), rows(), "edit", obj("""{"entry":"$entry","date":"2026-11-12","hours":8,"note":"Review","project":null}"""), inputs).getOrThrow()
        assertEquals(listOf(obj("""{"op":"upsert","kind":"Entry","id":"$entry","data":{"hours":8}}""")), edit.writes)
        val remove = AppExpress.plan(app, projected(), rows(), "remove", obj("""{"entry":"$entry"}"""), inputs).getOrThrow()
        assertEquals(listOf(obj("""{"op":"delete","id":"$entry"}""")), remove.writes)
    }

    @Test
    fun `a false require lands nothing with its message`() {
        engine()
        val out = AppExpress.plan(app, projected(), rows(), "log", obj("""{"date":"2026-11-13","hours":0,"note":"","project":""}"""), inputs)
        assertEquals("Log more than 0 hours", out.exceptionOrNull()?.message)
    }

    @Test
    fun `batch writes follow the boundary changes`() {
        assertEquals(obj("""{"op":"delete","id":"x"}"""), AppExpress.batchWrite(obj("""{"op":"delete","kind":"Entry","id":"x"}""")))
        assertEquals(obj("""{"op":"upsert","kind":"Entry","data":{"a":1},"newId":"x"}"""), AppExpress.batchWrite(obj("""{"op":"insert","kind":"Entry","id":"x","data":{"a":1}}""")))
        assertEquals(obj("""{"op":"upsert","kind":"Entry","id":"x","data":{}}"""), AppExpress.batchWrite(obj("""{"op":"update","kind":"Entry","id":"x"}""")))
        assertNull(AppExpress.batchWrite(obj("""{"op":"move","kind":"Entry","id":"x"}""")))
    }

    @Test
    fun `now is ISO with milliseconds in UTC`() {
        assertEquals("2026-11-07T09:00:00.000Z", AppExpress.isoMs(java.time.Instant.parse("2026-11-07T09:00:00Z").toEpochMilli()))
    }
}
