package com.exponential.app.domain

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * #EXP-2696: THE New composer, replayed against `new-composer.json`
 * (tabs, bottom row, team filter, dismiss, content, presentation, copy and
 * test ids) like TS `new-composer.test.ts`; every case compares the WHOLE
 * expected value.
 */
class NewComposerTest {

    private val fixture: JsonObject =
        Json.parseToJsonElement(contractFixtureJson("new-composer.json")).jsonObject

    private fun cases(name: String) = fixture.getValue(name).jsonArray.map { it.jsonObject }
    private fun JsonObject.str(name: String): String = getValue(name).jsonPrimitive.content
    private fun JsonObject.strOrNull(name: String): String? = (get(name) as? JsonPrimitive)?.takeIf { it.isString }?.content

    private fun JsonObject.boolOr(name: String, default: Boolean): Boolean = (get(name) as? JsonPrimitive)?.booleanOrNull ?: default

    private fun tabJson(tab: NewComposer.Tab) = buildJsonObject {
        put("value", tab.value)
        put("kind", tab.kind.wire)
        put("label", tab.label)
        put("separatorBefore", tab.separatorBefore)
    }

    private fun filterJson(value: List<String>?): JsonElement =
        value?.let { ids -> JsonArray(ids.map(::JsonPrimitive)) } ?: JsonPrimitive(NewComposer.ALL)

    private fun filterOf(raw: JsonElement): List<String>? =
        (raw as? JsonArray)?.map { it.jsonPrimitive.content }

    @Test
    fun `copy, test ids and constants are the contract's`() {
        val copy = fixture.getValue("copy").jsonObject
        val ours = mapOf(
            "issue" to NewComposer.Copy.ISSUE, "createIssue" to NewComposer.Copy.CREATE_ISSUE, "create" to NewComposer.Copy.CREATE,
            "allTeams" to NewComposer.Copy.ALL_TEAMS, "teams" to NewComposer.Copy.TEAMS, "teamsCount" to NewComposer.Copy.TEAMS_COUNT,
            "more" to NewComposer.Copy.MORE, "expand" to NewComposer.Copy.EXPAND, "collapse" to NewComposer.Copy.COLLAPSE,
            "close" to NewComposer.Copy.CLOSE, "discard" to NewComposer.Copy.DISCARD, "draftSaved" to NewComposer.Copy.DRAFT_SAVED,
            "reopen" to NewComposer.Copy.REOPEN, "titlePlaceholder" to NewComposer.Copy.TITLE_PLACEHOLDER,
            "descriptionPlaceholder" to NewComposer.Copy.DESCRIPTION_PLACEHOLDER, "agentPlaceholder" to NewComposer.Copy.AGENT_PLACEHOLDER,
            "devicePlaceholder" to NewComposer.Copy.DEVICE_PLACEHOLDER,
            "agent" to NewComposer.Copy.AGENT, "device" to NewComposer.Copy.DEVICE,
            "unavailable" to NewComposer.Copy.UNAVAILABLE, "agentUnavailable" to NewComposer.Copy.AGENT_UNAVAILABLE,
            "deviceUnavailable" to NewComposer.Copy.DEVICE_UNAVAILABLE, "deviceOffline" to NewComposer.Copy.DEVICE_OFFLINE,
            "deviceNoAgent" to NewComposer.Copy.DEVICE_NO_AGENT,
        )
        assertEquals(copy.keys, ours.keys)
        for ((key, value) in ours) assertEquals(key, copy.str(key), value)

        val ids = fixture.getValue("testIds").jsonObject
        val ourIds = mapOf(
            "root" to NewComposer.TestIds.ROOT, "tabs" to NewComposer.TestIds.TABS,
            "agentPlace" to NewComposer.TestIds.AGENT_PLACE, "devicePlace" to NewComposer.TestIds.DEVICE_PLACE, "more" to NewComposer.TestIds.MORE,
            "teamFilter" to NewComposer.TestIds.TEAM_FILTER, "expand" to NewComposer.TestIds.EXPAND, "close" to NewComposer.TestIds.CLOSE,
            "title" to NewComposer.TestIds.TITLE, "field" to NewComposer.TestIds.FIELD, "bottomRow" to NewComposer.TestIds.BOTTOM_ROW,
            "plus" to NewComposer.TestIds.PLUS, "action" to NewComposer.TestIds.ACTION,
        )
        assertEquals(ids.keys, ourIds.keys)
        for ((key, value) in ourIds) assertEquals(key, ids.str(key), value)

        val presentation = fixture.getValue("presentation").jsonObject
        assertEquals(presentation.getValue("floatingWidth").jsonPrimitive.int, NewComposer.FLOATING_WIDTH)
        assertEquals(presentation.getValue("expandedWidth").jsonPrimitive.int, NewComposer.EXPANDED_WIDTH)
        assertEquals(presentation.getValue("topOffset").jsonPrimitive.int, NewComposer.TOP_OFFSET)
        assertEquals(fixture.getValue("motion").jsonObject.getValue("switchMs").jsonPrimitive.int, NewComposer.SWITCH_MS)
        assertEquals(fixture.getValue("motion").jsonObject.getValue("presentMs").jsonPrimitive.int, NewComposer.PRESENT_MS)
        val max = fixture.getValue("tabs").jsonObject.getValue("maxVisible").jsonObject
        for (factor in NewComposer.FormFactor.entries) assertEquals(max.getValue(factor.wire).jsonPrimitive.int, factor.maxVisible)
        val row = fixture.getValue("bottomRow").jsonObject
        assertEquals(row.getValue("issue").jsonArray.map { it.jsonPrimitive.content }, NewComposer.ISSUE_FIELDS)
        assertEquals(row.getValue("agent").jsonArray.map { it.jsonPrimitive.content }, NewComposer.AGENT_FIELDS)
        assertEquals(row.getValue("device").jsonArray.map { it.jsonPrimitive.content }, NewComposer.DEVICE_FIELDS)
        assertEquals(fixture.getValue("teamFilter").jsonObject.str("allValue"), NewComposer.ALL)
    }

    @Test
    fun `every tabs case matches`() {
        for (case in cases("tabsCases")) {
            val input = case.getValue("input").jsonObject
            val result = NewComposer.tabs(
                agents = input.getValue("agents").jsonArray.map { it.jsonObject }.map { a ->
                    NewComposer.TabsAgent(a.str("id"), a.str("name"), a.strOrNull("role"), a.strOrNull("ownerId"), a.getValue("sortOrder").jsonPrimitive.int)
                },
                me = input.strOrNull("me"),
                devices = input.getValue("devices").jsonArray.map { it.jsonObject }.map { d ->
                    NewComposer.TabsDevice(d.str("id"), d.str("name"), d.getValue("online").jsonPrimitive.boolean, d.getValue("coding").jsonPrimitive.boolean)
                },
                picked = input.strOrNull("picked"),
                pickedName = input.strOrNull("pickedName"),
                agentsLoaded = input.boolOr("agentsLoaded", true),
                devicesLoaded = input.boolOr("devicesLoaded", true),
            )
            val actual = buildJsonObject {
                put("tabs", JsonArray(result.tabs.map(::tabJson)))
                put("selected", result.selected)
                put("state", result.state.wire)
                put("notice", result.notice?.let(::JsonPrimitive) ?: JsonNull)
            }
            assertEquals(case.str("name"), case.getValue("expected"), actual)
        }
    }

    @Test
    fun `every row case matches (EXP-2974)`() {
        val all = cases("rowCases")
        assertTrue(all.isNotEmpty())
        for (case in all) {
            val input = case.getValue("input").jsonObject
            val row = NewComposer.row(
                tabs = input.getValue("tabs").jsonArray.map { it.jsonObject }.map { t ->
                    NewComposer.Tab(t.str("value"), NewComposer.TabKind.fromWire(t.str("kind"))!!, t.str("label"), t.getValue("separatorBefore").jsonPrimitive.boolean)
                },
                selected = input.str("selected"),
                state = input.strOrNull("state")?.let { NewComposer.TargetState.fromWire(it)!! } ?: NewComposer.TargetState.Ready,
                formFactor = NewComposer.FormFactor.fromWire(input.str("formFactor"))!!,
                fits = input.getValue("fits").jsonPrimitive.boolean,
            )
            val actual = buildJsonObject {
                put("grouped", row.grouped)
                put(
                    "places",
                    JsonArray(
                        row.places.map { p ->
                            buildJsonObject {
                                put("value", p.value?.let(::JsonPrimitive) ?: JsonNull)
                                put("kind", p.kind.wire)
                                put("label", p.label)
                                put("separatorBefore", p.separatorBefore)
                                put("selected", p.selected)
                                put("menu", p.menu?.let { menu -> JsonArray(menu.map(::JsonPrimitive)) } ?: JsonNull)
                            }
                        },
                    ),
                )
            }
            assertEquals(case.str("name"), case.getValue("expected"), actual)
        }
    }

    @Test
    fun `every bottom row case matches`() {
        for (case in cases("bottomRowCases")) {
            val input = case.getValue("input").jsonObject
            val row = NewComposer.bottomRow(
                NewComposer.TabKind.fromWire(input.str("kind"))!!,
                assistant = (input["assistant"] as? JsonPrimitive)?.booleanOrNull == true,
                pinsModel = (input["pinsModel"] as? JsonPrimitive)?.booleanOrNull == true,
            )
            val actual = buildJsonObject {
                put("fields", JsonArray(row.fields.map { f -> buildJsonObject { put("id", f.id); put("mode", f.mode.wire) } }))
                put("action", row.action.wire)
            }
            assertEquals(case.str("name"), case.getValue("expected"), actual)
        }
    }

    @Test
    fun `every team filter case matches`() {
        for (case in cases("teamFilterCases")) {
            val input = case.getValue("input").jsonObject
            val next = NewComposer.teamFilterPick(
                filterOf(input.getValue("current")),
                input.str("pick"),
                input.getValue("teamIds").jsonArray.map { it.jsonPrimitive.content },
            )
            assertEquals(case.str("name"), case.getValue("expected"), filterJson(next))
        }
    }

    @Test
    fun `every team filter shown case matches (EXP-2782)`() {
        val all = cases("teamFilterShownCases")
        assertTrue(all.isNotEmpty())
        for (case in all) {
            val input = case.getValue("input").jsonObject
            val shown = NewComposer.teamFilterShown(
                NewComposer.TabKind.fromWire(input.str("kind"))!!,
                input.getValue("teamCount").jsonPrimitive.int,
            )
            assertEquals(case.str("name"), case.getValue("expected").jsonPrimitive.boolean, shown)
        }
    }

    @Test
    fun `every team label case matches`() {
        for (case in cases("teamLabelCases")) {
            val input = case.getValue("input").jsonObject
            val label = NewComposer.teamFilterLabel(
                filterOf(input.getValue("current")),
                input.getValue("teams").jsonArray.map { it.jsonObject }.map { NewComposer.NamedTeam(it.str("id"), it.str("name")) },
            )
            assertEquals(case.str("name"), case.str("expected"), label)
        }
    }

    @Test
    fun `every dismiss case matches`() {
        for (case in cases("dismissCases")) {
            val input = case.getValue("input").jsonObject
            val result = NewComposer.dismiss(
                NewComposer.Dismiss.fromWire(input.str("how"))!!,
                input.getValue("hasContent").jsonPrimitive.boolean,
            )
            val actual = buildJsonObject { put("keep", result.keep); put("toast", result.toast) }
            assertEquals(case.str("name"), case.getValue("expected"), actual)
        }
    }

    @Test
    fun `every content case matches`() {
        for (case in cases("contentCases")) {
            val input = case.getValue("input").jsonObject
            val title = input["title"]?.takeIf { it !is JsonNull }?.jsonPrimitive?.content
            val files = (input["attachmentIds"] as? JsonArray)?.map { it.jsonPrimitive.content }
            assertEquals(
                case.str("name"),
                case.getValue("expected").jsonPrimitive.boolean,
                NewComposer.hasContent(input.str("text"), title, files),
            )
        }
    }

    @Test
    fun `every presentation case matches`() {
        for (case in cases("presentationCases")) {
            val input = case.getValue("input").jsonObject
            val result = NewComposer.presentation(
                NewComposer.FormFactor.fromWire(input.str("formFactor"))!!,
                input.getValue("expanded").jsonPrimitive.boolean,
                home = input.str("host") == "home",
                kind = NewComposer.TabKind.fromWire(input.str("kind"))!!,
            )
            assertEquals(case.str("name"), case.str("expected"), result.wire)
        }
    }
}
