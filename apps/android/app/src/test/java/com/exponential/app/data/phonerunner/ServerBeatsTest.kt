package com.exponential.app.data.phonerunner

import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Test

/** #EXP-2782: the phone runner beats on every signed-in server; one failing server never blocks the rest. */
class ServerBeatsTest {
    private val calls = mutableListOf<String>()
    private val down = mutableSetOf<String>()

    private val beats = ServerBeats(
        register = { id, launch, hasModel ->
            if (id in down) error("$id is away")
            calls += "register $id launch=$launch model=$hasModel"
        },
        heartbeat = { id ->
            if (id in down) error("$id is away")
            calls += "heartbeat $id"
        },
        bind = { id -> calls += "bind $id"; true },
    )

    @Test
    fun everyServerRegistersThenBeatsInOneTick() = runBlocking {
        assertEquals(emptyMap<String, Throwable>(), beats.tick(listOf("a", "b"), hasModel = true))
        assertEquals(
            listOf("register a launch=true model=true", "bind a", "register b launch=true model=true", "bind b"),
            calls,
        )
        calls.clear()
        beats.tick(listOf("a", "b"), hasModel = true)
        assertEquals(listOf("heartbeat a", "heartbeat b"), calls)
    }

    @Test
    fun oneServerDownDoesNotBlockTheOthers() = runBlocking {
        beats.tick(listOf("a", "b", "c"), hasModel = false)
        calls.clear()
        down += "a"
        val failed = beats.tick(listOf("a", "b", "c"), hasModel = false)
        assertEquals(setOf("a"), failed.keys)
        assertEquals(listOf("heartbeat b", "heartbeat c"), calls)

        // Back: the refused server registers again (not a launch, its install already bound).
        calls.clear()
        down.clear()
        assertEquals(emptyMap<String, Throwable>(), beats.tick(listOf("a", "b", "c"), hasModel = false))
        assertEquals(listOf("register a launch=false model=false", "heartbeat b", "heartbeat c"), calls)
    }

    @Test
    fun aServerDownFromTheStartStillLetsTheOthersRegister() = runBlocking {
        down += "a"
        val failed = beats.tick(listOf("a", "b"), hasModel = true)
        assertEquals(setOf("a"), failed.keys)
        assertEquals(listOf("register b launch=true model=true", "bind b"), calls)
    }

    @Test
    fun aModelChangeRegistersAgainOnEveryServer() = runBlocking {
        beats.tick(listOf("a", "b"), hasModel = false)
        calls.clear()
        beats.tick(listOf("a", "b"), hasModel = true)
        assertEquals(listOf("register a launch=false model=true", "register b launch=false model=true"), calls)
    }

    @Test
    fun signingOutDropsTheServerAndSigningInIsAFreshLaunch() = runBlocking {
        beats.tick(listOf("a", "b"), hasModel = true)
        calls.clear()
        beats.tick(listOf("b"), hasModel = true)
        assertEquals(listOf("heartbeat b"), calls)
        calls.clear()
        beats.tick(listOf("a", "b"), hasModel = true)
        assertEquals(listOf("register a launch=true model=true", "bind a", "heartbeat b"), calls)
    }
}
