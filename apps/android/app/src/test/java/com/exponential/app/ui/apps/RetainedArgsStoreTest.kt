package com.exponential.app.ui.apps

import androidx.lifecycle.ViewModel
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.ViewModelStore
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotSame
import org.junit.Assert.assertSame
import org.junit.Test

/**
 * #EXP-2244: the Assistant tab's chat keeps its view models across a tab
 * switch: the same key hands the same store back, another key (a new
 * landing, another conversation) or its owner's [RetainedArgsStore.clear]
 * ends them.
 */
class RetainedArgsStoreTest {

    private class Probe : ViewModel() {
        var cleared = 0
        override fun onCleared() {
            cleared += 1
        }
    }

    private fun ViewModelStore.probe(): Probe = ViewModelProvider.create(this, FACTORY)[Probe::class]

    @Test
    fun `the same key keeps the store and its view models`() {
        val retained = RetainedArgsStore()
        val first = retained.storeFor("a" to mapOf("sessionId" to "s1"))
        val model = first.probe()
        val again = retained.storeFor("a" to mapOf("sessionId" to "s1"))
        assertSame(first, again)
        assertSame(model, again.probe())
        assertEquals(0, model.cleared)
    }

    @Test
    fun `another key clears the previous store`() {
        val retained = RetainedArgsStore()
        val first = retained.storeFor(0 to mapOf("sessionId" to "s1"))
        val model = first.probe()
        val next = retained.storeFor(1 to mapOf("sessionId" to "s1"))
        assertNotSame(first, next)
        assertEquals(1, model.cleared)
        assertNotSame(model, next.probe())
    }

    @Test
    fun `clear ends the kept view models and a later ask starts fresh`() {
        val retained = RetainedArgsStore()
        val first = retained.storeFor(0 to emptyMap<String, String?>())
        val model = first.probe()
        retained.clear()
        assertEquals(1, model.cleared)
        assertNotSame(first, retained.storeFor(0 to emptyMap<String, String?>()))
    }

    private companion object {
        val FACTORY = object : ViewModelProvider.Factory {
            @Suppress("UNCHECKED_CAST")
            override fun <T : ViewModel> create(modelClass: Class<T>): T = Probe() as T
        }
    }
}
