package com.exponential.app.domain

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** #AOS-4: [ModelJobs] replays `fixtures/model-jobs.json`. */
class ModelJobsTest {
    private val fixture = Json.parseToJsonElement(contractFixtureJson("model-jobs.json")).jsonObject

    private fun cases(key: String) = fixture.getValue(key).jsonArray.map { it.jsonObject }.also { assertTrue(key, it.isNotEmpty()) }
    private fun JsonElement?.str() = (this as? JsonPrimitive)?.takeIf { it !is JsonNull }?.contentOrNull
    private fun JsonObject.flag(key: String) = getValue(key).jsonPrimitive.boolean
    private fun logins(value: JsonElement?) = (value as JsonArray).map { it.jsonObject }.map { ModelJobs.Login(it["agent"].str()!!, it["email"].str(), it.flag("signedIn")) }
    private fun locals(value: JsonElement?) = (value as JsonArray).map { it.jsonObject }.map { ModelJobs.LocalModel(it["id"].str()!!, it.flag("installed")) }
    private fun view(ctx: JsonObject) = ModelJobs.view(ctx.getValue("jobs") as? JsonObject ?: JsonObject(emptyMap()), logins(ctx["accounts"]), locals(ctx["locals"]), ctx.flag("here"))

    @Test
    fun `the tables are the fixture's`() {
        val jobs = cases("jobs").map {
            ModelJobs.Job(
                it["job"].str()!!, it["title"].str()!!, it["subtitle"].str(), it["icon"].str()!!,
                it.flag("off"), it.flag("local"), it.flag("account"), it.flag("whenLocal"), it.getValue("preset").jsonObject,
            )
        }
        assertEquals(jobs, ModelJobs.JOBS)
        assertEquals(cases("locals").map { ModelJobs.Local(it["id"].str()!!, it["name"].str()!!) }, ModelJobs.LOCALS)
        assertEquals(cases("models").map { ModelJobs.Model(it["agent"].str()!!, it["model"].str()!!, it["label"].str()!!) }, ModelJobs.MODELS)
        val copy = fixture.getValue("copy").jsonObject
        val local = copy.getValue("local").jsonObject
        assertEquals(
            listOf(copy["title"], copy["off"], local["here"], local["elsewhere"], local["absent"]).map { it.str() },
            listOf(ModelJobs.Copy.TITLE, ModelJobs.Copy.OFF, ModelJobs.Copy.LOCAL_HERE, ModelJobs.Copy.LOCAL_ELSEWHERE, ModelJobs.Copy.LOCAL_ABSENT),
        )
    }

    @Test
    fun `every view case matches the fixture`() {
        for (case in cases("viewCases")) {
            val expect = case.getValue("expect").jsonArray.map { it.jsonObject }.map { row ->
                val options = row.getValue("options").jsonArray.map { it.jsonObject }.map {
                    ModelJobs.Option(it["key"].str()!!, it["label"].str()!!, it["description"].str(), it.getValue("pick").jsonObject)
                }
                ModelJobs.Row(row["job"].str()!!, row["title"].str()!!, row["subtitle"].str(), row["icon"].str()!!, row["value"].str()!!, options)
            }
            assertEquals(case["name"].str(), expect, view(case.getValue("ctx").jsonObject))
        }
    }

    @Test
    fun `the document is the shared one`() {
        for (case in cases("treeCases")) {
            val rows = view(case.getValue("ctx").jsonObject)
            val expect = case.getValue("expect").jsonObject
            assertEquals(expect["tree"], ModelJobs.tree(rows))
            assertEquals(expect["data"], ModelJobs.data(rows))
        }
    }

    @Test
    fun `every save case matches the fixture`() {
        for (case in cases("saveCases")) {
            val after = case.getValue("steps").jsonArray.map { it.jsonObject }.fold(ModelJobs.Saves(case.getValue("saved").jsonObject)) { saves, step ->
                val pick = step["pick"]?.jsonObject
                if (pick != null) saves.pick(pick["job"].str()!!, pick.getValue("pick").jsonObject)
                else saves.answered((step["saved"] ?: step.getValue("failed")).jsonPrimitive.int, ok = "saved" in step)
            }
            assertEquals(case["name"].str(), case.getValue("expect").jsonObject, after.shown)
        }
    }

    @Test
    fun `every fleet case matches the fixture`() {
        for (case in cases("fleetCases")) {
            val devices = case.getValue("devices").jsonArray.map { it.jsonObject }.map { ModelJobs.Device(it["agentAccounts"], it["models"]) }
            val expect = case.getValue("expect").jsonObject
            assertEquals(case["name"].str(), logins(expect["accounts"]) to locals(expect["locals"]), ModelJobs.fleet(devices))
        }
    }
}
