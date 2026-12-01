package com.exponential.app.domain

import java.io.File
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * #EXP-2278: the `#` menu over every member team, locked ×4 (TS
 * `issue-ref-menu.test.ts`, iOS `IssueRefMenuTests`, desktop
 * `domain::issue_ref_menu`) against the ONE contract fixture.
 */
class IssueRefMenuTest {

    private data class TestRow(
        override val id: String,
        override val identifier: String,
        override val teamId: String?,
    ) : IssueRefMenu.Row

    @Test
    fun `every fixture case arranges byte exact`() {
        val root = Json.parseToJsonElement(fixtureJson()).jsonObject
        val teams = root.getValue("teams").jsonArray.map {
            val obj = it.jsonObject
            IssueRefMenu.Team(obj.getValue("id").jsonPrimitive.content, obj.getValue("name").jsonPrimitive.content)
        }
        fun str(obj: JsonObject, key: String): String? =
            obj[key]?.takeUnless { it is JsonNull }?.jsonPrimitive?.content
        val cases = root.getValue("cases").jsonArray
        assertTrue(cases.size >= 10)
        for (element in cases) {
            val case = element.jsonObject
            val name = case.getValue("name").jsonPrimitive.content
            val ranked = case.getValue("ranked").jsonArray.map {
                val obj = it.jsonObject
                TestRow(
                    obj.getValue("id").jsonPrimitive.content,
                    obj.getValue("identifier").jsonPrimitive.content,
                    str(obj, "teamId"),
                )
            }
            val expected = case.getValue("expected").jsonArray.map {
                val obj = it.jsonObject
                obj.getValue("id").jsonPrimitive.content to str(obj, "badge")
            }
            val got = IssueRefMenu.arrange(
                ranked,
                query = case.getValue("query").jsonPrimitive.content,
                teamId = str(case, "teamId"),
                teams = teams,
                limit = case.getValue("limit").jsonPrimitive.int,
            )
            assertEquals(name, expected, got.map { it.row.id to it.badge })
        }
    }

    @Test
    fun `tokens normalize like the engine`() {
        assertEquals(listOf("er-1"), IssueRefMenu.tokens("  #er-1 "))
        assertEquals(listOf("fix", "ops-1"), IssueRefMenu.tokens("fix #ops-1"))
        assertEquals(emptyList<String>(), IssueRefMenu.tokens("   "))
    }
}

private fun fixtureJson(): String {
    val candidates = listOf(
        "../../../packages/domain-contract/fixtures/issue-ref-menu.json",
        "../../packages/domain-contract/fixtures/issue-ref-menu.json",
        "packages/domain-contract/fixtures/issue-ref-menu.json",
    )
    val file = candidates.map(::File).firstOrNull { it.isFile }
        ?: error("issue-ref-menu.json not found from ${File(".").absolutePath}")
    return file.readText()
}
