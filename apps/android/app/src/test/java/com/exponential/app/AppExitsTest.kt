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
}
