package com.exponential.app.data.electric

import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Test

/** #ERR-63: a failed lookup is "not found", a cancelled one stops its caller. */
@OptIn(ExperimentalCoroutinesApi::class)
class OrNullTest {
    @Test
    fun aFailedLookupIsNull() = runTest {
        assertEquals("s1", orNull { "s1" })
        assertNull(orNull<String> { error("no such table") })
    }

    @Test
    fun aCancelledLookupNeverReachesTheNavigation() = runTest {
        var navigated = false
        val effect = launch {
            orNull { CompletableDeferred<String>().await() }
            navigated = true
        }
        runCurrent()
        effect.cancel()
        effect.join()
        assertFalse(navigated)
    }
}
