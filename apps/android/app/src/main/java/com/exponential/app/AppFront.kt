package com.exponential.app

import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.first

/**
 * #ERR-59: whether the person has the app in front of them. Android ends a
 * hidden app that takes more than 2 % CPU ("excessive resource usage"), and
 * every push wakes one, often in a fresh process. The sync is parked while
 * hidden, so the database doesn't change: whatever reads whole tables waits
 * for [shown], and anything on a clock runs only while [inFront].
 */
object AppFront {
    private val front = MutableStateFlow(false)
    private val seen = MutableStateFlow(false)

    /** On screen now. */
    val inFront: StateFlow<Boolean> = front.asStateFlow()

    /** Was on screen at least once in this process. */
    val shown: StateFlow<Boolean> = seen.asStateFlow()

    /** ExponentialApp's process lifecycle. */
    fun set(on: Boolean) {
        front.value = on
        if (on) seen.value = true
    }

    suspend fun awaitShown() {
        seen.first { it }
    }
}
