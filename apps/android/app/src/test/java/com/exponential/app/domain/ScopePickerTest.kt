package com.exponential.app.domain

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.double
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.long
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

// #EXP-2254: the ScopePicker model, replayed off `scope-picker.json`
// (TS `scope-picker.test.ts`, same case names; a case's input merged over `world`).
class ScopePickerTest {
    private val fixture: JsonObject = Json.parseToJsonElement(contractFixtureJson("scope-picker.json")).jsonObject

    private fun JsonObject.str(key: String): String? =
        this[key]?.takeUnless { it is JsonNull }?.jsonPrimitive?.content

    private fun JsonObject.strings(key: String): List<String>? =
        this[key]?.takeUnless { it is JsonNull }?.jsonArray?.map { it.jsonPrimitive.content }

    private fun cases(key: String): List<JsonObject> =
        fixture.getValue(key).jsonArray.map { it.jsonObject }.also { assertTrue(key, it.isNotEmpty()) }

    private fun merged(case: JsonObject): JsonObject =
        JsonObject(fixture.getValue("world").jsonObject + case.getValue("input").jsonObject)

    private fun world(input: JsonObject) = ScopePicker.World(
        teams = input.getValue("teams").jsonArray.map {
            val t = it.jsonObject
            ScopePicker.Team(t.str("id")!!, t.str("name")!!, t.str("lastActivityAt"))
        },
        boards = input.getValue("boards").jsonArray.map {
            val b = it.jsonObject
            ScopePicker.Board(
                b.str("id")!!, b.str("teamId")!!, b.str("name")!!, b.str("prefix")!!,
                b.getValue("sortOrder").jsonPrimitive.double, b.str("icon"), b.str("repositoryId"), b.str("color"),
            )
        },
        repositories = input["repositories"]?.jsonArray.orEmpty().map {
            val r = it.jsonObject
            ScopePicker.Repository(r.str("id")!!, r.str("teamId")!!, r.str("fullName")!!)
        },
        issues = input["issues"]?.jsonArray.orEmpty().map {
            val i = it.jsonObject
            ScopePicker.Issue(i.str("identifier")!!, i.str("boardId")!!)
        },
    )

    private fun mode(input: JsonObject) =
        if (input.str("mode") == "teamBoard") ScopePicker.Mode.TEAM_BOARD else ScopePicker.Mode.TEAM

    private fun multi(input: JsonObject) = input["multi"]?.jsonPrimitive?.boolean ?: false

    private fun entries(element: JsonElement?): List<ScopePicker.Entry> =
        (element as? JsonArray).orEmpty().map { ScopePicker.Entry(it.jsonObject.str("teamId")!!, it.jsonObject.str("boardId")) }

    private fun json(value: String?): JsonElement = value?.let(::JsonPrimitive) ?: JsonNull
    private fun json(values: List<String>?): JsonElement = values?.let { JsonArray(it.map(::JsonPrimitive)) } ?: JsonNull

    private fun json(d: ScopePicker.Default) = JsonObject(
        mapOf("teamId" to json(d.teamId), "boardId" to json(d.boardId), "teamIds" to json(d.teamIds), "reason" to json(d.reason)),
    )

    private fun json(o: ScopePicker.Option) = JsonObject(
        mapOf(
            "id" to json(o.id), "team" to json(o.team), "board" to json(o.board), "label" to json(o.label),
            "prefix" to json(o.prefix), "icon" to json(o.icon), "hint" to json(o.hint),
        ),
    )

    private fun json(e: ScopePicker.Entry) = JsonObject(mapOf("teamId" to json(e.teamId), "boardId" to json(e.boardId)))

    @Test
    fun `copy, limits and keys are the fixture's`() {
        val copy = fixture.getValue("copy").jsonObject
        assertEquals(copy.str("suggested"), ScopePicker.COPY_SUGGESTED)
        assertEquals(copy.str("teams"), ScopePicker.COPY_TEAMS)
        assertEquals(copy.str("all"), ScopePicker.COPY_ALL)
        assertEquals(copy.str("more"), ScopePicker.COPY_MORE)
        assertEquals(copy.str("pair"), ScopePicker.COPY_PAIR)
        assertEquals(copy.str("chooseTeam"), ScopePicker.COPY_CHOOSE_TEAM)
        assertEquals(copy.str("chooseBoard"), ScopePicker.COPY_CHOOSE_BOARD)
        assertEquals(fixture.getValue("recentMax").jsonPrimitive.int, ScopePicker.RECENT_MAX)
        val storage = fixture.getValue("storage").jsonObject
        assertEquals(storage.str("key"), ScopePicker.STORAGE_KEY)
        assertEquals(storage.getValue("legacy").jsonObject.str("android"), ScopePicker.LEGACY_KEY)
        assertEquals(fixture.getValue("flash").jsonObject.getValue("durationMs").jsonPrimitive.long, ScopePicker.FLASH_MS)
        val hints = fixture.getValue("reasonHints").jsonObject
        assertEquals(hints.keys, ScopePicker.REASON_HINTS.keys)
        for ((reason, hint) in ScopePicker.REASON_HINTS) assertEquals(reason, hints.str(reason), hint)
        val testIds = fixture.getValue("testIds").jsonObject
        assertEquals(testIds.str("pill"), ScopePicker.TEST_ID_PILL)
        assertEquals(testIds.str("option")!!.replace("{id}", "x"), ScopePicker.optionTestId("x"))
        assertEquals(testIds.str("section")!!.replace("{id}", "x"), ScopePicker.sectionTestId("x"))
        assertEquals("scope-recent:v1:acc1:share", ScopePicker.recentKey("acc1", "share"))
    }

    @Test
    fun `resolveCases match the fixture`() {
        for (case in cases("resolveCases")) {
            val input = merged(case)
            val context = input["context"]?.jsonObject
            val cues = input["cues"]?.jsonObject
            val got = ScopePicker.resolveDefault(
                world = world(input),
                mode = mode(input),
                multi = multi(input),
                context = ScopePicker.Context(context?.str("boardId"), context?.str("teamId"), context?.strings("teamIds")),
                cues = ScopePicker.Cues(cues?.strings("issueRefs").orEmpty(), cues?.str("repositoryId"), cues?.str("url")),
                recents = entries(input["recents"]),
            )
            assertEquals(case.str("name"), case.getValue("expected"), json(got))
        }
    }

    @Test
    fun `optionCases match the fixture`() {
        for (case in cases("optionCases")) {
            val input = merged(case)
            val resolved = input["resolved"]?.takeUnless { it is JsonNull }?.jsonObject?.let {
                ScopePicker.Default(it.str("teamId"), it.str("boardId"), it.strings("teamIds"), it.str("reason"))
            }
            val got = ScopePicker.options(
                world = world(input),
                mode = mode(input),
                multi = multi(input),
                recents = entries(input["recents"]),
                resolved = resolved,
                query = input.str("query").orEmpty(),
            )
            val gotJson = JsonArray(
                got.map { s ->
                    JsonObject(mapOf("id" to json(s.id), "title" to json(s.title), "options" to JsonArray(s.options.map { json(it) })))
                },
            )
            assertEquals(case.str("name"), case.getValue("expected"), gotJson)
        }
    }

    @Test
    fun `pillCases match the fixture`() {
        for (case in cases("pillCases")) {
            val input = merged(case)
            val value = input.getValue("value").jsonObject
            val got = ScopePicker.pillLabel(
                world(input),
                mode(input),
                ScopePicker.Value(value.str("teamId"), value.str("boardId"), value.strings("teamIds")),
                multi(input),
            )
            assertEquals(case.str("name"), case.str("expected"), got)
        }
    }

    @Test
    fun `chip cases match the fixture`() {
        val chip = fixture.getValue("chip").jsonObject
        assertEquals(chip.str("testId"), ScopePicker.TEST_ID_CHIP)
        val cases = chip.getValue("cases").jsonArray.map { it.jsonObject }.also { assertTrue("chip.cases", it.isNotEmpty()) }
        for (case in cases) {
            val input = merged(case)
            val value = input.getValue("value").jsonObject
            val got = ScopePicker.chipLabel(
                world(input),
                ScopePicker.Value(value.str("teamId"), value.str("boardId"), value.strings("teamIds")),
            )
            assertEquals(case.str("name"), case.str("expected"), got)
        }
    }

    @Test
    fun `recordCases match the fixture`() {
        for (case in cases("recordCases")) {
            val input = case.getValue("input").jsonObject
            val entry = input.getValue("entry").jsonObject
            val got = ScopePicker.recordUse(entries(input["recents"]), ScopePicker.Entry(entry.str("teamId")!!, entry.str("boardId")))
            assertEquals(case.str("name"), case.getValue("expected"), JsonArray(got.map { json(it) }))
        }
    }

    @Test
    fun `textCueCases match the fixture`() {
        for (case in cases("textCueCases")) {
            val got = ScopePicker.textCues(case.str("input")!!)
            assertEquals(
                case.str("name"),
                case.getValue("expected"),
                JsonObject(mapOf("issueRefs" to json(got.issueRefs), "url" to json(got.url))),
            )
        }
    }

    @Test
    fun `repositoryCueCases match the fixture`() {
        val repositories = world(fixture.getValue("world").jsonObject).repositories
        for (case in cases("repositoryCueCases")) {
            val input = case.getValue("input").jsonObject
            val got = ScopePicker.repositoryCue(input.str("picked"), input.strings("deviceRepositories").orEmpty(), repositories)
            assertEquals(case.str("name"), case.str("expected"), got)
        }
    }

    @Test
    fun `followCases match the fixture`() {
        fun default(o: JsonObject) = ScopePicker.Default(o.str("teamId"), o.str("boardId"), o.strings("teamIds"), o.str("reason"))
        for (case in cases("followCases")) {
            val input = case.getValue("input").jsonObject
            val got = ScopePicker.follow(
                default(input.getValue("opened").jsonObject),
                default(input.getValue("held").jsonObject),
                default(input.getValue("fresh").jsonObject),
                input.getValue("picked").jsonPrimitive.boolean,
            )
            assertEquals(
                case.str("name"),
                case.getValue("expected"),
                JsonObject(mapOf("scope" to json(got.scope), "flash" to JsonPrimitive(got.flash))),
            )
        }
    }

    // ── #EXP-2625 `select` ───────────────────────────────────────────────────

    private fun selectCases(key: String): List<JsonObject> =
        fixture.getValue("select").jsonObject.getValue(key).jsonArray.map { it.jsonObject }.also { assertTrue(key, it.isNotEmpty()) }

    @Test
    fun `select copy is the fixture's`() {
        val copy = fixture.getValue("select").jsonObject.getValue("copy").jsonObject
        assertEquals(copy.str("board"), ScopePicker.SELECT_COPY_BOARD)
    }

    @Test
    fun `select nodeCases match the fixture`() {
        // #EXP-2782: the multi arm is gone on the phones (no composer draws it).
        for (case in selectCases("nodeCases")) {
            val input = merged(case)
            if (multi(input)) continue
            val v = input.getValue("value").jsonObject
            val images = (input["images"] as? JsonObject).orEmpty().mapValues { (_, it) -> (it as? JsonPrimitive)?.takeUnless { p -> p is JsonNull }?.content }
            val got = ScopePicker.selectProps(
                world(input), mode(input),
                ScopePicker.Value(v.str("teamId"), v.str("boardId"), v.strings("teamIds")),
                images = images, reason = input.str("reason"),
                title = input.str("title"),
            )
            // `expected_value` = only the node's value is pinned.
            case["expected"]?.let { assertEquals(case.str("name"), it, got) }
            case["expected_value"]?.let { assertEquals(case.str("name"), it, got.getValue("value")) }
        }
    }

    @Test
    fun `select changeCases match the fixture`() {
        for (case in selectCases("changeCases")) {
            val input = merged(case)
            if (multi(input)) continue
            val got = ScopePicker.selectChange(world(input), mode(input), input.str("value")!!)
            val expected = JsonObject(mapOf("teamId" to json(got.teamId), "boardId" to json(got.boardId), "teamIds" to json(got.teamIds)))
            assertEquals(case.str("name"), case.getValue("expected"), expected)
        }
    }
}
