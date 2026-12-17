package com.exponential.app.data.phonerunner

import kotlinx.coroutines.CancellationException

/**
 * #EXP-2782 (no active account): the phone runner's register/heartbeat for
 * EVERY signed-in server in one tick (one wake-up for them all). Each server
 * keeps its own state (registered with or without a model, install bound,
 * first register = a launch); a server that refuses or is away fails alone
 * and registers again next tick, the others beat on. A server signed out
 * drops its state, so signing in again is a fresh launch.
 */
internal class ServerBeats(
    /** `devices.register` on [accountId] ([launch] = the first one this run). */
    private val register: suspend (accountId: String, launch: Boolean, hasModel: Boolean) -> Unit,
    /** `devices.heartbeat` on [accountId]. */
    private val heartbeat: suspend (accountId: String) -> Unit,
    /** Binds the eNet install to the row on [accountId]; true = bound. */
    private val bind: suspend (accountId: String) -> Boolean,
) {
    private class State {
        var launch = true
        var registered: Boolean? = null
        var bound = false
    }

    private val states = mutableMapOf<String, State>()

    /** One beat on each of [accountIds]; the failures by account (empty = all beat). */
    suspend fun tick(accountIds: List<String>, hasModel: Boolean): Map<String, Throwable> {
        states.keys.retainAll(accountIds.toSet())
        val failed = linkedMapOf<String, Throwable>()
        for (accountId in accountIds) {
            val state = states.getOrPut(accountId) { State() }
            try {
                if (state.registered != hasModel) {
                    register(accountId, state.launch, hasModel)
                    state.launch = false
                    state.registered = hasModel
                    if (!state.bound) state.bound = bind(accountId)
                } else {
                    heartbeat(accountId)
                }
            } catch (err: CancellationException) {
                throw err
            } catch (err: Throwable) {
                // A refused beat (the row removed, the server away): register again next tick.
                state.registered = null
                failed[accountId] = err
            }
        }
        return failed
    }
}
