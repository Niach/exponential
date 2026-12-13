package com.exponential.app.data.electric

import java.io.IOException
import kotlinx.coroutines.CancellationException
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test

/** #ERR-54 follow-up: the sync path's VM-error rule. */
class FatalTest {
    @Test
    fun aVmErrorIsFatalAnywhereInTheCauseChain() {
        val oom = OutOfMemoryError("chunk")
        assertSame(oom, oom.fatalCause())
        assertSame(oom, IOException("read", CancellationException("call", oom)).fatalCause())
        val overflow = StackOverflowError()
        assertSame(overflow, RuntimeException(overflow).fatalCause())
    }

    @Test
    fun ordinaryFailuresAreNotFatal() {
        assertNull(IOException("HTTP 500").fatalCause())
        assertNull(CancellationException("kick").fatalCause())
        assertNull(IllegalStateException(IOException("reset")).fatalCause())
    }

    @Test
    fun runNonFatalCatchesFailuresButLetsAnOomThrough() {
        val failure = runNonFatal { throw IOException("HTTP 500") }
        assertTrue(failure.exceptionOrNull() is IOException)
        assertEquals(3, runNonFatal { 3 }.getOrNull())
        try {
            runNonFatal { throw IOException("wrapped", OutOfMemoryError("chunk")) }
            fail("an OOM must escape runNonFatal")
        } catch (error: OutOfMemoryError) {
            assertEquals("chunk", error.message)
        }
    }

    /** The subset snapshot decoders no longer turn an OOM into a "bad body" IOException. */
    @Test
    fun aSnapshotDecodeStillRejectsABadBody() {
        val json = kotlinx.serialization.json.Json { ignoreUnknownKeys = true }
        try {
            MessageSnapshot.rows(json, "not json")
            fail("a bad body must throw")
        } catch (error: IOException) {
            assertNull(error.fatalCause())
        }
    }
}
