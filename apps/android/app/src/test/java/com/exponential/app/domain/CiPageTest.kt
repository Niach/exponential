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
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.int
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * #EXP-2172: `packages/domain-contract/fixtures/ci-page.json` replayed against
 * [CiPage]. #EXP-2452: [CiPage] wraps the Rust domain core (which replays the
 * whole fixture in `domain` and `domain-ffi`); this keeps ONE replay through the
 * wrapper (the run groups: statuses, glyphs, kinds, authors cross back), the
 * specimen, and (#EXP-2665) THE runs list, its pickers and the running-jobs badge.
 */
class CiPageTest {

    private val fixture: JsonObject by lazy { Json.parseToJsonElement(contractFixtureJson("ci-page.json")).jsonObject }

    companion object {
        private fun JsonObject.str(key: String): String? = (this[key] as? JsonPrimitive)?.takeIf { it !is JsonNull }?.contentOrNull
        private fun JsonObject.list(key: String): List<JsonObject> = (this[key] as? JsonArray)?.map { it.jsonObject }.orEmpty()

        private fun JsonObject.strings(key: String): List<String> = (this[key] as? JsonArray)?.map { it.jsonPrimitive.content }.orEmpty()
        private fun JsonObject.intOr(key: String, default: Int): Int = (this[key] as? JsonPrimitive)?.intOrNull ?: default

        fun run(o: JsonObject) = CiPage.Run(
            id = o.str("id")!!, repositoryId = o.str("repositoryId")!!, number = o.getValue("number").jsonPrimitive.int,
            name = o.str("name")!!, sha = o.str("sha") ?: "", ref = o.str("ref"), trigger = o.str("trigger") ?: "",
            state = o.str("state")!!, pullRequestId = o.str("pullRequestId"), createdByUserId = o.str("createdByUserId"),
            provider = o.str("provider") ?: "exponential", startedAt = o.str("startedAt"), completedAt = o.str("completedAt"),
            createdAt = o.str("createdAt") ?: "",
            title = o.str("title"),
            mergeTrainId = o.str("mergeTrainId"),
        )

        fun job(o: JsonObject) = CiPage.Job(
            id = o.str("id") ?: "", runId = o.str("runId")!!, check = o.str("check") ?: "", status = o.str("status")!!,
            conclusion = o.str("conclusion"), runsOn = o.strings("runsOn"),
            runnerDeviceId = o.str("runnerDeviceId"), provider = o.str("provider") ?: "exponential",
        )

        fun pr(o: JsonObject) = CiPage.Pr(
            id = o.str("id")!!, number = o.getValue("number").jsonPrimitive.int, title = o.str("title") ?: "",
            repositoryId = o.str("repositoryId") ?: "", rootSessionId = o.str("rootSessionId"), base = o.str("base") ?: "",
            state = o.str("state") ?: "open", mergeState = o.str("mergeState"), mergeWait = o.str("mergeWait"),
            mergeHold = o.str("mergeHold"), mergeNow = (o["mergeNow"] as? JsonPrimitive)?.booleanOrNull ?: false,
            mergeAttempts = o.intOr("mergeAttempts", 0), mergePosition = (o["mergePosition"] as? JsonPrimitive)?.intOrNull,
            mergeTrainId = o.str("mergeTrainId"),
        )

        fun runner(o: JsonObject) = CiPage.Runner(
            id = o.str("id")!!, label = o.str("label")!!, platform = o.str("platform"),
            labels = o.strings("labels"),
            slots = o.getValue("slots").jsonPrimitive.int, lastSeenAt = o.str("lastSeenAt"),
        )

        fun train(o: JsonObject) = CiPage.Train(
            id = o.str("id")!!, repositoryId = o.str("repositoryId")!!, base = o.str("base")!!, baseSha = o.str("baseSha"),
            units = o.getValue("units").jsonArray.map { u -> u.jsonArray.map { it.jsonPrimitive.content } },
            state = o.str("state")!!, attempt = o.intOr("attempt", 0), bisectOf = o.str("bisectOf"),
            pending = o.getValue("pending").jsonArray.map { h -> h.jsonArray.map { u -> u.jsonArray.map { it.jsonPrimitive.content } } },
            untested = o.getValue("untested").jsonPrimitive.boolean, testedSha = o.str("testedSha"),
            createdAt = o.str("createdAt")!!, finishedAt = o.str("finishedAt"),
        )

        fun trainEvent(o: JsonObject) = CiPage.TrainEvent(
            id = o.str("id")!!, repositoryId = o.str("repositoryId")!!, pullRequestId = o.str("pullRequestId")!!,
            mergeTrainId = o.str("mergeTrainId"), kind = o.str("kind")!!, base = o.str("base")!!, attempt = o.intOr("attempt", 0),
            reason = o.str("reason"), checks = o.strings("checks"), ciJobId = o.str("ciJobId"), jobUrl = o.str("jobUrl"),
            files = o.strings("files"), sha = o.str("sha"), byUserId = o.str("byUserId"), createdAt = o.str("createdAt")!!,
        )

        fun repo(o: JsonObject) = CiPage.Repo(o.str("id")!!, o.str("fullName")!!, o.str("defaultBranch"))

        /** ci-page.json's `scenario` (or a badge case's input) as [CiPage.Input]. */
        fun input(o: JsonObject) = CiPage.Input(
            runs = o.list("runs").map(::run),
            jobs = o.list("jobs").map(::job),
            repos = o.list("repos").map(::repo),
            pullRequests = o.list("pullRequests").map(::pr),
            sessions = o.list("sessions").map { CiPage.Session(it.str("id")!!, it.str("userId")!!) },
            runners = o.list("runners").map(::runner),
            users = o.list("users").map { CiPage.User(it.str("id")!!, it.str("name")!!, it.str("image")) },
            trains = o.list("trains").map(::train),
            trainEvents = o.list("trainEvents").map(::trainEvent),
            viewerId = o.str("viewerId") ?: "",
            now = o.str("now") ?: "",
            utcOffsetMinutes = (o["utcOffsetMinutes"] as? JsonPrimitive)?.intOrNull ?: 0,
        )
    }

    private fun s(v: String?): JsonElement = v?.let(::JsonPrimitive) ?: JsonNull

    private fun json(u: CiPage.User?): JsonElement =
        u?.let { a -> buildJsonObject { put("id", a.id); put("name", a.name); put("image", s(a.image)) } } ?: JsonNull

    private fun json(r: CiPage.RunListRow) = buildJsonObject {
        put("id", r.id); put("status", r.status.wire); put("statusLabel", r.statusLabel); put("glyph", r.glyph.wire)
        put("tone", r.tone); put("title", r.title); put("workflow", r.workflow); put("repositoryId", r.repositoryId)
        put("repository", r.repository); put("repo", r.repo); put("ref", r.ref); put("sha", r.sha); put("trigger", r.trigger)
        put("source", r.source); put("sourceLabel", r.sourceLabel); put("sourceIcon", r.sourceIcon)
        put("duration", s(r.duration)); put("at", r.at)
        put("author", json(r.author))
        put("kind", r.kind); put("identifier", s(r.identifier))
        put("subtitle", r.subtitle); put("phoneSubtitle", r.phoneSubtitle)
    }

    private fun json(g: CiPage.RunGroup) = buildJsonObject {
        put("id", g.id); put("title", g.title)
        put("rows", JsonArray(g.rows.map(::json)))
    }

    private fun filter(o: JsonObject): CiPage.RunFilter {
        val f = o.getValue("filter").jsonObject
        return CiPage.RunFilter(f.str("status")!!, f.str("repositoryId"), f.str("source"))
    }

    private val scenario by lazy { input(fixture.getValue("scenario").jsonObject) }

    @Test
    fun `every run list case matches the fixture`() {
        val cases = fixture.list("runGroupsCases")
        assertTrue(cases.isNotEmpty())
        for (case in cases) {
            val kinds = (case["kinds"] as? JsonArray)?.map { it.jsonPrimitive.content }
            assertEquals(case.str("name"), case.getValue("expected"), JsonArray(CiPage.runGroups(scenario, filter(case), kinds).map(::json)))
        }
        for (case in fixture.list("dayTitleCases")) {
            assertEquals(
                case.str("day"),
                case.str("expected"),
                CiPage.dayTitle(case.str("day")!!, case.str("now")!!, case.getValue("utcOffsetMinutes").jsonPrimitive.int),
            )
        }
    }

    @Test
    fun `the shot's specimen is the fixture's scenario`() {
        assertEquals(scenario, CiPageSpecimen.INPUT)
    }

    private fun runsFilter(o: JsonObject): CiPage.RunsFilter {
        val f = o.getValue("filter").jsonObject
        return CiPage.RunsFilter(f.str("status") ?: "all", f.str("repositoryId"), f.str("branch"), f.str("event") ?: "all")
    }

    private fun json(r: CiPage.RunsRow) = buildJsonObject {
        json(r.row).forEach { (k, v) -> put(k, v) }
        put("detail", r.detail); put("phoneDetail", r.phoneDetail); put("meta", r.meta)
    }

    private fun json(o: CiPage.Option) = buildJsonObject { put("label", o.label); put("value", o.value) }

    /** #EXP-2665 `runsCases`: THE runs list through the wrapper. */
    @Test
    fun `every runs case matches the fixture`() {
        val cases = fixture.list("runsCases")
        assertTrue(cases.isNotEmpty())
        for (case in cases) {
            val world = (case["input"] as? JsonObject)?.let(::input) ?: scenario
            assertEquals(case.str("name"), case.getValue("expected"), JsonArray(CiPage.runs(world, runsFilter(case)).map(::json)))
        }
    }

    /** #EXP-2665 `branchCases`: the Branch and Repository pickers' options. */
    @Test
    fun `every branch case matches the fixture`() {
        for (case in fixture.list("branchCases")) {
            val world = (case["input"] as? JsonObject)?.let(::input) ?: scenario
            val snap = CiPage.runsSnapshot(world, CiPage.RunsFilter(repositoryId = case.str("repositoryId")))
            assertEquals(case.str("name"), case.getValue("expected"), JsonArray(snap.branchOptions.map(::json)))
            assertEquals(case.str("name"), case.getValue("repoOptions"), JsonArray(snap.repoOptions.map(::json)))
        }
    }

    /** #EXP-2665 `runningJobsCases` (nav-badges.json destination `ci`). */
    @Test
    fun `every running jobs case matches the fixture`() {
        val cases = fixture.list("runningJobsCases")
        assertTrue(cases.isNotEmpty())
        for (case in cases) {
            val badge = NavBadges.ciBadge(input(case.getValue("input").jsonObject))
            val expected = case.getValue("expected").jsonObject
            assertEquals(case.str("name"), expected.getValue("count").jsonPrimitive.int, badge.count)
            assertEquals(case.str("name"), NavBadges.Tone.Muted, badge.tone)
        }
    }

    /** #EXP-2452: the screen's index answers what the one-shot call answers,
     *  through every way a table moves: first read, a clock tick, a row
     *  changing in place (a copy: equal rows need not be the same instance),
     *  a run arriving and one going, a viewer change. */
    @Test
    fun theIndexAnswersWhatTheOneShotCallAnswers() {
        val base = CiPageSpecimen.INPUT
        val steps = listOf(
            base,
            base.copy(now = "2026-11-27T10:30:05.000Z"),
            base.copy(jobs = base.jobs.mapIndexed { i, job -> if (i == 1) job.copy(status = "in_progress", runnerDeviceId = "dev-mac") else job.copy() }),
            base.copy(runs = listOf(base.runs[1].copy(id = "r-new", number = 999)) + base.runs.dropLast(1)),
            // A run leaves the middle, one arrives at the end, a job changes.
            base.copy(runs = base.runs.filterIndexed { i, _ -> i != 4 } + base.runs[2].copy(id = "r-tail", number = 1001)),
            // A run moves to the top (no edit fits: the order crosses).
            base.copy(runs = listOf(base.runs[6]) + base.runs.filterIndexed { i, _ -> i != 6 }),
            base.copy(runs = base.runs.reversed(), viewerId = "u-other"),
            // Twenty new runs at once (past the walk's lookahead).
            base.copy(runs = (1..20).map { base.runs[0].copy(id = "r-burst-$it", number = 2000 + it) } + base.runs),
            base,
        )
        val filters = listOf(CiPage.RunsFilter(), CiPage.RunsFilter(status = "failed", event = "pull_request"))
        CiPage.Index().use { index ->
            for ((i, input) in steps.withIndex()) {
                for (filter in filters) {
                    assertEquals("step $i $filter", CiPage.runsSnapshot(input, filter), index.runs(input, filter))
                }
                assertEquals("step $i repo", CiPage.runsSnapshot(input, CiPage.RunsFilter(), "repo-engine"), index.runs(input, CiPage.RunsFilter(), "repo-engine"))
            }
        }
    }
}
