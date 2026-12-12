package com.exponential.app.data.ci

import android.app.Application
import androidx.room.Room
import com.exponential.app.data.db.ExponentialDatabase
import android.database.sqlite.SQLiteBlobTooBigException
import com.exponential.app.domain.CiRun
import com.exponential.app.domain.NavBadges
import java.io.File
import java.time.Instant
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

/**
 * #EXP-2722 heap guard: Android 0.14.174 ran a Pixel 7 out of heap on every
 * start. The CI badge (built at startup) and the CI page read
 * `SELECT * FROM ci_jobs` (98k rows, `steps` included) and filtered in
 * Kotlin. These seed thousands of finished jobs with heavy `steps` beside a
 * few running ones and pin that the badge counts in SQL and the page reads
 * only its window's jobs, without `steps`.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], application = Application::class)
class CiJobsHeapGuardTest {
    private lateinit var db: ExponentialDatabase

    private val now = Instant.parse("2026-12-11T12:00:00Z")
    private val old = "2026-10-01 08:00:00.000+00"
    private val recent = "2026-12-10 08:00:00.000+00"

    @Before
    fun setUp() {
        db = Room.inMemoryDatabaseBuilder(RuntimeEnvironment.getApplication(), ExponentialDatabase::class.java)
            .allowMainThreadQueries()
            .build()
        val sql = db.openHelper.writableDatabase
        val steps = "[" + (1..40).joinToString(",") { """{"name":"step $it","status":"completed","conclusion":"success"}""" } + "]"
        sql.beginTransaction()
        try {
            fun run(id: String, state: String, at: String, number: Int) = sql.execSQL(
                "INSERT INTO ci_runs (id, team_id, repository_id, number, name, sha, trigger, state, started_at, provider, created_at, updated_at) " +
                    "VALUES (?, 't', 'repo', ?, 'ci', 'abc', 'push', ?, ?, 'exponential', ?, ?)",
                arrayOf<Any?>(id, number, state, at, at, at),
            )
            fun job(id: String, runId: String, status: String, conclusion: String?) = sql.execSQL(
                "INSERT INTO ci_jobs (id, team_id, run_id, `key`, `check`, position, status, conclusion, steps, provider, created_at, updated_at) " +
                    "VALUES (?, 't', ?, ?, ?, 0, ?, ?, ?, 'exponential', '', '')",
                arrayOf<Any?>(id, runId, id, "check $id", status, conclusion, steps),
            )
            // 399 finished runs months ago × 20 finished jobs = 7,980 rows.
            for (r in 0 until 399) {
                run("old-$r", "success", old, r)
                for (j in 0 until 20) job("old-$r-$j", "old-$r", "completed", "success")
            }
            // Yesterday: one failed run, one green run (its state decides, its jobs stay unread).
            run("recent", "failure", recent, 400)
            for (j in 0 until 5) job("recent-$j", "recent", "completed", if (j == 0) "failure" else "success")
            run("green", "success", recent, 399)
            for (j in 0 until 5) job("green-$j", "green", "completed", "success")
            // Two pending runs: 3 running jobs, 2 queued; one stale pending run.
            run("live-a", "pending", recent, 401)
            run("live-b", "pending", old, 402)
            job("live-a-0", "live-a", "in_progress", null)
            job("live-a-1", "live-a", "in_progress", null)
            job("live-a-2", "live-a", "queued", null)
            job("live-b-0", "live-b", "in_progress", null)
            job("live-b-1", "live-b", "queued", null)
            sql.setTransactionSuccessful()
        } finally {
            sql.endTransaction()
        }
    }

    @After
    fun tearDown() = db.close()

    @Test
    fun `the badge counts the running jobs of pending runs in SQL`() = runBlocking {
        assertEquals(NavBadges.badge(3, attention = false), ciBadgeOf(db).first())
    }

    @Test
    fun `the page reads only its window's jobs, without steps`() = runBlocking {
        val since = ciPageSinceDay(now)
        assertEquals("2026-11-26", since)
        val runs = db.ciRunDao().observeForPage(since).first().map { it.id }.toSet()
        assertEquals(setOf("green", "recent", "live-a", "live-b"), runs)
        val jobs = db.ciJobDao().observeForPage(since).first()
        assertEquals(10, jobs.size)
        assertEquals(setOf("recent", "live-a", "live-b"), jobs.map { it.runId }.toSet())
        assertEquals("check live-a-0", jobs.first { it.id == "live-a-0" }.check)
    }

    @Test
    fun `the window's date prefix keeps ISO timestamps of its first day`() = runBlocking {
        db.openHelper.writableDatabase.execSQL(
            "INSERT INTO ci_runs (id, team_id, repository_id, number, name, sha, trigger, state, started_at, provider, created_at, updated_at) " +
                "VALUES ('iso', 't', 'repo', 500, 'ci', 'abc', 'push', 'success', '2026-11-26T00:10:00Z', 'exponential', '', '')",
        )
        assertTrue(db.ciRunDao().observeForPage(ciPageSinceDay(now)).first().any { it.id == "iso" })
    }

    @Test
    fun `the repository's CI section reads its newest runs' job statuses only`() = runBlocking {
        val jobs = db.ciJobDao().observeStatusesByRepository("repo", 50).first()
        // Runs 353..402 by number (50 runs): old 353..398 (46) × 20, green 5, recent 5, live 5.
        assertEquals(46 * 20 + 5 + 5 + 5, jobs.size)
    }

    /** #ERR-52: one `ci_jobs` row over the 2 MB CursorWindow (its `steps`)
     *  threw SQLiteBlobTooBigException from `SELECT *` and crashed the run
     *  page. The run page and the held-jobs read now select their columns
     *  and read an oversized `steps` as none. */
    @Test
    fun `a run page with a row over 2 MB reads instead of throwing`() = runBlocking {
        val huge = "[" + (1..9_000).joinToString(",") { """{"name":"${"x".repeat(255)} $it","status":"completed","conclusion":"success","startedAt":null,"completedAt":null}""" } + "]"
        assertTrue(huge.length > 2_500_000)
        val sql = db.openHelper.writableDatabase
        sql.execSQL(
            "INSERT INTO ci_jobs (id, team_id, run_id, `key`, `check`, position, status, conclusion, steps, held_by, held_reason, provider, created_at, updated_at) " +
                "VALUES ('big', 't', 'live-a', 'big', 'check big', 9, 'queued', NULL, ?, 'mint', 'game', 'exponential', '', '')",
            arrayOf<Any?>(huge),
        )
        // The control: the old `SELECT *` cannot read this row.
        val thrown = runCatching { sql.query("SELECT * FROM ci_jobs WHERE id = 'big'").use { it.moveToFirst(); it.getString(it.getColumnIndexOrThrow("steps")) } }
        assertTrue(thrown.exceptionOrNull().toString(), thrown.exceptionOrNull() is SQLiteBlobTooBigException)

        val jobs = db.ciJobDao().observeByRun("live-a").first()
        assertEquals(listOf("live-a-0", "live-a-1", "live-a-2", "big"), jobs.map { it.id })
        val big = jobs.last()
        assertEquals("[]", big.steps)
        assertTrue(CiRun.parseSteps(big.steps).isEmpty())
        assertEquals(40, CiRun.parseSteps(jobs.first().steps).size)

        val held = db.ciJobDao().observeHeld(listOf("live-a")).first()
        assertEquals("live-a", held.single().runId)
        assertEquals("game", held.single().heldReason)
    }

    /** Never again an unbounded read of the jobs table (the 0.14.174 OOM). */
    @Test
    fun `no DAO reads the whole ci_jobs table`() {
        val daos = listOf("src/main/java/com/exponential/app/data/db/Daos.kt", "app/src/main/java/com/exponential/app/data/db/Daos.kt")
            .map(::File).first { it.isFile }.readText()
        // #ERR-52: and never `SELECT *` at all (a single 2 MB+ row).
        assertFalse(daos.contains("\"SELECT * FROM ci_jobs"))
        val source = listOf("src/main/java/com/exponential/app/data/ci/CiPageSource.kt", "app/src/main/java/com/exponential/app/data/ci/CiPageSource.kt")
            .map(::File).first { it.isFile }.readText()
        assertFalse(source.contains("ciJobDao().observeAll()"))
        assertFalse(source.contains("ciRunDao().observeAll()"))
    }
}
