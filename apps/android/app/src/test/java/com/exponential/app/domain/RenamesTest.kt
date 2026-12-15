package com.exponential.app.domain

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** #EXP-2767: renames.json replayed, the same cases ×4 (web renames.test.ts). */
class RenamesTest {

    private val fixture = Json.parseToJsonElement(contractFixtureJson("renames.json")).jsonObject

    private fun cases(key: String): List<JsonObject> =
        fixture.getValue(key).jsonArray.map { it.jsonObject }.also { assertTrue(key, it.isNotEmpty()) }

    private fun JsonObject.str(key: String) = getValue(key).jsonPrimitive.content
    private fun JsonObject.strs(key: String) = (this[key] as? JsonArray)?.map { it.jsonPrimitive.content } ?: emptyList()

    @Test
    fun theConstantsAndCopyAreTheContracts() {
        assertEquals(fixture.getValue("slugMax").jsonPrimitive.int, Renames.SLUG_MAX)
        assertEquals(fixture.strs("reservedSlugs"), Renames.RESERVED_SLUGS)
        val copy = fixture.getValue("copy").jsonObject
        assertEquals(copy.str("slugLabel"), Renames.Copy.SLUG_LABEL)
        assertEquals(copy.str("prefixLabel"), Renames.Copy.PREFIX_LABEL)
        assertEquals(copy.str("slugInvalid"), Renames.Copy.SLUG_INVALID)
        assertEquals(copy.str("slugTaken"), Renames.Copy.SLUG_TAKEN)
        assertEquals(copy.str("prefixInvalid"), Renames.Copy.PREFIX_INVALID)
        assertEquals(copy.str("prefixTaken"), Renames.Copy.PREFIX_TAKEN)
    }

    @Test
    fun everySuggestCase() = cases("suggestCases").forEach {
        assertEquals(it.str("name"), it.str("slug"), Renames.slugSuggestion(it.str("input")))
    }

    @Test
    fun everyDraftCase() = cases("draftCases").forEach {
        val input = it.getValue("input").jsonObject
        assertEquals(
            it.str("name"),
            it.str("draft"),
            Renames.slugDraft(input.str("savedName"), input.str("savedSlug"), input.str("name"), input.str("slug"), input.getValue("edited").jsonPrimitive.boolean),
        )
    }

    @Test
    fun everySlugCase() = cases("slugCases").forEach {
        assertEquals(it.str("name"), it.getValue("valid").jsonPrimitive.boolean, Renames.validSlug(it.str("input")))
    }

    @Test
    fun everyPrefixCase() = cases("prefixCases").forEach {
        assertEquals(it.str("name"), it.getValue("prefix").jsonPrimitive.contentOrNull, Renames.normalizePrefix(it.str("input")))
    }

    @Test
    fun everyBoardSlugCase() = cases("boardSlugCases").forEach { case ->
        val boards = case.getValue("boards").jsonArray.map { it.jsonObject }.map { Renames.SlugHolder(it.str("id"), it.str("slug"), it.strs("previousSlugs")) }
        assertEquals(case.str("name"), case.getValue("board").jsonPrimitive.contentOrNull, Renames.boardForSlug(case.str("slug"), boards))
    }

    @Test
    fun everyIdentifierCase() = cases("identifierCases").forEach { case ->
        val boards = case.getValue("boards").jsonArray.map { it.jsonObject }.map { Renames.PrefixHolder(it.str("prefix"), it.strs("previousPrefixes")) }
        assertEquals(case.str("name"), case.str("current"), Renames.currentIdentifier(case.str("identifier"), boards))
    }
}
