package com.exponential.app.domain

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * #EXP-2549: the settings dialog ×4 — `settings-nav.json` `dialog`
 * `dialogCases`, `linkCases`, `searchCases` and `headCases` replay against
 * [SettingsDialog] (TS `settings-dialog.test.ts`, Rust `settings_dialog`).
 */
class SettingsDialogTest {

    private val dialog: JsonObject by lazy {
        Json.parseToJsonElement(contractFixtureJson("settings-nav.json")).jsonObject.getValue("dialog").jsonObject
    }

    private fun JsonObject.str(key: String): String? =
        this[key]?.takeUnless { it is JsonNull }?.jsonPrimitive?.content

    private fun JsonObject.devices(key: String): List<SettingsDialog.Device> =
        getValue(key).jsonArray.map { it.jsonObject }.map { SettingsDialog.Device(it.str("id")!!, it.str("name")!!) }

    private fun viewer(case: JsonObject) = SettingsDialog.Viewer(
        platform = case.str("platform")!!,
        isOwner = case.str("role") == "owner",
        isCloud = case.getValue("cloud").jsonPrimitive.boolean,
        device = case["device"]?.takeUnless { it is JsonNull }?.jsonObject?.let { SettingsDialog.Device(it.str("id")!!, it.str("name")!!) },
        devices = case.devices("devices"),
        teams = case.getValue("teams").jsonArray.map { it.jsonPrimitive.content },
    )

    @Test
    fun `dialogCases replay`() {
        val cases = dialog.getValue("dialogCases").jsonArray.map { it.jsonObject }
        assertTrue(cases.isNotEmpty())
        for (case in cases) {
            val expected = case.getValue("expected").jsonArray.map { it.jsonObject }.map { group ->
                SettingsDialog.Group(
                    id = group.str("id")!!,
                    label = group.str("label"),
                    items = group.getValue("items").jsonArray.map { it.jsonPrimitive.content },
                )
            }
            assertEquals(case.str("name"), expected, SettingsDialog.groups(viewer(case)))
        }
    }

    @Test
    fun `linkCases replay`() {
        val cases = dialog.getValue("linkCases").jsonArray.map { it.jsonObject }
        assertTrue(cases.isNotEmpty())
        for (case in cases) {
            val expected = case["expected"]?.takeUnless { it is JsonNull }?.jsonObject?.let {
                SettingsDialog.Target(it.str("page"), it.str("team"), it.str("sub"))
            }
            val actual = SettingsDialog.linkTarget(
                path = case.str("path")!!,
                platform = case.str("platform")!!,
                isOwner = case.str("role") == "owner",
                isCloud = case.getValue("cloud").jsonPrimitive.boolean,
                currentTeam = case.str("currentTeam"),
                thisDevice = case.str("thisDevice"),
            )
            assertEquals(case.str("name"), expected, actual)
        }
    }

    @Test
    fun `searchCases replay`() {
        val cases = dialog.getValue("searchCases").jsonArray.map { it.jsonObject }
        assertTrue(cases.isNotEmpty())
        for (case in cases) {
            val expected = case.getValue("expected").jsonArray.map { it.jsonObject }.map { group ->
                group.str("page")!! to group.getValue("rows").jsonArray.map { it.jsonPrimitive.content }
            }
            val actual = SettingsDialog.search(case.str("query")!!, viewer(case)).map { group ->
                group.page to group.rows.map { it.label }
            }
            assertEquals(case.str("name"), expected, actual)
            val view = case["view"]?.takeUnless { it is JsonNull }?.jsonObject?.let { v ->
                SettingsDialog.SearchView(
                    title = v.str("title")!!,
                    caption = v.str("caption")!!,
                    sections = v.getValue("sections").jsonArray.map { it.jsonObject }.map {
                        SettingsDialog.SearchSection(it.str("page")!!, it.str("title")!!, it.str("action")!!, it.str("id")!!, it.str("render")!!)
                    },
                    empty = v.str("empty"),
                )
            }
            assertEquals("view: ${case.str("name")}", view, SettingsDialog.searchView(case.str("query")!!, viewer(case)))
        }
    }

    @Test
    fun `headCases replay`() {
        val cases = dialog.getValue("headCases").jsonArray.map { it.jsonObject }
        assertTrue(cases.isNotEmpty())
        for (case in cases) {
            val expected = case.getValue("expected").jsonObject
            val head = SettingsDialog.pageHead(
                id = case.str("page")!!,
                team = case.str("team"),
                device = case.str("device"),
                deviceName = case.str("deviceName"),
            )
            assertEquals(case.str("name"), SettingsDialog.Head(expected.str("title")!!, expected.str("description")!!), head)
        }
    }

    @Test
    fun `search head counts rows and pages`() {
        val viewer = SettingsDialog.Viewer(isOwner = true, teams = listOf("acme"))
        val groups = SettingsDialog.search("digest", viewer)
        val head = SettingsDialog.searchHead(" digest ", groups)
        assertEquals("Results for “digest”", head.title)
        assertEquals("2 settings on 1 page", head.description)
        assertEquals("No settings match “zz”", SettingsDialog.searchEmpty("zz"))
    }
}
