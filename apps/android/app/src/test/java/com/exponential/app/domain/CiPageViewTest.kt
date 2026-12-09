package com.exponential.app.domain

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * #EXP-2172: [CiPageView] builds the SAME genUI trees as web
 * `apps/web/src/lib/ci-page-view.ts`: `fixtures/ci-page-view.json` replayed
 * node for node (ids, props, slots, events, child order). #EXP-2665:
 * `runsCases`, THE runs list (and the repo page's CI tab with a `repositoryId`).
 */
class CiPageViewTest {

    private val golden: JsonObject by lazy { Json.parseToJsonElement(contractFixtureJson("ci-page-view.json")).jsonObject }
    private val scenario: CiPage.Input by lazy {
        CiPageTest.input(Json.parseToJsonElement(contractFixtureJson("ci-page.json")).jsonObject.getValue("scenario").jsonObject)
    }

    private fun JsonObject.str(key: String): String? = (this[key] as? JsonPrimitive)?.takeIf { it !is JsonNull }?.contentOrNull

    private fun normalize(e: JsonElement): JsonElement = when (e) {
        is JsonObject -> JsonObject(e.mapValues { normalize(it.value) })
        is JsonArray -> JsonArray(e.map(::normalize))
        is JsonPrimitive -> if (!e.isString && e !is JsonNull) e.content.toDoubleOrNull()?.let(::JsonPrimitive) ?: e else e
    }

    @Test
    fun `the runs list tree is web's`() {
        val cases = golden.getValue("runsCases").jsonArray.map { it.jsonObject }
        assertTrue(cases.isNotEmpty())
        assertTrue(cases.any { it.str("repositoryId") != null })
        for (case in cases) {
            val world = when (case.str("world")) {
                "empty" -> scenario.copy(runs = emptyList(), jobs = emptyList(), pullRequests = emptyList(), runners = emptyList(), trains = emptyList(), trainEvents = emptyList())
                else -> scenario
            }
            val f = case.getValue("filter").jsonObject
            val state = CiPageView.State(
                filter = CiPage.RunsFilter(f.str("status") ?: "all", f.str("repositoryId"), f.str("branch"), f.str("event") ?: "all"),
                phone = case.getValue("phone").jsonPrimitive.boolean,
                repositoryId = case.str("repositoryId"),
            )
            assertEquals(case.str("name"), normalize(case.getValue("tree")), normalize(CiPageView.ciRunsTree(world, state)))
            // The screen's index answers what the one-shot call answers.
            CiPage.Index().use { index ->
                assertEquals(case.str("name"), CiPageView.snapshot(world, state), CiPageView.snapshot(world, state, index))
            }
        }
    }

    /** The pickers' events move the filter as web's page does (a new
     *  repository clears the branch; `all` = none). */
    @Test
    fun `picker events move the filter`() {
        val f = CiPage.RunsFilter(branch = "main", repositoryId = "repo-engine")
        assertEquals(f.copy(status = "failed"), CiPageView.filterAfter(f, CiPageView.Events.STATUS, "failed"))
        assertEquals(f.copy(repositoryId = "repo-site", branch = null), CiPageView.filterAfter(f, CiPageView.Events.REPOSITORY, "repo-site"))
        assertEquals(f.copy(branch = null), CiPageView.filterAfter(f, CiPageView.Events.BRANCH, "all"))
        assertEquals(f.copy(event = "train"), CiPageView.filterAfter(f, CiPageView.Events.EVENT, "train"))
        assertEquals(null, CiPageView.filterAfter(f, CiPageView.Events.EVENT, "nope"))
        assertEquals(null, CiPageView.filterAfter(f, CiPageView.Events.OPEN_RUN, null))
    }
}
