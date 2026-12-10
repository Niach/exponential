package com.exponential.app.domain

import com.exponential.app.domain.DeviceModels.toJson
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * #EXP-2248: [DeviceModels] replays `fixtures/device-models.json` — every
 * `cases` entry's view equals its `expect` exactly (nulls kept), and the
 * copy, kinds, icons, actions, commands and testIds are the fixture's.
 */
class DeviceModelsTest {

    private val fixture: JsonObject by lazy { Json.parseToJsonElement(contractFixtureJson("device-models.json")).jsonObject }

    private fun JsonObject.obj(key: String) = getValue(key).jsonObject
    private fun JsonObject.str(key: String) = getValue(key).jsonPrimitive.content
    private fun JsonObject.strings() = mapValues { it.value.jsonPrimitive.content }

    private fun ctx(o: JsonObject) = DeviceModels.Context(
        local = o.getValue("local").jsonPrimitive.boolean,
        owner = o.getValue("owner").jsonPrimitive.boolean,
        online = o.getValue("online").jsonPrimitive.boolean,
        capable = o.getValue("capable").jsonPrimitive.boolean,
        device = o.str("device"),
        peers = fixturePeers(o),
    )

    @Test
    fun `every case matches the fixture`() {
        val cases = fixture.getValue("cases").jsonArray.map { it.jsonObject }
        assertTrue(cases.size >= 10)
        for (case in cases) {
            val models = case.getValue("models")
            val report = if (models is JsonNull) null else DeviceModels.fromJson(models.jsonObject).also { assertNotNull(case.str("name"), it) }
            val actual: JsonElement = DeviceModels.view(report, ctx(case.obj("ctx")))?.toJson() ?: JsonNull
            assertEquals(case.str("name"), case.getValue("expect"), actual)
        }
    }

    @Test
    fun `every case parses from its synced jsonb text the same way`() {
        for (case in fixture.getValue("cases").jsonArray.map { it.jsonObject }) {
            val models = case.getValue("models")
            val parsed = DeviceModels.parse(if (models is JsonNull) null else models.toString())
            val actual: JsonElement = DeviceModels.view(parsed, ctx(case.obj("ctx")))?.toJson() ?: JsonNull
            assertEquals(case.str("name"), case.getValue("expect"), actual)
        }
        assertNull(DeviceModels.parse(""))
        assertNull(DeviceModels.parse("not json"))
    }

    @Test
    fun `modelSize rounds like the reference`() {
        assertEquals("674 MB", DeviceModels.modelSize(674342336))
        assertEquals("1.2 GB", DeviceModels.modelSize(1299999999, down = true))
        assertEquals("1.3 GB", DeviceModels.modelSize(1250000000))
    }

    @Test
    fun `copy, kinds, icons, actions, commands and testIds are the fixture's`() {
        assertEquals(fixture.str("cap"), DeviceModels.CAP)
        assertEquals(fixture.obj("commands").strings(), DeviceModels.COMMANDS)
        assertEquals(
            fixture.getValue("kinds").jsonArray.map {
                val k = it.jsonObject
                DeviceModels.Kind(k.str("kind"), k.str("icon"), k.str("tone"), k.getValue("managed").jsonPrimitive.boolean)
            },
            DeviceModels.KINDS,
        )
        assertEquals(fixture.obj("roleIcons").strings(), DeviceModels.ROLE_ICONS)
        assertEquals(
            fixture.obj("actions").mapValues { (_, v) ->
                val a = v.jsonObject
                DeviceModels.ActionCopy(a.str("label"), a.str("icon"), a.getValue("destructive").jsonPrimitive.boolean)
            },
            DeviceModels.ACTIONS,
        )
        val copy = fixture.obj("copy")
        val c = DeviceModels.Copy
        assertEquals(copy.str("title"), c.TITLE)
        assertEquals(copy.str("reveal"), c.REVEAL)
        assertEquals(copy.str("used"), c.USED)
        assertEquals(copy.str("ram"), c.RAM)
        assertEquals(copy.str("needsGpu"), c.NEEDS_GPU)
        assertEquals(copy.str("needsRam"), c.NEEDS_RAM)
        assertEquals(copy.str("progress"), c.PROGRESS)
        assertEquals(copy.str("failed"), c.FAILED)
        assertEquals(copy.str("failedUnknown"), c.FAILED_UNKNOWN)
        assertEquals(copy.str("removeConfirm"), c.REMOVE_CONFIRM)
        assertEquals(copy.str("onPeer"), c.ON_PEER)
        assertEquals(copy.obj("groups").strings(), c.GROUPS)
        assertEquals(copy.obj("roles").strings(), c.ROLES)
        assertEquals(copy.obj("badges").strings(), c.BADGES)
        val notices = copy.obj("notices")
        fun notice(o: JsonObject) = DeviceModels.NoticeCopy(o.str("type"), o.str("title"), o.str("message"))
        assertEquals(notice(notices.obj("update")), c.NOTICE_UPDATE)
        assertEquals(notice(notices.obj("offline")), c.NOTICE_OFFLINE)
        assertEquals(setOf("update", "offline"), notices.keys)
        val ids = fixture.obj("testIds")
        assertEquals(ids.str("section"), DeviceModels.TestIds.SECTION)
        assertEquals(ids.str("row"), DeviceModels.TestIds.ROW)
        assertEquals(ids.str("menu"), DeviceModels.TestIds.MENU)
        assertEquals(ids.str("button"), DeviceModels.TestIds.BUTTON)
    }

    @Test
    fun `the tree and its events route remote actions only`() {
        val case = fixture.getValue("cases").jsonArray.map { it.jsonObject }.first { it.str("name").startsWith("UI generation from a phone") }
        val view = DeviceModels.view(DeviceModels.fromJson(case.obj("models")), ctx(case.obj("ctx")))!!
        val tree = DeviceModels.tree(view)
        assertEquals("Stack", tree.str("component"))
        // #EXP-2519: top-level Sections, Models first, then one per group.
        val sections = tree.getValue("children").jsonArray.map { it.jsonObject }
        assertEquals(listOf(DeviceModels.TestIds.SECTION, "device-models-group-ui"), sections.map { it.str("id") })
        assertTrue(sections.all { it.str("component") == "Section" })
        val models = sections.first()
        val text = tree.toString()
        assertTrue(text.contains("\"device-model-menu-ui.2b\""))
        assertTrue(text.contains("\"device-model-button-ui.4b\""))
        val menuCtx = buildJsonObject { put("modelId", "ui.2b") }
        assertEquals("remove" to "ui.2b", DeviceModels.eventAction(DeviceModels.EVENT, menuCtx, buildJsonObject { put("value", "remove") }))
        assertNull(DeviceModels.eventAction(DeviceModels.EVENT, menuCtx, buildJsonObject { put("value", "reveal") }))
        assertNull(DeviceModels.eventAction("other", menuCtx, buildJsonObject { put("value", "remove") }))
        val buttonCtx = buildJsonObject { put("modelId", "ui.4b"); put("action", "download") }
        assertEquals("download" to "ui.4b", DeviceModels.eventAction(DeviceModels.EVENT, buttonCtx, null))
        val prompt = DeviceModels.removePrompt("Express 2B")
        assertEquals("Remove Express 2B? It downloads again when you need it.", prompt.title)
        assertEquals(listOf("cancel", "remove"), prompt.actions.map { it.id })
        assertEquals(JsonPrimitive("Models"), models.obj("props")["title"])
    }
}
