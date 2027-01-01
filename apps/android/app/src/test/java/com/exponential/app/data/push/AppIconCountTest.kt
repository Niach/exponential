package com.exponential.app.data.push

import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Test

/** #ERR-59: a hidden app counts once, however many pushes and processes ask. */
class AppIconCountTest {
    private var slot: String? = null
    private var reads = 0
    private var front = false

    /** A new instance = a new process over the same storage. */
    private fun process() = AppIconCount({ slot }, { slot = it })

    private fun AppIconCount.ask(number: Int, vararg accounts: String, whole: Boolean = true) = runBlocking {
        count(accounts.toList(), { front }) {
            reads++
            AppIconCount.Read(number, whole)
        }
    }

    @Test
    fun `pushes to a hidden app read the chats once, across processes`() {
        assertEquals(3, process().ask(3, "a", "b"))
        repeat(5) { assertEquals(3, process().ask(9, "b", "a")) }
        assertEquals(1, reads)
    }

    @Test
    fun `an open app always reads, and opening it ends the kept number`() {
        val badge = process()
        badge.ask(3, "a")
        front = true
        badge.forget()
        assertEquals(4, badge.ask(4, "a"))
        assertEquals(5, badge.ask(5, "a"))
        front = false
        assertEquals("what it read while open was not kept", 6, badge.ask(6, "a"))
        assertEquals(6, badge.ask(7, "a"))
    }

    @Test
    fun `another set of accounts reads again`() {
        process().ask(3, "a", "b")
        assertEquals(1, process().ask(1, "a"))
        assertEquals(2, reads)
    }

    @Test
    fun `a read that missed an account, or that the app was opened under, is not kept`() {
        process().ask(0, "a", whole = false)
        assertEquals(2, process().ask(2, "a"))
        slot = null
        val opened = runBlocking {
            process().count(listOf("a"), { front }) {
                front = true
                AppIconCount.Read(8, true)
            }
        }
        assertEquals(8, opened)
        assertEquals(null, slot)
        // Opened and hidden again while one count ran: its number is an old one.
        front = false
        val badge = process()
        runBlocking {
            badge.count(listOf("a"), { front }) {
                badge.forget()
                AppIconCount.Read(8, true)
            }
        }
        assertEquals(null, slot)
    }
}
