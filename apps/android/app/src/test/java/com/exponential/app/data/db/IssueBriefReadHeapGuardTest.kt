package com.exponential.app.data.db

import android.app.Application
import androidx.room.Room
import com.exponential.app.domain.retainedSize
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

/**
 * #EXP-2793 (ANDROID-45) heap guard: the whole issues table with every
 * description (23 MB on the #ERR-53 rig: 8k issues, ~4.5 KB each) stayed
 * reachable from the Chats list and every chat, only for the `#` menu's
 * ranking. Those readers take [IssueDao.observeAllBrief]: every row, each
 * description cut to [DESCRIPTION_BRIEF_CHARS], everything else as stored.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], application = Application::class)
class IssueBriefReadHeapGuardTest {

    private lateinit var db: ExponentialDatabase

    @Before
    fun setUp() {
        db = Room.inMemoryDatabaseBuilder(RuntimeEnvironment.getApplication(), ExponentialDatabase::class.java).build()
    }

    @After
    fun tearDown() {
        db.close()
    }

    private fun issue(i: Int) = IssueEntity(
        id = "i-%05d".format(i),
        boardId = "b-${i % 4}",
        number = i,
        identifier = "EXP-$i",
        title = "Issue $i",
        description = if (i % 10 == 0) null else "résumé of issue $i: " + "a long description paragraph ".repeat(150),
        status = "backlog",
        statusId = "st-$i",
        priority = "none",
        assigneeId = "u-1",
        creatorId = "u-2",
        sortOrder = i.toDouble(),
        estimate = i % 5,
        createdAt = "2026-12-15T00:00:00Z",
        updatedAt = "2026-12-15T00:00:%02dZ".format(i % 60),
    )

    @Test
    fun theBriefReadKeepsEveryRowWithItsDescriptionCut() = runBlocking<Unit> {
        val n = 1_000
        val dao = db.issueDao()
        for (i in 0 until n) dao.upsert(issue(i))
        val whole = withTimeout(10_000) { dao.observeAll().first { it.size == n } }
        val brief = withTimeout(10_000) { dao.observeAllBrief().first { it.size == n } }
        assertEquals(whole.map { it.id }, brief.map { it.id })
        for ((w, b) in whole.zip(brief)) {
            assertEquals(w.copy(description = null), b.copy(description = null))
            assertEquals(w.description?.take(DESCRIPTION_BRIEF_CHARS), b.description)
        }
        val wholeBytes = retainedSize(whole)
        val briefBytes = retainedSize(brief)
        println("EXP-2793: $n issues, whole read retains ${wholeBytes / 1_000} kB, brief ${briefBytes / 1_000} kB")
        assertTrue("brief read retained $briefBytes B of $wholeBytes", briefBytes * 4 < wholeBytes)
    }

    /**
     * #EXP-2909: a screen under a chat (the board list, My Issues, the issue
     * page) holds the chat's own row instances, never a second copy.
     */
    @Test
    fun aBoardAndMyIssuesHoldTheRowsOfTheBriefRead() = runBlocking<Unit> {
        val n = 400
        val dao = db.issueDao()
        for (i in 0 until n) dao.upsert(issue(i))
        val held = withTimeout(10_000) { dao.observeAllBrief().first { it.size == n } }
        val byId = held.associateBy { it.id }
        val board = withTimeout(10_000) { dao.observeByBoard("b-1").first() }
        val mine = withTimeout(10_000) { dao.observeByAssignee("u-1").first() }
        assertEquals((0 until n).filter { it % 4 == 1 }.map { "i-%05d".format(it) }, board.map { it.id })
        assertEquals(held.map { it.id }, mine.map { it.id })
        for (row in board + mine) assertSame(byId.getValue(row.id), row)
    }
}
