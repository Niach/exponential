package com.exponential.app

import com.exponential.app.AppExits.Exit
import org.junit.Assert.assertEquals
import org.junit.Test

/** #ERR-59: which ends of a former process become an event. */
class AppExitsTest {
    private fun exit(at: Long, reason: Int, importance: Int = 100) = Exit(at, reason, 0, importance, 0, 0, null)

    @Test
    fun `failures newer than the last told one, oldest first`() {
        val native = exit(30, AppExits.REASON_CRASH_NATIVE)
        val memory = exit(20, AppExits.REASON_LOW_MEMORY)
        val told = exit(10, AppExits.REASON_CRASH)
        assertEquals(listOf(memory, native), AppExits.untold(listOf(native, memory, told), toldMs = 10))
    }

    @Test
    fun `a cached app reclaimed, a swipe away and an ANR say nothing`() {
        val exits = listOf(
            exit(1, AppExits.REASON_LOW_MEMORY, importance = 400),
            exit(2, AppExits.REASON_SIGNALED, importance = 400),
            exit(3, android.app.ApplicationExitInfo.REASON_USER_REQUESTED),
            exit(4, android.app.ApplicationExitInfo.REASON_ANR),
        )
        assertEquals(emptyList<Exit>(), AppExits.untold(exits, toldMs = 0))
    }

    @Test
    fun `the memory limit is told under one name, any other REASON_OTHER is not`() {
        val limit = Exit(1, AppExits.REASON_OTHER, 0, 400, 0, 0, "MemoryLimiter:AnonSwap")
        val newer = exit(2, AppExits.REASON_MEMORY_LIMITER, importance = 400)
        val cached = Exit(3, AppExits.REASON_OTHER, 0, 400, 0, 0, "too many cached")
        assertEquals(listOf(limit, newer), AppExits.untold(listOf(cached, newer, limit), toldMs = 0))
        assertEquals(listOf("memory limit", "memory limit"), listOf(limit, newer).map(AppExits::name))
    }

    @Test
    fun `the tags carry Android's own words and whether this version was ended`() {
        val cpu = Exit(1_000, AppExits.REASON_EXCESSIVE, 0, 400, 2_048, 4_096, "excessive cpu 9000 during\n300000 dur=900001 limit=2")
        val tags = AppExits.tags(cpu, updatedMs = 1_000)
        assertEquals("excessive cpu 9000 during 300000 dur=900001 limit=2", tags["exit_detail"])
        assertEquals("this", tags["exit_version"])
        assertEquals("1970-01-01T00:00:01Z", tags["exit_at"])
        assertEquals("4", tags["exit_rss_mb"])
        assertEquals("older", AppExits.tags(cpu, updatedMs = 1_001)["exit_version"])
        assertEquals("none", AppExits.tags(exit(1, AppExits.REASON_CRASH), 0)["exit_detail"])
        assertEquals(200, AppExits.tags(cpu.copy(description = "x".repeat(500)), 0)["exit_detail"]?.length)
    }
}
