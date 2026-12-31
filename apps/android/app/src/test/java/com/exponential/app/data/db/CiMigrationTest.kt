package com.exponential.app.data.db

import androidx.sqlite.db.SupportSQLiteDatabase
import com.exponential.app.data.ci.toPagePr
import com.exponential.app.data.ci.toPageRun
import com.exponential.app.data.ci.toPageTrain
import com.exponential.app.data.ci.toPageTrainEvent
import com.exponential.app.ui.ci.toRunRow
import com.exponential.app.domain.CiRun
import com.exponential.app.domain.RunnerSettings
import java.lang.reflect.Proxy
import kotlinx.serialization.json.Json
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * #EXP-1617 / #EXP-1804: v125 adds `devices.runner` and the `ci_runs` +
 * `ci_jobs` tables (index names = the ones Room derives from the entities'
 * `@Index`, or the open fails validation); only the devices shape refetches.
 * Plus the wire decode of the two new shapes' rows and the runner column.
 */
class CiMigrationTest {
    private fun recording(statements: MutableList<String>): SupportSQLiteDatabase =
        Proxy.newProxyInstance(
            SupportSQLiteDatabase::class.java.classLoader,
            arrayOf(SupportSQLiteDatabase::class.java),
        ) { _, method, args ->
            if (method.name == "execSQL") {
                statements += args!![0] as String
                null
            } else {
                error("unexpected ${method.name}")
            }
        } as SupportSQLiteDatabase

    // Mirrors HttpClientProvider's shared Json.
    private val json = Json {
        ignoreUnknownKeys = true
        explicitNulls = false
        encodeDefaults = true
    }

    @Test
    fun `v125 adds devices runner and the ci tables and refetches only devices`() {
        assertEquals(124, MIGRATION_124_125.startVersion)
        assertEquals(125, MIGRATION_124_125.endVersion)
        val statements = mutableListOf<String>()
        MIGRATION_124_125.migrate(recording(statements))
        assertEquals("ALTER TABLE `devices` ADD COLUMN `runner` TEXT", statements.first())
        assertTrue(statements.any { it.startsWith("CREATE TABLE IF NOT EXISTS `ci_runs`") })
        assertTrue(statements.any { it.startsWith("CREATE TABLE IF NOT EXISTS `ci_jobs`") })
        for (index in listOf("index_ci_runs_team_id", "index_ci_jobs_run_id", "index_ci_jobs_team_id", "index_ci_jobs_runner_device_id")) {
            assertTrue(index, statements.any { it.contains("`$index`") })
        }
        val refetches = statements.filter { it.contains("electric_offsets") }
        assertEquals(1, refetches.size)
        assertTrue(refetches.single().endsWith("WHERE `shape` = 'devices'"))
    }

    @Test
    fun `a ci_jobs row decodes with its jsonb steps and text integers`() {
        val row = json.decodeFromString(
            CiJobEntity.serializer(),
            """
            {"id": "j2", "team_id": "t1", "run_id": "r12", "key": "test", "check": "test (linux)",
             "position": "1", "runs_on": ["linux"], "needs": ["j1"], "matrix": {}, "timeout_min": 60,
             "status": "completed", "conclusion": "failure", "reason": null, "runner_device_id": "d1",
             "steps": [{"name": "Checkout", "status": "completed", "conclusion": "success", "startedAt": 1794564255000, "completedAt": 1794564259000}],
             "log_key": "ci-logs/j2", "log_bytes": "2048", "queued_at": "2026-11-13 10:00:00+00",
             "started_at": "2026-11-13 10:04:15+00", "completed_at": "2026-11-13 10:12:40+00",
             "created_at": "2026-11-13 10:00:00+00", "updated_at": "2026-11-13 10:12:40+00"}
            """.trimIndent(),
        )
        assertEquals(1, row.position)
        assertEquals(2048, row.logBytes)
        assertEquals(
            listOf(CiRun.Step("Checkout", "completed", "success", 1794564255000, 1794564259000)),
            CiRun.parseSteps(row.steps),
        )
    }

    @Test
    fun `a ci_runs row decodes with only its required columns`() {
        val row = json.decodeFromString(CiRunEntity.serializer(), """{"id": "r12", "number": 12, "state": "pending"}""")
        assertEquals(12, row.number)
        assertNull(row.error)
    }

    @Test
    fun `the devices runner column decodes and parses`() {
        val row = json.decodeFromString(
            DeviceEntity.serializer(),
            """{"id": "d1", "user_id": "u1", "device_id": "dev-1", "runner": {"enabled": true, "labels": ["gpu"], "slots": 2, "timeoutMin": 60}}""",
        )
        assertEquals(RunnerSettings.Settings(true, listOf("gpu"), 2, 60), RunnerSettings.parse(row.runner))
        val bare = json.decodeFromString(DeviceEntity.serializer(), """{"id": "d1", "user_id": "u1", "device_id": "dev-1"}""")
        assertNull(RunnerSettings.parse(bare.runner))
    }

    @Test
    fun `v137 adds the GitHub columns and the title, and refetches only the ci shapes`() {
        assertEquals(136, MIGRATION_136_137.startVersion)
        assertEquals(137, MIGRATION_136_137.endVersion)
        val statements = mutableListOf<String>()
        MIGRATION_136_137.migrate(recording(statements))
        for (column in listOf("provider", "external_id", "external_url", "external_attempt", "external_access", "title")) {
            assertTrue(column, statements.any { it.startsWith("ALTER TABLE `ci_runs` ADD COLUMN `$column`") })
        }
        for (column in listOf("provider", "external_id", "external_url")) {
            assertTrue(column, statements.any { it.startsWith("ALTER TABLE `ci_jobs` ADD COLUMN `$column`") })
        }
        val refetches = statements.filter { it.contains("electric_offsets") }
        assertEquals(1, refetches.size)
        assertTrue(refetches.single().endsWith("WHERE `shape` IN ('ci_runs', 'ci_jobs')"))
        val row = json.decodeFromString(CiRunEntity.serializer(), """{"id": "r1", "state": "pending", "title": "Mirror prunes deleted branches"}""")
        assertEquals("Mirror prunes deleted branches", row.title)
    }

    @Test
    fun `a GitHub ci_runs row decodes its external columns`() {
        val row = json.decodeFromString(
            CiRunEntity.serializer(),
            """{"id": "g1", "number": "1207", "state": "failure", "provider": "github", "external_id": "998", "external_url": "https://github.com/acme/mobile/actions/runs/998", "external_attempt": "2", "external_access": "write"}""",
        )
        assertEquals("github", row.provider)
        assertEquals(2, row.externalAttempt)
        assertEquals("write", row.externalAccess)
        val ours = json.decodeFromString(CiRunEntity.serializer(), """{"id": "r1", "state": "pending"}""")
        assertEquals("exponential", ours.provider)
    }

    @Test
    fun `v138 adds merge_train_id and the merge queue tables, and refetches only ci_runs`() {
        assertEquals(137, MIGRATION_137_138.startVersion)
        assertEquals(138, MIGRATION_137_138.endVersion)
        val statements = mutableListOf<String>()
        MIGRATION_137_138.migrate(recording(statements))
        assertEquals("ALTER TABLE `ci_runs` ADD COLUMN `merge_train_id` TEXT", statements.first())
        assertTrue(statements.any { it.startsWith("CREATE TABLE IF NOT EXISTS `merge_trains`") })
        assertTrue(statements.any { it.startsWith("CREATE TABLE IF NOT EXISTS `merge_train_events`") })
        for (index in listOf(
            "index_merge_trains_team_id", "index_merge_trains_repository_id", "index_merge_train_events_team_id",
            "index_merge_train_events_repository_id", "index_merge_train_events_merge_train_id",
        )) {
            assertTrue(index, statements.any { it.contains("`$index`") })
        }
        val refetches = statements.filter { it.contains("electric_offsets") }
        assertEquals(1, refetches.size)
        assertTrue(refetches.single().endsWith("WHERE `shape` = 'ci_runs'"))
    }

    @Test
    fun `merge queue rows decode with their jsonb columns into the CI page's inputs`() {
        val train = json.decodeFromString(
            MergeTrainEntity.serializer(),
            """{"id": "t1", "team_id": "team", "repository_id": "repo", "base": "main", "base_sha": "3db841e", "units": [["pr-1"], ["pr-2", "pr-3"]],
             "state": "testing", "attempt": "1", "bisect_of": null, "pending": [[["pr-4"]]], "untested": "false", "tested_sha": null,
             "finished_at": null, "created_at": "2026-11-27 10:28:00+00", "updated_at": "2026-11-27 10:28:00+00"}""",
        )
        val page = train.toPageTrain()
        assertEquals(listOf(listOf("pr-1"), listOf("pr-2", "pr-3")), page.units)
        assertEquals(listOf(listOf(listOf("pr-4"))), page.pending)
        assertEquals(1, page.attempt)
        val event = json.decodeFromString(
            MergeTrainEventEntity.serializer(),
            """{"id": "e1", "team_id": "team", "repository_id": "repo", "pull_request_id": "pr-1", "merge_train_id": "t1", "kind": "failing",
             "base": "main", "attempt": "2", "reason": null, "checks": ["test (linux)"], "ci_job_id": "j1", "job_url": null,
             "files": [], "sha": null, "by_user_id": null, "created_at": "2026-11-27 10:28:00+00"}""",
        ).toPageTrainEvent()
        assertEquals(listOf("test (linux)"), event.checks)
        assertEquals(emptyList<String>(), event.files)
        assertEquals(2, event.attempt)
        val run = json.decodeFromString(CiRunEntity.serializer(), """{"id": "r91", "state": "pending", "merge_train_id": "t1"}""")
        assertEquals("t1", run.toPageRun().mergeTrainId)
    }

    @Test
    fun `v150 refetches only ci_runs, and conclusion decodes`() {
        val statements = mutableListOf<String>()
        RefetchCiRuns().onPostMigrate(recording(statements))
        assertEquals(1, statements.size)
        assertTrue(statements.single().endsWith("WHERE `shape` = 'ci_runs'"))
        val run = json.decodeFromString(CiRunEntity.serializer(), """{"id": "r7", "state": "failure", "conclusion": "cancelled"}""")
        assertEquals("cancelled", run.conclusion)
        assertEquals("cancelled", run.toPageRun().conclusion)
    }

    @Test
    fun `v156 refetches only pull_requests, and who goes first reaches the runs list`() {
        val statements = mutableListOf<String>()
        RefetchPullRequests().onPostMigrate(recording(statements))
        assertEquals(1, statements.size)
        assertTrue(statements.single().endsWith("WHERE `shape` = 'pull_requests'"))
        val pr = json.decodeFromString(
            PullRequestEntity.serializer(),
            """{"id": "p1", "checks_first_at": "2026-12-31 08:00:00+00", "checks_first_by": "u1"}""",
        )
        assertEquals("u1", pr.toPagePr().first?.by)
        assertEquals(null, pr.copy(checksFirstAt = null).toPagePr().first)
    }

    @Test
    fun `a ci runJobs job decodes from its camelCase keys and jsonb arrays`() {
        // #EXP-2724: `ci.runJobs` answers the synced columns, camelCase, jsonb as JSON.
        val job = json.decodeFromString(
            CiJobEntity.serializer(),
            """{"id": "j1", "teamId": "team", "runId": "r7", "key": "test", "check": "test (linux)", "position": 2,
             "runsOn": ["linux"], "needs": ["build"], "matrix": {"os": "linux"}, "timeoutMin": 60, "status": "completed",
             "conclusion": "failure", "reason": null, "runnerDeviceId": "d1",
             "steps": [{"name": "Checkout", "status": "completed", "conclusion": "success", "startedAt": 1794564255000, "completedAt": 1794564259000}],
             "logKey": null, "logBytes": 0, "queuedAt": "2026-11-10T08:00:00.000Z", "startedAt": "2026-11-10T08:00:01.000Z",
             "completedAt": "2026-11-10T08:02:00.000Z", "provider": "exponential", "externalId": null, "externalUrl": null,
             "heldBy": null, "heldReason": null, "createdAt": "2026-11-10T08:00:00.000Z", "updatedAt": "2026-11-10T08:02:00.000Z"}""",
        )
        assertEquals("r7", job.runId)
        assertEquals("d1", job.runnerDeviceId)
        assertEquals(2, job.position)
        val row = job.toRunRow()
        assertEquals("""["build"]""", row.needs)
        assertEquals(1, CiRun.parseSteps(row.steps).size)
        assertEquals("2026-11-10T08:02:00.000Z", row.completedAt)
    }
}
