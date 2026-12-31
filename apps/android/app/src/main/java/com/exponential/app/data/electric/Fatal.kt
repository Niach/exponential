package com.exponential.app.data.electric

import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive

/**
 * #ERR-54 follow-up: the sync path never treats a VM error as a retryable
 * failure. ANDROID-43 was `ShapeClient.runLoop` catching an
 * `OutOfMemoryError` as a transport error and re-requesting the very chunk
 * that ran the heap out, three times in nine seconds, until the next OOM
 * landed somewhere it could not be caught.
 *
 * A VM error crashes the process instead (reported as fatal). Nothing is
 * lost by that: a response's rows commit in ONE transaction and its cursor is
 * written right after, so the next launch resumes at the last committed
 * response instead of offset=-1. Backing off in-process instead would keep
 * every other shape allocating on a heap in an unknown state and hide the
 * failure from the crash reporter.
 */
internal fun Throwable.fatalCause(): VirtualMachineError? {
    var t: Throwable? = this
    var depth = 0
    // ktor and Room may wrap the error; a bounded walk guards against cycles.
    while (t != null && depth < 16) {
        if (t is VirtualMachineError) return t
        t = t.cause
        depth++
    }
    return null
}

/** Throws the VM error in this throwable's cause chain, if there is one. */
internal fun Throwable.rethrowIfFatal() {
    fatalCause()?.let { throw it }
}

/** [runCatching] that lets a VM error (an OOM) through. */
internal inline fun <T> runNonFatal(block: () -> T): Result<T> =
    try {
        Result.success(block())
    } catch (error: Throwable) {
        error.rethrowIfFatal()
        Result.failure(error)
    }

/**
 * [block]'s value, null when it fails. A CANCELLED caller stops here instead
 * (#ERR-63): read as "not found", the cancellation let the deep-link drain of a
 * destroyed activity go on and navigate its dead controller, which crashed.
 */
internal suspend inline fun <T> orNull(block: () -> T): T? {
    val result = runCatching(block)
    currentCoroutineContext().ensureActive()
    return result.getOrNull()
}
