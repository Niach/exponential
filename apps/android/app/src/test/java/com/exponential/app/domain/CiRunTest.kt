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
import kotlinx.serialization.json.longOrNull
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * #EXP-1617 / #EXP-1804 / #EXP-2452: [CiRun] and [RunnerSettings] are thin
 * wrappers over the Rust domain core (which replays every case of
 * `ci-run.json` and `runner-settings.json`); this keeps a representative
 * replay THROUGH the wrappers (the mapping to the binding and back) and the
 * Kotlin-owned specimens.
 */
class CiRunTest {

    private val fixture: JsonObject by lazy { Json.parseToJsonElement(contractFixtureJson("ci-run.json")).jsonObject }
    private val runner: JsonObject by lazy { Json.parseToJsonElement(contractFixtureJson("runner-settings.json")).jsonObject }

    private fun JsonObject.str(key: String): String? = (this[key] as? JsonPrimitive)?.takeIf { it !is JsonNull }?.contentOrNull
    private fun JsonObject.obj(key: String): JsonObject = getValue(key).jsonObject
    private fun JsonObject.cases(key: String): List<JsonObject> = getValue(key).jsonArray.map { it.jsonObject }
    private fun JsonObject.long(key: String): Long? = (this[key] as? JsonPrimitive)?.takeIf { it !is JsonNull }?.longOrNull
    private fun epoch(iso: String) = WireTimestamps.parseEpochMs(iso)!!

    private fun job(json: JsonElement): CiRun.Job {
        val o = json.jsonObject
        return CiRun.Job(
            id = o.str("id") ?: "",
            check = o.str("check") ?: "",
            position = (o["position"] as? JsonPrimitive)?.int ?: 0,
            status = o.str("status")!!,
            conclusion = o.str("conclusion"),
            reason = o.str("reason"),
            runnerLabel = o.str("runnerLabel"),
            startedAt = o.str("startedAt"),
            completedAt = o.str("completedAt"),
            steps = (o["steps"] as? JsonArray)?.map(::step).orEmpty(),
        )
    }

    private fun step(json: JsonElement): CiRun.Step {
        val o = json.jsonObject
        return CiRun.Step(o.str("name")!!, o.str("status")!!, o.str("conclusion"), o.long("startedAt"), o.long("completedAt"))
    }

    private fun run(o: JsonObject) = CiRun.Run(
        id = o.str("id") ?: "",
        number = (o["number"] as? JsonPrimitive)?.int ?: 0,
        name = o.str("name") ?: "",
        state = o.str("state")!!,
        error = o.str("error"),
        sha = o.str("sha")!!,
        startedAt = o.str("startedAt"),
        completedAt = o.str("completedAt"),
        ref = o.str("ref"),
        provider = o.str("provider") ?: "exponential",
        externalUrl = o.str("externalUrl"),
        externalAccess = o.str("externalAccess"),
        title = o.str("title"),
        createdAt = o.str("createdAt") ?: "",
    )

    private fun row(o: JsonObject) = listOf(o.str("id"), o.str("title"), o.str("subtitle"), o.str("glyph"), o.str("tone"), o.str("duration"), o.str("status"), o.str("statusTone"))
    private fun row(r: CiRun.JobRow) = listOf(r.id, r.title, r.subtitle, r.glyph.wire, r.tone.wire, r.duration, r.status.wire, r.statusTone.wire)

    @Test
    fun `the jobs filter copy and threshold are the fixture's`() {
        val copy = fixture.obj("copy")
        assertEquals(copy.str("filterJobs"), CiRun.Copy.FILTER_JOBS)
        assertEquals(copy.str("noJobMatches"), CiRun.Copy.NO_JOB_MATCHES)
        assertEquals(fixture.long("jobFilterAbove"), CiRun.JOB_FILTER_ABOVE.toLong())
    }

    @Test
    fun `every jobRows case matches the fixture`() {
        for (case in fixture.cases("jobRows")) {
            val actual = CiRun.jobRows(case.getValue("jobs").jsonArray.map(::job), epoch(case.str("now")!!))
            assertEquals(case.str("name"), case.getValue("expected").jsonArray.map { row(it.jsonObject) }, actual.map(::row))
        }
    }

    @Test
    fun `every actions case matches the fixture`() {
        for (case in fixture.cases("actions")) {
            val expected = case.obj("expected")
            val actual = CiRun.actions(case.str("state")!!, case.str("error"), case.str("provider"), case.str("externalAccess"), case.str("externalUrl"))
            val expectedActions = CiRun.Actions(
                primary = expected.str("primary"),
                fix = expected.getValue("fix").jsonPrimitive.boolean,
                menu = expected.getValue("menu").jsonArray.map { it.jsonPrimitive.content },
            )
            assertEquals(case.str("name"), expectedActions, actual)
        }
    }

    @Test
    fun `the specimen is the fixture's`() {
        val specimen = fixture.obj("specimen")
        assertEquals(specimen.str("now"), CiRun.SPECIMEN_NOW)
        assertEquals(run(specimen.obj("run")), CiRun.SPECIMEN_RUN)
        assertEquals(specimen.str("repository"), CiRun.SPECIMEN_REPOSITORY)
        val pr = specimen.obj("pullRequest")
        assertEquals(CiRun.PullRequest(pr.getValue("number").jsonPrimitive.int, pr.str("base")!!), CiRun.SPECIMEN_PULL_REQUEST)
        assertEquals(specimen.str("author"), CiRun.SPECIMEN_AUTHOR)
        assertEquals(specimen.getValue("jobs").jsonArray.map(::job), CiRun.SPECIMEN_JOBS)
        assertEquals(specimen.str("selected"), CiRun.SPECIMEN_SELECTED)
        assertEquals(specimen.str("log"), CiRun.SPECIMEN_LOG)
        // The specimen's selection is the rule's own pick too (its first failing job).
        assertEquals(CiRun.SPECIMEN_SELECTED, CiRun.defaultJob(CiRun.SPECIMEN_JOBS, null))
        // Steps cross as their synced jsonb text; anything unreadable = none.
        val steps = specimen.getValue("jobs").jsonArray[1].jsonObject.getValue("steps")
        assertEquals(steps.jsonArray.map(::step), CiRun.parseSteps(steps.toString()))
        assertEquals(emptyList<CiRun.Step>(), CiRun.parseSteps("{not json"))
    }

    @Test
    fun `run links parse`() {
        assertEquals("acme" to "r12", CiRun.parsePath("/t/acme/ci/r12?job=j2"))
        assertEquals("j2", CiRun.jobParam("/t/acme/ci/r12?job=j2"))
        assertEquals(null, CiRun.jobParam("/t/acme/ci/r12"))
        assertEquals(null, CiRun.parsePath("/t/acme/ci"))
        assertEquals(null, CiRun.parsePath("/t/acme/sessions/r12"))
        assertTrue(isCiRunLink("https://app.exponential.at/t/acme/ci/r12?job=j2", "https://app.exponential.at"))
        assertEquals(false, isCiRunLink("https://github.com/o/r/actions/runs/1/job/5", "https://app.exponential.at"))
        assertEquals(false, isCiRunLink("https://app.exponential.at/t/acme/sessions/s1", "https://app.exponential.at"))
    }

    // ── runner-settings.json ────────────────────────────────────────────

    private fun runnerJob(json: JsonElement): RunnerSettings.RunnerJob {
        val o = json.jsonObject
        return RunnerSettings.RunnerJob(
            id = o.str("id")!!,
            runnerDeviceId = o.str("runnerDeviceId"),
            check = o.str("check")!!,
            runNumber = o.getValue("runNumber").jsonPrimitive.int,
            repo = o.str("repo")!!,
            status = o.str("status")!!,
            conclusion = o.str("conclusion"),
            startedAt = o.str("startedAt"),
            completedAt = o.str("completedAt"),
        )
    }

    @Test
    fun `every recentJobs case matches the fixture`() {
        val cases = runner.cases("recentJobs")
        assertTrue(cases.isNotEmpty())
        for (case in cases) {
            val actual = RunnerSettings.recentJobs(case.str("deviceId")!!, case.getValue("jobs").jsonArray.map(::runnerJob), epoch(case.str("now")!!))
            assertEquals(case.str("name"), case.getValue("expected").jsonArray.map { row(it.jsonObject).take(6) }, actual.map { row(it).take(6) })
        }
    }

    @Test
    fun `the runner specimen is the fixture's (with recentJobs 0)`() {
        val specimen = runner.obj("specimen")
        val device = specimen.obj("device")
        assertEquals(device.str("id"), RunnerSettings.SPECIMEN_DEVICE_ID)
        assertEquals(device.str("label"), RunnerSettings.SPECIMEN_LABEL)
        assertEquals(device.str("platform"), RunnerSettings.SPECIMEN_PLATFORM)
        assertEquals(device.getValue("caps").jsonArray.map { it.jsonPrimitive.content }, RunnerSettings.SPECIMEN_CAPS)
        assertEquals(RunnerSettings.parse(device.getValue("runner").toString()), RunnerSettings.SPECIMEN_SETTINGS)
        val recent = runner.cases("recentJobs").first()
        assertEquals(recent.str("now"), RunnerSettings.SPECIMEN_NOW)
        assertEquals(recent.getValue("jobs").jsonArray.map(::runnerJob), RunnerSettings.SPECIMEN_JOBS)
        assertEquals(null, RunnerSettings.parse(null))
    }
}
