package com.exponential.app

import io.sentry.SentryEvent
import io.sentry.protocol.SentryException
import io.sentry.protocol.SentryStackFrame
import io.sentry.protocol.SentryStackTrace
import org.junit.Assert.assertEquals
import org.junit.Assert.assertSame
import org.junit.Test

/** #ERR-56: GlitchTip retraces only values[0], so it must be the one with frames. */
class ExceptionOrderTest {
    private fun ex(type: String, frames: Int) = SentryException().apply {
        this.type = type
        stacktrace = SentryStackTrace(List(frames) { SentryStackFrame().apply { function = "f$it" } })
    }

    private fun event(vararg values: SentryException) = SentryEvent().apply { exceptions = values.toList() }

    private fun types(e: SentryEvent) = e.exceptions!!.map { it.type }

    @Test
    fun `the 0_14_180 OOM shape puts the OOM first and keeps both`() {
        val oom = ex("OutOfMemoryError", 14)
        val e = ExceptionOrder.framesFirst(event(ex("sd4", 0), oom))
        assertEquals(listOf("OutOfMemoryError", "sd4"), types(e))
        assertSame(oom, e.exceptions!![0])
        assertEquals(14, e.exceptions!![0].stacktrace!!.frames!!.size)
        assertEquals(0, e.exceptions!![1].stacktrace!!.frames!!.size)
    }

    @Test
    fun `leading empties move behind the first with frames, rest keep order`() {
        val e = ExceptionOrder.framesFirst(event(ex("a", 0), ex("b", 0), ex("C", 3), ex("d", 0), ex("E", 2)))
        assertEquals(listOf("C", "a", "b", "d", "E"), types(e))
    }

    @Test
    fun `a null stacktrace counts as empty`() {
        val e = ExceptionOrder.framesFirst(event(SentryException().apply { type = "n" }, ex("F", 1)))
        assertEquals(listOf("F", "n"), types(e))
    }

    @Test
    fun `all empty leaves the event as is`() {
        val values = listOf(ex("a", 0), ex("b", 0))
        val e = SentryEvent().apply { exceptions = values }
        ExceptionOrder.framesFirst(e)
        assertEquals(listOf("a", "b"), types(e))
    }

    @Test
    fun `already ordered is unchanged`() {
        val e = ExceptionOrder.framesFirst(event(ex("F", 2), ex("a", 0), ex("G", 1)))
        assertEquals(listOf("F", "a", "G"), types(e))
    }

    @Test
    fun `a single exception and none stay unchanged`() {
        assertEquals(listOf("only"), types(ExceptionOrder.framesFirst(event(ex("only", 0)))))
        assertEquals(listOf("only"), types(ExceptionOrder.framesFirst(event(ex("only", 5)))))
        val none = SentryEvent()
        assertSame(none, ExceptionOrder.framesFirst(none))
    }

    @Test
    fun `the pure reorder works on any list`() {
        assertEquals(listOf(2, 0, 1, 0), ExceptionOrder.framesFirst(listOf(0, 1, 2, 0)) { it == 2 })
        assertEquals(listOf(0, 0), ExceptionOrder.framesFirst(listOf(0, 0)) { it == 2 })
    }
}
