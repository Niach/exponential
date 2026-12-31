package com.exponential.app.domain

import java.util.concurrent.ConcurrentHashMap
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.SharedFlow

/**
 * #EXP-3000 (merge-train.json `approvalChanges`, web `seen-head.ts`): what the
 * app showed of a pull request's changes; an approval names that commit. A
 * refusal ("has new commits") takes it back until the changes were on screen
 * again.
 */
object SeenHeads {
    /** `Refused` / `Shown` = the state moved; `Look` = a press asks for the
     *  changes. */
    enum class Change { Refused, Shown, Look }

    data class Event(val pullRequestId: String, val change: Change)

    private val states = ConcurrentHashMap<String, MergeTrain.ApprovalChanges>()
    private val _events = MutableSharedFlow<Event>(extraBufferCapacity = 32)
    val events: SharedFlow<Event> = _events

    private fun step(pullRequestId: String, event: MergeTrain.ApprovalEvent) {
        states[pullRequestId] = MergeTrain.approvalChanges(of(pullRequestId), event)
    }

    fun of(pullRequestId: String): MergeTrain.ApprovalChanges =
        states[pullRequestId] ?: MergeTrain.ApprovalChanges()

    fun loaded(pullRequestId: String, headSha: String?, files: Int) =
        step(pullRequestId, MergeTrain.ApprovalEvent.Loaded(headSha, files))

    /** The changes themselves are on screen. */
    fun shown(pullRequestId: String, headSha: String?) {
        step(pullRequestId, MergeTrain.ApprovalEvent.Shown(headSha))
        _events.tryEmit(Event(pullRequestId, Change.Shown))
    }

    /** An approval was refused: another commit is newest by now. */
    fun refused(pullRequestId: String) {
        step(pullRequestId, MergeTrain.ApprovalEvent.Refused)
        _events.tryEmit(Event(pullRequestId, Change.Refused))
    }

    /** A press opens the changes: a failed load loads them again. */
    fun look(pullRequestId: String) {
        _events.tryEmit(Event(pullRequestId, Change.Look))
    }

    /** Whether changes loaded at [headSha] ([failed] = none: the load failed)
     *  load again after [change]. */
    fun loadsAgain(pullRequestId: String, change: Change, headSha: String?, failed: Boolean): Boolean = when (change) {
        Change.Refused -> true
        Change.Look -> failed
        Change.Shown -> !failed && headSha != null && headSha != of(pullRequestId).changes
    }
}
